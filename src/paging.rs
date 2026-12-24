//! Whether a list goes on after the page just printed, and which flag reads on.
//!
//! The API caps a page (50 rows on most routes) whatever `--limit` asks for, so a list
//! that is cut off has to say so in both output modes ([`Paging::emit`]):
//!
//! - text: a footer under the table, on stdout.
//! - json: a `paging` notice on stderr (see `notices`), only when there is more. When
//!   the command succeeded, its absence means the list ended here.

use colored::Colorize;
use serde_json::{json, Map, Value};

use crate::commands::ReadFilter;
use crate::config::OutputFormat;
use crate::notices;
use crate::render::sanitize;

/// Where a printed page sits in its list. Built by one of the constructors, one per
/// way the API pages; `None` from them means the API said nothing about paging.
#[derive(Debug, Clone, PartialEq)]
pub struct Paging {
    /// The footer's parts, joined with ` · `.
    parts: Vec<String>,
    /// The `paging` notice without `next`.
    facts: Map<String, Value>,
    /// The flag (or whole command) that reads on, when there is more.
    next: Option<String>,
}

fn facts(pairs: Value) -> Map<String, Value> {
    pairs.as_object().cloned().unwrap_or_default()
}

impl Paging {
    /// A page-numbered list, from the `meta` beside its rows.
    pub fn from_meta(meta: Option<&Value>) -> Option<Self> {
        let num = |key: &str| meta?.get(key).and_then(Value::as_u64);
        let page = num("page")?;
        let total_pages = num("total_pages").unwrap_or(page);
        // A key that may not read every nest gets `total` recounted over this page alone,
        // while `total_pages` still counts the whole list. Leave out a total that can't be.
        let total = num("total").filter(|t| {
            let full_pages = total_pages.saturating_sub(1);
            num("per_page").is_none_or(|per| full_pages == 0 || *t > per.saturating_mul(full_pages))
        });

        let mut parts = vec![format!("page {page}/{total_pages}")];
        let mut facts = facts(json!({ "page": page, "totalPages": total_pages }));
        if let Some(t) = total {
            parts.push(format!("{t} total"));
            facts.insert("total".into(), t.into());
        }
        let mut paging = Self {
            parts,
            facts,
            next: None,
        };
        if page < total_pages {
            paging.set_next_page(page + 1);
        }
        Some(paging)
    }

    /// A page of posts. With a read filter the server filters after it pages, so `meta`
    /// counts the posts the filter took out as well and is not repeated here.
    ///
    /// Unless told otherwise the server puts the matches first (unread: newest first,
    /// read: oldest first), so a page that is not full is the last one with any. In any
    /// other order they can be on every page, and only the page count says stop.
    pub fn for_posts(
        meta: Option<&Value>,
        rows: usize,
        filter: &ReadFilter,
        sort: Option<&str>,
    ) -> Option<Self> {
        let filtered = meta?.get("unreadFiltered").and_then(Value::as_bool) == Some(true);
        if !filtered {
            return Self::from_meta(meta);
        }
        let num = |key: &str| meta?.get(key).and_then(Value::as_u64);
        let (page, total_pages) = (num("page")?, num("total_pages")?);
        let matches_first = if filter.unread {
            "-createdAt"
        } else {
            "createdAt"
        };
        let ended = sort.is_none_or(|s| s == matches_first)
            && num("per_page").is_some_and(|per| (rows as u64) < per);
        if ended || page >= total_pages {
            return None;
        }
        let mut paging = Self {
            parts: vec![format!("page {page}")],
            facts: facts(json!({ "page": page, "unreadFiltered": true })),
            next: None,
        };
        paging.set_next_page(page + 1);
        Some(paging)
    }

    /// A numbered page from a route that sends no `meta`. The caller works out whether
    /// there is more.
    pub fn numbered(page: u32, more: bool) -> Option<Self> {
        let page = u64::from(page.max(1));
        more.then(|| {
            let mut paging = Self {
                parts: vec![format!("page {page}")],
                facts: facts(json!({ "page": page })),
                next: None,
            };
            paging.set_next_page(page + 1);
            paging
        })
    }

    /// A `--skip`/`--limit` list from a route that sends no `meta`: a full page may have
    /// more behind it.
    pub fn skipped(skip: u32, page_size: u32, rows: usize) -> Option<Self> {
        let rows = u32::try_from(rows).unwrap_or(u32::MAX);
        (page_size > 0 && rows >= page_size).then(|| {
            let next = skip.saturating_add(page_size);
            Self {
                parts: vec![format!(
                    "showing {}-{}",
                    skip.saturating_add(1),
                    skip.saturating_add(rows)
                )],
                facts: facts(json!({ "skip": skip, "nextSkip": next })),
                next: Some(format!("--skip {next}")),
            }
        })
    }

    /// A list that goes on from a cursor, read with `flag`.
    pub fn cursor(flag: &str, cursor: Option<&str>) -> Option<Self> {
        let cursor = sanitize(cursor?);
        Some(Self {
            parts: Vec::new(),
            facts: facts(json!({ "nextCursor": cursor })),
            next: Some(format!("{flag} {cursor}")),
        })
    }

    fn set_next_page(&mut self, page: u64) {
        self.facts.insert("nextPage".into(), page.into());
        self.next = Some(format!("--page {page}"));
    }

    /// Read on with another command: `command` goes in front of the flag.
    pub fn via(mut self, command: &str) -> Self {
        self.next = self.next.map(|flag| format!("{command} {flag}"));
        self
    }

    pub fn has_more(&self) -> bool {
        self.next.is_some()
    }

    /// `page 1/3 · 120 total · --page 2 for more`
    pub fn footer(&self) -> String {
        let mut parts = self.parts.clone();
        if let Some(next) = &self.next {
            parts.push(format!("{next} for more"));
        }
        parts.join(" · ")
    }

    /// `{"paging": {…, "next": "--page 2"}}`, or `None` when the list ends here.
    pub fn notice(&self) -> Option<Map<String, Value>> {
        let next = self.next.as_ref()?;
        let mut facts = self.facts.clone();
        facts.insert("next".into(), next.as_str().into());
        Some(Map::from_iter([("paging".into(), Value::Object(facts))]))
    }

    /// Say where the page sits: after the rows, in either output mode. `rows` is how many
    /// were printed; an empty page only gets a footer when there is more after it.
    pub fn emit(paging: Option<&Self>, rows: usize, output: OutputFormat) {
        let Some(p) = paging else { return };
        match output {
            OutputFormat::Json => {
                if let Some(n) = p.notice() {
                    notices::emit(&n, output);
                }
            }
            OutputFormat::Text => {
                if rows > 0 || p.has_more() {
                    println!("{}", p.footer().dimmed());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNREAD: ReadFilter = ReadFilter {
        unread: true,
        read: false,
    };
    const READ: ReadFilter = ReadFilter {
        unread: false,
        read: true,
    };

    #[test]
    fn meta_names_the_next_page_until_the_last() {
        let meta = json!({"page":1,"per_page":50,"total_pages":3,"total":120});
        let p = Paging::from_meta(Some(&meta)).unwrap();
        assert_eq!(p.footer(), "page 1/3 · 120 total · --page 2 for more");
        assert_eq!(
            Value::Object(p.notice().unwrap()),
            json!({"paging":{"page":1,"totalPages":3,"total":120,"nextPage":2,"next":"--page 2"}})
        );

        let meta = json!({"page":3,"per_page":50,"total_pages":3,"total":120});
        let p = Paging::from_meta(Some(&meta)).unwrap();
        assert_eq!(p.footer(), "page 3/3 · 120 total");
        assert!(p.notice().is_none());

        assert!(Paging::from_meta(None).is_none());
        assert!(Paging::from_meta(Some(&json!({"total": 4}))).is_none());
    }

    #[test]
    fn a_total_that_contradicts_the_page_count_is_left_out() {
        let meta = json!({"page":1,"per_page":50,"total_pages":3,"total":12});
        let p = Paging::from_meta(Some(&meta)).unwrap();
        assert_eq!(p.footer(), "page 1/3 · --page 2 for more");
        assert!(p.notice().unwrap()["paging"].get("total").is_none());
    }

    #[test]
    fn filtered_posts_claim_no_total_and_stop_at_a_short_page() {
        let meta =
            json!({"page":1,"per_page":50,"total_pages":3,"total":120,"unreadFiltered":true});
        let full = Paging::for_posts(Some(&meta), 50, &UNREAD, None).unwrap();
        assert_eq!(full.footer(), "page 1 · --page 2 for more");
        assert_eq!(
            Value::Object(full.notice().unwrap()),
            json!({"paging":{"page":1,"unreadFiltered":true,"nextPage":2,"next":"--page 2"}})
        );
        // The matches come first in these orders, so a short page is the last.
        assert!(Paging::for_posts(Some(&meta), 3, &UNREAD, None).is_none());
        assert!(Paging::for_posts(Some(&meta), 3, &UNREAD, Some("-createdAt")).is_none());
        assert!(Paging::for_posts(Some(&meta), 3, &READ, Some("createdAt")).is_none());
        // In any other order they can be on a later page, even after an empty one.
        assert!(Paging::for_posts(Some(&meta), 0, &UNREAD, Some("createdAt")).is_some());
        assert!(Paging::for_posts(Some(&meta), 3, &READ, Some("-createdAt")).is_some());

        let last =
            json!({"page":3,"per_page":50,"total_pages":3,"total":120,"unreadFiltered":true});
        assert!(Paging::for_posts(Some(&last), 0, &UNREAD, Some("createdAt")).is_none());
    }

    #[test]
    fn skipped_only_when_the_page_is_full() {
        let p = Paging::skipped(50, 50, 50).unwrap();
        assert_eq!(p.footer(), "showing 51-100 · --skip 100 for more");
        assert_eq!(p.notice().unwrap()["paging"]["nextSkip"], 100);
        assert!(Paging::skipped(0, 50, 30).is_none());
        assert!(Paging::skipped(0, 0, 0).is_none());
    }

    #[test]
    fn cursor_and_other_command() {
        let p = Paging::cursor("--before", Some("abc")).unwrap();
        assert_eq!(p.footer(), "--before abc for more");
        assert!(Paging::cursor("--before", None).is_none());

        let p = Paging::numbered(1, true).unwrap().via("nestr dm posts t1");
        assert_eq!(p.footer(), "page 1 · nestr dm posts t1 --page 2 for more");
        assert!(Paging::numbered(1, false).is_none());
    }
}

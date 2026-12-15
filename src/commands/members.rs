//! `nestr nests members`: who the members of a nest are, and how many.
//!
//! The server decides what "members" means by the nest's label: a circle answers
//! with its circle members (everyone filling a role in it, plus the lead and rep
//! links of its direct sub-circles), any other nest with the people it is assigned
//! to. `meta.source` says which (`circle` or `users`), and `meta.total` is the full
//! count whatever the page size.

use anyhow::Result;
use colored::Colorize;
use serde_json::Value;

use crate::api_client::{unwrap_data, NestrClient};
use crate::commands::activity::query_param_of;
use crate::config::{OutputFormat, ResolvedConfig};
use crate::render;

/// Most pages `--all` reads before it stops (at 500 a page, 100 000 people).
pub const ALL_PAGE_CAP: usize = 200;

#[derive(clap::Args, Debug)]
pub struct MembersArgs {
    /// Nest id: a circle, a role, or any other nest. A circle answers with its
    /// members; any other nest with the people it is assigned to (a role's fillers).
    pub id: String,
    /// For a circle: also count everyone filling a role anywhere beneath it,
    /// sub-circles included.
    #[arg(long)]
    pub include_sub_circles: bool,
    /// Include people suspended in the workspace.
    #[arg(long)]
    pub include_suspended: bool,
    /// Page size: the server's default is 200, at most 500. The total printed is
    /// always the full count.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=500))]
    pub limit: Option<u32>,
    /// Continue from this cursor: the one printed under the previous page (with
    /// `-o json` it is `next_cursor` in the meta line on stderr).
    #[arg(long, conflicts_with = "all")]
    pub after: Option<String>,
    /// Read every page and print everyone.
    #[arg(long)]
    pub all: bool,
}

/// The query params a members read passes through.
#[derive(Debug, Clone, Default)]
pub struct MembersQuery {
    pub include_sub_circles: bool,
    pub include_suspended: bool,
    pub limit: Option<u32>,
}

/// One page of members and the cursor for the next page, when there is one.
#[derive(Debug, Clone)]
pub struct MembersPage {
    pub users: Vec<Value>,
    pub meta: Option<Value>,
    pub next: Option<String>,
}

/// Every page read by `--all`. `meta` is the first page's (its `total` is the
/// full count); `capped` is true when the page cap stopped the read early.
#[derive(Debug, Clone)]
pub struct AllMembers {
    pub users: Vec<Value>,
    pub meta: Option<Value>,
    pub capped: bool,
}

pub async fn fetch_page(
    client: &NestrClient,
    id: &str,
    q: &MembersQuery,
    after: Option<&str>,
) -> crate::error::Result<MembersPage> {
    let limit = q.limit.map(|n| n.to_string());
    let mut params: Vec<(&str, &str)> = Vec::new();
    if q.include_sub_circles {
        params.push(("includeSubCircles", "true"));
    }
    if q.include_suspended {
        params.push(("includeSuspended", "true"));
    }
    if let Some(l) = &limit {
        params.push(("limit", l));
    }
    if let Some(a) = after {
        params.push(("after", a));
    }
    let raw: Value = client.get(&format!("/nests/{id}/members"), &params).await?;
    let (data, meta, links) = unwrap_data(raw);
    let users = match data {
        Value::Array(a) => a,
        _ => Vec::new(),
    };
    let has_more = meta
        .as_ref()
        .and_then(|m| m.get("has_more"))
        .and_then(Value::as_bool);
    let next = links
        .as_ref()
        .and_then(|l| l.get("next"))
        .and_then(Value::as_str)
        .and_then(|n| query_param_of(n, "after"))
        .filter(|_| has_more != Some(false));
    Ok(MembersPage { users, meta, next })
}

/// Follow the `after` cursor until the last page, a cursor that does not move,
/// or `max_pages`.
pub async fn fetch_all(
    client: &NestrClient,
    id: &str,
    q: &MembersQuery,
    max_pages: usize,
) -> crate::error::Result<AllMembers> {
    let mut users = Vec::new();
    let mut meta = None;
    let mut after: Option<String> = None;
    for _ in 0..max_pages.max(1) {
        let page = fetch_page(client, id, q, after.as_deref()).await?;
        users.extend(page.users);
        if meta.is_none() {
            meta = page.meta;
        }
        match page.next {
            Some(c) if after.as_deref() != Some(c.as_str()) => after = Some(c),
            _ => {
                return Ok(AllMembers {
                    users,
                    meta,
                    capped: false,
                })
            }
        }
    }
    Ok(AllMembers {
        users,
        meta,
        capped: true,
    })
}

fn str_at<'a>(v: &'a Value, keys: &[&str]) -> &'a str {
    let mut cur = v;
    for k in keys {
        match cur.get(k) {
            Some(next) => cur = next,
            None => return "",
        }
    }
    cur.as_str().unwrap_or("")
}

/// Whether a member is suspended in the workspace the list was read in: the
/// server puts `suspended` in `workspaces[<id>]` for that workspace. When the
/// active workspace is known and the reply has its entry, only that entry counts;
/// otherwise the reply's single entry (the nest's own workspace) does.
fn is_suspended(user: &Value, workspace: Option<&str>) -> bool {
    let Some(ws) = user.get("workspaces").and_then(Value::as_object) else {
        return false;
    };
    let has_suspended = |roles: &Value| {
        roles
            .as_array()
            .is_some_and(|r| r.iter().any(|x| x == "suspended"))
    };
    match workspace.and_then(|id| ws.get(id)) {
        Some(roles) => has_suspended(roles),
        None => ws.values().any(has_suspended),
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The text view: a table of names and a footer with the count, what kind of
/// members these are, and how to read on when there are more.
pub fn members_text(
    users: &[Value],
    meta: Option<&Value>,
    next: Option<&str>,
    workspace: Option<&str>,
) -> String {
    let source = meta.map(|m| str_at(m, &["source"])).unwrap_or("");
    let total = meta
        .and_then(|m| m.get("total"))
        .and_then(Value::as_u64)
        .unwrap_or(users.len() as u64);
    let sub_circles = meta
        .and_then(|m| m.get("includeSubCircles"))
        .and_then(Value::as_bool)
        == Some(true);
    let (one, many) = if source == "users" {
        ("assignee", "assignees")
    } else {
        ("circle member", "circle members")
    };

    if users.is_empty() && total == 0 {
        let msg = if source == "users" {
            "No one is assigned to this nest, so it has no members."
        } else {
            "This circle has no members."
        };
        return msg.yellow().to_string();
    }

    let rows: Vec<Vec<String>> = users
        .iter()
        .map(|u| {
            let mut note = Vec::new();
            if u.get("bot").and_then(Value::as_bool) == Some(true) {
                note.push("bot");
            }
            if is_suspended(u, workspace) {
                note.push("suspended");
            }
            vec![
                str_at(u, &["profile", "fullName"]).to_string(),
                str_at(u, &["username"]).to_string(),
                str_at(u, &["_id"]).to_string(),
                note.join(", "),
            ]
        })
        .collect();
    let mut out = render::format_table(&["NAME", "USERNAME", "ID", "NOTE"], rows);

    let shown = users.len() as u64;
    let mut footer = if shown < total {
        format!("{shown} of {}", plural(total, one, many))
    } else {
        plural(total, one, many)
    };
    if source == "users" {
        footer.push_str(" (this nest is not a circle: these are the people it is assigned to)");
    } else if sub_circles {
        footer.push_str(", sub-circles included");
    }
    if let Some(c) = next {
        footer.push_str(&format!(
            " · --after {} for more, or --all",
            render::sanitize(c)
        ));
    }
    out.push('\n');
    out.push_str(&footer.dimmed().to_string());
    out
}

/// Print one result: `-o json` prints the bare user array on stdout and the meta,
/// with `next_cursor`, as one line on stderr.
fn output(
    users: &[Value],
    meta: Option<Value>,
    next: Option<&str>,
    cfg: &ResolvedConfig,
) -> Result<()> {
    let format = cfg.output;
    match format {
        OutputFormat::Json => {
            render::print_json(&Value::Array(users.to_vec()))?;
            let mut m = match meta {
                Some(Value::Object(m)) => m,
                _ => serde_json::Map::new(),
            };
            m.insert(
                "next_cursor".into(),
                next.map_or(Value::Null, |c| Value::String(c.into())),
            );
            render::emit_meta(Some(&Value::Object(m)), format);
        }
        OutputFormat::Text => {
            let ws = Some(cfg.workspace_id.as_str()).filter(|w| !w.is_empty());
            println!("{}", members_text(users, meta.as_ref(), next, ws))
        }
    }
    Ok(())
}

pub async fn run(args: MembersArgs, cfg: &ResolvedConfig, client: &NestrClient) -> Result<()> {
    let q = MembersQuery {
        include_sub_circles: args.include_sub_circles,
        include_suspended: args.include_suspended,
        // --all reads the largest pages the server allows unless told otherwise.
        limit: args.limit.or(args.all.then_some(500)),
    };
    if args.all {
        let all = fetch_all(client, &args.id, &q, ALL_PAGE_CAP).await?;
        if all.capped {
            eprintln!(
                "{}",
                format!(
                    "Stopped after {ALL_PAGE_CAP} pages ({} people); the list goes on.",
                    all.users.len()
                )
                .yellow()
            );
        }
        output(&all.users, all.meta, None, cfg)
    } else {
        let page = fetch_page(client, &args.id, &q, args.after.as_deref()).await?;
        output(&page.users, page.meta, page.next.as_deref(), cfg)
    }
}

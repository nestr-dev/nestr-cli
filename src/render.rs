use anyhow::Result;
use colored::Colorize;
use serde_json::Value;
use tabled::builder::Builder;

use crate::config::OutputFormat;
use crate::views::{
    AgentModeView, AgentReachView, AgentView, AppView, ChangeView, ChildView, CompactNest,
    ConnectionView, ConnectorTemplateView, ConnectorView, GroupView, InsightView, LinkView,
    OccurrenceView, PartView, RoleView, StatusView, TensionView, UserView, WebhookView,
};

/// Write DEL and the C1 controls in serialized JSON as `\u00XX`. serde_json escapes
/// only the controls below 0x20, and some terminals act on a raw C1 byte (U+009B is
/// CSI). In JSON these characters can only sit inside a string, so the document
/// still parses to the same data.
pub fn escape_json_controls(json: String) -> String {
    if !json.contains(|c| matches!(c, '\u{7f}'..='\u{9f}')) {
        return json;
    }
    let mut out = String::with_capacity(json.len() + 16);
    for c in json.chars() {
        match c {
            '\u{7f}'..='\u{9f}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            _ => out.push(c),
        }
    }
    out
}

pub fn format_json(rows: &[Value]) -> Result<String> {
    Ok(escape_json_controls(serde_json::to_string_pretty(rows)?))
}

/// Pretty JSON; a single element renders as a bare object (nicer for `get`).
pub fn format_json_auto(rows: &[Value]) -> Result<String> {
    if let [row] = rows {
        Ok(escape_json_controls(serde_json::to_string_pretty(row)?))
    } else {
        format_json(rows)
    }
}

pub fn format_table(headers: &[&str], rows: Vec<Vec<String>>) -> String {
    let mut builder = Builder::default();
    builder.push_record(headers.iter().map(|h| h.to_string()));
    for row in rows {
        builder.push_record(row.iter().map(|c| clean_text(c)));
    }
    builder.build().to_string()
}

pub fn print_no_results(msg: &str) {
    println!("{}", msg.yellow());
}

/// Render a single object either as JSON or via a caller-supplied text summary.
pub fn render_object(
    value: &Value,
    output: OutputFormat,
    text_summary: impl Fn(&Value),
) -> Result<()> {
    match output {
        OutputFormat::Json => println!("{}", format_json_auto(std::slice::from_ref(value))?),
        OutputFormat::Text => text_summary(value),
    }
    Ok(())
}

/// Pretty-print a raw value as-is (array or object) — the `-o json` path.
pub fn print_json(value: &Value) -> Result<()> {
    println!(
        "{}",
        escape_json_controls(serde_json::to_string_pretty(value)?)
    );
    Ok(())
}

/// Standard compact table for any list of Nest-shaped objects.
/// A DELETED column joins only when a row was deleted (a `deleted:` or
/// `include-deleted:` search), so live listings keep their usual columns.
pub fn nest_table(nests: &[CompactNest]) -> String {
    let show_deleted = nests.iter().any(|n| n.deleted_at.is_some());
    let rows: Vec<Vec<String>> = nests
        .iter()
        .map(|n| {
            let mut row = vec![
                n.id.clone(),
                n.title.clone(),
                n.due.clone().unwrap_or_default(),
                match n.completed {
                    Some(true) => "✓".to_string(),
                    _ => String::new(),
                },
                n.labels_str(),
            ];
            if show_deleted {
                row.push(n.deleted_at.clone().unwrap_or_default());
            }
            row
        })
        .collect();
    let mut headers = vec!["ID", "TITLE", "DUE", "DONE", "LABELS"];
    if show_deleted {
        headers.push("DELETED");
    }
    format_table(&headers, rows)
}

/// Render a list of Nest-shaped objects: raw JSON, or a compact table + footers.
pub fn output_nests(
    data: &Value,
    meta: Option<&Value>,
    output: OutputFormat,
    supports_page: bool,
) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let nests: Vec<CompactNest> = serde_json::from_value(data.clone()).unwrap_or_default();
            if nests.is_empty() {
                print_no_results("No results.");
                return Ok(());
            }
            println!("{}", nest_table(&nests));
            if let Some(f) = pagination_footer(meta, supports_page) {
                println!("{f}");
            }
            print_hints(data);
        }
    }
    Ok(())
}

/// Text for one page of a series' occurrences: the series it belongs to, a table
/// keyed by INSTANT (what `skip` and `edit` take), and how to get the next page.
/// START is what the occurrence prints, which differs from its instant once moved.
pub fn occurrences_text(page: &Value) -> String {
    let series_id = page.get("seriesId").and_then(Value::as_str);
    let Some(series_id) = series_id else {
        return "This nest has no recurrence rule, so it has no occurrences. Set one with `nestr nests recurrence set <id> <RRULE>`.".yellow().to_string();
    };
    let mut out = Vec::new();
    let title = page
        .pointer("/series/title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let all_day = if page.get("allDay").and_then(Value::as_bool) == Some(true) {
        " · all-day"
    } else {
        ""
    };
    out.push(clean_text(&format!("Series {series_id}  {title}{all_day}")));
    let rows: Vec<OccurrenceView> = page
        .get("occurrences")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    if rows.is_empty() {
        out.push("No occurrences on this page.".yellow().to_string());
    } else {
        let rows = rows
            .iter()
            .map(|o| {
                vec![
                    o.instant.map(|i| i.to_string()).unwrap_or_default(),
                    o.start.clone().unwrap_or_default(),
                    o.title.clone(),
                    o.state(),
                    o.nest_id.clone().unwrap_or_default(),
                ]
            })
            .collect();
        out.push(format_table(
            &["INSTANT", "START", "TITLE", "STATE", "NEST"],
            rows,
        ));
    }
    let has_more = page.get("hasMore").and_then(Value::as_bool) == Some(true);
    if page.get("truncated").and_then(Value::as_bool) == Some(true) {
        out.push(
            "The server stopped walking the rule here; asking again from this cursor returns the same page."
                .dimmed()
                .to_string(),
        );
    } else if has_more {
        if let Some(next) = page.get("nextCursorMs").and_then(Value::as_i64) {
            out.push(
                format!("more: rerun with --cursor {next} (keep --past/--limit as they were)")
                    .dimmed()
                    .to_string(),
            );
        }
    }
    out.join("\n")
}

/// The canonical web permalink for a nest: `{host}/n/{id}`, or
/// `{host}/n/{parentId}/{id}#{tab}` when a parent context is known (opens the nest in
/// context). The path segment is `/n/` — never `/nest/`, `/nests/`, or a `#/`
/// hash route. Returns `None` for an empty id so callers can skip the line.
///
/// The `#tab` selects the parent's tab that lists the nest. Without it the web app
/// opens whichever tab this person last used there (or the first tab, on a circle
/// Structure > About), so the same link shows different things to different people.
/// It belongs to the left pane, so it is only added in the two-id form.
pub fn nest_url(
    host: &str,
    parent_id: Option<&str>,
    id: &str,
    labels: &[String],
) -> Option<String> {
    if id.is_empty() {
        return None;
    }
    let base = host.trim_end_matches('/');
    Some(
        match parent_id.filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case("inbox")) {
            Some(parent) => {
                let tab = containing_tab(labels)
                    .map(|t| format!("#{t}"))
                    .unwrap_or_default();
                format!("{base}/n/{parent}/{id}{tab}")
            }
            None => format!("{base}/n/{id}"),
        },
    )
}

/// The parent tab that lists a nest with these labels, first match wins (so a
/// scrum story labelled `project, userstory` lands on Projects). Mirrors the
/// MCP's `LABEL_CONTAINING_TAB`; an unmapped label gets no hash, and a hash naming
/// a tab the parent lacks is ignored by the app, so a miss costs nothing.
fn containing_tab(labels: &[String]) -> Option<&'static str> {
    labels.iter().find_map(|l| {
        Some(match l.as_str() {
            "project" | "individual-action" | "sprint" | "epic" => "projects",
            "task" => "tasks",
            "role" | "circle" | "anchor-circle" => "roles",
            "domain" | "policy" => "policies",
            "meeting" | "governance" | "tactical" | "tension" => "meetings",
            "metric" => "metrics",
            "checklist" => "checklists",
            "goal" | "result" => "goals",
            "skill" => "skills",
            "feedback" => "feedback",
            "note" => "notes",
            _ => return None,
        })
    })
}

/// Render a single Nest-shaped object as a detail block (or raw JSON). `host` is the
/// active profile's host, used to print the nest's canonical web permalink in text
/// mode so callers never have to guess the URL.
pub fn output_nest_detail(data: &Value, host: &str, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let n: CompactNest = serde_json::from_value(data.clone()).unwrap_or_default();
            println!("{}  [{}]", clean_text(&n.title), clean_text(&n.id));
            if let Some(p) = n.purpose.as_deref().filter(|s| !s.is_empty()) {
                println!("purpose: {}", clean_text(p));
            }
            if !n.labels.is_empty() {
                println!("labels: {}", clean_text(&n.labels_str()));
            }
            if let Some(s) = &n.start {
                println!("start: {}", clean_text(s));
            }
            if let Some(d) = &n.due {
                println!("due: {}", clean_text(d));
            }
            if n.all_day == Some(true) {
                println!("all-day: true");
            }
            if let Some(c) = n.completed {
                println!("completed: {c}");
            }
            let labels = crate::views::label_codes(&n.labels);
            if let Some(url) = nest_url(host, n.parent_id.as_deref(), &n.id, &labels) {
                println!("url: {}", sanitize(&url));
            }
            print_hints(data);
        }
    }
    Ok(())
}

/// Build a `page x/y · N total · --page n for more` footer from a `meta` object.
/// `supports_page` gates the `--page n for more` hint for commands without a
/// `--page` flag (the page/total counts still print). (COR-11)
pub fn pagination_footer(meta: Option<&Value>, supports_page: bool) -> Option<String> {
    let m = meta?;
    let page = m.get("page").and_then(Value::as_u64)?;
    let total_pages = m.get("total_pages").and_then(Value::as_u64).unwrap_or(page);
    let mut s = format!("page {page}/{total_pages}");
    if let Some(total) = m.get("total").and_then(Value::as_u64) {
        s.push_str(&format!(" · {total} total"));
    }
    if supports_page && page < total_pages {
        s.push_str(&format!(" · --page {} for more", page + 1));
    }
    Some(s.dimmed().to_string())
}

/// Footer for skip/limit-paginated lists that return no `meta` (notifications).
/// Prints when the page is full (rows == limit), pointing at the next `--skip`.
/// `limit` defaults to the server's 50 when not given. (COR-10)
pub fn skip_limit_footer(skip: u32, limit: Option<u32>, rows: usize) -> Option<String> {
    let limit = limit.unwrap_or(50);
    if rows as u32 == limit && limit > 0 {
        let next = skip + limit;
        Some(
            format!(
                "showing {}-{} · --skip {next} for more",
                skip + 1,
                skip + rows as u32
            )
            .dimmed()
            .to_string(),
        )
    } else {
        None
    }
}

/// Best-effort: surface the first `hints[].url` found anywhere in the payload.
/// Phase 1 does not request hints by default, so this is usually dormant.
pub fn hint_line(data: &Value) -> Option<String> {
    fn find(v: &Value) -> Option<String> {
        match v {
            Value::Array(a) => a.iter().find_map(find),
            Value::Object(o) => {
                if let Some(Value::Array(hints)) = o.get("hints") {
                    for h in hints {
                        if let Some(u) = h.get("url").and_then(Value::as_str) {
                            return Some(u.to_string());
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }
    find(data).map(|u| format!("next: {}", clean_text(&u)).dimmed().to_string())
}

/// One nest's hints as `- [severity] label (type)` lines, each followed by the
/// search that finds the other nests with the same problem, when it carries one.
fn nest_hint_lines(nest: &Value, indent: &str) -> Vec<String> {
    let mut out = Vec::new();
    for h in nest
        .get("hints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let s = |k: &str| clean_text(h.get(k).and_then(Value::as_str).unwrap_or(""));
        out.push(format!(
            "{indent}- [{}] {} ({})",
            s("severity"),
            s("label"),
            s("type")
        ));
        let q = h.get("query");
        let search = q.and_then(|q| q.get("search")).and_then(Value::as_str);
        let scope = q.and_then(|q| q.get("scope")).and_then(Value::as_str);
        if let (Some(search), Some(scope)) = (search, scope) {
            out.push(format!(
                "{indent}    find the rest: nestr search \"{}\" --in {}",
                clean_text(search).replace('"', "\\\""),
                clean_text(scope)
            ));
        }
    }
    out
}

/// Text lines for the `hints` on a nest, or on each nest of a listing (grouped
/// under the nest's title). Empty when nothing carries hints.
pub fn hint_lines(data: &Value) -> Vec<String> {
    match data {
        Value::Array(nests) => nests
            .iter()
            .flat_map(|n| {
                let lines = nest_hint_lines(n, "  ");
                if lines.is_empty() {
                    return lines;
                }
                let s = |k: &str| clean_text(n.get(k).and_then(Value::as_str).unwrap_or(""));
                let mut out = vec![format!("{} [{}]", s("title"), s("_id"))];
                out.extend(lines);
                out
            })
            .collect(),
        _ => nest_hint_lines(data, ""),
    }
}

/// Print the hints block, or fall back to the single `next:` url line.
fn print_hints(data: &Value) {
    let lines = hint_lines(data);
    if !lines.is_empty() {
        println!("hints:");
        for l in lines {
            println!("{l}");
        }
    } else if let Some(h) = hint_line(data) {
        println!("{h}");
    }
}

/// Compact table for roles/circles. ACC/DOM are counts; full titles live in `role_detail`.
pub fn role_table(roles: &[RoleView]) -> String {
    let rows: Vec<Vec<String>> = roles
        .iter()
        .map(|r| {
            vec![
                r.id.clone(),
                r.title.clone(),
                r.acc_titles().len().to_string(),
                r.domain_titles().len().to_string(),
                r.labels_str(),
            ]
        })
        .collect();
    format_table(&["ID", "TITLE", "ACC", "DOM", "LABELS"], rows)
}

/// Render a list of roles/circles: raw JSON, or a compact table + footer.
pub fn output_roles(
    data: &Value,
    meta: Option<&Value>,
    output: OutputFormat,
    supports_page: bool,
) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let roles: Vec<RoleView> = serde_json::from_value(data.clone()).unwrap_or_default();
            if roles.is_empty() {
                print_no_results("No results.");
                return Ok(());
            }
            println!("{}", role_table(&roles));
            if let Some(f) = pagination_footer(meta, supports_page) {
                println!("{f}");
            }
        }
    }
    Ok(())
}

/// Drop ANSI/terminal control sequences from an API-derived string before it is
/// printed to a terminal. Keeps `\n` and `\t`; removes ESC, BEL, CSI/OSC bytes,
/// bare CR, etc. Guards against OSC-52 clipboard writes, title spoofing, and
/// cursor/erase tricks authored by other workspace members (SEC-1).
pub fn sanitize(s: &str) -> String {
    remove_escape_sequences(s)
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

/// Remove whole terminal escape sequences, not only their control bytes: dropping
/// just the ESC left `[31m` behind in every table. Covers CSI (`ESC [` or the C1
/// byte, parameters, then a final byte), OSC/DCS/SOS/PM/APC strings up to BEL or
/// ST (their one-byte C1 forms too), and two-byte escapes. A lone ESC before `<` or
/// `&` is kept, so a sequence split by an HTML tag or entity still joins up once the
/// tag is stripped or the entity decoded, and is removed then.
fn remove_escape_sequences(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let csi_body = match (c, next) {
            ('\u{1b}', Some('[')) => Some(i + 2),
            ('\u{9b}', _) => Some(i + 1),
            _ => None,
        };
        if let Some(mut j) = csi_body {
            while j < chars.len() && ('\u{20}'..='\u{3f}').contains(&chars[j]) {
                j += 1;
            }
            if j < chars.len() && ('\u{40}'..='\u{7e}').contains(&chars[j]) {
                j += 1;
            }
            i = j;
            continue;
        }
        let string_body = match (c, next) {
            ('\u{1b}', Some(']' | 'P' | 'X' | '^' | '_')) => Some(i + 2),
            ('\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}', _) => Some(i + 1),
            _ => None,
        };
        if let Some(mut j) = string_body {
            // Up to BEL, ST (`ESC \`) or the one-byte ST.
            while j < chars.len() {
                if chars[j] == '\u{07}' || chars[j] == '\u{9c}' {
                    j += 1;
                    break;
                }
                if chars[j] == '\u{1b}' && chars.get(j + 1) == Some(&'\\') {
                    j += 2;
                    break;
                }
                j += 1;
            }
            i = j;
            continue;
        }
        if c == '\u{1b}' {
            match next {
                // Intermediate bytes, then the final one (e.g. `ESC ( B`). Not `&`:
                // that starts an entity, which may encode the rest of the sequence.
                Some(n) if n != '&' && ('\u{20}'..='\u{2f}').contains(&n) => {
                    let mut j = i + 1;
                    while j < chars.len() && ('\u{20}'..='\u{2f}').contains(&chars[j]) {
                        j += 1;
                    }
                    i = (j + 1).min(chars.len());
                    continue;
                }
                Some(n) if n != '<' && ('\u{30}'..='\u{7e}').contains(&n) => {
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The uniform cleaner for every API string shown in text mode. Mirrors the web
/// app's `html2plaintext`: strip the HTML tags, then decode the full HTML5 entity
/// set (`&nbsp;`, `&amp;`, `&#8217;`, …) via `htmlize`. Kept single-line — table
/// cells can't hold the `<p>`/`<br>` breaks `html2plaintext` emits, so they collapse
/// to spaces — and re-sanitized *after* decoding so an entity-encoded control char
/// (e.g. `&#27;`) can't smuggle a terminal escape back in.
pub fn clean_text(s: &str) -> String {
    // Whole sequences only before the tags go: a lone ESC must survive to meet the
    // rest of a sequence an HTML tag split off, for the final sanitize to remove.
    let stripped = strip_html(&remove_escape_sequences(s));
    let decoded = htmlize::unescape(stripped.as_str());
    sanitize(&decoded)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Strip HTML tags and collapse whitespace from rich-text titles for terminal display.
/// Accountability/domain titles can be HTML that the server's `cleanText` doesn't touch.
fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Detail block for a single role/circle, listing full accountability/domain titles.
pub fn role_detail(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let r: RoleView = serde_json::from_value(data.clone()).unwrap_or_default();
            println!("{}  [{}]", clean_text(&r.title), clean_text(&r.id));
            if let Some(p) = r.purpose.as_deref().filter(|s| !s.is_empty()) {
                println!("purpose: {}", clean_text(p));
            }
            if let Some(pid) = &r.parent_id {
                println!("parent: {}", clean_text(pid));
            }
            let acc = r.acc_titles();
            if !acc.is_empty() {
                println!("accountabilities:");
                for a in acc {
                    println!("  - {}", clean_text(&a));
                }
            }
            let dom = r.domain_titles();
            if !dom.is_empty() {
                println!("domains:");
                for d in dom {
                    println!("  - {}", clean_text(&d));
                }
            }
            if !r.labels.is_empty() {
                println!("labels: {}", clean_text(&r.labels_str()));
            }
        }
    }
    Ok(())
}

pub fn user_table(users: &[UserView]) -> String {
    let rows: Vec<Vec<String>> = users
        .iter()
        .map(|u| {
            vec![
                u.id.clone(),
                u.username.clone().unwrap_or_default(),
                u.full_name(),
                if u.bot == Some(true) { "bot" } else { "" }.to_string(),
                u.labels.join(", "),
            ]
        })
        .collect();
    format_table(&["ID", "USERNAME", "NAME", "BOT", "LABELS"], rows)
}

pub fn group_table(groups: &[GroupView]) -> String {
    let rows: Vec<Vec<String>> = groups
        .iter()
        .map(|g| vec![g.id.clone(), g.name.clone().unwrap_or_default()])
        .collect();
    format_table(&["ID", "NAME"], rows)
}

pub fn app_table(apps: &[AppView]) -> String {
    let rows: Vec<Vec<String>> = apps
        .iter()
        .map(|a| {
            vec![
                a.id.clone(),
                a.title.clone().unwrap_or_default(),
                if a.enabled { "✓" } else { "" }.to_string(),
                if a.paid == Some(true) { "paid" } else { "" }.to_string(),
                a.category.clone().unwrap_or_default(),
            ]
        })
        .collect();
    format_table(&["ID", "TITLE", "ENABLED", "PLAN", "CATEGORY"], rows)
}

/// Compact table for tensions.
pub fn tension_table(tensions: &[TensionView]) -> String {
    let rows: Vec<Vec<String>> = tensions
        .iter()
        .map(|t| {
            vec![
                t.id.clone(),
                t.title.clone(),
                t.status.clone().unwrap_or_default(),
                crate::views::join_labels(&t.labels),
            ]
        })
        .collect();
    format_table(&["ID", "TITLE", "STATUS", "LABELS"], rows)
}

pub fn output_tensions(
    data: &Value,
    meta: Option<&Value>,
    output: OutputFormat,
    supports_page: bool,
) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let ts: Vec<TensionView> = serde_json::from_value(data.clone()).unwrap_or_default();
            if ts.is_empty() {
                print_no_results("No tensions.");
                return Ok(());
            }
            println!("{}", tension_table(&ts));
            if let Some(f) = pagination_footer(meta, supports_page) {
                println!("{f}");
            }
        }
    }
    Ok(())
}

pub fn tension_detail(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let t: TensionView = serde_json::from_value(data.clone()).unwrap_or_default();
            println!("{}  [{}]", clean_text(&t.title), clean_text(&t.id));
            if let Some(s) = &t.status {
                println!("status: {}", clean_text(s));
            }
            if let Some(d) = t.description.as_deref().filter(|s| !s.is_empty()) {
                println!("description: {}", clean_text(d));
            }
            for (label, key) in [("feeling", "tension.feeling"), ("needs", "tension.needs")] {
                if let Some(v) = data
                    .get("fields")
                    .and_then(|f| f.get(key))
                    .and_then(Value::as_str)
                {
                    if !v.is_empty() {
                        println!("{label}: {}", clean_text(v));
                    }
                }
            }
            if !t.labels.is_empty() {
                println!(
                    "labels: {}",
                    clean_text(&crate::views::join_labels(&t.labels))
                );
            }
        }
    }
    Ok(())
}

/// One row per part, summarising its primary proposal item (`items[0]`).
pub fn output_parts(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let parts: Vec<PartView> = serde_json::from_value(data.clone()).unwrap_or_default();
            if parts.is_empty() {
                print_no_results("No parts.");
                return Ok(());
            }
            let rows: Vec<Vec<String>> = parts
                .iter()
                .map(|p| {
                    let item = p.items.first();
                    let action = item
                        .and_then(|i| i.get("action"))
                        .and_then(Value::as_str)
                        .unwrap_or("-")
                        .to_string();
                    let title = item
                        .and_then(|i| i.get("title"))
                        .and_then(Value::as_str)
                        .map(clean_text)
                        .or_else(|| p.title.clone())
                        .unwrap_or_default();
                    let labels = item
                        .and_then(|i| i.get("labels"))
                        .and_then(|l| l.as_array())
                        .map(|a| crate::views::join_labels(a))
                        .unwrap_or_else(|| crate::views::join_labels(&p.labels));
                    let role = p.role.clone().unwrap_or_default();
                    vec![p.id.clone(), action, title, labels, role]
                })
                .collect();
            println!(
                "{}",
                format_table(&["PART", "ACTION", "TITLE", "LABELS", "ROLE"], rows)
            );
        }
    }
    Ok(())
}

fn value_display(v: &Value) -> String {
    match v {
        Value::Null => "—".to_string(),
        Value::String(s) => clean_text(s),
        Value::Array(a) => a.iter().map(value_display).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

pub fn changes_table(changes: &[ChangeView]) -> String {
    let rows: Vec<Vec<String>> = changes
        .iter()
        .map(|c| {
            vec![
                c.variable.clone(),
                value_display(&c.old_value),
                value_display(&c.new_value),
            ]
        })
        .collect();
    format_table(&["VARIABLE", "OLD", "NEW"], rows)
}

pub fn output_changes(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let changes: Vec<ChangeView> = serde_json::from_value(data.clone()).unwrap_or_default();
            if changes.is_empty() {
                print_no_results("No changes.");
                return Ok(());
            }
            println!("{}", changes_table(&changes));
        }
    }
    Ok(())
}

pub fn output_status(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let s: StatusView = serde_json::from_value(data.clone()).unwrap_or_default();
            println!("status: {}", clean_text(s.status.as_deref().unwrap_or("-")));
            for r in &s.responses {
                println!(
                    "  {}: {} {}",
                    clean_text(r.user_id.as_deref().unwrap_or("-")),
                    clean_text(r.response.as_deref().unwrap_or("none")),
                    clean_text(r.voted_at.as_deref().unwrap_or(""))
                );
            }
            if let Some(a) = &s.autoapprove {
                println!("autoapprove: {}", clean_text(a));
            }
        }
    }
    Ok(())
}

pub fn output_children(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let children: Vec<ChildView> = serde_json::from_value(data.clone()).unwrap_or_default();
            if children.is_empty() {
                print_no_results("No children.");
                return Ok(());
            }
            let rows: Vec<Vec<String>> = children
                .iter()
                .map(|c| {
                    vec![
                        c.id.clone(),
                        c.title.clone().map(|t| clean_text(&t)).unwrap_or_default(),
                        crate::views::join_labels(&c.labels),
                        c.link_id.clone().unwrap_or_default(),
                    ]
                })
                .collect();
            println!("{}", format_table(&["ID", "TITLE", "LABEL", "LINK"], rows));
        }
    }
    Ok(())
}

/// Render an optional metric value, dropping a trailing `.0` on integral floats.
pub fn fmt_num(v: Option<f64>) -> String {
    match v {
        None => String::new(),
        Some(n) if n.fract() == 0.0 => format!("{}", n as i64),
        Some(n) => format!("{n}"),
    }
}

pub fn link_table(links: &[LinkView]) -> String {
    let rows: Vec<Vec<String>> = links
        .iter()
        .map(|l| {
            vec![
                l.id.clone(),
                l.title.clone(),
                l.relation.clone().unwrap_or_default(),
                l.direction.clone().unwrap_or_default(),
                crate::views::join_labels(&l.labels),
            ]
        })
        .collect();
    format_table(&["ID", "TITLE", "RELATION", "DIRECTION", "LABELS"], rows)
}

pub fn output_links(
    data: &Value,
    meta: Option<&Value>,
    output: OutputFormat,
    supports_page: bool,
) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let links: Vec<LinkView> = serde_json::from_value(data.clone()).unwrap_or_default();
            if links.is_empty() {
                print_no_results("No links.");
                return Ok(());
            }
            println!("{}", link_table(&links));
            if let Some(f) = pagination_footer(meta, supports_page) {
                println!("{f}");
            }
        }
    }
    Ok(())
}

pub fn insight_table(insights: &[InsightView]) -> String {
    let rows: Vec<Vec<String>> = insights
        .iter()
        .map(|i| {
            vec![
                i.type_.clone().unwrap_or_default(),
                i.title.clone().unwrap_or_default(),
                i.data_type.clone().unwrap_or_default(),
                fmt_num(i.current_value),
                fmt_num(i.compare_value),
                i.goal.clone().unwrap_or_default(),
            ]
        })
        .collect();
    format_table(
        &["TYPE", "TITLE", "KIND", "CURRENT", "COMPARE", "GOAL"],
        rows,
    )
}

/// `from → to` of a `{from, to}` period in an insights meta, as the server sent it.
fn period_span(meta: Option<&Value>, key: &str) -> Option<String> {
    let p = meta?.get(key)?;
    let from = p.get("from").and_then(Value::as_str)?;
    let to = p.get("to").and_then(Value::as_str)?;
    Some(format!("{} → {}", clean_text(from), clean_text(to)))
}

/// The two lines naming the exact dates an insight analysed and compared against.
fn period_lines(meta: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = period_span(meta, "period") {
        out.push(format!("period:   {p}"));
    }
    if let Some(c) = period_span(meta, "comparePeriod") {
        out.push(format!("compared: {c}"));
    }
    out
}

/// How a value of this kind reads against the periods, in the server's words
/// (`meta.valueSemantics`), so the CLI never states it differently.
fn semantics_line(meta: Option<&Value>, kind: &str) -> Option<String> {
    let s = meta?.get("valueSemantics")?.get(kind)?.as_str()?;
    Some(format!("{}: {}", clean_text(kind), clean_text(s)))
}

/// `insights list` in text: the periods, the table, then how each kind present reads.
pub fn insights_text(data: &Value, meta: Option<&Value>) -> String {
    let insights: Vec<InsightView> = serde_json::from_value(data.clone()).unwrap_or_default();
    if insights.is_empty() {
        return "No insights.".yellow().to_string();
    }
    let mut out = period_lines(meta);
    out.push(insight_table(&insights));
    let mut kinds: Vec<&str> = Vec::new();
    for k in insights.iter().filter_map(|i| i.data_type.as_deref()) {
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    out.extend(kinds.iter().filter_map(|k| semantics_line(meta, k)));
    out.join("\n")
}

/// `insights get` in text: the value and its compare value, each with its period.
pub fn insight_detail_text(data: &Value, meta: Option<&Value>) -> String {
    let i: InsightView = serde_json::from_value(data.clone()).unwrap_or_default();
    let mut out = vec![format!(
        "{}  [{}]",
        clean_text(&i.title.clone().unwrap_or_default()),
        clean_text(&i.type_.clone().unwrap_or_default())
    )];
    if let Some(d) = i.description.as_deref().filter(|s| !s.is_empty()) {
        out.push(format!("description: {}", clean_text(d)));
    }
    let period = period_span(meta, "period");
    let compared = period_span(meta, "comparePeriod");
    let with = |v: String, span: Option<String>| match span {
        Some(s) => format!("{v}  ({s})"),
        None => v,
    };
    out.push(with(
        format!("current: {}", fmt_num(i.current_value)),
        period,
    ));
    out.push(with(
        format!("compare: {}", fmt_num(i.compare_value)),
        compared,
    ));
    if let Some(line) = i.data_type.as_deref().and_then(|k| semantics_line(meta, k)) {
        out.push(line);
    }
    if let Some(g) = &i.goal {
        out.push(format!("goal: {}", clean_text(g)));
    }
    out.join("\n")
}

/// A compare row's percent change: a number, or the string `Infinity` the
/// server sends for a change from zero.
fn fmt_percent(v: Option<&Value>) -> String {
    match v {
        Some(Value::Number(n)) => {
            let f = n.as_f64().unwrap_or_default();
            let sign = if f > 0.0 { "+" } else { "" };
            format!("{sign}{}%", fmt_num(Some(f)))
        }
        Some(Value::String(s)) => clean_text(s),
        _ => String::new(),
    }
}

/// `insights compare` in text: one row per circle, the parent set apart because
/// its value includes its children.
pub fn compare_text(data: &Value, meta: Option<&Value>) -> String {
    let rows_in = data.as_array().cloned().unwrap_or_default();
    if rows_in.is_empty() {
        return "No circles to compare.".yellow().to_string();
    }
    let mut out = Vec::new();
    if let Some(m) = meta {
        let mut head = vec![format!("metric: {}", clean_text(str_of(m, "metricId")))];
        // A display format (percentage, range), not a dataType.
        let format = str_of(m, "valueType");
        if !format.is_empty() {
            head.push(format!("format: {}", clean_text(format)));
        }
        let goal = str_of(m, "goal");
        if !goal.is_empty() {
            head.push(format!("goal: {}", clean_text(goal)));
        }
        out.push(head.join("  "));
    }
    out.extend(period_lines(meta));
    let mut set_apart = false;
    let rows = rows_in
        .iter()
        .map(|r| {
            let apart = r.get("excludeFromComparison").and_then(Value::as_bool) == Some(true)
                || r.get("isParent").and_then(Value::as_bool) == Some(true);
            set_apart |= apart;
            let title = str_of(r, "title").to_string();
            vec![
                if apart {
                    format!("{title} (parent)")
                } else {
                    title
                },
                str_of(r, "nestId").to_string(),
                fmt_num(r.get("value").and_then(Value::as_f64)),
                fmt_num(r.get("compareValue").and_then(Value::as_f64)),
                fmt_num(r.get("delta").and_then(Value::as_f64)),
                fmt_percent(r.get("deltaPercent")),
                str_of(r, "direction").to_string(),
            ]
        })
        .collect();
    out.push(format_table(
        &[
            "CIRCLE",
            "ID",
            "VALUE",
            "COMPARE",
            "DELTA",
            "CHANGE",
            "DIRECTION",
        ],
        rows,
    ));
    if set_apart {
        out.push(
            "(parent) includes its child circles, so don't rank it against them."
                .dimmed()
                .to_string(),
        );
    }
    out.join("\n")
}

/// Render an insight-history point array (`{date, value}`) as a DATE·VALUE table.
pub fn output_history(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let points = data.as_array().cloned().unwrap_or_default();
            if points.is_empty() {
                print_no_results("No history.");
                return Ok(());
            }
            let rows: Vec<Vec<String>> = points
                .iter()
                .map(|p| {
                    vec![
                        p.get("date")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        fmt_num(p.get("value").and_then(Value::as_f64)),
                    ]
                })
                .collect();
            println!("{}", format_table(&["DATE", "VALUE"], rows));
        }
    }
    Ok(())
}

/// Under `-o json`, a response's `meta` (the periods an insight covers, whether a
/// point list has more) goes to stderr as one `{"meta": …}` line, so stdout stays
/// the bare data and scripts that pipe it keep working. Nothing in text mode.
pub fn emit_meta(meta: Option<&Value>, output: OutputFormat) {
    if output != OutputFormat::Json {
        return;
    }
    if let Some(m) = meta.filter(|m| m.as_object().is_some_and(|o| !o.is_empty())) {
        eprintln!(
            "{}",
            escape_json_controls(serde_json::json!({ "meta": m }).to_string())
        );
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `nests series list` as a table: one row per series.
pub fn series_text(data: &Value) -> String {
    let list = data.as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        return "This nest has no dataseries.".yellow().to_string();
    }
    let rows = list
        .iter()
        .map(|s| {
            let current = s
                .get("current")
                .filter(|c| c.is_object())
                .map(|c| {
                    format!(
                        "{} at {}",
                        fmt_num(c.get("value").and_then(Value::as_f64)),
                        str_of(c, "date")
                    )
                })
                .unwrap_or_else(|| "-".into());
            let state = if s.get("hidden").and_then(Value::as_bool) == Some(true) {
                "hidden: read-only"
            } else {
                "in use"
            };
            vec![
                str_of(s, "key").to_string(),
                str_of(s, "seriesId").to_string(),
                str_of(s, "dataType").to_string(),
                str_of(s, "trackedField").to_string(),
                current,
                state.to_string(),
            ]
        })
        .collect();
    format_table(
        &["KEY", "SERIES", "KIND", "TRACKS", "CURRENT", "STATE"],
        rows,
    )
}

/// `nests series points` as an ID·DATE·VALUE table, with a footer when the
/// server held points back (`meta.has_more`): there is no cursor, so narrow.
pub fn points_text(data: &Value, meta: Option<&Value>) -> String {
    let points = data.as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    if points.is_empty() {
        out.push("No points.".yellow().to_string());
    } else {
        let rows = points
            .iter()
            .map(|p| {
                vec![
                    str_of(p, "id").to_string(),
                    str_of(p, "date").to_string(),
                    fmt_num(p.get("value").and_then(Value::as_f64)),
                ]
            })
            .collect();
        out.push(format_table(&["ID", "DATE", "VALUE"], rows));
    }
    let has_more = meta
        .and_then(|m| m.get("has_more"))
        .and_then(Value::as_bool)
        == Some(true);
    if has_more {
        out.push(
            "more points: narrow --from/--to to read the rest, or raise --limit (max 5000)"
                .dimmed()
                .to_string(),
        );
    }
    out.join("\n")
}

pub fn webhook_table(hooks: &[WebhookView]) -> String {
    let rows: Vec<Vec<String>> = hooks
        .iter()
        .map(|w| {
            vec![
                w.id.clone(),
                w.url.clone().unwrap_or_default(),
                w.type_.clone().unwrap_or_default(),
                w.event.clone().unwrap_or_default(),
                w.label.clone().unwrap_or_default(),
            ]
        })
        .collect();
    format_table(&["ID", "URL", "TYPE", "EVENT", "LABEL"], rows)
}

pub fn output_webhooks(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let hooks: Vec<WebhookView> = serde_json::from_value(data.clone()).unwrap_or_default();
            if hooks.is_empty() {
                print_no_results("No webhooks.");
                return Ok(());
            }
            println!("{}", webhook_table(&hooks));
        }
    }
    Ok(())
}

pub fn webhook_detail(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let w: WebhookView = serde_json::from_value(data.clone()).unwrap_or_default();
            println!(
                "{}  [{}]",
                clean_text(&w.url.clone().unwrap_or_default()),
                clean_text(&w.id)
            );
            println!(
                "{} {}",
                clean_text(&w.type_.clone().unwrap_or_default()),
                clean_text(&w.event.clone().unwrap_or_default())
            );
            if let Some(l) = &w.label {
                println!("label: {}", clean_text(l));
            }
            if let Some(a) = &w.ancestor_id {
                println!("ancestor: {}", clean_text(a));
            }
            if let Some(c) = &w.created_at {
                println!("created: {}", clean_text(c));
            }
            if w.trigger_count.is_some() || w.error_count.is_some() {
                println!(
                    "triggers: {}  errors: {}",
                    w.trigger_count.unwrap_or(0),
                    w.error_count.unwrap_or(0)
                );
            }
        }
    }
    Ok(())
}

fn yes_no(b: Option<bool>) -> String {
    match b {
        Some(true) => "yes".into(),
        Some(false) => "no".into(),
        None => String::new(),
    }
}

pub fn output_agents(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let agents: Vec<AgentView> = serde_json::from_value(data.clone()).unwrap_or_default();
            if agents.is_empty() {
                print_no_results("No agents.");
                return Ok(());
            }
            let rows = agents
                .iter()
                .map(|a| vec![a.id.clone(), a.name(), a.kind().to_string()])
                .collect();
            println!("{}", format_table(&["ID", "NAME", "KIND"], rows));
        }
    }
    Ok(())
}

pub fn agent_detail(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let a: AgentView = serde_json::from_value(data.clone()).unwrap_or_default();
            println!("{}  [{}]", clean_text(&a.name()), clean_text(&a.id));
            println!("kind: {}", a.kind());
        }
    }
    Ok(())
}

pub fn agent_mode(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let m: AgentModeView = serde_json::from_value(data.clone()).unwrap_or_default();
            if m.cleared == Some(true) {
                println!("Cleared this nest's own mode; the agent inherits again.");
                return Ok(());
            }
            let mode = clean_text(&m.mode.unwrap_or_default());
            match &m.source {
                Some(src) => println!("mode: {mode}  ({})", clean_text(src)),
                None => println!("mode: {mode}"),
            }
            if let Some(r) = &m.recheck {
                println!("recheck: {}", clean_text(r));
            }
            if let Some(s) = &m.start {
                println!("start: {}", clean_text(s));
            }
            if let Some(t) = &m.tzid {
                println!("time zone: {}", clean_text(t));
            }
            if let Some(n) = &m.next_run_at {
                println!("next run: {}", clean_text(n));
            }
        }
    }
    Ok(())
}

pub fn agent_run(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let nest = data.get("nestId").and_then(Value::as_str).unwrap_or("");
            println!("Agent dispatched on {}.", clean_text(nest));
            match data.get("watchUrl").and_then(Value::as_str) {
                // URLs skip clean_text: its entity decoding would mangle `&…` query params.
                Some(url) => println!("Watch it at {}", sanitize(url)),
                None => println!("It reports back on the item it was run on."),
            }
        }
    }
    Ok(())
}

pub fn output_agent_reach(
    data: &Value,
    agent: &str,
    connections: Option<&Value>,
    output: OutputFormat,
) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => println!("{}", agent_reach_text(data, agent, connections)),
    }
    Ok(())
}

/// An agent's reach as a table. `connections` is the workspace connections listing,
/// when it could be read: the reach rows don't say a role connector is held back for
/// instruction approval, the listing does, so the two are joined on the connection id.
pub fn agent_reach_text(data: &Value, agent: &str, connections: Option<&Value>) -> String {
    let reach: Vec<AgentReachView> = serde_json::from_value(data.clone()).unwrap_or_default();
    if reach.is_empty() {
        return "This agent can reach no connectors.".yellow().to_string();
    }
    let listing: Vec<ConnectionView> = connections
        .and_then(|c| serde_json::from_value(c.clone()).ok())
        .unwrap_or_default();
    let held: std::collections::HashSet<&str> = listing
        .iter()
        .filter(|c| c.is_held_for(agent))
        .map(|c| c.id.as_str())
        .collect();
    let mut any_held = false;
    let rows = reach
        .iter()
        .map(|r| {
            let via = match (&r.role_title, &r.connector_title) {
                (Some(role), Some(connector)) => format!("{role} / {connector}"),
                (Some(role), None) => role.clone(),
                _ => String::new(),
            };
            let is_held = held.contains(r.connection_id.as_str());
            any_held |= is_held;
            vec![
                r.connector_name.clone(),
                yes_no(r.available),
                r.source.clone().unwrap_or_default(),
                via,
                r.scope.clone().unwrap_or_default(),
                if is_held {
                    "held".into()
                } else {
                    String::new()
                },
                r.reason.clone().unwrap_or_default(),
                r.connection_id.clone(),
            ]
        })
        .collect();
    let mut out = format_table(
        &[
            "CONNECTOR",
            "AVAILABLE",
            "SOURCE",
            "VIA",
            "ACCOUNT",
            "SCHEDULED",
            "REASON",
            "CONNECTION",
        ],
        rows,
    );
    if any_held {
        out.push_str(
            "\n\nheld: this agent's scheduled runs don't get this connector until someone it is shared with \
             approves the role's latest instructions. Manual runs still use it. \
             `nestr connectors connections list` shows where to approve.",
        );
    }
    out
}

pub fn output_connectors(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => println!("{}", connectors_text(data)),
    }
    Ok(())
}

/// The catalog as a table. SHARED is whether one shared account may stand in for
/// everyone who reaches the connector; it is off until an admin allows it in the app.
pub fn connectors_text(data: &Value) -> String {
    let connectors: Vec<ConnectorView> = serde_json::from_value(data.clone()).unwrap_or_default();
    if connectors.is_empty() {
        return "No connectors.".yellow().to_string();
    }
    let rows = connectors
        .iter()
        .map(|c| {
            vec![
                c.id.clone(),
                c.name.clone(),
                c.type_.clone().unwrap_or_default(),
                c.auth_strategy.clone().unwrap_or_default(),
                yes_no(c.enabled),
                yes_no(Some(c.allows_shared())),
                c.target(),
            ]
        })
        .collect();
    format_table(
        &["ID", "NAME", "TYPE", "AUTH", "ENABLED", "SHARED", "TARGET"],
        rows,
    )
}

/// Who a shared account on a connection would reach, from the `reach` the bind and
/// connect-link responses carry. `None` when sharing does not apply (the server
/// sends null: the connector allows no shared account, or one person or agent owns it).
pub fn shared_reach_sentence(reach: &Value) -> Option<String> {
    let boundary = reach.get("boundary").and_then(Value::as_str)?;
    let count = |key: &str| reach.get(key).and_then(Value::as_u64).unwrap_or(0);
    let (people, agents) = (count("people"), count("agents"));
    let where_ = if boundary == "workspace" {
        "the workspace"
    } else {
        "the role"
    };
    let people = format!("{people} {}", if people == 1 { "person" } else { "people" });
    let agents = format!("{agents} {}", if agents == 1 { "agent" } else { "agents" });
    let later = if reach.get("growsWithMembership").and_then(Value::as_bool) == Some(true) {
        ", plus anyone who joins later"
    } else {
        ""
    };
    Some(format!(
        "A shared account here would be used by everyone in {where_}: {people} and {agents} \
         today{later}. Whoever opens the link should connect a personal account just for \
         themselves; share only a service account."
    ))
}

pub fn connector_detail(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let c: ConnectorView = serde_json::from_value(data.clone()).unwrap_or_default();
            println!("{}  [{}]", clean_text(&c.name), clean_text(&c.id));
            println!(
                "{} via {}",
                clean_text(&c.type_.clone().unwrap_or_default()),
                clean_text(&c.auth_strategy.clone().unwrap_or_default())
            );
            let target = c.target();
            if !target.is_empty() {
                println!("target: {}", clean_text(&target));
            }
            println!("enabled: {}", yes_no(c.enabled));
            if c.allows_shared() {
                println!("shared accounts: allowed");
            } else {
                println!(
                    "shared accounts: off (everyone connects their own; a workspace admin can \
                     allow one in the app, under workspace settings > Integrations)"
                );
            }
        }
    }
    Ok(())
}

pub fn output_connector_templates(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let templates: Vec<ConnectorTemplateView> =
                serde_json::from_value(data.clone()).unwrap_or_default();
            if templates.is_empty() {
                print_no_results("This deployment offers no connector templates.");
                return Ok(());
            }
            let rows = templates
                .iter()
                .map(|t| {
                    vec![
                        t.id.clone(),
                        t.name.clone(),
                        t.type_.clone().unwrap_or_default(),
                        t.category.clone().unwrap_or_default(),
                        t.blurb.clone().unwrap_or_default(),
                    ]
                })
                .collect();
            println!(
                "{}",
                format_table(&["ID", "NAME", "TYPE", "CATEGORY", "ABOUT"], rows)
            );
        }
    }
    Ok(())
}

pub fn output_connections(data: &Value, host: &str, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => println!("{}", connections_text(data, host)),
    }
    Ok(())
}

/// The connections listing as a table, then a note under it for each connection that
/// would otherwise look broken: a role connector held back on scheduled runs pending
/// instruction approval, or a shared account its connector no longer allows.
pub fn connections_text(data: &Value, host: &str) -> String {
    let conns: Vec<ConnectionView> = serde_json::from_value(data.clone()).unwrap_or_default();
    if conns.is_empty() {
        return "No connections.".yellow().to_string();
    }
    let rows = conns
        .iter()
        .map(|c| {
            let held = c.pending_approvals.len() as u64 + c.pending_approvals_more.unwrap_or(0);
            vec![
                c.id.clone(),
                c.connector_name.clone(),
                c.owner_type(),
                c.owner_label.clone().unwrap_or_default(),
                c.status.clone().unwrap_or_default(),
                c.connected_count.unwrap_or(0).to_string(),
                if held > 0 {
                    held.to_string()
                } else {
                    String::new()
                },
            ]
        })
        .collect();
    let mut out = format_table(
        &[
            "ID",
            "CONNECTOR",
            "OWNER TYPE",
            "OWNER",
            "STATUS",
            "CONNECTED",
            "HELD",
        ],
        rows,
    );
    let base = host.trim_end_matches('/');
    for c in &conns {
        let name = clean_text(&c.connector_name);
        if c.is_held() {
            out.push_str(&format!(
                "\n\n{name} [{}] is held back on scheduled runs until someone it is shared \
                 with, or a workspace admin, approves the role's latest instructions. The \
                 credential is fine and changing the connector won't release it. Manual runs \
                 still use it. A reconnect by someone it is shared with also approves.",
                sanitize(&c.id)
            ));
            for p in &c.pending_approvals {
                let title = clean_text(p.nest_title.as_deref().unwrap_or(""));
                let asked = p
                    .asked_at
                    .as_deref()
                    .map(|a| format!(", asked {}", clean_text(a)))
                    .unwrap_or_default();
                let link = p
                    .comment_path
                    .as_deref()
                    .map(|path| format!(": {}", sanitize(&format!("{base}{path}"))))
                    .unwrap_or_default();
                let you = if p.can_approve == Some(true) {
                    " (you can approve)"
                } else {
                    ""
                };
                out.push_str(&format!("\n  - {title}{asked}{link}{you}"));
            }
            if let Some(more) = c.pending_approvals_more.filter(|m| *m > 0) {
                out.push_str(&format!("\n  - and {more} more"));
            }
        }
        if c.has_disallowed_shared_account() {
            out.push_str(&format!(
                "\n\n{name} [{}] has a shared account, but the connector no longer allows \
                 shared accounts, so nobody uses it. Connect a personal account, or have a \
                 workspace admin allow shared accounts in the app (workspace settings > \
                 Integrations).",
                sanitize(&c.id)
            ));
        }
    }
    out
}

/// The result of binding a connector: the new connection and, for a role owner,
/// the connector nest that now holds the access.
pub fn connection_bound(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let id = clean_text(data.get("_id").and_then(Value::as_str).unwrap_or(""));
            println!("Connection created [{id}].");
            // connectorNestId since connectors left domains; domainId on older servers.
            let nest = data
                .get("connectorNestId")
                .or_else(|| data.get("domainId"))
                .and_then(Value::as_str);
            if let Some(nest) = nest {
                let created = data
                    .get("connectorNestCreated")
                    .or_else(|| data.get("domainCreated"))
                    .and_then(Value::as_bool)
                    == Some(true);
                let verb = if created { "created" } else { "found" };
                println!("connector: {} ({verb})", clean_text(nest));
            }
            println!(
                "Nobody can use it until an account is connected: run `nestr connectors connections link {id}` and give the link to a person to open."
            );
            if let Some(reach) = data.get("reach").and_then(shared_reach_sentence) {
                println!("{reach}");
            }
        }
    }
    Ok(())
}

pub fn connect_link(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let url = data.get("url").and_then(Value::as_str).unwrap_or("");
            println!("{}", sanitize(url));
            eprintln!(
                "Give this link to a person to open. They sign in or enter the key there, so the secret never passes through the CLI."
            );
            // To stderr, like the line above, so stdout stays the bare URL.
            if let Some(reach) = data.get("reach").and_then(shared_reach_sentence) {
                eprintln!("Tell them first: {reach}");
            }
        }
    }
    Ok(())
}

/// Direct-message threads. `show_status` adds an open/closed column, for listings
/// that can mix the two (`dm list --include-closed`).
pub fn dm_thread_table(threads: &[crate::views::DmThreadView], show_status: bool) -> String {
    let rows: Vec<Vec<String>> = threads
        .iter()
        .map(|t| {
            let mut row = vec![
                t.id.clone(),
                t.title.clone().unwrap_or_default(),
                t.users.join(", "),
                t.ques.join(", "),
                t.last_post_at.clone().unwrap_or_default(),
            ];
            if show_status {
                row.push(if t.is_closed() { "closed" } else { "open" }.to_string());
            }
            row
        })
        .collect();
    let mut headers = vec!["ID", "TITLE", "USERS", "QUEUES", "LAST POST"];
    if show_status {
        headers.push("STATUS");
    }
    format_table(&headers, rows)
}

/// Queue threads. The queue listing carries no participants, so no USERS column.
pub fn queue_thread_table(threads: &[crate::views::DmThreadView]) -> String {
    let rows: Vec<Vec<String>> = threads
        .iter()
        .map(|t| {
            vec![
                t.id.clone(),
                t.title.clone().unwrap_or_default(),
                t.ques.join(", "),
                t.last_post_at.clone().unwrap_or_default(),
            ]
        })
        .collect();
    format_table(&["ID", "TITLE", "QUEUES", "LAST POST"], rows)
}

pub fn queue_table(queues: &[crate::views::QueueView]) -> String {
    let rows: Vec<Vec<String>> = queues
        .iter()
        .map(|q| {
            vec![
                q.key.clone(),
                q.title.clone().unwrap_or_default(),
                if q.subscribed { "yes" } else { "no" }.to_string(),
                q.workspace_id.clone().unwrap_or_default(),
            ]
        })
        .collect();
    format_table(&["KEY", "TITLE", "SUBSCRIBED", "WORKSPACE"], rows)
}

/// Posts (comments or direct messages), oldest first as the API returns them.
pub fn post_table(posts: &[crate::views::PostView]) -> String {
    let rows: Vec<Vec<String>> = posts
        .iter()
        .map(|p| {
            vec![
                p.id.clone(),
                p.created_by.clone().unwrap_or_default(),
                p.text(),
                p.created_at.clone().unwrap_or_default(),
            ]
        })
        .collect();
    format_table(&["ID", "BY", "BODY", "AT"], rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nest_url_builds_canonical_n_path() {
        // Canonical permalink is HOST/n/{id} — path is `/n/`, never `/nest/` or `/#/nest`.
        assert_eq!(
            nest_url("https://app.nestr.io", None, "abc", &[]),
            Some("https://app.nestr.io/n/abc".to_string())
        );
        // A trailing slash on the host must not double up.
        assert_eq!(
            nest_url("https://app.nestr.io/", None, "abc", &[]),
            Some("https://app.nestr.io/n/abc".to_string())
        );
        // A known parent context yields HOST/n/{parentId}/{id} (opens in context).
        assert_eq!(
            nest_url("https://app.nestr.io", Some("p1"), "abc", &[]),
            Some("https://app.nestr.io/n/p1/abc".to_string())
        );
        // An empty parent is ignored, not interpolated as `/n//abc`.
        assert_eq!(
            nest_url("https://app.nestr.io", Some(""), "abc", &[]),
            Some("https://app.nestr.io/n/abc".to_string())
        );
        // No id → no link.
        assert_eq!(nest_url("https://app.nestr.io", None, "", &[]), None);
    }

    #[test]
    fn nest_url_carries_the_containing_tab_in_the_two_id_form() {
        let labels = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            nest_url(
                "https://app.nestr.io",
                Some("c1"),
                "p1",
                &labels(&["project", "userstory"])
            ),
            Some("https://app.nestr.io/n/c1/p1#projects".to_string())
        );
        assert_eq!(
            nest_url("https://app.nestr.io", Some("c1"), "r1", &labels(&["role"])),
            Some("https://app.nestr.io/n/c1/r1#roles".to_string())
        );
        // Unmapped label: no guess.
        assert_eq!(
            nest_url(
                "https://app.nestr.io",
                Some("c1"),
                "x",
                &labels(&["custom"])
            ),
            Some("https://app.nestr.io/n/c1/x".to_string())
        );
        // The bare form never gets a hash: it would select a tab on the nest itself.
        assert_eq!(
            nest_url("https://app.nestr.io", None, "p1", &labels(&["project"])),
            Some("https://app.nestr.io/n/p1".to_string())
        );
        // Inbox is not a container you can open in the left pane.
        assert_eq!(
            nest_url(
                "https://app.nestr.io",
                Some("inbox"),
                "i1",
                &labels(&["task"])
            ),
            Some("https://app.nestr.io/n/i1".to_string())
        );
    }

    #[test]
    fn json_is_pretty_array() {
        let out = format_json(&[json!({"a":1})]).unwrap();
        assert!(out.contains("\"a\": 1"));
        assert!(out.starts_with('['));
    }

    #[test]
    fn table_has_headers_and_rows() {
        let out = format_table(&["NAME", "HOST"], vec![vec!["prod".into(), "x".into()]]);
        assert!(out.contains("NAME"));
        assert!(out.contains("prod"));
    }

    #[test]
    fn json_auto_unwraps_single_but_keeps_multiple() {
        let single = format_json_auto(&[json!({"a":1})]).unwrap();
        assert!(
            single.starts_with('{'),
            "single element should be a bare object, got: {single}"
        );

        let multiple = format_json_auto(&[json!({"a":1}), json!({"b":2})]).unwrap();
        assert!(
            multiple.starts_with('['),
            "multiple elements should be a JSON array, got: {multiple}"
        );
    }

    #[test]
    fn nest_table_renders_id_and_title() {
        use crate::views::CompactNest;
        let n: CompactNest =
            serde_json::from_value(json!({"_id":"abc","title":"Do thing","labels":["now"]}))
                .unwrap();
        let out = nest_table(&[n]);
        assert!(out.contains("abc"));
        assert!(out.contains("Do thing"));
        assert!(out.contains("now"));
    }

    #[test]
    fn pagination_footer_present_only_when_more_pages() {
        let meta = json!({"page":1,"total_pages":3,"total":57});
        let f = pagination_footer(Some(&meta), true).unwrap();
        assert!(f.contains("page 1/3"));
        assert!(f.contains("57 total"));
        assert!(f.contains("--page 2"));
        let suppressed = pagination_footer(Some(&meta), false).unwrap();
        assert!(suppressed.contains("page 1/3") && !suppressed.contains("for more"));
        let last = json!({"page":3,"total_pages":3,"total":57});
        assert!(!pagination_footer(Some(&last), true)
            .unwrap()
            .contains("for more"));
        assert!(pagination_footer(None, true).is_none());
    }

    #[test]
    fn skip_limit_footer_only_when_page_full() {
        // Full page (rows == limit) → footer pointing at the next skip.
        let f = skip_limit_footer(0, Some(50), 50).unwrap();
        assert!(f.contains("showing 1-50") && f.contains("--skip 50"));
        // With an offset.
        let f2 = skip_limit_footer(50, Some(50), 50).unwrap();
        assert!(f2.contains("showing 51-100") && f2.contains("--skip 100"));
        // Partial page → no footer.
        assert!(skip_limit_footer(0, Some(50), 30).is_none());
        // Default limit (50) applied when None; full page → footer.
        assert!(skip_limit_footer(0, None, 50).is_some());
        // Zero limit → no footer.
        assert!(skip_limit_footer(0, Some(0), 0).is_none());
    }

    #[test]
    fn hint_line_none_when_absent() {
        assert!(hint_line(&json!([{"_id":"a"}])).is_none());
    }

    #[test]
    fn hint_line_extracts_first_url() {
        let data = json!([{"_id":"a","hints":[{"url":"/nests/a/children?search=x"}]}]);
        let line = hint_line(&data).unwrap();
        assert!(line.contains("/nests/a/children?search=x"));
    }

    #[test]
    fn role_table_shows_counts_and_title() {
        use crate::views::RoleView;
        let r: RoleView = serde_json::from_value(json!({
            "_id": "r1", "title": "Lead", "labels": ["role"],
            "accountabilities": [{"title": "x"}, {"title": "y"}], "domains": [{"title": "z"}]
        }))
        .unwrap();
        let out = role_table(&[r]);
        assert!(out.contains("Lead") && out.contains("r1"));
        assert!(out.contains('2') && out.contains('1')); // 2 acc, 1 dom
    }

    #[test]
    fn strip_html_removes_tags_and_collapses_whitespace() {
        assert_eq!(
            strip_html("<div><div>Hello   world</div></div>"),
            "Hello world"
        );
        assert_eq!(strip_html("plain"), "plain");
    }

    #[test]
    fn user_and_group_and_app_tables_render() {
        use crate::views::{AppView, GroupView, UserView};
        let u: UserView = serde_json::from_value(
            json!({"_id":"u1","username":"a@b.c","profile":{"fullName":"A B"}}),
        )
        .unwrap();
        assert!(user_table(&[u]).contains("a@b.c"));
        let g: GroupView = serde_json::from_value(json!({"_id":"g1","name":"leads"})).unwrap();
        assert!(group_table(&[g]).contains("leads"));
        let a: AppView =
            serde_json::from_value(json!({"_id":"okr","title":"OKR","enabled":true})).unwrap();
        assert!(app_table(&[a]).contains("OKR"));
        let paid: AppView = serde_json::from_value(
            json!({"_id":"goals","title":"Goals","enabled":true,"paid":true,"plans":["plan_pro"],"category":"app"}),
        )
        .unwrap();
        let out = app_table(&[paid]);
        assert!(out.contains("paid") && out.contains("app"), "{out}");
    }

    #[test]
    fn tension_table_shows_status() {
        use crate::views::TensionView;
        let t: TensionView =
            serde_json::from_value(json!({"_id":"t1","title":"Gap","status":"draft","labels":[]}))
                .unwrap();
        let out = tension_table(&[t]);
        assert!(out.contains("Gap") && out.contains("draft") && out.contains("t1"));
    }

    #[test]
    fn changes_table_renders_old_arrow_new() {
        use crate::views::ChangeView;
        let c: ChangeView = serde_json::from_value(
            json!({"variable":"role.title","newValue":"New","oldValue":null}),
        )
        .unwrap();
        let out = changes_table(&[c]);
        assert!(out.contains("role.title") && out.contains("New"));
    }

    #[test]
    fn changes_table_joins_array_values_without_brackets() {
        use crate::views::ChangeView;
        let c: ChangeView = serde_json::from_value(
            json!({"variable":"circle.labels","newValue":["circle"],"oldValue":["role"]}),
        )
        .unwrap();
        let out = changes_table(&[c]);
        assert!(out.contains("circle") && out.contains("role") && !out.contains('['));
    }

    #[test]
    fn link_table_shows_relation_direction() {
        use crate::views::LinkView;
        let l: LinkView = serde_json::from_value(
            json!({"_id":"n1","title":"Mtg","relation":"meeting","direction":"outgoing","labels":[]}),
        )
        .unwrap();
        let out = link_table(&[l]);
        assert!(out.contains("Mtg") && out.contains("meeting") && out.contains("outgoing"));
    }

    #[test]
    fn fmt_num_drops_trailing_zero() {
        assert_eq!(fmt_num(Some(12.0)), "12");
        assert_eq!(fmt_num(Some(1.5)), "1.5");
        assert_eq!(fmt_num(None), "");
    }

    #[test]
    fn insight_table_formats_values() {
        use crate::views::InsightView;
        let i: InsightView = serde_json::from_value(
            json!({"type":"roles","title":"Roles","currentValue":12,"compareValue":10,"goal":"high"}),
        )
        .unwrap();
        let out = insight_table(&[i]);
        assert!(out.contains("roles") && out.contains("12") && out.contains("high"));
    }

    #[test]
    fn webhook_table_shows_url_type_event() {
        use crate::views::WebhookView;
        let w: WebhookView = serde_json::from_value(
            json!({"_id":"wh1","url":"https://x.test/h","type":"nest","event":"create"}),
        )
        .unwrap();
        let out = webhook_table(&[w]);
        assert!(
            out.contains("wh1")
                && out.contains("https://x.test/h")
                && out.contains("nest")
                && out.contains("create")
        );
    }

    #[test]
    fn sanitize_keeps_url_query_entities_intact() {
        // Connect and watch links go through sanitize, not clean_text, whose
        // entity decoding would turn `&notify` into `¬ify`.
        let url = "https://app.test/n/ws?a=1&notify=x&copy=y";
        assert_eq!(sanitize(url), url);
    }

    #[test]
    fn sanitize_strips_control_but_keeps_tab_newline() {
        let dirty = "a\u{1b}]0;pwn\u{07}b\tc\nd\u{1b}[31mx";
        let clean = sanitize(dirty);
        assert!(!clean.contains('\u{1b}'), "ESC must be removed");
        assert!(!clean.contains('\u{07}'), "BEL must be removed");
        assert!(
            clean.contains('\t') && clean.contains('\n'),
            "tab/newline kept"
        );
    }

    #[test]
    fn sanitize_removes_whole_escape_sequences() {
        assert_eq!(sanitize("Review pack\u{1b}[31m"), "Review pack");
        assert_eq!(sanitize("\u{1b}[1;31mred\u{1b}[0m done"), "red done");
        // Cursor movement and screen clears.
        assert_eq!(sanitize("x\u{1b}[2Ay\u{1b}[2J"), "xy");
        // OSC titles, ended by BEL or by ST (ESC \).
        assert_eq!(sanitize("a\u{1b}]0;title\u{07}b"), "ab");
        assert_eq!(sanitize("a\u{1b}]0;title\u{1b}\\b"), "ab");
        // The one-byte C1 form of CSI.
        assert_eq!(sanitize("\u{9b}31mz"), "z");
        // An unterminated sequence at the end leaves nothing either.
        assert_eq!(sanitize("tail\u{1b}[31"), "tail");
        // One-byte C1 strings: OSC ended by the C1 ST, DCS ended by BEL.
        assert_eq!(sanitize("a\u{9d}0;title\u{9c}b"), "ab");
        assert_eq!(sanitize("a\u{90}q\u{07}b"), "ab");
    }

    #[test]
    fn sanitize_leaves_ordinary_brackets_alone() {
        assert_eq!(sanitize("[draft] Plan [31m]"), "[draft] Plan [31m]");
    }

    #[test]
    fn clean_text_removes_a_sequence_split_by_an_entity_or_a_tag() {
        assert_eq!(clean_text("&#27;[31mWon"), "Won");
        assert_eq!(clean_text("\u{1b}&#91;31mWon"), "Won");
        assert_eq!(clean_text("\u{1b}<b>[31m</b>Won"), "Won");
    }

    #[test]
    fn clean_text_strips_escapes_and_html() {
        let v = clean_text("evil\u{1b}]0;pwn\u{07}<b>title</b>");
        assert!(!v.contains('\u{1b}') && !v.contains('\u{07}'));
        assert!(!v.contains('<') && !v.contains('>'));
        assert!(v.contains("title"));
    }

    #[test]
    fn clean_text_decodes_full_html_entities() {
        // The actual reported bug: BSVA titles showed `&nbsp;`.
        assert_eq!(clean_text("BSV&nbsp;Association"), "BSV Association");
        // Named entities beyond the basic five (html-escape couldn't do these).
        assert_eq!(clean_text("R&amp;D &mdash; done"), "R&D — done");
        assert_eq!(clean_text("it&#39;s &ldquo;quoted&rdquo;"), "it's “quoted”");
        // Tags stripped first, then entity decoded (so `&lt;` stays literal text).
        assert_eq!(clean_text("<b>a&amp;b</b>"), "a&b");
        assert_eq!(clean_text("3 &lt; 5"), "3 < 5");
    }

    #[test]
    fn clean_text_sanitizes_entity_encoded_control_chars() {
        // Decoding HTML entities can resurrect terminal control chars, so clean_text
        // re-sanitizes AFTER the decode. Cover every way an ESC/BEL/NUL can be smuggled
        // in as an entity — SEC-1 (terminal-escape injection) must stay closed.
        for payload in [
            "x&#27;[31mred",      // decimal ESC + CSI colour
            "x&#x1b;[31mred",     // hex ESC
            "bell&#7;here",       // decimal BEL
            "bell&#x07;here",     // hex BEL
            "nul&#0;here",        // NUL
            "t&#27;]0;pwned&#7;", // OSC window-title injection, both delimiters as entities
        ] {
            let v = clean_text(payload);
            assert!(
                !v.contains('\u{1b}') && !v.contains('\u{07}') && !v.contains('\u{0}'),
                "control char leaked for {payload:?}: {v:?}"
            );
        }
    }

    #[test]
    fn format_table_cleans_cell_escapes() {
        let out = format_table(&["T"], vec![vec!["x\u{1b}]0;pwn\u{07}y".to_string()]]);
        assert!(!out.contains('\u{1b}') && !out.contains('\u{07}'));
    }

    #[test]
    fn json_output_escapes_the_controls_serde_leaves_raw() {
        let v = json!({"title": "a\u{9b}31mb\u{7f}c\u{1b}d \u{a0}é"});
        for out in [
            format_json(std::slice::from_ref(&v)).unwrap(),
            format_json_auto(std::slice::from_ref(&v)).unwrap(),
        ] {
            assert!(
                !out.contains(|c: char| c.is_control() && c != '\n'),
                "{out:?}"
            );
            assert!(out.contains("\\u009b") && out.contains("\\u007f"));
            assert!(out.contains("\u{a0}é"), "ordinary text is left alone");
        }
        let back: Value =
            serde_json::from_str(&format_json_auto(std::slice::from_ref(&v)).unwrap()).unwrap();
        assert_eq!(back, v);
    }
}

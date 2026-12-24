use anyhow::Result;
use clap::Subcommand;
use serde_json::Value;

use crate::api_client::{unwrap_data, NestrClient};
use crate::commands::{resolve_client, stable_order, GlobalArgs};
use crate::{render, safety, validation};

#[derive(Subcommand)]
pub enum NestsCmd {
    /// Get one or more nests by id (comma-join multiple).
    Get {
        /// Nest id(s), comma-separated for several.
        ids: String,
        #[arg(long)]
        clean_text: bool,
        /// Include field metadata.
        #[arg(long)]
        fields_meta: bool,
        /// Include contextual hints: `--hints` (full) or `--hints=summary` (no teaching prose).
        #[arg(long, value_name = "LEVEL", num_args = 0..=1, require_equals = true, default_missing_value = "full",
              value_parser = HINT_LEVELS)]
        hints: Option<String>,
        /// Keep only these hint types (comma-separated). Needs --hints.
        #[arg(long, value_delimiter = ',', requires = "hints")]
        hint_types: Vec<String>,
        /// Drop hints below this severity. Needs --hints.
        #[arg(long, value_parser = SEVERITIES, requires = "hints")]
        min_severity: Option<String>,
        /// Single nest: which label and circle context defines each field and property.
        #[arg(long)]
        provenance: bool,
        /// Single nest: your composed rights, with what blocks each operation and why.
        #[arg(long)]
        rights: bool,
        /// With --rights, compose them for this user id instead (needs nest admin).
        #[arg(long, value_name = "USER_ID", requires = "rights")]
        for_user: Option<String>,
        /// Single nest: who can perform these operations (comma-separated).
        #[arg(long, value_delimiter = ',', value_parser = ["read", "update", "delete", "create"])]
        who_can: Vec<String>,
    },
    /// List the direct children of a nest.
    Children {
        id: String,
        /// Filter children by text (server switches to depth-1 search).
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
        #[arg(long)]
        page: Option<u32>,
        #[arg(long)]
        clean_text: bool,
        /// Sort order, e.g. `title`, `-createdAt`.
        #[arg(long)]
        sort: Option<String>,
        /// Include per-child hints: `--hints` (summary) or `--hints=full`.
        #[arg(long, value_name = "LEVEL", num_args = 0..=1, require_equals = true, default_missing_value = "summary",
              value_parser = HINT_LEVELS)]
        hints: Option<String>,
        /// Keep only these hint types (comma-separated). Needs --hints.
        #[arg(long, value_delimiter = ',', requires = "hints")]
        hint_types: Vec<String>,
        /// Drop hints below this severity. Needs --hints.
        #[arg(long, value_parser = SEVERITIES, requires = "hints")]
        min_severity: Option<String>,
    },
    /// Create a nest, or one from a template with --template.
    Create {
        /// The nest's name — what shows in lists. Optional with --template, which
        /// uses the template's title unless you give one.
        #[arg(long, required_unless_present = "template")]
        title: Option<String>,
        /// Parent nest id. Makes this a child/subtask of that nest (omit for a top-level nest).
        #[arg(long)]
        parent: Option<String>,
        /// One-line statement of *why* this exists. Optional for a project (inherited from
        /// the parent if unset); central for circles and roles. Keep it to a single line —
        /// the body goes in --description, never here.
        #[arg(long)]
        purpose: Option<String>,
        /// The body: the actual details/content of the nest. Renders as Markdown in the
        /// web app; literal angle brackets (`<id>`, `x < y`) are stripped by the server's
        /// HTML sanitizer — write `&lt;id&gt;` to keep them.
        #[arg(long)]
        description: Option<String>,
        /// Prime label sets what the nest *is*: project, goal, result, checklist, meeting,
        /// metric, feedback, circle, role, anchor-circle, tension, userstory, sprint,
        /// epic, milestone. A plain todo is the non-prime `task` label (the server
        /// attaches it automatically when you omit labels; pass it to be explicit).
        /// Repeatable, but at most one prime label (others may be free-form, e.g. urgent).
        /// Exception: `userstory` implies `project`, so that pair is accepted.
        /// With --template the labels come from the template, so --label is refused.
        #[arg(long = "label", conflicts_with = "template")]
        labels: Vec<String>,
        /// Create it from a template: an id from `nestr templates list <parent>`, or a
        /// core role key (circle_lead, secretary, facilitator, rep_link). Needs
        /// --parent. If you may not create it directly (a role or circle outside your
        /// rights), propose it in a governance tension instead. Over 300 items it
        /// finishes in the background: check with `nestr nests get <id>`.
        #[arg(long, value_name = "TEMPLATE_ID", requires = "parent")]
        template: Option<String>,
        /// With --template: report what would be created and write nothing. Still a
        /// write request, so --read-only blocks it too.
        #[arg(long, requires = "template")]
        dry_run: bool,
        /// With a core or registered role --template: switch on the new role's
        /// "follow template" setting, as the app's switch does, so the template keeps
        /// driving the fields it locks instead of them being edited by hand.
        #[arg(long, requires = "template")]
        follow_template: bool,
        /// Due date, ISO format (e.g. 2026-07-01). With --start it is the end of the
        /// span (a meeting's finish, a span's last day); without one, the deadline.
        #[arg(long)]
        due: Option<String>,
        /// When it begins: an ISO 8601 date-time (2026-10-05T09:00:00+02:00), or a
        /// yyyy-mm-dd date for a whole day. With --due it makes a span, and --due is then
        /// the end. yyyy-mm-dd dates are all-day on UTC day edges, so they read as the
        /// same dates in every timezone. The server refuses an unreadable date, or a due
        /// before the start, with a validation error.
        #[arg(long)]
        start: Option<String>,
        /// Whole calendar days (true) or instants (false). Bare `--all-day` means true;
        /// yyyy-mm-dd dates imply it.
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        all_day: Option<bool>,
        /// Assign user(s) to the nest by id (repeatable). Sets the nest's `users`.
        /// Pass the literal `me` to assign yourself. A project/task with no assignee
        /// shows up under nobody's work — assign whoever does the work.
        #[arg(long = "assignee")]
        assignees: Vec<String>,
        /// Set an app/namespaced field as KEY=VALUE (repeatable), e.g.
        /// --field sprint.capacity=20 --field sprint.term='{"from":"2026-08-01","to":"2026-08-14"}'.
        /// KEY is label.field (`nests get <id> --fields-meta` lists the codes). VALUE is
        /// typed by a JSON parse when it is valid JSON (numbers, booleans, objects) and
        /// sent as a plain string otherwise; quote as JSON ('"true"') to force a string.
        /// Keys are passed through and validated by the server.
        #[arg(long = "field")]
        fields: Vec<String>,
        /// Proxy-assign the new nest to a role or circle by id, as the assign dialog in
        /// the app does: it keeps its parent and shows under the role as a mirror. An
        /// --assignee in the same call is the owner; without one the role's first filler
        /// is. Only a nest inside a role or circle can be proxy-assigned; one directly
        /// under a role or circle is moved there instead, with a warning.
        #[arg(long, value_name = "ROLE_OR_CIRCLE_ID")]
        proxy_assign: Option<String>,
        /// Create it already done, e.g. to record work that is finished. Bare
        /// `--completed` means true. For a task, tension or meeting; a project's
        /// state lives in its status field instead (--field project.status=Done).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        completed: Option<bool>,
    },
    /// Update fields on a nest.
    Update {
        id: String,
        /// The nest's name.
        #[arg(long)]
        title: Option<String>,
        /// One-line *why* (inherited from the parent if unset). Body text goes in --description.
        #[arg(long)]
        purpose: Option<String>,
        /// The body: the actual details/content of the nest. Renders as Markdown in the
        /// web app; literal angle brackets (`<id>`, `x < y`) are stripped by the server's
        /// HTML sanitizer — write `&lt;id&gt;` to keep them.
        #[arg(long)]
        description: Option<String>,
        /// Due date, ISO format (e.g. 2026-07-01). With --start it is the end of the
        /// span (a meeting's finish, a span's last day); without one, the deadline.
        #[arg(long)]
        due: Option<String>,
        /// When it begins: an ISO 8601 date-time (2026-10-05T09:00:00+02:00), or a
        /// yyyy-mm-dd date for a whole day. With --due it makes a span, and --due is then
        /// the end. yyyy-mm-dd dates are all-day on UTC day edges, so they read as the
        /// same dates in every timezone. The server refuses an unreadable date, or a due
        /// before the start, with a validation error.
        #[arg(long)]
        start: Option<String>,
        /// Whole calendar days (true) or instants (false). Bare `--all-day` means true;
        /// yyyy-mm-dd dates imply it.
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        all_day: Option<bool>,
        /// Remove the start, leaving --due as a plain deadline.
        #[arg(long, conflicts_with = "start")]
        clear_start: bool,
        /// Remove the due date. On a meeting, a --start sent with it re-derives the
        /// end from the meeting's duration, so the due is not cleared.
        #[arg(long, conflicts_with = "due")]
        clear_due: bool,
        /// Mark the nest done (or not).
        #[arg(long)]
        completed: Option<bool>,
        /// Move the nest under a new parent id.
        #[arg(long)]
        parent: Option<String>,
        /// Replace the label set (repeatable) — sends the full set, not a delta, so re-list
        /// any labels you want to keep. At most one prime label, except `userstory` with its
        /// implied `project` (a story carries both, so re-list both). To toggle a single
        /// label without touching the rest, use `nests label add/remove`.
        #[arg(long = "label")]
        labels: Vec<String>,
        /// Replace the assigned user(s) by id (repeatable) — sends the full set, so re-list
        /// anyone you want to keep. Pass the literal `me` for yourself.
        #[arg(long = "assignee")]
        assignees: Vec<String>,
        /// Set an app/namespaced field as KEY=VALUE (repeatable), e.g.
        /// --field sprint.status=active. Same typing rules as on create; only the
        /// fields named are touched.
        #[arg(long = "field")]
        fields: Vec<String>,
        /// Proxy-assign the nest to a role or circle by id, as the assign dialog in the
        /// app does: it keeps its parent and shows under the role as a mirror. Its current
        /// owner stays when they fill that role; otherwise the role's first filler takes
        /// over. Pass --assignee to choose the owner yourself. Naming the role or circle
        /// it already sits in clears it. Only a nest inside a role or circle can be
        /// proxy-assigned; one directly under a role or circle is moved there instead,
        /// with a warning.
        #[arg(long, value_name = "ROLE_OR_CIRCLE_ID")]
        proxy_assign: Option<String>,
        /// Remove the proxy-assignment (sends `proxyAssign: null`).
        #[arg(long, conflicts_with = "proxy_assign")]
        clear_proxy_assign: bool,
    },
    /// Delete a nest (soft delete).
    Delete { id: String },
    /// Move a nest before/after another.
    Reorder {
        id: String,
        #[arg(value_parser = ["before", "after"])]
        position: String,
        related_id: String,
    },
    /// Reorder a set of nests in the workspace to the given order.
    BulkReorder {
        /// Nest ids in the desired order.
        #[arg(required = true, num_args = 1..)]
        ids: Vec<String>,
    },
    /// Activity on a nest and everything beneath it, newest first. --since reads back
    /// to an entry; --follow keeps polling and prints new entries as JSON lines.
    Activity(crate::commands::activity::NestActivityArgs),
    /// Who the members of a nest are, with names, and how many. For a circle: everyone
    /// filling a role in it plus the lead and rep links of its direct sub-circles. For
    /// any other nest: the people it is assigned to (for a role, its fillers).
    Members(crate::commands::members::MembersArgs),
    /// Files attached to a nest (or a comment).
    Files {
        #[command(subcommand)]
        cmd: crate::commands::files::FilesCmd,
    },
    /// Add or remove a label on a nest.
    Label {
        #[command(subcommand)]
        cmd: LabelCmd,
    },
    /// Make a nest repeat, and list, skip, edit or delete its occurrences.
    Recurrence {
        #[command(subcommand)]
        cmd: crate::commands::recurrence::RecurrenceCmd,
    },
    /// A nest's dataseries: list them, read their dated points, backfill, correct
    /// or delete points.
    Series {
        #[command(subcommand)]
        cmd: crate::commands::series::SeriesCmd,
    },
}

#[derive(Subcommand)]
pub enum LabelCmd {
    /// Add a label to a nest.
    Add { id: String, label_id: String },
    /// Remove a label from a nest.
    Remove { id: String, label_id: String },
}

/// Hint levels the nest reads accept.
pub const HINT_LEVELS: [&str; 2] = ["full", "summary"];
/// Hint severities, lowest first.
pub const SEVERITIES: [&str; 4] = ["info", "suggestion", "warning", "alert"];

/// The `hints`/`hintTypes`/`minSeverity` query params of a nest read.
#[derive(Debug, Clone, Default)]
pub struct HintOpts {
    pub level: Option<String>,
    pub types: Vec<String>,
    pub min_severity: Option<String>,
}

impl HintOpts {
    pub fn params(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        if let Some(l) = &self.level {
            out.push(("hints", l.clone()));
        }
        if !self.types.is_empty() {
            out.push(("hintTypes", self.types.join(",")));
        }
        if let Some(m) = &self.min_severity {
            out.push(("minSeverity", m.clone()));
        }
        out
    }

    /// The params for reading `ids`. Nestr reads hints only on a single-nest read
    /// and drops them on `nests/a,b`, where the nests would read as having none,
    /// so asking for hints on several ids is an error.
    pub fn params_for(&self, ids: &str) -> anyhow::Result<Vec<(&'static str, String)>> {
        let out = self.params();
        if !out.is_empty() && ids.contains(',') {
            anyhow::bail!(
                "--hints, --hint-types and --min-severity work on a single nest id: Nestr \
                 ignores them when reading several nests at once"
            );
        }
        Ok(out)
    }
}

/// The single-nest diagnosis params of a nest read: `provenance`, `rights`
/// (optionally `forUser`) and `whoCan`.
#[derive(Debug, Clone, Default)]
pub struct Diagnosis {
    pub provenance: bool,
    pub rights: bool,
    pub for_user: Option<String>,
    pub who_can: Vec<String>,
}

impl Diagnosis {
    fn any(&self) -> bool {
        self.provenance || self.rights || !self.who_can.is_empty()
    }

    /// Query params for reading `ids`; an error when asked of several nests.
    pub fn params(&self, ids: &str) -> anyhow::Result<Vec<(&'static str, String)>> {
        if self.any() && ids.contains(',') {
            anyhow::bail!("--provenance, --rights and --who-can work on a single nest id");
        }
        let mut out = Vec::new();
        if self.provenance {
            out.push(("provenance", "true".to_string()));
        }
        if self.rights {
            out.push(("rights", "true".to_string()));
        }
        if let Some(u) = &self.for_user {
            out.push(("forUser", u.clone()));
        }
        if !self.who_can.is_empty() {
            out.push(("whoCan", self.who_can.join(",")));
        }
        Ok(out)
    }
}

/// Text mode: the diagnosis blocks a single-nest read returned, as indented JSON.
fn print_diagnosis(data: &Value) -> Result<()> {
    for (key, heading) in [
        ("rights", "rights"),
        ("whoCan", "who can"),
        ("fieldsProvenance", "provenance"),
    ] {
        if let Some(v) = data.get(key) {
            println!("{heading}:");
            for line in render::sanitize(&serde_json::to_string_pretty(v)?).lines() {
                println!("  {line}");
            }
        }
    }
    Ok(())
}

pub async fn fetch_get(
    client: &NestrClient,
    ids: &str,
    params: &[(&str, &str)],
) -> crate::error::Result<Value> {
    let raw: Value = client.get(&format!("/nests/{ids}"), params).await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn fetch_children(
    client: &NestrClient,
    id: &str,
    params: &[(&str, &str)],
) -> crate::error::Result<(Value, Option<Value>)> {
    let raw: Value = client.get(&format!("/nests/{id}/children"), params).await?;
    let (data, meta, _) = unwrap_data(raw);
    Ok((data, meta))
}

/// Resolve `--assignee` tokens into the `users` array Nestr stores on a nest. Ids
/// pass through unchanged; the literal `me` is expanded to the authenticated user's
/// id via a single `/users/me` lookup (performed only when `me` is present, so the
/// common explicit-id case stays network-free).
pub async fn resolve_assignees(
    client: &NestrClient,
    assignees: &[String],
) -> crate::error::Result<Vec<String>> {
    if !assignees.iter().any(|a| a == "me") {
        return Ok(assignees.to_vec());
    }
    let my_id = crate::commands::me::my_id(client, "--assignee me").await?;
    Ok(assignees
        .iter()
        .map(|a| if a == "me" { my_id.clone() } else { a.clone() })
        .collect())
}

/// Parse repeatable `--field KEY=VALUE` pairs into the `fields` object the API
/// accepts on create/update. KEY is the label-namespaced field path
/// (`sprint.term`, `userstory.points`); the server resolves it against the
/// nest's label schema, so unknown keys are passed through rather than guessed
/// at client-side. VALUE is typed by a JSON parse when it is valid JSON
/// (`20` → number, `true` → bool, `{…}` → object, `"true"` → string) and sent
/// as a plain string otherwise.
pub fn parse_field_args(pairs: &[String]) -> crate::error::Result<serde_json::Map<String, Value>> {
    let mut fields = serde_json::Map::new();
    for pair in pairs {
        let Some((key, raw)) = pair.split_once('=') else {
            return Err(crate::error::NestrError::Validation(format!(
                "--field expects KEY=VALUE, got '{pair}' (e.g. --field sprint.capacity=20)"
            )));
        };
        if key.is_empty() {
            return Err(crate::error::NestrError::Validation(format!(
                "--field expects KEY=VALUE with a non-empty key, got '{pair}'"
            )));
        }
        let value =
            serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.into()));
        fields.insert(key.to_string(), value);
    }
    Ok(fields)
}

/// Assemble the `POST /nests` body. Pure so the field mapping — including the
/// `users` assignment that an unassigned project would otherwise miss — is unit
/// testable without a client. Optional fields are omitted (not sent as null/empty).
#[allow(clippy::too_many_arguments)]
pub fn create_body(
    title: Option<String>,
    parent: Option<String>,
    purpose: Option<String>,
    description: Option<String>,
    labels: &[String],
    due: Option<String>,
    users: &[String],
    fields: &serde_json::Map<String, Value>,
) -> Value {
    let mut body = serde_json::Map::new();
    if let Some(t) = title {
        body.insert("title".into(), t.into());
    }
    if let Some(p) = parent {
        body.insert("parentId".into(), p.into());
    }
    if let Some(p) = purpose {
        body.insert("purpose".into(), p.into());
    }
    if let Some(d) = description {
        body.insert("description".into(), d.into());
    }
    if !labels.is_empty() {
        body.insert("labels".into(), Value::from(labels.to_vec()));
    }
    if let Some(d) = due {
        body.insert("due".into(), d.into());
    }
    if !users.is_empty() {
        body.insert("users".into(), Value::from(users.to_vec()));
    }
    if !fields.is_empty() {
        body.insert("fields".into(), Value::Object(fields.clone()));
    }
    Value::Object(body)
}

/// Assemble the `PATCH /nests/{id}` body. Only fields the caller actually passed are
/// sent; `labels` and `users` are full-set replacements (re-list anything to keep).
#[allow(clippy::too_many_arguments)]
pub fn update_body(
    title: Option<String>,
    purpose: Option<String>,
    description: Option<String>,
    due: Option<String>,
    completed: Option<bool>,
    parent: Option<String>,
    labels: &[String],
    users: &[String],
    fields: &serde_json::Map<String, Value>,
) -> Value {
    let mut body = serde_json::Map::new();
    if let Some(t) = title {
        body.insert("title".into(), t.into());
    }
    if let Some(p) = purpose {
        body.insert("purpose".into(), p.into());
    }
    if let Some(d) = description {
        body.insert("description".into(), d.into());
    }
    if let Some(d) = due {
        body.insert("due".into(), d.into());
    }
    if let Some(c) = completed {
        body.insert("completed".into(), c.into());
    }
    if let Some(p) = parent {
        body.insert("parentId".into(), p.into());
    }
    if !labels.is_empty() {
        body.insert("labels".into(), Value::from(labels.to_vec()));
    }
    if !users.is_empty() {
        body.insert("users".into(), Value::from(users.to_vec()));
    }
    if !fields.is_empty() {
        body.insert("fields".into(), Value::Object(fields.clone()));
    }
    Value::Object(body)
}

/// Add the schedule keys to a create/update body: `start`, `allDay`, and
/// `start: null` / `due: null` for `--clear-start` / `--clear-due`. The server
/// writes `start`/`allDay`, and a `due` sent with them, through the schedule
/// editor's own path and refuses an unreadable date with a 422; a `due` on its
/// own takes the direct write.
pub fn apply_schedule(
    body: &mut Value,
    start: Option<String>,
    all_day: Option<bool>,
    clear_start: bool,
    clear_due: bool,
) {
    let Some(map) = body.as_object_mut() else {
        return;
    };
    if let Some(s) = start {
        map.insert("start".into(), s.into());
    } else if clear_start {
        map.insert("start".into(), Value::Null);
    }
    if clear_due {
        map.insert("due".into(), Value::Null);
    }
    if let Some(a) = all_day {
        map.insert("allDay".into(), a.into());
    }
}

/// Add `proxyAssign` to a create/update body: the role or circle id, or `null` for
/// `--clear-proxy-assign`. The server applies it the way the app's assign dialog does.
pub fn apply_proxy_assign(body: &mut Value, proxy_assign: Option<String>, clear: bool) {
    let Some(map) = body.as_object_mut() else {
        return;
    };
    if let Some(id) = proxy_assign {
        map.insert("proxyAssign".into(), id.into());
    } else if clear {
        map.insert("proxyAssign".into(), Value::Null);
    }
}

pub async fn create_nest(client: &NestrClient, body: &Value) -> crate::error::Result<Value> {
    let raw: Value = client.post("/nests", body).await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn update_nest(
    client: &NestrClient,
    id: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client.patch(&format!("/nests/{id}"), body).await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn delete_nest(client: &NestrClient, id: &str) -> crate::error::Result<Value> {
    let raw: Value = client.delete(&format!("/nests/{id}")).await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn reorder_nest(
    client: &NestrClient,
    id: &str,
    position: &str,
    related_id: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .patch(
            &format!("/nests/{id}/reorder/{position}/{related_id}"),
            &serde_json::json!({}),
        )
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn bulk_reorder(
    client: &NestrClient,
    workspace_id: &str,
    ids: &[String],
) -> crate::error::Result<Value> {
    let body = serde_json::to_value(ids)?;
    let raw: Value = client
        .patch(&format!("/workspaces/{workspace_id}/reorder"), &body)
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn set_label(
    client: &NestrClient,
    id: &str,
    label_id: &str,
    add: bool,
) -> crate::error::Result<Value> {
    let verb = if add { "add_label" } else { "remove_label" };
    let raw: Value = client
        .patch(
            &format!("/nests/{id}/{verb}/{label_id}"),
            &serde_json::json!({}),
        )
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

/// Guard `nests label add` so it can't give a nest a second prime label. When the label
/// being added is a prime, fetch the nest and reject early if it already carries a different
/// prime — mirroring the one-prime rule that `create`/`update --label` enforce. Adding a
/// non-prime label skips the fetch and is always allowed.
pub async fn ensure_prime_compatible(client: &NestrClient, id: &str, label_id: &str) -> Result<()> {
    if !validation::is_prime(label_id) {
        return Ok(());
    }
    let nest = fetch_get(client, id, &[]).await?;
    let existing = nest
        .get("labels")
        .and_then(Value::as_array)
        .map(|a| crate::views::label_codes(a))
        .unwrap_or_default();
    validation::validate_added_prime(&existing, label_id)
}

pub async fn run(cmd: NestsCmd, g: &GlobalArgs) -> Result<()> {
    if let NestsCmd::Recurrence { cmd } = cmd {
        return crate::commands::recurrence::run(cmd, g).await;
    }
    if let NestsCmd::Series { cmd } = cmd {
        return crate::commands::series::run(cmd, g).await;
    }
    let (cfg, client) = resolve_client(g).await?;
    match cmd {
        NestsCmd::Get {
            ids,
            clean_text,
            fields_meta,
            hints,
            hint_types,
            min_severity,
            provenance,
            rights,
            for_user,
            who_can,
        } => {
            let mut hint_params = HintOpts {
                level: hints,
                types: hint_types,
                min_severity,
            }
            .params_for(&ids)?;
            hint_params.extend(
                Diagnosis {
                    provenance,
                    rights,
                    for_user,
                    who_can,
                }
                .params(&ids)?,
            );
            let mut params: Vec<(&str, &str)> = Vec::new();
            if clean_text {
                params.push(("cleanText", "true"));
            }
            if fields_meta {
                params.push(("fieldsMetaData", "true"));
            }
            params.extend(hint_params.iter().map(|(k, v)| (*k, v.as_str())));
            let data = fetch_get(&client, &ids, &params).await?;
            if data.is_array() {
                render::output_nests(&data, None, cfg.output)?;
            } else {
                render::output_nest_detail(&data, &cfg.host, cfg.output)?;
                if cfg.output == crate::config::OutputFormat::Text {
                    print_diagnosis(&data)?;
                }
            }
        }
        NestsCmd::Children {
            id,
            search,
            limit,
            page,
            clean_text,
            sort,
            hints,
            hint_types,
            min_severity,
        } => {
            let hint_params = HintOpts {
                level: hints,
                types: hint_types,
                min_severity,
            }
            .params();
            let limit = limit.map(|n| n.to_string());
            let page = page.map(|n| n.to_string());
            let mut params: Vec<(&str, &str)> = Vec::new();
            if let Some(s) = &search {
                params.push(("search", s));
            }
            if let Some(l) = &limit {
                params.push(("limit", l));
            }
            if let Some(p) = &page {
                params.push(("page", p));
            }
            if clean_text {
                params.push(("cleanText", "true"));
            }
            if let Some(s) = &sort {
                params.push(("sort", s));
            }
            params.extend(hint_params.iter().map(|(k, v)| (*k, v.as_str())));
            stable_order(&mut params, search.as_deref());
            let (data, meta) = fetch_children(&client, &id, &params).await?;
            render::output_nests(&data, meta.as_ref(), cfg.output)?;
        }
        NestsCmd::Create {
            title,
            parent,
            purpose,
            description,
            labels,
            template,
            dry_run,
            follow_template,
            due,
            start,
            all_day,
            assignees,
            fields,
            proxy_assign,
            completed,
        } => {
            safety::enforce_read_only(g.read_only, "nests create")?;
            validation::validate_prime_labels(&labels)?;
            let field_values = parse_field_args(&fields)?;
            let users = resolve_assignees(&client, &assignees).await?;
            let mut body = create_body(
                title,
                parent,
                purpose,
                description,
                &labels,
                due,
                &users,
                &field_values,
            );
            apply_schedule(&mut body, start, all_day, false, false);
            apply_proxy_assign(&mut body, proxy_assign, false);
            if let Some(c) = completed {
                body["completed"] = c.into();
            }
            if let Some(t) = template {
                use crate::commands::templates;
                templates::apply_template_keys(&mut body, &t, follow_template, dry_run);
                let outcome = templates::create(&client, &body, dry_run).await?;
                templates::output_outcome(&outcome, &cfg.host, cfg.output)?;
                return Ok(());
            }
            let data = create_nest(&client, &body).await?;
            render::output_nest_detail(&data, &cfg.host, cfg.output)?;
        }
        NestsCmd::Update {
            id,
            title,
            purpose,
            description,
            due,
            start,
            all_day,
            clear_start,
            clear_due,
            completed,
            parent,
            labels,
            assignees,
            fields,
            proxy_assign,
            clear_proxy_assign,
        } => {
            safety::enforce_read_only(g.read_only, "nests update")?;
            if !labels.is_empty() {
                validation::validate_prime_labels(&labels)?;
            }
            let field_values = parse_field_args(&fields)?;
            let users = resolve_assignees(&client, &assignees).await?;
            let mut body = update_body(
                title,
                purpose,
                description,
                due,
                completed,
                parent,
                &labels,
                &users,
                &field_values,
            );
            apply_schedule(&mut body, start, all_day, clear_start, clear_due);
            apply_proxy_assign(&mut body, proxy_assign, clear_proxy_assign);
            let data = update_nest(&client, &id, &body).await?;
            render::output_nest_detail(&data, &cfg.host, cfg.output)?;
        }
        NestsCmd::Delete { id } => {
            safety::enforce_read_only(g.read_only, "nests delete")?;
            safety::confirm_destructive(&format!("Delete nest '{id}'?"), g.yes)?;
            let data = delete_nest(&client, &id).await?;
            let msg = data
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("deleted");
            println!("{} ({id})", render::clean_text(msg));
        }
        NestsCmd::Reorder {
            id,
            position,
            related_id,
        } => {
            safety::enforce_read_only(g.read_only, "nests reorder")?;
            let data = reorder_nest(&client, &id, &position, &related_id).await?;
            render::output_nest_detail(&data, &cfg.host, cfg.output)?;
        }
        NestsCmd::BulkReorder { ids } => {
            safety::enforce_read_only(g.read_only, "bulk-reorder")?;
            let data = bulk_reorder(&client, cfg.require_workspace()?, &ids).await?;
            render::output_nests(&data, None, cfg.output)?;
        }
        NestsCmd::Activity(args) => {
            crate::commands::activity::run_nest(args, &cfg, &client).await?
        }
        NestsCmd::Members(args) => crate::commands::members::run(args, &cfg, &client).await?,
        NestsCmd::Files { cmd } => crate::commands::files::run(cmd, &cfg, &client, g).await?,
        NestsCmd::Label { cmd } => {
            safety::enforce_read_only(g.read_only, "nests label")?;
            let data = match cmd {
                LabelCmd::Add { id, label_id } => {
                    ensure_prime_compatible(&client, &id, &label_id).await?;
                    set_label(&client, &id, &label_id, true).await?
                }
                LabelCmd::Remove { id, label_id } => {
                    set_label(&client, &id, &label_id, false).await?
                }
            };
            render::output_nest_detail(&data, &cfg.host, cfg.output)?;
        }
        NestsCmd::Recurrence { .. } | NestsCmd::Series { .. } => {
            unreachable!("dispatched above")
        }
    }
    Ok(())
}

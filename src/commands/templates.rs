//! Templates: what a nest offers under "Apply template", capturing an item as a
//! template, and the reply of a create that uses one (`nests create --template`).
//!
//! Templates are nests, so there is no resource of their own: the list is
//! `GET /nests/{id}/templates`, and applying or capturing one is an ordinary
//! `POST /nests` told apart by its body (`template`; `type: "template"` with
//! `source`). Every such create answers with a `templateReport`; a dry run answers
//! with the report alone, and one over 300 items answers 202 and finishes in the
//! background.

use anyhow::Result;
use clap::Subcommand;
use colored::Colorize;
use serde_json::{Map, Value};

use crate::api_client::{unwrap_data, NestrClient};
use crate::commands::{resolve_client, GlobalArgs};
use crate::config::OutputFormat;
use crate::error::NestrError;
use crate::{render, safety};

#[derive(Subcommand)]
pub enum TemplatesCmd {
    /// The templates you can use when creating at a nest: what the app offers under
    /// "Apply template" there. Captured templates stored at that nest or above it and,
    /// for roles, the core and registered roles. Apply one with
    /// `nests create --parent <nest> --template <id>`; read its contents with
    /// `nests children <id>`.
    List {
        /// Where you are creating: the circle, role or other nest the new item goes under.
        nest: String,
        /// Narrow by label id, e.g. circleplus-role or circleplus-circle (repeatable,
        /// or comma-separated). Full label ids, not the short `role`/`circle` names.
        #[arg(long = "label", value_delimiter = ',')]
        labels: Vec<String>,
    },
    /// Capture an existing item as a template (admins only): a deep copy of what you
    /// may read, stored at --into. Credentials are never copied.
    Capture {
        /// The item to copy as a template.
        source: String,
        /// Where to store the template: the workspace, or a circle whose templates it
        /// joins. It is offered there and in everything beneath.
        #[arg(long, value_name = "NEST_ID")]
        into: String,
        /// The template's name. Defaults to the item's title.
        #[arg(long)]
        title: Option<String>,
        /// Capture only the governance structure: roles, circles, accountabilities,
        /// domains and policies.
        #[arg(long)]
        governance_only: bool,
        /// Keep who fills roles and who is assigned.
        #[arg(long)]
        include_users: bool,
        /// Keep comments.
        #[arg(long)]
        include_comments: bool,
        /// Report what would be copied and write nothing. Still a write request, so
        /// --read-only blocks it too.
        #[arg(long)]
        dry_run: bool,
    },
}

pub async fn fetch_list(
    client: &NestrClient,
    nest: &str,
    labels: &[String],
) -> crate::error::Result<Vec<Value>> {
    let joined = labels.join(",");
    let mut params: Vec<(&str, &str)> = Vec::new();
    if !joined.is_empty() {
        params.push(("label", &joined));
    }
    let raw: Value = client
        .get(&format!("/nests/{nest}/templates"), &params)
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(match data {
        Value::Array(a) => a,
        _ => Vec::new(),
    })
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `templates list` as a table.
pub fn list_text(data: &[Value]) -> String {
    if data.is_empty() {
        return "No templates are offered here.".yellow().to_string();
    }
    let rows: Vec<Vec<String>> = data
        .iter()
        .map(|t| {
            let items = t
                .get("nodeCount")
                .and_then(Value::as_u64)
                .map(|n| n.to_string())
                .unwrap_or_default();
            let follows = if t.get("followTemplate").and_then(Value::as_bool) == Some(true) {
                "yes"
            } else {
                ""
            };
            vec![
                str_of(t, "_id").to_string(),
                str_of(t, "title").to_string(),
                str_of(t, "kind").to_string(),
                str_of(t, "source").to_string(),
                str_of(t, "scopeTitle").to_string(),
                items,
                follows.to_string(),
            ]
        })
        .collect();
    let mut out = render::format_table(
        &[
            "ID",
            "TITLE",
            "KIND",
            "SOURCE",
            "STORED IN",
            "ITEMS",
            "FOLLOWS",
        ],
        rows,
    );
    let n = data.len();
    out.push('\n');
    out.push_str(
        &format!(
            "{n} template{} · apply one with nests create --parent <nest> --template <id>",
            if n == 1 { "" } else { "s" }
        )
        .dimmed()
        .to_string(),
    );
    out
}

/// Add the keys of a create from a template to a `POST /nests` body. Flags that
/// were not passed are left out.
pub fn apply_template_keys(body: &mut Value, template: &str, follow_template: bool, dry_run: bool) {
    let Some(map) = body.as_object_mut() else {
        return;
    };
    map.insert("template".into(), template.into());
    if follow_template {
        map.insert("followTemplate".into(), true.into());
    }
    if dry_run {
        map.insert("dryRun".into(), true.into());
    }
}

/// The options of `templates capture`.
#[derive(Debug, Clone, Default)]
pub struct CaptureOpts {
    pub title: Option<String>,
    pub governance_only: bool,
    pub include_users: bool,
    pub include_comments: bool,
    pub dry_run: bool,
}

/// The `POST /nests` body that captures `source` as a template under `into`. Only
/// the flags passed are sent: the server keeps its own defaults for keys that are
/// absent.
pub fn capture_body(source: &str, into: &str, o: &CaptureOpts) -> Value {
    let mut map = Map::new();
    map.insert("parentId".into(), into.into());
    map.insert("type".into(), "template".into());
    map.insert("source".into(), source.into());
    if let Some(t) = &o.title {
        map.insert("title".into(), t.clone().into());
    }
    for (on, key) in [
        (o.governance_only, "governanceOnly"),
        (o.include_users, "includeUsers"),
        (o.include_comments, "includeComments"),
        (o.dry_run, "dryRun"),
    ] {
        if on {
            map.insert(key.into(), true.into());
        }
    }
    Value::Object(map)
}

/// What a create that uses a template answered.
#[derive(Debug, Clone)]
pub enum TemplateOutcome {
    /// A dry run: `{dryRun: true, templateReport}`, nothing written.
    DryRun(Value),
    /// Done: the created nest (or new template) with its `templateReport`.
    Created(Value),
    /// Over 300 items: the new nest, still being filled in the background
    /// (`data.templateRun`).
    Running(Value),
}

impl TemplateOutcome {
    pub fn data(&self) -> &Value {
        match self {
            Self::DryRun(d) | Self::Created(d) | Self::Running(d) => d,
        }
    }
}

/// Sort a template create's reply into its outcome. A reply without a report
/// means the server did not read the template keys, and an older one creates a
/// plain nest instead: that is an error naming what was created.
pub fn classify(raw: Value, dry_run: bool) -> crate::error::Result<TemplateOutcome> {
    let accepted = raw.get("status").and_then(Value::as_str) == Some("accepted");
    let (data, _, _) = unwrap_data(raw);
    let id = render::sanitize(str_of(&data, "_id"));
    let is_dry = data.get("dryRun").and_then(Value::as_bool) == Some(true);
    if dry_run && !is_dry {
        return Err(NestrError::Ignored(format!(
            "This Nestr server did not do a dry run: it created nest '{id}'. Check it with \
             `nestr nests get {id}` and delete it if it is not wanted. Templates need a newer \
             Nestr server."
        )));
    }
    if is_dry {
        return Ok(TemplateOutcome::DryRun(data));
    }
    if accepted {
        return Ok(TemplateOutcome::Running(data));
    }
    if data.get("templateReport").is_some() {
        return Ok(TemplateOutcome::Created(data));
    }
    Err(NestrError::Ignored(format!(
        "This Nestr server ignored the template and created nest '{id}' as a plain nest. \
         Templates need a newer Nestr server; delete '{id}' if it is not wanted."
    )))
}

/// Send a create that uses a template and sort its reply.
pub async fn create(
    client: &NestrClient,
    body: &Value,
    dry_run: bool,
) -> crate::error::Result<TemplateOutcome> {
    let raw: Value = client.post("/nests", body).await?;
    classify(raw, dry_run)
}

fn report_lines(report: &Value, out: &mut Vec<String>) {
    if let Some(skipped) = report.get("skipped").and_then(Value::as_array) {
        for s in skipped {
            let count = s.get("count").and_then(Value::as_u64).unwrap_or(0);
            out.push(format!("  skipped {count} ({})", str_of(s, "reason")));
        }
    }
    if let Some(connectors) = report.get("connectors").and_then(Value::as_array) {
        for c in connectors {
            let mut line = format!(
                "  connector {}: tool {}",
                str_of(c, "title"),
                str_of(c, "tool")
            );
            if c.get("accessCreated").and_then(Value::as_bool) == Some(true) {
                line.push_str(", access created");
            }
            out.push(line);
        }
    }
}

fn items(n: u64) -> String {
    format!("{n} item{}", if n == 1 { "" } else { "s" })
}

/// The text summary of a template create: what was (or would be) made, what was
/// skipped, and what happened to connectors.
pub fn outcome_text(outcome: &TemplateOutcome) -> String {
    let data = outcome.data();
    let report = data.get("templateReport").cloned().unwrap_or(Value::Null);
    let created = report.get("created").and_then(Value::as_u64).unwrap_or(0);
    let capture = matches!(str_of(&report, "intent"), "capture" | "copy");
    let id = str_of(data, "_id");
    let title = str_of(data, "title");
    let mut lines = Vec::new();
    match outcome {
        TemplateOutcome::DryRun(_) => {
            let what = if capture { "the template" } else { "this" };
            lines.push(format!(
                "Dry run: {what} would create {}. Nothing was written.",
                items(created)
            ));
        }
        TemplateOutcome::Created(_) if capture => {
            lines.push(format!(
                "Captured template '{title}' ({id}): {}.",
                items(created)
            ));
        }
        TemplateOutcome::Created(_) => {
            lines.push(format!(
                "Created '{title}' ({id}) from the template: {}.",
                items(created)
            ));
        }
        TemplateOutcome::Running(_) => {
            let total = data
                .pointer("/data/templateRun/total")
                .and_then(Value::as_u64)
                .map(|n| format!(" of {}", items(n)))
                .unwrap_or_default();
            lines.push(format!(
                "Created '{title}' ({id}); the template{total} is still being copied in the \
                 background. Check with `nestr nests get {id}` until templateRun.status is done."
            ));
        }
    }
    report_lines(&report, &mut lines);
    render::sanitize(&lines.join("\n"))
}

/// Print a template create: `-o json` prints the reply's data as it is; text
/// prints the created nest (when there is one) and the summary.
pub fn output_outcome(outcome: &TemplateOutcome, host: &str, format: OutputFormat) -> Result<()> {
    match format {
        OutputFormat::Json => render::print_json(outcome.data())?,
        OutputFormat::Text => {
            let capture = matches!(
                outcome
                    .data()
                    .pointer("/templateReport/intent")
                    .and_then(Value::as_str),
                Some("capture" | "copy")
            );
            if !matches!(outcome, TemplateOutcome::DryRun(_)) && !capture {
                render::output_nest_detail(outcome.data(), host, format)?;
            }
            println!("{}", outcome_text(outcome));
        }
    }
    Ok(())
}

pub async fn run(cmd: TemplatesCmd, g: &GlobalArgs) -> Result<()> {
    let (cfg, client) = resolve_client(g).await?;
    match cmd {
        TemplatesCmd::List { nest, labels } => {
            let data = fetch_list(&client, &nest, &labels).await?;
            match cfg.output {
                OutputFormat::Json => render::print_json(&Value::Array(data))?,
                OutputFormat::Text => println!("{}", list_text(&data)),
            }
        }
        TemplatesCmd::Capture {
            source,
            into,
            title,
            governance_only,
            include_users,
            include_comments,
            dry_run,
        } => {
            safety::enforce_read_only(g.read_only, "templates capture")?;
            let opts = CaptureOpts {
                title,
                governance_only,
                include_users,
                include_comments,
                dry_run,
            };
            let body = capture_body(&source, &into, &opts);
            let outcome = create(&client, &body, dry_run).await?;
            output_outcome(&outcome, &cfg.host, cfg.output)?;
        }
    }
    Ok(())
}

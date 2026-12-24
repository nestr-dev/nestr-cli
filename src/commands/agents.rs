use anyhow::Result;
use clap::{Subcommand, ValueEnum};
use serde_json::{json, Map, Value};

use crate::api_client::{unwrap_data, NestrClient};
use crate::commands::{resolve_client, GlobalArgs};
use crate::error::NestrError;
use crate::render;
use crate::safety;

#[derive(Subcommand)]
pub enum AgentsCmd {
    /// List the workspace's agents.
    List,
    /// Get an agent by its user id.
    Get { agent_id: String },
    /// Create an agent (admin).
    Create {
        /// The agent's own name (e.g. "Collab"), not the name of the work it does.
        #[arg(long)]
        name: String,
        /// What the agent is like: its character, not its instructions.
        #[arg(long)]
        description: Option<String>,
        /// Create an assistant: an agent that can never be assigned to a role.
        #[arg(long)]
        assistant: bool,
        /// Runtime wiring as JSON, e.g. '{"runtimeCallbackUrl":"https://…","tokenTtlSeconds":300}'.
        /// Omit for an agent that runs on Nestr's own runtime.
        #[arg(long, value_name = "JSON")]
        config: Option<String>,
    },
    /// Change an agent's settings (admin). Only the flags you pass change.
    Update {
        agent_id: String,
        #[command(flatten)]
        changes: AgentChanges,
    },
    /// Run an agent now on a nest (needs a user or OAuth login, not an API key).
    Run {
        agent_id: String,
        /// The role, project or task the run is pinned to.
        #[arg(long)]
        nest: String,
        /// What this run is for. Omit for a plain "advance this item" run.
        #[arg(long)]
        message: Option<String>,
    },
    /// What connectors an agent can use, and why not when it can't.
    Connectors { agent_id: String },
    /// How an agent operates on a nest: reactive or autonomous on a cadence, and
    /// how capable a model its runs there may use.
    Mode {
        #[command(subcommand)]
        cmd: ModeCmd,
    },
    /// AI usage per role for one calendar month (UTC), in AI tokens (the credit
    /// unit, 1000 per US dollar). Circle admins see the roles in their circle and
    /// below, workspace admins every role, an agent the roles it fills. A run
    /// counts once it finishes.
    Usage {
        /// The month, as YYYY-MM. Defaults to the current month.
        #[arg(long, value_parser = parse_month)]
        month: Option<String>,
        /// Only this role.
        #[arg(long, value_name = "ROLE_ID", conflicts_with = "mine")]
        role: Option<String>,
        /// Only the roles in this circle and its sub-circles, with the circle's total
        /// and its share of the workspace. Not with --role or --mine.
        #[arg(
            long,
            value_name = "CIRCLE_ID",
            conflicts_with_all = ["role", "mine"],
            value_parser = clap::builder::NonEmptyStringValueParser::new()
        )]
        circle: Option<String>,
        /// Only the roles the calling agent fills.
        #[arg(long)]
        mine: bool,
    },
}

/// Accept a month as YYYY-MM (01 to 12).
pub fn parse_month(s: &str) -> std::result::Result<String, String> {
    let ok = s.len() == 7
        && s.as_bytes()[4] == b'-'
        && s[..4].bytes().all(|b| b.is_ascii_digit())
        && s[5..].bytes().all(|b| b.is_ascii_digit())
        && matches!(s[5..].parse::<u8>(), Ok(1..=12));
    if ok {
        Ok(s.to_string())
    } else {
        Err(format!(
            "expected a month as YYYY-MM, e.g. 2026-11, got '{s}'"
        ))
    }
}

/// The query params of `agents usage`.
#[derive(Debug, Clone, Default)]
pub struct UsageQuery {
    pub month: Option<String>,
    pub role: Option<String>,
    pub circle: Option<String>,
    pub mine: bool,
}

pub async fn fetch_usage(
    client: &NestrClient,
    ws: &str,
    q: &UsageQuery,
) -> crate::error::Result<Value> {
    let mut params: Vec<(&str, &str)> = Vec::new();
    if let Some(m) = &q.month {
        params.push(("month", m));
    }
    if let Some(r) = &q.role {
        params.push(("roleId", r));
    }
    if let Some(c) = &q.circle {
        params.push(("circleId", c));
    }
    if q.mine {
        params.push(("mine", "true"));
    }
    let raw: Value = client
        .get(&format!("/workspaces/{ws}/ai-usage"), &params)
        .await?;
    Ok(unwrap_data(raw).0)
}

fn count(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn usage_row(name: &str, circle: &str, v: &Value) -> Vec<String> {
    vec![
        name.to_string(),
        circle.to_string(),
        count(v, "aiTokens").to_string(),
        count(v, "runs").to_string(),
        count(v, "inputLlmTokens").to_string(),
        count(v, "outputLlmTokens").to_string(),
    ]
}

/// `agents usage` as text: one row per role you may read, the circle's total when
/// one circle was asked for, then the buckets that make up the rest of the workspace
/// total (left out when empty), then the total.
pub fn usage_text(data: &Value) -> String {
    let s = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or("");
    let mut rows: Vec<Vec<String>> = data
        .get("roles")
        .and_then(Value::as_array)
        .map(|roles| {
            roles
                .iter()
                .map(|r| {
                    let name = r
                        .get("roleName")
                        .and_then(Value::as_str)
                        .or_else(|| r.get("roleId").and_then(Value::as_str))
                        .unwrap_or("");
                    let circle = r.get("circleName").and_then(Value::as_str).unwrap_or("");
                    usage_row(name, circle, r)
                })
                .collect()
        })
        .unwrap_or_default();
    // Left out by the server for the anchor circle, whose total is the workspace's.
    let circle = data.get("circle").filter(|c| c.is_object());
    let circle_name = circle
        .and_then(|c| {
            c.get("circleName")
                .and_then(Value::as_str)
                .or_else(|| c.get("circleId").and_then(Value::as_str))
        })
        .unwrap_or("");
    if let Some(c) = circle {
        rows.push(usage_row("Circle total", circle_name, c));
    }
    for (key, label) in [
        ("otherRoles", "Other roles"),
        ("noRole", "No role"),
        ("beforeTracking", "Before tracking"),
    ] {
        if let Some(v) = data
            .get(key)
            .filter(|v| count(v, "runs") > 0 || count(v, "aiTokens") > 0)
        {
            rows.push(usage_row(label, "", v));
        }
    }
    if let Some(v) = data.get("workspaceTotal") {
        rows.push(usage_row("Workspace total", "", v));
    }
    let mut out = render::sanitize(&format!(
        "AI usage for {} (day {} of {}, as of {})\n",
        s("month"),
        count(data, "daysElapsed"),
        count(data, "daysInMonth"),
        s("asOf"),
    ));
    out.push_str(&render::format_table(
        &[
            "ROLE",
            "CIRCLE",
            "AI TOKENS",
            "RUNS",
            "INPUT LLM TOKENS",
            "OUTPUT LLM TOKENS",
        ],
        rows,
    ));
    let mut notes = Vec::new();
    if let Some(share) = circle
        .and_then(|c| c.get("shareOfWorkspace"))
        .and_then(Value::as_f64)
    {
        notes.push(format!(
            "{} used {:.1}% of the workspace's AI tokens.",
            render::clean_text(circle_name),
            share * 100.0
        ));
    }
    if !s("perRoleCompleteFrom").is_empty() {
        notes.push(format!(
            "Per-role figures are complete from {}.",
            s("perRoleCompleteFrom")
        ));
    }
    if !s("dataLag").is_empty() {
        notes.push(s("dataLag").to_string());
    }
    for n in notes {
        out.push('\n');
        out.push_str(&render::sanitize(&n));
    }
    out
}

/// The settings `agents update` can change. Every flag is optional; at least one is needed.
#[derive(clap::Args, Debug, Default)]
pub struct AgentChanges {
    /// The agent's own name (e.g. "Collab"), not the name of the work it does.
    #[arg(long)]
    pub name: Option<String>,
    /// What the agent is like: its character, not its instructions (those live in a
    /// skill on the role it fills).
    #[arg(long)]
    pub description: Option<String>,
    /// Make it an assistant, which can never be assigned to a role. Refused while it
    /// still fills one: unassign it there first.
    #[arg(long, conflicts_with = "assignable")]
    pub assistant: bool,
    /// Let an assistant be assigned to roles again.
    #[arg(long)]
    pub assignable: bool,
    /// Whether it may search the web. Bare `--web-search` means true.
    #[arg(long, num_args = 0..=1, default_missing_value = "true")]
    pub web_search: Option<bool>,
    /// active, paused or disabled.
    #[arg(long, value_parser = ["active", "paused", "disabled"])]
    pub status: Option<String>,
    /// Runtime wiring as JSON, e.g. '{"runtimeCallbackUrl":"https://…","tokenTtlSeconds":300}'.
    /// Replaces the stored wiring as a whole.
    #[arg(long, value_name = "JSON")]
    pub config: Option<String>,
}

#[derive(Subcommand)]
pub enum ModeCmd {
    /// Show an agent's mode on a nest, and where it comes from.
    Get {
        agent_id: String,
        #[arg(long)]
        nest: String,
    },
    /// Set an agent's mode on a nest, the ceiling on its model, or both (needs a user
    /// or OAuth login, not an API key).
    Set {
        agent_id: String,
        /// The role, project or task this setting is for.
        #[arg(long)]
        nest: String,
        /// reactive acts when triggered; autonomous works on a cadence. Leave it out
        /// to change only --complexity.
        #[arg(long, value_enum)]
        mode: Option<AgentMode>,
        /// Required with autonomous: hourly, daily, weekly, or an RRULE such as
        /// FREQ=WEEKLY;BYDAY=MO,WE,FR. The most often is every 15 minutes:
        /// FREQ=MINUTELY;INTERVAL=15.
        #[arg(long, required_if_eq("mode", "autonomous"))]
        recheck: Option<String>,
        /// ISO date-time the schedule starts at; also sets the time of day it runs.
        /// A value with no offset is read as local time in --tz. Defaults to now.
        #[arg(long)]
        start: Option<String>,
        /// IANA time zone the schedule keeps its local time in (default UTC).
        #[arg(long)]
        tz: Option<String>,
        /// Ceiling on how capable a model the agent's own runs on this nest may use.
        /// easy: always the cheapest. medium: the cheapest or the mid model. hard: any
        /// model. auto: no ceiling of its own, so one set on a role or circle above
        /// applies; with none there either, only scheduled runs are capped, at medium.
        /// Without --mode only the ceiling changes and the schedule keeps running.
        #[arg(long, value_parser = ["auto", "easy", "medium", "hard"])]
        complexity: Option<String>,
    },
    /// Clear a nest's own setting, ceiling included, so the agent inherits again.
    Clear {
        agent_id: String,
        #[arg(long)]
        nest: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum AgentMode {
    Reactive,
    Autonomous,
}

/// Parse a JSON-object flag value, naming the flag in the error.
pub fn parse_json_object(flag: &str, raw: &str) -> crate::error::Result<Value> {
    match serde_json::from_str::<Value>(raw) {
        Ok(v @ Value::Object(_)) => Ok(v),
        _ => Err(NestrError::Validation(format!(
            "{flag} expects a JSON object, got '{raw}'"
        ))),
    }
}

/// Assemble the `POST /workspaces/:ws/agents` body. Optional fields are omitted.
pub fn create_body(
    name: String,
    description: Option<String>,
    assistant: bool,
    config: Option<Value>,
) -> Value {
    let mut body = Map::new();
    body.insert("name".into(), name.into());
    if let Some(d) = description {
        body.insert("description".into(), d.into());
    }
    if assistant {
        body.insert("roleAssignable".into(), false.into());
    }
    if let Some(c) = config {
        body.insert("agentConfig".into(), c);
    }
    Value::Object(body)
}

/// Assemble the `PATCH /workspaces/:ws/agents/:userId` body from the flags passed.
/// The server refuses an empty body, so an update that changes nothing is refused
/// here, before a request goes out.
pub fn update_body(changes: AgentChanges) -> crate::error::Result<Value> {
    let mut body = Map::new();
    if let Some(n) = changes.name {
        body.insert("name".into(), n.into());
    }
    if let Some(d) = changes.description {
        body.insert("description".into(), d.into());
    }
    if changes.assistant {
        body.insert("roleAssignable".into(), false.into());
    } else if changes.assignable {
        body.insert("roleAssignable".into(), true.into());
    }
    if let Some(w) = changes.web_search {
        body.insert("webSearch".into(), w.into());
    }
    if let Some(s) = changes.status {
        body.insert("status".into(), s.into());
    }
    if let Some(c) = changes.config {
        body.insert("agentConfig".into(), parse_json_object("--config", &c)?);
    }
    if body.is_empty() {
        return Err(NestrError::Validation(
            "Nothing to update: pass at least one of --name, --description, --assistant, \
             --assignable, --web-search, --status, --config."
                .into(),
        ));
    }
    Ok(Value::Object(body))
}

/// The `PUT /nests/:id/agents/:userId/mode` body that clears the nest's own setting.
pub fn clear_mode_body() -> Value {
    json!({ "mode": null })
}

/// Assemble the `PUT /nests/:id/agents/:userId/mode` body that sets a mode, a
/// complexity ceiling, or both. The cadence only travels with autonomous: the server
/// ignores it on reactive, and sending it there reads as a schedule never set. With
/// no mode only the ceiling is sent, because naming the cadence again restarts it.
pub fn mode_body(
    mode: Option<AgentMode>,
    recheck: Option<String>,
    start: Option<String>,
    tz: Option<String>,
    complexity: Option<String>,
) -> crate::error::Result<Value> {
    let mut body = Map::new();
    if mode != Some(AgentMode::Autonomous) && (recheck.is_some() || start.is_some() || tz.is_some())
    {
        return Err(NestrError::Validation(
            "--recheck, --start and --tz only apply to --mode autonomous".into(),
        ));
    }
    match mode {
        None if complexity.is_none() => {
            return Err(NestrError::Validation(
                "Nothing to set: pass --mode, --complexity, or both.".into(),
            ));
        }
        None => {}
        Some(AgentMode::Reactive) => {
            body.insert("mode".into(), "reactive".into());
        }
        Some(AgentMode::Autonomous) => {
            let Some(recheck) = recheck else {
                return Err(NestrError::Validation(
                    "--mode autonomous needs --recheck (hourly, daily, weekly, or an RRULE \
                     such as FREQ=DAILY; at most every 15 minutes)"
                        .into(),
                ));
            };
            body.insert("mode".into(), "autonomous".into());
            body.insert("recheck".into(), recheck.into());
            if let Some(s) = start {
                body.insert("start".into(), s.into());
            }
            if let Some(t) = tz {
                body.insert("tzid".into(), t.into());
            }
        }
    }
    if let Some(c) = complexity {
        body.insert("complexity".into(), c.into());
    }
    Ok(Value::Object(body))
}

pub async fn fetch_list(client: &NestrClient, ws: &str) -> crate::error::Result<Value> {
    let raw: Value = client.get(&format!("/workspaces/{ws}/agents"), &[]).await?;
    Ok(unwrap_data(raw).0)
}

pub async fn fetch_get(client: &NestrClient, ws: &str, agent: &str) -> crate::error::Result<Value> {
    let raw: Value = client
        .get(&format!("/workspaces/{ws}/agents/{agent}"), &[])
        .await?;
    Ok(unwrap_data(raw).0)
}

pub async fn create_agent(
    client: &NestrClient,
    ws: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .post(&format!("/workspaces/{ws}/agents"), body)
        .await?;
    Ok(unwrap_data(raw).0)
}

pub async fn update_agent(
    client: &NestrClient,
    ws: &str,
    agent: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .patch(&format!("/workspaces/{ws}/agents/{agent}"), body)
        .await?;
    Ok(unwrap_data(raw).0)
}

pub async fn run_agent(
    client: &NestrClient,
    ws: &str,
    agent: &str,
    nest: &str,
    message: Option<&str>,
) -> crate::error::Result<Value> {
    let mut body = Map::new();
    body.insert("nestId".into(), nest.into());
    if let Some(m) = message {
        body.insert("message".into(), m.into());
    }
    let raw: Value = client
        .post(
            &format!("/workspaces/{ws}/agents/{agent}/run"),
            &Value::Object(body),
        )
        .await?;
    Ok(unwrap_data(raw).0)
}

pub async fn fetch_reach(
    client: &NestrClient,
    ws: &str,
    agent: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .get(&format!("/workspaces/{ws}/agents/{agent}/connectors"), &[])
        .await?;
    Ok(unwrap_data(raw).0)
}

pub async fn fetch_mode(
    client: &NestrClient,
    nest: &str,
    agent: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .get(&format!("/nests/{nest}/agents/{agent}/mode"), &[])
        .await?;
    Ok(unwrap_data(raw).0)
}

pub async fn set_mode(
    client: &NestrClient,
    nest: &str,
    agent: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .put(&format!("/nests/{nest}/agents/{agent}/mode"), body)
        .await?;
    Ok(unwrap_data(raw).0)
}

pub async fn run(cmd: AgentsCmd, g: &GlobalArgs) -> Result<()> {
    // Resolving the client can refresh an expired login, so a wrong flag is refused
    // before that: it needs no request and shouldn't surface as a login error.
    if let AgentsCmd::Mode {
        cmd:
            ModeCmd::Set {
                mode,
                recheck,
                start,
                tz,
                complexity,
                ..
            },
    } = &cmd
    {
        mode_body(
            *mode,
            recheck.clone(),
            start.clone(),
            tz.clone(),
            complexity.clone(),
        )?;
    }
    let (cfg, client) = resolve_client(g).await?;
    match cmd {
        AgentsCmd::List => {
            let ws = cfg.require_workspace()?;
            let data = fetch_list(&client, ws).await?;
            render::output_agents(&data, cfg.output)?;
        }
        AgentsCmd::Get { agent_id } => {
            let ws = cfg.require_workspace()?;
            let data = fetch_get(&client, ws, &agent_id).await?;
            render::agent_detail(&data, cfg.output)?;
        }
        AgentsCmd::Create {
            name,
            description,
            assistant,
            config,
        } => {
            safety::enforce_read_only(g.read_only, "agents create")?;
            let ws = cfg.require_workspace()?;
            let config = config
                .as_deref()
                .map(|c| parse_json_object("--config", c))
                .transpose()?;
            let body = create_body(name, description, assistant, config);
            let data = create_agent(&client, ws, &body).await?;
            render::agent_detail(&data, cfg.output)?;
        }
        AgentsCmd::Update { agent_id, changes } => {
            safety::enforce_read_only(g.read_only, "agents update")?;
            let ws = cfg.require_workspace()?;
            let body = update_body(changes)?;
            let data = update_agent(&client, ws, &agent_id, &body).await?;
            render::agent_detail(&data, cfg.output)?;
        }
        AgentsCmd::Run {
            agent_id,
            nest,
            message,
        } => {
            safety::enforce_read_only(g.read_only, "agents run")?;
            let ws = cfg.require_workspace()?;
            let data = run_agent(&client, ws, &agent_id, &nest, message.as_deref()).await?;
            render::agent_run(&data, cfg.output)?;
        }
        AgentsCmd::Connectors { agent_id } => {
            let ws = cfg.require_workspace()?;
            let data = fetch_reach(&client, ws, &agent_id).await?;
            // The reach rows don't say a role connector is held back for instruction
            // approval; the connections listing does. Text only (-o json stays the reach
            // as the API sends it), and a listing that can't be read leaves the table as is.
            let connections = match cfg.output {
                crate::config::OutputFormat::Text => {
                    crate::commands::connectors::fetch_connections(&client, ws, false)
                        .await
                        .ok()
                }
                crate::config::OutputFormat::Json => None,
            };
            render::output_agent_reach(&data, &agent_id, connections.as_ref(), cfg.output)?;
        }
        AgentsCmd::Usage {
            month,
            role,
            circle,
            mine,
        } => {
            let ws = cfg.require_workspace()?;
            let q = UsageQuery {
                month,
                role,
                circle,
                mine,
            };
            let data = fetch_usage(&client, ws, &q).await?;
            match cfg.output {
                crate::config::OutputFormat::Json => render::print_json(&data)?,
                crate::config::OutputFormat::Text => println!("{}", usage_text(&data)),
            }
        }
        // The mode routes are nest-scoped, so they need no workspace.
        AgentsCmd::Mode { cmd } => match cmd {
            ModeCmd::Get { agent_id, nest } => {
                let data = fetch_mode(&client, &nest, &agent_id).await?;
                render::agent_mode(&data, cfg.output)?;
            }
            ModeCmd::Set {
                agent_id,
                nest,
                mode,
                recheck,
                start,
                tz,
                complexity,
            } => {
                safety::enforce_read_only(g.read_only, "agents mode set")?;
                let body = mode_body(mode, recheck, start, tz, complexity)?;
                let data = set_mode(&client, &nest, &agent_id, &body).await?;
                render::agent_mode(&data, cfg.output)?;
            }
            ModeCmd::Clear { agent_id, nest } => {
                safety::enforce_read_only(g.read_only, "agents mode clear")?;
                let body = clear_mode_body();
                let data = set_mode(&client, &nest, &agent_id, &body).await?;
                render::agent_mode(&data, cfg.output)?;
            }
        },
    }
    Ok(())
}

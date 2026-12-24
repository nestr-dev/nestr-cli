use anyhow::Result;
use clap::Subcommand;
use serde_json::{Map, Value};

use crate::api_client::{unwrap_data, NestrClient};
use crate::commands::{resolve_client, stable_order, GlobalArgs};
use crate::config::{OutputFormat, ResolvedConfig};
use crate::{render, safety, validation};

#[derive(Subcommand)]
pub enum TensionsCmd {
    /// List tensions created by or assigned to you.
    Mine {
        #[arg(long)]
        context: Option<String>,
        #[arg(long)]
        page: Option<u32>,
    },
    /// List tensions awaiting your consent vote.
    AwaitingConsent {
        #[arg(long)]
        context: Option<String>,
        #[arg(long)]
        page: Option<u32>,
    },
    /// List tensions under a circle/role.
    List {
        nest_id: String,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
        #[arg(long)]
        page: Option<u32>,
    },
    /// Get one tension.
    Get { nest_id: String, tension_id: String },
    /// Create a tension under a circle/role.
    Create {
        nest_id: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        feeling: Option<String>,
        #[arg(long)]
        needs: Option<String>,
    },
    /// Update a tension.
    Update {
        nest_id: String,
        tension_id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        feeling: Option<String>,
        #[arg(long)]
        needs: Option<String>,
    },
    /// Delete a tension.
    Delete { nest_id: String, tension_id: String },
    /// Show a tension's status + vote tally.
    Status { nest_id: String, tension_id: String },
    /// Submit a draft tension for consent (draft → proposed).
    Submit { nest_id: String, tension_id: String },
    /// Retract a proposed tension (proposed → draft).
    Retract { nest_id: String, tension_id: String },
    /// Record your consent vote.
    ///
    /// A consent decision belongs to a person, so it is taken from the token and cannot be
    /// cast for somebody else. A token naming no user, which is what a workspace API key is,
    /// is refused with a 403, as is one naming several; vote from a user-scoped key or after
    /// `nestr auth login`. Submitting and retracting still work from a workspace key.
    Vote {
        nest_id: String,
        tension_id: String,
        #[arg(value_parser = ["accept", "escalate"])]
        decision: String,
    },
    /// Proposal parts of a tension.
    Parts {
        #[command(subcommand)]
        cmd: PartsCmd,
    },
}

#[derive(Subcommand)]
pub enum PartsCmd {
    /// List proposal parts.
    List { nest_id: String, tension_id: String },
    /// Add a part: a new role/circle/policy, or an operational output.
    ///
    /// With `--label role|circle|policy` the part proposes a new governance item. With
    /// no label it is an operational output, the work the tension asks for: give
    /// `--user` for who does it and `--role` for the role it is asked of.
    Add {
        nest_id: String,
        tension_id: String,
        #[arg(long)]
        title: String,
        /// Governance item to propose. Omit for an operational output.
        #[arg(long, value_parser = ["role", "circle", "policy"])]
        label: Option<String>,
        /// Role id the output is asked of (operational output).
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        purpose: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        parent: Option<String>,
        /// Accountability title on the new item (repeatable).
        #[arg(long = "accountability")]
        accountabilities: Vec<String>,
        /// Domain title on the new item (repeatable).
        #[arg(long = "domain")]
        domains: Vec<String>,
        #[arg(long = "user")]
        users: Vec<String>,
        #[arg(long)]
        due: Option<String>,
    },
    /// Edit a proposal part you added.
    Modify {
        nest_id: String,
        tension_id: String,
        part_id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        purpose: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        label: Option<String>,
        /// Role id the output is asked of (operational output); "" clears it.
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        parent: Option<String>,
        /// Accountability title (repeatable). Passing any replaces the
        /// accountabilities; leave the flag out to keep them as they are.
        #[arg(long = "accountability")]
        accountabilities: Vec<String>,
        /// Domain title (repeatable). Passing any replaces the domains; leave
        /// the flag out to keep them as they are.
        #[arg(long = "domain")]
        domains: Vec<String>,
        #[arg(long = "user")]
        users: Vec<String>,
        #[arg(long)]
        due: Option<String>,
    },
    /// Remove a proposal part you added.
    Remove {
        nest_id: String,
        tension_id: String,
        part_id: String,
    },
    /// Propose a change to an existing governance item.
    ProposeUpdate {
        nest_id: String,
        tension_id: String,
        #[arg(long)]
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        purpose: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        parent: Option<String>,
        /// Accountability title (repeatable). Passing any replaces the
        /// accountabilities; leave the flag out to keep them as they are.
        #[arg(long = "accountability")]
        accountabilities: Vec<String>,
        /// Domain title (repeatable). Passing any replaces the domains; leave
        /// the flag out to keep them as they are.
        #[arg(long = "domain")]
        domains: Vec<String>,
        #[arg(long = "user")]
        users: Vec<String>,
        #[arg(long)]
        due: Option<String>,
    },
    /// Propose removing an existing governance item.
    ProposeDelete {
        nest_id: String,
        tension_id: String,
        #[arg(long)]
        id: String,
    },
    /// Show the computed diff for a proposal part.
    Changes {
        nest_id: String,
        tension_id: String,
        part_id: String,
    },
    /// Accountabilities/domains of a proposal part.
    Children {
        #[command(subcommand)]
        cmd: ChildrenCmd,
    },
}

#[derive(Subcommand)]
pub enum ChildrenCmd {
    /// List a part's children.
    List {
        nest_id: String,
        tension_id: String,
        part_id: String,
    },
    /// Add an accountability/domain to a proposal part.
    Add {
        nest_id: String,
        tension_id: String,
        part_id: String,
        #[arg(long)]
        title: String,
        #[arg(long, value_parser = ["accountability", "domain"])]
        label: Option<String>,
    },
    /// Rename a child.
    Update {
        nest_id: String,
        tension_id: String,
        part_id: String,
        child_id: String,
        #[arg(long)]
        title: String,
    },
    /// Delete a child.
    Delete {
        nest_id: String,
        tension_id: String,
        part_id: String,
        child_id: String,
    },
}

// ---- API helpers (all return unwrapped data) ----

fn base(nest: &str, tid: &str) -> String {
    format!("/nests/{nest}/tensions/{tid}")
}

pub async fn fetch_mine(
    client: &NestrClient,
    params: &[(&str, &str)],
) -> crate::error::Result<(Value, Option<Value>)> {
    let raw: Value = client.get("/users/me/tensions", params).await?;
    let (data, meta, _) = unwrap_data(raw);
    Ok((data, meta))
}

pub async fn fetch_awaiting(
    client: &NestrClient,
    params: &[(&str, &str)],
) -> crate::error::Result<(Value, Option<Value>)> {
    let raw: Value = client
        .get("/users/me/tensions/awaiting-my-consent", params)
        .await?;
    let (data, meta, _) = unwrap_data(raw);
    Ok((data, meta))
}

pub async fn fetch_list(
    client: &NestrClient,
    nest: &str,
    params: &[(&str, &str)],
) -> crate::error::Result<(Value, Option<Value>)> {
    let raw: Value = client
        .get(&format!("/nests/{nest}/tensions"), params)
        .await?;
    let (data, meta, _) = unwrap_data(raw);
    Ok((data, meta))
}

pub async fn fetch_get(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    params: &[(&str, &str)],
) -> crate::error::Result<Value> {
    let raw: Value = client.get(&base(nest, tid), params).await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn create_tension(
    client: &NestrClient,
    nest: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .post(&format!("/nests/{nest}/tensions"), body)
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn update_tension(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client.patch(&base(nest, tid), body).await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn delete_tension(
    client: &NestrClient,
    nest: &str,
    tid: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client.delete(&base(nest, tid)).await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn fetch_status(
    client: &NestrClient,
    nest: &str,
    tid: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .get(&format!("{}/status", base(nest, tid)), &[])
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn set_status(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    state: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .patch(
            &format!("{}/status", base(nest, tid)),
            &serde_json::json!({ "status": state }),
        )
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

/// Build a tension write body with feeling/needs folded into `fields`.
fn tension_body(
    title: Option<String>,
    description: Option<String>,
    feeling: Option<String>,
    needs: Option<String>,
) -> Value {
    let mut fields = Map::new();
    if let Some(f) = feeling {
        fields.insert("tension.feeling".into(), f.into());
    }
    if let Some(n) = needs {
        fields.insert("tension.needs".into(), n.into());
    }
    let mut body = Map::new();
    if let Some(t) = title {
        body.insert("title".into(), t.into());
    }
    if let Some(d) = description {
        body.insert("description".into(), d.into());
    }
    if !fields.is_empty() {
        body.insert("fields".into(), Value::Object(fields));
    }
    Value::Object(body)
}

fn clean_params(output: OutputFormat) -> Vec<(&'static str, &'static str)> {
    if output == OutputFormat::Text {
        vec![("cleanText", "true")]
    } else {
        Vec::new()
    }
}

/// Map a `vote` decision to the status state the API expects.
fn vote_state(decision: &str) -> &'static str {
    if decision == "accept" {
        "accepted"
    } else {
        "escalated"
    }
}

pub async fn run(cmd: TensionsCmd, g: &GlobalArgs) -> Result<()> {
    let (cfg, client) = resolve_client(g).await?;
    match cmd {
        TensionsCmd::Mine { context, page } => {
            let page = page.map(|n| n.to_string());
            let mut params: Vec<(&str, &str)> = Vec::new();
            if let Some(c) = &context {
                params.push(("context", c));
            }
            if let Some(p) = &page {
                params.push(("page", p));
            }
            let (data, meta) = fetch_mine(&client, &params).await?;
            render::output_tensions(&data, meta.as_ref(), cfg.output)?;
        }
        TensionsCmd::AwaitingConsent { context, page } => {
            let page = page.map(|n| n.to_string());
            let mut params: Vec<(&str, &str)> = Vec::new();
            if let Some(c) = &context {
                params.push(("context", c));
            }
            if let Some(p) = &page {
                params.push(("page", p));
            }
            let (data, meta) = fetch_awaiting(&client, &params).await?;
            render::output_tensions(&data, meta.as_ref(), cfg.output)?;
        }
        TensionsCmd::List {
            nest_id,
            search,
            limit,
            page,
        } => {
            let limit = limit.map(|n| n.to_string());
            let page = page.map(|n| n.to_string());
            let mut params = clean_params(cfg.output);
            if let Some(s) = &search {
                params.push(("search", s));
            }
            if let Some(l) = &limit {
                params.push(("limit", l));
            }
            if let Some(p) = &page {
                params.push(("page", p));
            }
            stable_order(&mut params, search.as_deref());
            let (data, meta) = fetch_list(&client, &nest_id, &params).await?;
            render::output_tensions(&data, meta.as_ref(), cfg.output)?;
        }
        TensionsCmd::Get {
            nest_id,
            tension_id,
        } => {
            let data = fetch_get(&client, &nest_id, &tension_id, &clean_params(cfg.output)).await?;
            render::tension_detail(&data, cfg.output)?;
        }
        TensionsCmd::Create {
            nest_id,
            title,
            description,
            feeling,
            needs,
        } => {
            safety::enforce_read_only(g.read_only, "tensions create")?;
            let body = tension_body(Some(title), description, feeling, needs);
            let data = create_tension(&client, &nest_id, &body).await?;
            render::tension_detail(&data, cfg.output)?;
        }
        TensionsCmd::Update {
            nest_id,
            tension_id,
            title,
            description,
            feeling,
            needs,
        } => {
            safety::enforce_read_only(g.read_only, "tensions update")?;
            let body = tension_body(title, description, feeling, needs);
            let data = update_tension(&client, &nest_id, &tension_id, &body).await?;
            render::tension_detail(&data, cfg.output)?;
        }
        TensionsCmd::Delete {
            nest_id,
            tension_id,
        } => {
            safety::enforce_read_only(g.read_only, "tensions delete")?;
            safety::confirm_destructive(&format!("Delete tension '{tension_id}'?"), g.yes)?;
            let data = delete_tension(&client, &nest_id, &tension_id).await?;
            let msg = data
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("deleted");
            println!("{} ({tension_id})", render::clean_text(msg));
        }
        TensionsCmd::Status {
            nest_id,
            tension_id,
        } => {
            let data = fetch_status(&client, &nest_id, &tension_id).await?;
            render::output_status(&data, cfg.output)?;
        }
        TensionsCmd::Submit {
            nest_id,
            tension_id,
        } => {
            safety::enforce_read_only(g.read_only, "tensions submit")?;
            let data = set_status(&client, &nest_id, &tension_id, "proposed").await?;
            render::output_status(&data, cfg.output)?;
        }
        TensionsCmd::Retract {
            nest_id,
            tension_id,
        } => {
            safety::enforce_read_only(g.read_only, "tensions retract")?;
            let data = set_status(&client, &nest_id, &tension_id, "draft").await?;
            render::output_status(&data, cfg.output)?;
        }
        TensionsCmd::Vote {
            nest_id,
            tension_id,
            decision,
        } => {
            safety::enforce_read_only(g.read_only, "tensions vote")?;
            let data = set_status(&client, &nest_id, &tension_id, vote_state(&decision)).await?;
            render::output_status(&data, cfg.output)?;
        }
        TensionsCmd::Parts { cmd } => run_parts(cmd, &cfg, &client, g).await?,
    }
    Ok(())
}

// ---- Parts API helpers ----

pub async fn fetch_parts(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    params: &[(&str, &str)],
) -> crate::error::Result<Value> {
    let raw: Value = client
        .get(&format!("{}/parts", base(nest, tid)), params)
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn add_part(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .post(&format!("{}/parts", base(nest, tid)), body)
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn modify_part(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    part: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .patch(&format!("{}/parts/{part}", base(nest, tid)), body)
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn remove_part(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    part: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .delete(&format!("{}/parts/{part}", base(nest, tid)))
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn propose_update(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .patch(&format!("{}/parts", base(nest, tid)), body)
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn propose_delete(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    item_id: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .delete_body(
            &format!("{}/parts", base(nest, tid)),
            &serde_json::json!({ "_id": item_id }),
        )
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn fetch_changes(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    part: &str,
    params: &[(&str, &str)],
) -> crate::error::Result<Value> {
    let raw: Value = client
        .get(&format!("{}/parts/{part}/changes", base(nest, tid)), params)
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

/// Shared body builder for part add/modify/propose-update.
/// Caller inserts `_id` for propose-update.
#[allow(clippy::too_many_arguments)]
fn part_body(
    title: Option<String>,
    purpose: Option<String>,
    description: Option<String>,
    label: Option<String>,
    role: Option<String>,
    parent: Option<String>,
    accountabilities: &[String],
    domains: &[String],
    users: &[String],
    due: Option<String>,
) -> Map<String, Value> {
    let mut body = Map::new();
    if let Some(t) = title {
        body.insert("title".into(), t.into());
    }
    if let Some(p) = purpose {
        body.insert("purpose".into(), p.into());
    }
    if let Some(d) = description {
        body.insert("description".into(), d.into());
    }
    if let Some(l) = label {
        body.insert("labels".into(), Value::Array(vec![l.into()]));
    }
    if let Some(r) = role {
        body.insert("role".into(), r.into());
    }
    if let Some(p) = parent {
        body.insert("parentId".into(), p.into());
    }
    if !accountabilities.is_empty() {
        body.insert(
            "accountabilities".into(),
            Value::Array(accountabilities.iter().map(|s| s.clone().into()).collect()),
        );
    }
    if !domains.is_empty() {
        body.insert(
            "domains".into(),
            Value::Array(domains.iter().map(|s| s.clone().into()).collect()),
        );
    }
    if !users.is_empty() {
        body.insert(
            "users".into(),
            Value::Array(users.iter().map(|s| s.clone().into()).collect()),
        );
    }
    if let Some(d) = due {
        body.insert("due".into(), d.into());
    }
    body
}

async fn run_parts(
    cmd: PartsCmd,
    cfg: &ResolvedConfig,
    client: &NestrClient,
    g: &GlobalArgs,
) -> Result<()> {
    match cmd {
        PartsCmd::List {
            nest_id,
            tension_id,
        } => {
            let data =
                fetch_parts(client, &nest_id, &tension_id, &clean_params(cfg.output)).await?;
            render::output_parts(&data, cfg.output)?;
        }
        PartsCmd::Add {
            nest_id,
            tension_id,
            title,
            label,
            role,
            purpose,
            description,
            parent,
            accountabilities,
            domains,
            users,
            due,
        } => {
            safety::enforce_read_only(g.read_only, "tensions parts add")?;
            if let Some(l) = &label {
                validation::validate_prime_labels(std::slice::from_ref(l))?;
            }
            let body = part_body(
                Some(title),
                purpose,
                description,
                label,
                role,
                parent,
                &accountabilities,
                &domains,
                &users,
                due,
            );
            let data = add_part(client, &nest_id, &tension_id, &Value::Object(body)).await?;
            render::output_parts(&Value::Array(vec![data]), cfg.output)?;
        }
        PartsCmd::Modify {
            nest_id,
            tension_id,
            part_id,
            title,
            purpose,
            description,
            label,
            role,
            parent,
            accountabilities,
            domains,
            users,
            due,
        } => {
            safety::enforce_read_only(g.read_only, "tensions parts modify")?;
            let body = part_body(
                title,
                purpose,
                description,
                label,
                role,
                parent,
                &accountabilities,
                &domains,
                &users,
                due,
            );
            let data = modify_part(
                client,
                &nest_id,
                &tension_id,
                &part_id,
                &Value::Object(body),
            )
            .await?;
            render::output_parts(&Value::Array(vec![data]), cfg.output)?;
        }
        PartsCmd::Remove {
            nest_id,
            tension_id,
            part_id,
        } => {
            safety::enforce_read_only(g.read_only, "tensions parts remove")?;
            safety::confirm_destructive(&format!("Remove proposal part '{part_id}'?"), g.yes)?;
            let data = remove_part(client, &nest_id, &tension_id, &part_id).await?;
            let msg = data
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("removed");
            println!("{} ({part_id})", render::clean_text(msg));
        }
        PartsCmd::ProposeUpdate {
            nest_id,
            tension_id,
            id,
            title,
            purpose,
            description,
            label,
            parent,
            accountabilities,
            domains,
            users,
            due,
        } => {
            safety::enforce_read_only(g.read_only, "tensions parts propose-update")?;
            let mut body = part_body(
                title,
                purpose,
                description,
                label,
                None,
                parent,
                &accountabilities,
                &domains,
                &users,
                due,
            );
            body.insert("_id".into(), id.into());
            let data = propose_update(client, &nest_id, &tension_id, &Value::Object(body)).await?;
            render::output_parts(&Value::Array(vec![data]), cfg.output)?;
        }
        PartsCmd::ProposeDelete {
            nest_id,
            tension_id,
            id,
        } => {
            safety::enforce_read_only(g.read_only, "tensions parts propose-delete")?;
            let data = propose_delete(client, &nest_id, &tension_id, &id).await?;
            render::output_parts(&Value::Array(vec![data]), cfg.output)?;
        }
        PartsCmd::Changes {
            nest_id,
            tension_id,
            part_id,
        } => {
            let data = fetch_changes(
                client,
                &nest_id,
                &tension_id,
                &part_id,
                &clean_params(cfg.output),
            )
            .await?;
            render::output_changes(&data, cfg.output)?;
        }
        PartsCmd::Children { cmd } => run_children(cmd, cfg, client, g).await?,
    }
    Ok(())
}

// ---- Children API helpers ----

pub async fn fetch_children(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    part: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .get(&format!("{}/parts/{part}/children", base(nest, tid)), &[])
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn add_child(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    part: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .post(&format!("{}/parts/{part}/children", base(nest, tid)), body)
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn update_child(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    part: &str,
    child: &str,
    body: &Value,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .patch(
            &format!("{}/parts/{part}/children/{child}", base(nest, tid)),
            body,
        )
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn delete_child(
    client: &NestrClient,
    nest: &str,
    tid: &str,
    part: &str,
    child: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .delete(&format!(
            "{}/parts/{part}/children/{child}",
            base(nest, tid)
        ))
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

async fn run_children(
    cmd: ChildrenCmd,
    cfg: &ResolvedConfig,
    client: &NestrClient,
    g: &GlobalArgs,
) -> Result<()> {
    match cmd {
        ChildrenCmd::List {
            nest_id,
            tension_id,
            part_id,
        } => {
            let data = fetch_children(client, &nest_id, &tension_id, &part_id).await?;
            render::output_children(&data, cfg.output)?;
        }
        ChildrenCmd::Add {
            nest_id,
            tension_id,
            part_id,
            title,
            label,
        } => {
            safety::enforce_read_only(g.read_only, "tensions parts children add")?;
            let mut body = Map::new();
            body.insert("title".into(), title.into());
            if let Some(l) = label {
                body.insert("labels".into(), Value::Array(vec![l.into()]));
            }
            let data = add_child(
                client,
                &nest_id,
                &tension_id,
                &part_id,
                &Value::Object(body),
            )
            .await?;
            render::output_children(&Value::Array(vec![data]), cfg.output)?;
        }
        ChildrenCmd::Update {
            nest_id,
            tension_id,
            part_id,
            child_id,
            title,
        } => {
            safety::enforce_read_only(g.read_only, "tensions parts children update")?;
            let data = update_child(
                client,
                &nest_id,
                &tension_id,
                &part_id,
                &child_id,
                &serde_json::json!({ "title": title }),
            )
            .await?;
            render::output_children(&Value::Array(vec![data]), cfg.output)?;
        }
        ChildrenCmd::Delete {
            nest_id,
            tension_id,
            part_id,
            child_id,
        } => {
            safety::enforce_read_only(g.read_only, "tensions parts children delete")?;
            safety::confirm_destructive(&format!("Delete proposal item '{child_id}'?"), g.yes)?;
            let data = delete_child(client, &nest_id, &tension_id, &part_id, &child_id).await?;
            let msg = data
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("deleted");
            println!("{} ({child_id})", render::clean_text(msg));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vote_state_maps_decision() {
        assert_eq!(vote_state("accept"), "accepted");
        assert_eq!(vote_state("escalate"), "escalated");
    }

    #[test]
    fn operational_output_part_sends_role_and_no_labels() {
        let body = part_body(
            Some("Draft the budget".into()),
            None,
            None,
            None,
            Some("r1".into()),
            None,
            &[],
            &[],
            &["u1".into()],
            None,
        );
        assert_eq!(
            Value::Object(body),
            serde_json::json!({"title":"Draft the budget","role":"r1","users":["u1"]})
        );
    }
}

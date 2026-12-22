use anyhow::Result;
use clap::Subcommand;
use serde_json::Value;

use crate::api_client::{unwrap_data, NestrClient};
use crate::commands::{resolve_client, GlobalArgs};
use crate::config::OutputFormat;
use crate::{render, safety};

#[derive(Subcommand)]
pub enum PlanCmd {
    /// Show today's plan (nests labelled `now`). It is what you chose for today: a due
    /// date never puts an item here (`nestr due` lists those). To take an item off
    /// until a later day, `nestr snooze` it rather than removing it.
    Today,
    /// Add nests to today's plan.
    Add {
        #[arg(required = true, num_args = 1..)]
        ids: Vec<String>,
    },
    /// Remove nests from today's plan.
    Remove {
        #[arg(required = true, num_args = 1..)]
        ids: Vec<String>,
    },
    /// Reorder today's plan: the listed items go to the top in the given order, the
    /// rest stay as they are. Every item must be on today's plan (OAuth login only).
    Reorder {
        #[arg(required = true, num_args = 1..)]
        ids: Vec<String>,
    },
    /// Move one item before or after another. Both must be on today's plan (OAuth
    /// login only).
    Move {
        id: String,
        #[arg(value_parser = ["before", "after"])]
        position: String,
        related_id: String,
    },
}

pub async fn fetch_today(client: &NestrClient) -> crate::error::Result<Value> {
    Ok(fetch_today_with_due(client).await?.0)
}

/// Today's plan plus `dueOrOverdue`: how many of your open todos and projects are
/// due today or overdue. A due date never puts an item on Today, so the count is
/// only mentioned, never added. Left out for tokens limited to specific nests.
pub async fn fetch_today_with_due(
    client: &NestrClient,
) -> crate::error::Result<(Value, Option<u64>)> {
    let raw: Value = client.get("/users/me/today", &[]).await?;
    let due = raw.get("dueOrOverdue").and_then(Value::as_u64);
    let (data, _, _) = unwrap_data(raw);
    Ok((data, due))
}

/// The line `plan today` adds when something is due or overdue.
pub fn due_note(due: Option<u64>) -> Option<String> {
    match due {
        Some(n) if n > 0 => Some(format!(
            "{n} of your items are due today or overdue: `nestr due` lists them. A due date \
             never puts an item on Today."
        )),
        _ => None,
    }
}

/// Add (`add=true`) or remove the personal `now` label on one nest.
pub async fn set_now(client: &NestrClient, id: &str, add: bool) -> crate::error::Result<Value> {
    let verb = if add { "add_label" } else { "remove_label" };
    let raw: Value = client
        .patch(&format!("/nests/{id}/{verb}/now"), &serde_json::json!({}))
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

/// Put the listed items at the top of today's plan, in this order.
pub async fn reorder(client: &NestrClient, ids: &[String]) -> crate::error::Result<Value> {
    let body = serde_json::to_value(ids)?;
    let raw: Value = client.patch("/users/me/today/reorder", &body).await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

/// Move one item of today's plan `before` or `after` another one on it.
pub async fn move_item(
    client: &NestrClient,
    id: &str,
    position: &str,
    related_id: &str,
) -> crate::error::Result<Value> {
    let raw: Value = client
        .patch(
            &format!("/users/me/today/{id}/reorder/{position}/{related_id}"),
            &serde_json::json!({}),
        )
        .await?;
    let (data, _, _) = unwrap_data(raw);
    Ok(data)
}

pub async fn run(cmd: PlanCmd, g: &GlobalArgs) -> Result<()> {
    let (cfg, client) = resolve_client(g).await?;
    match cmd {
        PlanCmd::Today => {
            let (data, due) = fetch_today_with_due(&client).await?;
            render::output_nests(&data, None, cfg.output, false)?;
            // On stderr, so stdout stays the plan: a line in text, one JSON object in json.
            if let Some(note) = due_note(due) {
                match cfg.output {
                    OutputFormat::Json => {
                        eprintln!(
                            "{}",
                            serde_json::json!({ "dueOrOverdue": due, "note": note })
                        )
                    }
                    OutputFormat::Text => eprintln!("{note}"),
                }
            }
        }
        PlanCmd::Add { ids } => {
            safety::enforce_read_only(g.read_only, "plan add")?;
            for id in &ids {
                set_now(&client, id, true).await?;
            }
            println!("Added {} nest(s) to today's plan.", ids.len());
        }
        PlanCmd::Remove { ids } => {
            safety::enforce_read_only(g.read_only, "plan remove")?;
            for id in &ids {
                set_now(&client, id, false).await?;
            }
            println!("Removed {} nest(s) from today's plan.", ids.len());
        }
        PlanCmd::Reorder { ids } => {
            safety::enforce_read_only(g.read_only, "plan reorder")?;
            let data = reorder(&client, &ids).await?;
            render::output_nests(&data, None, cfg.output, false)?;
        }
        PlanCmd::Move {
            id,
            position,
            related_id,
        } => {
            safety::enforce_read_only(g.read_only, "plan move")?;
            let data = move_item(&client, &id, &position, &related_id).await?;
            render::output_nest_detail(&data, &cfg.host, cfg.output)?;
        }
    }
    Ok(())
}

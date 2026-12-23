//! Your Waiting and Due lists, snoozing, and the scheduled label changes behind it.
//!
//! A snooze is a scheduled change: the label an item carries (`now` for Today,
//! `waiting` for Waiting) comes off now and goes back on at the start of a chosen
//! day or at a chosen time. A due date is a real deadline: it never puts an item on Today and is never
//! moved to hide one. All of these routes need a user login (OAuth); a workspace
//! API key is refused.

use anyhow::{bail, Result};
use clap::{Args, Subcommand, ValueEnum};
use serde_json::{json, Value};

use crate::api_client::{unwrap_data, NestrClient};
use crate::commands::{nests, resolve_client, GlobalArgs};
use crate::config::OutputFormat;
use crate::render::{self, clean_text, print_json};
use crate::{safety, views};

/// What `--until` / `--at` take, checked by [`parse_when`].
const WHEN_HELP: &str = "YYYY-MM-DD[THH:mm]";

#[derive(Args)]
pub struct DueArgs {
    /// Only rows listed for this reason.
    #[arg(long, value_enum)]
    pub reason: Option<DueReason>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum DueReason {
    Overdue,
    Due,
    Snoozed,
}

impl DueReason {
    fn as_str(self) -> &'static str {
        match self {
            DueReason::Overdue => "overdue",
            DueReason::Due => "due",
            DueReason::Snoozed => "snoozed",
        }
    }
}

#[derive(Args)]
pub struct SnoozeArgs {
    /// The nest to snooze.
    pub nest: String,
    /// When it comes back. A day (YYYY-MM-DD, after today) means the start of that day.
    /// A time (YYYY-MM-DDTHH:mm) may be later today, and is local time in the time zone
    /// of your Nestr profile; add Z or an offset (+02:00) for an exact moment. Due
    /// changes are applied every five minutes, so it can come back a few minutes late.
    #[arg(long, value_name = WHEN_HELP, value_parser = parse_when)]
    pub until: String,
    /// The label that comes off now and back on then: `now` (Today) or `waiting`
    /// (Waiting), or a personal label marked snoozable. Defaults to whichever of
    /// `now`/`waiting` the nest carries.
    #[arg(long)]
    pub label: Option<String>,
}

#[derive(Args)]
pub struct UnsnoozeArgs {
    /// A snoozed nest, or the id of a scheduled change (from `nestr scheduled list`).
    pub target: String,
}

#[derive(Subcommand)]
pub enum ScheduledCmd {
    /// List your scheduled changes, soonest first (at most 500). Only pending ones
    /// unless --status says otherwise; ask for `failed` when an item did not come back.
    /// AT is in UTC; SET FOR says whether a time was chosen, or a day (AT is then the
    /// start of that day in your time zone).
    List {
        /// Only changes on this nest.
        #[arg(long)]
        nest: Option<String>,
        /// Only changes for this label, e.g. now or waiting.
        #[arg(long)]
        label: Option<String>,
        /// Which changes to list (default pending).
        #[arg(long, value_enum)]
        status: Option<ChangeStatus>,
        /// Only changes before this ISO day (YYYY-MM-DD) or date-time.
        #[arg(long)]
        before: Option<String>,
    },
    /// Schedule a label change on a nest for a later day or time. Without --snooze
    /// nothing changes until then. Scheduling the same nest, op and label again moves the
    /// existing change. To snooze, `nestr snooze` is shorter.
    Add {
        nest: String,
        /// What happens then: the label goes on (add) or comes off (remove).
        #[arg(long, value_enum)]
        op: ChangeOp,
        /// The label as you name it, e.g. now or waiting.
        #[arg(long)]
        label: String,
        /// When it applies. A day (YYYY-MM-DD, after today) means the start of that day.
        /// A time (YYYY-MM-DDTHH:mm) may be later today, and is local time in the time
        /// zone of your Nestr profile; add Z or an offset (+02:00) for an exact moment.
        /// Due changes are applied every five minutes, so it can land a few minutes late.
        #[arg(long, value_name = WHEN_HELP, value_parser = parse_when)]
        at: String,
        /// With --op add only: also take the label off now, so the nest leaves its
        /// list until then (a snooze).
        #[arg(long)]
        snooze: bool,
    },
    /// Move a pending change to another day or time. For a snooze this changes when the
    /// item comes back. Moving to a day takes off the time it had.
    Move {
        change_id: String,
        /// The new day (YYYY-MM-DD, after today) or time (YYYY-MM-DDTHH:mm, local time in
        /// the time zone of your Nestr profile, or exact with Z or an offset). Due changes
        /// are applied every five minutes, so it can land a few minutes late.
        #[arg(long, value_name = WHEN_HELP, value_parser = parse_when)]
        at: String,
    },
    /// Apply a pending change now instead of when it was set for. For a snooze this ENDS the
    /// snooze: the label goes back on and the item returns to its list.
    Apply { change_id: String },
    /// Cancel a pending change without applying it. For a snooze the item stays OFF
    /// its list: the label does not come back. To end a snooze and get the item
    /// back, use `apply` (or `nestr unsnooze`) instead.
    Cancel { change_id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ChangeOp {
    /// The label goes on (`addLabel`).
    Add,
    /// The label comes off (`removeLabel`).
    Remove,
}

impl ChangeOp {
    pub fn api(self) -> &'static str {
        match self {
            ChangeOp::Add => "addLabel",
            ChangeOp::Remove => "removeLabel",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ChangeStatus {
    Pending,
    Applied,
    Cancelled,
    Failed,
}

impl ChangeStatus {
    fn as_str(self) -> &'static str {
        match self {
            ChangeStatus::Pending => "pending",
            ChangeStatus::Applied => "applied",
            ChangeStatus::Cancelled => "cancelled",
            ChangeStatus::Failed => "failed",
        }
    }
}

/// When a change applies: a day (`YYYY-MM-DD`) or a date-time (`YYYY-MM-DDTHH:mm`,
/// seconds optional, with or without `Z` or an offset). It takes exactly the forms the
/// server does and returns the text as typed: a time without an offset is local time in
/// the zone of your Nestr profile, which only the server knows. For the same reason the
/// server decides whether the moment lies ahead.
pub fn parse_when(s: &str) -> std::result::Result<String, String> {
    let valid = s.is_ascii()
        && match s.split_once('T') {
            Some((day, time)) => is_real_day(day) && is_clock_time(time),
            None => is_real_day(s),
        };
    if valid {
        Ok(s.to_string())
    } else {
        Err(format!(
            "'{s}' is not a valid day or time: use YYYY-MM-DD, or YYYY-MM-DDTHH:mm for a time"
        ))
    }
}

/// Exactly `len` digits, as a number.
fn digits(s: &str, len: usize) -> Option<u32> {
    (s.len() == len && s.bytes().all(|c| c.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// `YYYY-MM-DD`, and a day the calendar has.
fn is_real_day(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    let [year, month, day] = parts[..] else {
        return false;
    };
    let (Some(year), Some(month), Some(day)) = (digits(year, 4), digits(month, 2), digits(day, 2))
    else {
        return false;
    };
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days_in_month = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=12).contains(&month) && (1..=days_in_month).contains(&day)
}

/// `HH:mm`, with optional `:ss` and fraction, then optionally `Z` or `±HH:mm`.
fn is_clock_time(s: &str) -> bool {
    let clock = if let Some(utc) = s.strip_suffix('Z') {
        utc
    } else if let Some((clock, offset)) = s.split_once(['+', '-']) {
        // The server takes offsets up to 14:59.
        let ok = offset.split_once(':').is_some_and(|(h, m)| {
            digits(h, 2).is_some_and(|h| h <= 14) && digits(m, 2).is_some_and(|m| m <= 59)
        });
        if !ok {
            return false;
        }
        clock
    } else {
        s
    };
    let parts: Vec<&str> = clock.split(':').collect();
    let (hour, minute, second) = match parts[..] {
        [h, m] => (h, m, "00"),
        [h, m, s] => (h, m, s),
        _ => return false,
    };
    let second = match second.split_once('.') {
        Some((sec, frac)) if !frac.is_empty() && frac.bytes().all(|c| c.is_ascii_digit()) => sec,
        Some(_) => return false,
        None => second,
    };
    digits(hour, 2).is_some_and(|h| h <= 23)
        && digits(minute, 2).is_some_and(|m| m <= 59)
        && digits(second, 2).is_some_and(|s| s <= 59)
}

// ---- API calls --------------------------------------------------------------

pub async fn fetch_waiting(client: &NestrClient) -> crate::error::Result<Value> {
    let raw: Value = client.get("/users/me/waiting", &[]).await?;
    Ok(unwrap_data(raw).0)
}

pub async fn fetch_due(client: &NestrClient) -> crate::error::Result<Value> {
    let raw: Value = client.get("/users/me/due", &[]).await?;
    Ok(unwrap_data(raw).0)
}

pub async fn list_changes(
    client: &NestrClient,
    params: &[(&str, &str)],
) -> crate::error::Result<Value> {
    let raw: Value = client.get("/users/me/scheduled-changes", params).await?;
    Ok(unwrap_data(raw).0)
}

pub async fn create_change(client: &NestrClient, body: &Value) -> crate::error::Result<Value> {
    let raw: Value = client.post("/users/me/scheduled-changes", body).await?;
    Ok(unwrap_data(raw).0)
}

pub async fn move_change(client: &NestrClient, id: &str, at: &str) -> crate::error::Result<Value> {
    let raw: Value = client
        .patch(
            &format!("/users/me/scheduled-changes/{id}"),
            &json!({ "at": at }),
        )
        .await?;
    Ok(unwrap_data(raw).0)
}

pub async fn apply_change(client: &NestrClient, id: &str) -> crate::error::Result<Value> {
    let raw: Value = client
        .post(
            &format!("/users/me/scheduled-changes/{id}/apply"),
            &json!({}),
        )
        .await?;
    Ok(unwrap_data(raw).0)
}

pub async fn cancel_change(client: &NestrClient, id: &str) -> crate::error::Result<Value> {
    let raw: Value = client
        .delete(&format!("/users/me/scheduled-changes/{id}"))
        .await?;
    Ok(unwrap_data(raw).0)
}

/// The body of a scheduled change. `snooze` is only sent when asked for, and only
/// goes with `addLabel`: a snooze takes the label off now and puts it back on later.
pub fn change_body(nest: &str, op: ChangeOp, label: &str, at: &str, snooze: bool) -> Result<Value> {
    if snooze && op != ChangeOp::Add {
        bail!(
            "--snooze only works with --op add: a snooze takes the label off now and puts it \
             back on later."
        );
    }
    let mut body = json!({ "nestId": nest, "op": op.api(), "label": label, "at": at });
    if snooze {
        body["snooze"] = Value::Bool(true);
    }
    Ok(body)
}

/// The label `snooze` takes off when none is given: whichever of `now` and `waiting`
/// the nest carries. Both or neither is an error that says what to do instead.
pub fn default_snooze_label(nest: &Value, id: &str) -> Result<String> {
    let labels = nest
        .get("labels")
        .and_then(Value::as_array)
        .map(|a| views::label_codes(a))
        .unwrap_or_default();
    let has = |l: &str| labels.iter().any(|x| x == l);
    match (has("now"), has("waiting")) {
        (true, false) => Ok("now".into()),
        (false, true) => Ok("waiting".into()),
        (true, true) => bail!(
            "{id} is on both Today (now) and Waiting (waiting). Pass --label now or --label \
             waiting to say which list it leaves."
        ),
        (false, false) => bail!(
            "{id} is not on Today (now) or Waiting (waiting), so there is nothing to snooze it \
             off. If it is already snoozed, `nestr scheduled list --nest {id}` shows the change \
             and `nestr scheduled move <change-id> --at <day-or-time>` moves it. A project on \
             Waiting through its status, or a sent proposal, cannot be snoozed. For a personal \
             label marked snoozable, pass --label."
        ),
    }
}

/// Pending changes that bring a label back on a nest: what `unsnooze` can apply.
/// The server reads every pending addLabel of your own label as a snooze.
pub fn pending_adds(changes: &Value) -> Vec<Value> {
    changes
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|c| {
                    c["op"] == "addLabel" && c["status"].as_str().is_none_or(|s| s == "pending")
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// What `unsnooze <target>` resolved to.
#[derive(Debug)]
pub enum UnsnoozeTarget {
    /// The one pending snooze on the nest, or the change named by id.
    Change(Value),
    /// The nest has more than one pending snooze; the caller must pick one.
    Ambiguous(Vec<Value>),
}

/// Find the change `unsnooze` should apply. A nest with one pending snooze resolves
/// to it; with several it does not guess. Otherwise the target is read as a change id.
pub async fn resolve_unsnooze(client: &NestrClient, target: &str) -> Result<UnsnoozeTarget> {
    let on_nest = pending_adds(&list_changes(client, &[("nestId", target)]).await?);
    match on_nest.len() {
        1 => return Ok(UnsnoozeTarget::Change(on_nest.into_iter().next().unwrap())),
        n if n > 1 => return Ok(UnsnoozeTarget::Ambiguous(on_nest)),
        _ => {}
    }
    let all = list_changes(client, &[]).await?;
    let found = all
        .as_array()
        .and_then(|rows| rows.iter().find(|c| c["_id"] == target))
        .cloned();
    match found {
        Some(c) if c["op"] == "addLabel" => Ok(UnsnoozeTarget::Change(c)),
        Some(_) => bail!(
            "{target} takes a label off rather than bringing one back, so it is not a snooze. \
             To apply it now anyway, use `nestr scheduled apply {target}`."
        ),
        None => bail!(
            "Nothing to unsnooze: {target} is not a nest with a pending snooze, nor the id of a \
             pending scheduled change. `nestr scheduled list` shows what is pending; a snooze \
             that did not come back shows under `--status failed`."
        ),
    }
}

// ---- rendering --------------------------------------------------------------

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn op_word(op: &str) -> &str {
    match op {
        "addLabel" => "add",
        "removeLabel" => "remove",
        other => other,
    }
}

/// What a change was set for. `at` is a UTC instant either way, so this is what tells a
/// chosen time from a day, whose `at` is the start of that day in the user's zone.
fn set_for(row: &Value) -> &'static str {
    if row["hasTime"] == true {
        "time"
    } else {
        "day"
    }
}

/// When a change applies, for a message: the day or time as typed. A time also gets the
/// UTC moment the server made of it, which shows which time zone it was read in.
fn when_text(typed: &str, change: &Value) -> String {
    let spoken = typed.replacen('T', " at ", 1);
    match s(change, "at") {
        at if change["hasTime"] == true && !at.is_empty() => {
            format!("{spoken} ({})", clean_text(at))
        }
        _ => spoken,
    }
}

pub fn changes_table(rows: &[Value]) -> String {
    let show_error = rows.iter().any(|c| !s(c, "error").is_empty());
    let mut headers = vec!["ID", "NEST", "OP", "LABEL", "AT", "SET FOR", "STATUS"];
    if show_error {
        headers.push("ERROR");
    }
    let rows = rows
        .iter()
        .map(|c| {
            let mut row = vec![
                s(c, "_id").to_string(),
                s(c, "nestId").to_string(),
                op_word(s(c, "op")).to_string(),
                s(c, "label").to_string(),
                s(c, "at").to_string(),
                set_for(c).to_string(),
                s(c, "status").to_string(),
            ];
            if show_error {
                row.push(s(c, "error").to_string());
            }
            row
        })
        .collect();
    render::format_table(&headers, rows)
}

fn output_changes(data: &Value, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(data)?,
        OutputFormat::Text => {
            let rows = data.as_array().map(Vec::as_slice).unwrap_or_default();
            if rows.is_empty() {
                render::print_no_results("No scheduled changes.");
            } else {
                println!("{}", changes_table(rows));
            }
        }
    }
    Ok(())
}

pub fn due_table(rows: &[Value]) -> String {
    let snoozed = |r: &Value| r["reason"] == "snoozed";
    let show_set_for = rows.iter().any(snoozed);
    let mut headers = vec!["REASON", "DATE", "ID", "TITLE", "LABEL"];
    if show_set_for {
        headers.push("SET FOR");
    }
    let rows = rows
        .iter()
        .map(|r| {
            let mut row = vec![
                s(r, "reason").to_string(),
                s(r, "date").to_string(),
                s(r, "_id").to_string(),
                s(r, "title").to_string(),
                s(r, "label").to_string(),
            ];
            if show_set_for {
                // Only a snooze says whether a time was chosen; a due date does not.
                row.push(if snoozed(r) { set_for(r) } else { "" }.to_string());
            }
            row
        })
        .collect();
    render::format_table(&headers, rows)
}

/// Keep only the rows listed for `reason`; all rows when none is given.
pub fn filter_due(data: Value, reason: Option<DueReason>) -> Value {
    match (reason, data) {
        (Some(r), Value::Array(rows)) => Value::Array(
            rows.into_iter()
                .filter(|row| row["reason"] == r.as_str())
                .collect(),
        ),
        (_, data) => data,
    }
}

/// One line saying what a scheduled change now does, for text output.
pub fn applied_message(change: &Value) -> Result<String> {
    let label = clean_text(s(change, "label"));
    if s(change, "status") == "applied" {
        let place = if s(change, "op") == "addLabel" {
            "back on"
        } else {
            "off"
        };
        Ok(format!(
            "Applied: '{label}' is {place} nest {}.",
            clean_text(s(change, "nestId"))
        ))
    } else {
        let error = s(change, "error");
        let why = if error.is_empty() {
            String::new()
        } else {
            format!(" ({})", clean_text(error))
        };
        bail!(
            "Not applied: the change is now {}{why}.",
            clean_text(s(change, "status"))
        )
    }
}

/// What a cancelled change leaves behind. A cancelled add (a snooze) does not put
/// its label back, so the item stays off its list.
pub fn cancelled_message(change: &Value) -> String {
    let label = clean_text(s(change, "label"));
    let nest = clean_text(s(change, "nestId"));
    if s(change, "op") == "addLabel" {
        let readd = match label.as_str() {
            "now" => format!(" (`nestr plan add {nest}`)"),
            "waiting" => format!(" (`nestr nests label add {nest} waiting`)"),
            _ => String::new(),
        };
        format!(
            "Cancelled. The nest stays as it is now: '{label}' does not come back, so a snoozed \
             item stays off its list. To put it back, add the label again{readd}."
        )
    } else {
        format!("Cancelled. The nest stays as it is now: '{label}' stays on nest {nest}.")
    }
}

/// Print a change: its JSON, or a message line for text.
fn output_change(change: &Value, message: &str, output: OutputFormat) -> Result<()> {
    match output {
        OutputFormat::Json => print_json(change),
        OutputFormat::Text => {
            println!("{message}");
            Ok(())
        }
    }
}

fn ambiguous_error(nest: &str, rows: &[Value]) -> anyhow::Error {
    anyhow::anyhow!(
        "{nest} has {} pending snoozes, and unsnooze does not guess which one to end:\n{}\n\
         Run `nestr unsnooze <change-id>` with the one to apply.",
        rows.len(),
        changes_table(rows)
    )
}

// ---- runners ----------------------------------------------------------------

pub async fn run_waiting(g: &GlobalArgs) -> Result<()> {
    let (cfg, client) = resolve_client(g).await?;
    let data = fetch_waiting(&client).await?;
    render::output_nests(&data, None, cfg.output, false)
}

pub async fn run_due(args: DueArgs, g: &GlobalArgs) -> Result<()> {
    let (cfg, client) = resolve_client(g).await?;
    let data = filter_due(fetch_due(&client).await?, args.reason);
    match cfg.output {
        OutputFormat::Json => print_json(&data)?,
        OutputFormat::Text => {
            let rows = data.as_array().map(Vec::as_slice).unwrap_or_default();
            if rows.is_empty() {
                render::print_no_results("Nothing is overdue, due or snoozed.");
            } else {
                println!("{}", due_table(rows));
            }
        }
    }
    Ok(())
}

pub async fn run_snooze(args: SnoozeArgs, g: &GlobalArgs) -> Result<()> {
    safety::enforce_read_only(g.read_only, "snooze")?;
    let (cfg, client) = resolve_client(g).await?;
    let label = match args.label {
        Some(l) => l,
        None => {
            let nest = nests::fetch_get(&client, &args.nest, &[]).await?;
            default_snooze_label(&nest, &args.nest)?
        }
    };
    let body = change_body(&args.nest, ChangeOp::Add, &label, &args.until, true)?;
    let change = create_change(&client, &body).await?;
    let message = format!(
        "Snoozed: '{}' is off nest {} now and comes back on {}. Change {}: `nestr unsnooze` \
         brings it back early.",
        clean_text(s(&change, "label")),
        clean_text(&args.nest),
        when_text(&args.until, &change),
        clean_text(s(&change, "_id")),
    );
    output_change(&change, &message, cfg.output)
}

pub async fn run_unsnooze(args: UnsnoozeArgs, g: &GlobalArgs) -> Result<()> {
    safety::enforce_read_only(g.read_only, "unsnooze")?;
    let (cfg, client) = resolve_client(g).await?;
    let change = match resolve_unsnooze(&client, &args.target).await? {
        UnsnoozeTarget::Change(c) => c,
        UnsnoozeTarget::Ambiguous(rows) => return Err(ambiguous_error(&args.target, &rows)),
    };
    let id = s(&change, "_id").to_string();
    let applied = apply_change(&client, &id).await?;
    finish_apply(&applied, cfg.output)
}

/// Print an applied change, and fail when it did not apply.
fn finish_apply(change: &Value, output: OutputFormat) -> Result<()> {
    let message = applied_message(change);
    match output {
        OutputFormat::Json => {
            print_json(change)?;
            message.map(|_| ())
        }
        OutputFormat::Text => {
            println!("{}", message?);
            Ok(())
        }
    }
}

pub async fn run_scheduled(cmd: ScheduledCmd, g: &GlobalArgs) -> Result<()> {
    let (cfg, client) = resolve_client(g).await?;
    match cmd {
        ScheduledCmd::List {
            nest,
            label,
            status,
            before,
        } => {
            let mut params: Vec<(&str, &str)> = Vec::new();
            for (k, v) in [
                ("nestId", nest.as_deref()),
                ("label", label.as_deref()),
                ("status", status.map(ChangeStatus::as_str)),
                ("before", before.as_deref()),
            ] {
                if let Some(v) = v {
                    params.push((k, v));
                }
            }
            let data = list_changes(&client, &params).await?;
            output_changes(&data, cfg.output)?;
        }
        ScheduledCmd::Add {
            nest,
            op,
            label,
            at,
            snooze,
        } => {
            safety::enforce_read_only(g.read_only, "scheduled add")?;
            let body = change_body(&nest, op, &label, &at, snooze)?;
            let change = create_change(&client, &body).await?;
            let label = clean_text(s(&change, "label"));
            let when = when_text(&at, &change);
            let message = if snooze {
                format!(
                    "Snoozed: '{label}' is off nest {} now and comes back on {when}.",
                    clean_text(&nest)
                )
            } else {
                let verb = if op == ChangeOp::Add {
                    "goes on"
                } else {
                    "comes off"
                };
                format!(
                    "Scheduled for {when}: '{label}' {verb} nest {}.",
                    clean_text(&nest)
                )
            };
            let message = format!("{message} Change {}.", clean_text(s(&change, "_id")));
            output_change(&change, &message, cfg.output)?;
        }
        ScheduledCmd::Move { change_id, at } => {
            safety::enforce_read_only(g.read_only, "scheduled move")?;
            let change = move_change(&client, &change_id, &at).await?;
            let message = format!(
                "Moved to {}. Change {}.",
                when_text(&at, &change),
                clean_text(&change_id)
            );
            output_change(&change, &message, cfg.output)?;
        }
        ScheduledCmd::Apply { change_id } => {
            safety::enforce_read_only(g.read_only, "scheduled apply")?;
            let change = apply_change(&client, &change_id).await?;
            finish_apply(&change, cfg.output)?;
        }
        ScheduledCmd::Cancel { change_id } => {
            safety::enforce_read_only(g.read_only, "scheduled cancel")?;
            safety::confirm_destructive(
                &format!(
                    "Cancel scheduled change '{change_id}'? If it is a snooze, the item stays \
                     off its list (`nestr scheduled apply` brings it back instead)."
                ),
                g.yes,
            )?;
            let change = cancel_change(&client, &change_id).await?;
            let message = cancelled_message(&change);
            match cfg.output {
                // stdout stays the change; stderr carries the note as one JSON object.
                OutputFormat::Json => {
                    print_json(&change)?;
                    eprintln!("{}", json!({ "note": message }));
                }
                OutputFormat::Text => println!("{message}"),
            }
        }
    }
    Ok(())
}

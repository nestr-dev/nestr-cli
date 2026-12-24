//! Deserialize-only "view" structs backing the text renderers. These tolerate
//! Nestr's polymorphic payloads (unknown fields ignored, missing fields default).
//! NEVER used for `-o json` output — that path prints the raw `Value`.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// A null value reads as the default, as a missing key does, so one null row cannot empty a list.
fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// The compact field set the CLI renders for any Nest-shaped object
/// (search hits, children, projects, inbox items, daily-plan items).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CompactNest {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub purpose: Option<String>,
    #[serde(default)]
    pub completed: Option<bool>,
    #[serde(default)]
    pub labels: Vec<Value>,
    #[serde(default)]
    pub due: Option<String>,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default, rename = "allDay")]
    pub all_day: Option<bool>,
    #[serde(default, rename = "parentId")]
    pub parent_id: Option<String>,
    /// Only on a deleted nest: when it was deleted (`deleted:` searches).
    #[serde(default, rename = "deletedAt")]
    pub deleted_at: Option<String>,
}

impl CompactNest {
    /// Best-effort join of label identifiers: handles `["code"]` and `[{code|title|_id}]`.
    pub fn labels_str(&self) -> String {
        label_codes(&self.labels).join(",")
    }
}

/// A comment (a Nest with `type:"comment"`). Body may live under `body` or `title`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PostView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, rename = "createdBy")]
    pub created_by: Option<String>,
    #[serde(default, rename = "createdAt")]
    pub created_at: Option<String>,
}

impl PostView {
    pub fn text(&self) -> String {
        self.body
            .clone()
            .or_else(|| self.title.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NotificationView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, rename = "actorName")]
    pub actor_name: Option<String>,
    #[serde(default, rename = "createdAt")]
    pub created_at: Option<String>,
    #[serde(default, rename = "isRead")]
    pub is_read: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LabelView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default, rename = "applicableTo", deserialize_with = "null_as_default")]
    pub applicable_to: Vec<String>,
    /// Colour and icon as a single-label read (and an edit) returns them.
    #[serde(default, deserialize_with = "null_as_default")]
    pub display: LabelDisplay,
    /// Personal labels only: whether items carrying it can be snoozed.
    #[serde(default)]
    pub snoozable: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LabelDisplay {
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

impl LabelView {
    /// The colour to show: top-level when present, else the read's `display.color`.
    pub fn shown_color(&self) -> &str {
        self.color
            .as_deref()
            .or(self.display.color.as_deref())
            .unwrap_or("")
    }

    /// The icon to show: top-level when present, else the read's `display.icon`.
    pub fn shown_icon(&self) -> &str {
        self.icon
            .as_deref()
            .or(self.display.icon.as_deref())
            .unwrap_or("")
    }
}

/// Extract display titles from an `accountabilities`/`domains` array, whose items
/// are either `{_id, title}` objects or bare strings.
pub fn view_titles(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            Value::String(s) => Some(s.clone()),
            Value::Object(_) => i.get("title").and_then(|v| v.as_str()).map(str::to_string),
            _ => None,
        })
        .collect()
}

/// A role or a circle: a Nest plus `accountabilities[]` and `domains[]`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RoleView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub purpose: Option<String>,
    #[serde(default)]
    pub labels: Vec<Value>,
    #[serde(default, rename = "parentId")]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub accountabilities: Vec<Value>,
    #[serde(default)]
    pub domains: Vec<Value>,
}

impl RoleView {
    pub fn labels_str(&self) -> String {
        self.labels
            .iter()
            .filter_map(|l| match l {
                Value::String(s) => Some(s.clone()),
                Value::Object(_) => l
                    .get("code")
                    .or_else(|| l.get("title"))
                    .or_else(|| l.get("_id"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(",")
    }
    pub fn acc_titles(&self) -> Vec<String> {
        view_titles(&self.accountabilities)
    }
    pub fn domain_titles(&self) -> Vec<String> {
        view_titles(&self.domains)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UserProfile {
    #[serde(default, rename = "fullName")]
    pub full_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UserView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub profile: Option<UserProfile>,
    #[serde(default)]
    pub bot: Option<bool>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub labels: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

impl UserView {
    pub fn full_name(&self) -> String {
        self.profile
            .as_ref()
            .and_then(|p| p.full_name.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GroupView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AppView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    /// Needs a paid plan; an enabled paid app blocks a move to Personal.
    #[serde(default)]
    pub paid: Option<bool>,
    /// `app` (Applications tab) or `integration` (Integrations tab).
    #[serde(default)]
    pub category: Option<String>,
}

/// Extract label identifiers (handles `["code"]` and `[{code|title|_id}]`), skipping
/// anything that yields no string. The single source of truth for reading a nest's labels.
pub fn label_codes(labels: &[Value]) -> Vec<String> {
    labels
        .iter()
        .filter_map(|l| match l {
            Value::String(s) => Some(s.clone()),
            Value::Object(_) => l
                .get("code")
                .or_else(|| l.get("title"))
                .or_else(|| l.get("_id"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            _ => None,
        })
        .collect()
}

/// Join label identifiers for display (handles `["code"]` and `[{code|title|_id}]`).
pub fn join_labels(labels: &[Value]) -> String {
    label_codes(labels).join(",")
}

/// A tension: a Nest with a computed `status`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct TensionView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub labels: Vec<Value>,
    #[serde(default, rename = "parentId")]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub completed: Option<bool>,
}

/// A proposal part: contains one or more proposal items.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PartView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub items: Vec<Value>,
    /// Operational outputs have no `items`: their labels and role sit on the part.
    #[serde(default)]
    pub labels: Vec<Value>,
    #[serde(default)]
    pub role: Option<String>,
}

/// One line of a computed diff for a proposal part.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ChangeView {
    #[serde(default, rename = "nestId")]
    pub nest_id: Option<String>,
    #[serde(default)]
    pub variable: String,
    #[serde(default, rename = "newValue")]
    pub new_value: Value,
    #[serde(default, rename = "oldValue")]
    pub old_value: Value,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StatusResponse {
    #[serde(default, rename = "userId")]
    pub user_id: Option<String>,
    #[serde(default)]
    pub response: Option<String>,
    #[serde(default, rename = "votedAt")]
    pub voted_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StatusView {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub responses: Vec<StatusResponse>,
    #[serde(default)]
    pub autoapprove: Option<String>,
}

/// An accountability/domain child of a proposal part.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ChildView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub labels: Vec<Value>,
    #[serde(default, rename = "linkId")]
    pub link_id: Option<String>,
}

/// A graph-link edge: the linked nest, annotated with its relation + direction.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LinkView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub labels: Vec<Value>,
    #[serde(default)]
    pub relation: Option<String>,
    #[serde(default)]
    pub direction: Option<String>,
}

/// A workspace webhook subscription.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebhookView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default, rename = "type")]
    pub type_: Option<String>,
    #[serde(default)]
    pub event: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default, rename = "ancestorId")]
    pub ancestor_id: Option<String>,
    #[serde(default, rename = "createdAt")]
    pub created_at: Option<String>,
    #[serde(default, rename = "triggerCount")]
    pub trigger_count: Option<u64>,
    #[serde(default, rename = "errorCount")]
    pub error_count: Option<u64>,
}

/// An agent (bot user) in the workspace.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AgentView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub profile: Option<Value>,
    /// Set on an assistant: an agent that can never fill a role.
    #[serde(default)]
    pub assistant: Option<bool>,
}

impl AgentView {
    pub fn name(&self) -> String {
        self.profile
            .as_ref()
            .and_then(|p| p.get("fullName"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    }

    pub fn kind(&self) -> &'static str {
        if self.assistant == Some(true) {
            "assistant"
        } else {
            "agent"
        }
    }
}

/// One agent's operating mode on one nest.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AgentModeView {
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub recheck: Option<String>,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub tzid: Option<String>,
    #[serde(default, rename = "nextRunAt")]
    pub next_run_at: Option<String>,
    /// The ceiling on the agent's model: auto, easy, medium or hard. A set that
    /// changed only this comes back without a mode or schedule.
    #[serde(default)]
    pub complexity: Option<String>,
    /// own, inherited or default. Absent on a set.
    #[serde(default)]
    pub source: Option<String>,
    /// Set when a nest's own setting was cleared.
    #[serde(default)]
    pub cleared: Option<bool>,
}

/// A connector catalog entry. Holds no secret.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ConnectorView {
    #[serde(default, rename = "_id")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "type")]
    pub type_: Option<String>,
    #[serde(default, rename = "authStrategy")]
    pub auth_strategy: Option<String>,
    #[serde(default)]
    pub config: Option<Value>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub exposure: Option<Value>,
}

impl ConnectorView {
    /// Whether one shared account may stand in for everyone who reaches it. Off
    /// unless the catalog says so: the server treats a missing flag as off.
    pub fn allows_shared(&self) -> bool {
        self.exposure
            .as_ref()
            .and_then(|e| e.get("allowShared"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// The endpoint url (mcp/api) or command (cli).
    pub fn target(&self) -> String {
        let cfg = self.config.as_ref();
        cfg.and_then(|c| c.get("url"))
            .or_else(|| cfg.and_then(|c| c.get("command")))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    }
}

/// A connector template this deployment can add in one click.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ConnectorTemplateView {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default, rename = "type")]
    pub type_: Option<String>,
    #[serde(default)]
    pub blurb: Option<String>,
}

/// A binding as the workspace connections listing reports it. Holds no secret.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ConnectionView {
    #[serde(default, rename = "connectionId")]
    pub id: String,
    #[serde(default, rename = "connectorName")]
    pub connector_name: String,
    #[serde(default)]
    pub owner: Option<Value>,
    #[serde(default, rename = "ownerLabel")]
    pub owner_label: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, rename = "connectedCount")]
    pub connected_count: Option<u64>,
    /// Each credential on the binding, with whose it is. Never a secret.
    #[serde(default)]
    pub authorizations: Vec<Value>,
    /// Scheduled runs this role connector is held back from until someone it is
    /// shared with approves the role's latest instructions.
    #[serde(default, rename = "pendingInstructionApprovals")]
    pub pending_approvals: Vec<PendingApprovalView>,
    /// Items past the server's read that also wait on this connector.
    #[serde(default, rename = "pendingInstructionApprovalsMore")]
    pub pending_approvals_more: Option<u64>,
}

/// One scheduled run a role connector is held back from, pending instruction approval.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PendingApprovalView {
    #[serde(default, rename = "nestTitle")]
    pub nest_title: Option<String>,
    #[serde(default, rename = "askedAt")]
    pub asked_at: Option<String>,
    /// App path of the ask comment (or the item): a page for a person.
    #[serde(default, rename = "commentPath")]
    pub comment_path: Option<String>,
    /// Whether the CALLER may approve it.
    #[serde(default, rename = "canApprove")]
    pub can_approve: Option<bool>,
    /// The agent whose scheduled run is waiting, when the server recorded it.
    #[serde(default, rename = "agentUserId")]
    pub agent_user_id: Option<String>,
}

impl ConnectionView {
    pub fn is_held(&self) -> bool {
        !self.pending_approvals.is_empty() || self.pending_approvals_more.unwrap_or(0) > 0
    }

    /// Whether a run of this agent is among the waiting ones. An entry that names no
    /// agent, or items past the server's read, may be this agent's, so they count.
    pub fn is_held_for(&self, agent: &str) -> bool {
        self.pending_approvals_more.unwrap_or(0) > 0
            || self
                .pending_approvals
                .iter()
                .any(|p| p.agent_user_id.as_deref().is_none_or(|a| a == agent))
    }

    /// A shared account sits on the binding but its connector no longer allows
    /// one, so it is not used (and does not count as connected).
    pub fn has_disallowed_shared_account(&self) -> bool {
        self.authorizations
            .iter()
            .any(|a| a.get("sharedNotAllowed").and_then(Value::as_bool) == Some(true))
    }

    pub fn owner_type(&self) -> String {
        self.owner
            .as_ref()
            .and_then(|o| o.get("type"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    }
}

/// What an agent can use through one binding, and why not when it can't.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AgentReachView {
    #[serde(default, rename = "connectionId")]
    pub connection_id: String,
    #[serde(default, rename = "connectorName")]
    pub connector_name: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub available: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default, rename = "roleTitle")]
    pub role_title: Option<String>,
    /// The role's connector the access comes through (`domainTitle` on older servers).
    #[serde(default, rename = "connectorTitle", alias = "domainTitle")]
    pub connector_title: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// An organizational-health metric (insight).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct InsightView {
    #[serde(default, rename = "nestId")]
    pub nest_id: Option<String>,
    #[serde(default, rename = "type")]
    pub type_: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "currentValue")]
    pub current_value: Option<f64>,
    #[serde(default, rename = "compareValue")]
    pub compare_value: Option<f64>,
    #[serde(default, rename = "dataType")]
    pub data_type: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
}

/// One occurrence of a recurring series, virtual or materialized
/// (`GET nests/:id/recurrence`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OccurrenceView {
    #[serde(default)]
    pub instant: Option<i64>,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub r#virtual: bool,
    #[serde(default, rename = "nestId")]
    pub nest_id: Option<String>,
    #[serde(default)]
    pub excluded: bool,
    #[serde(default)]
    pub altered: bool,
}

impl OccurrenceView {
    /// What this occurrence is, spelled out: a caller that ignores `excluded`
    /// renders a meeting somebody cancelled.
    pub fn state(&self) -> String {
        if self.excluded {
            return "skipped".into();
        }
        let mut parts: Vec<&str> = vec![if self.r#virtual { "virtual" } else { "nest" }];
        if self.altered {
            parts.push("altered");
        }
        if self.completed {
            parts.push("done");
        }
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compact_nest_tolerates_unknown_and_missing_fields() {
        let n: CompactNest =
            serde_json::from_value(json!({"_id":"x","title":"T","extra":"ignored"})).unwrap();
        assert_eq!(n.id, "x");
        assert_eq!(n.title, "T");
        assert!(n.due.is_none());
        assert_eq!(n.labels_str(), "");
    }

    #[test]
    fn compact_nest_reads_the_schedule() {
        let n: CompactNest = serde_json::from_value(json!({
            "start":"2026-10-05T00:00:00.000Z","due":"2026-10-09T00:00:00.000Z","allDay":true
        }))
        .unwrap();
        assert_eq!(n.start.as_deref(), Some("2026-10-05T00:00:00.000Z"));
        assert_eq!(n.all_day, Some(true));
    }

    #[test]
    fn labels_str_handles_strings_and_objects() {
        let n: CompactNest = serde_json::from_value(
            json!({"labels":["now", {"code":"project"}, {"title":"Goal"}, 42]}),
        )
        .unwrap();
        assert_eq!(n.labels_str(), "now,project,Goal");
    }

    #[test]
    fn post_text_prefers_body_then_title() {
        let p: PostView = serde_json::from_value(json!({"title":"t"})).unwrap();
        assert_eq!(p.text(), "t");
        let p: PostView = serde_json::from_value(json!({"body":"b","title":"t"})).unwrap();
        assert_eq!(p.text(), "b");
    }

    #[test]
    fn role_view_extracts_accountability_and_domain_titles() {
        let r: RoleView = serde_json::from_value(json!({
            "_id": "r1", "title": "Facilitator", "labels": ["role"],
            "accountabilities": [{"_id": "a1", "title": "Run meetings"}, "Keep records"],
            "domains": [{"_id": "d1", "title": "The agenda"}]
        }))
        .unwrap();
        assert_eq!(r.acc_titles(), vec!["Run meetings", "Keep records"]);
        assert_eq!(r.domain_titles(), vec!["The agenda"]);
        assert_eq!(r.labels_str(), "role");
    }

    #[test]
    fn user_view_pulls_full_name_and_tolerates_missing_profile() {
        let u: UserView = serde_json::from_value(
            json!({"_id": "u1", "username": "a@b.c", "profile": {"fullName": "A B"}}),
        )
        .unwrap();
        assert_eq!(u.full_name(), "A B");
        let u2: UserView = serde_json::from_value(json!({"_id": "u2"})).unwrap();
        assert_eq!(u2.full_name(), "");
    }

    #[test]
    fn app_view_defaults_enabled_false() {
        let a: AppView = serde_json::from_value(json!({"_id": "okr", "title": "OKR"})).unwrap();
        assert!(!a.enabled);
    }

    #[test]
    fn tension_view_reads_status_and_tolerates_missing() {
        let t: TensionView = serde_json::from_value(
            json!({"_id":"t1","title":"Gap","labels":["circleplus-prepared-tension"],"status":"proposed"}),
        )
        .unwrap();
        assert_eq!(t.id, "t1");
        assert_eq!(t.status.as_deref(), Some("proposed"));
        let t2: TensionView = serde_json::from_value(json!({"_id":"t2","title":"x"})).unwrap();
        assert!(t2.status.is_none());
        assert_eq!(join_labels(&t.labels), "circleplus-prepared-tension");
    }

    #[test]
    fn change_view_tolerates_null_old_new() {
        let c: ChangeView = serde_json::from_value(
            json!({"variable":"role.title","newValue":"Treasurer","oldValue":null}),
        )
        .unwrap();
        assert_eq!(c.variable, "role.title");
        assert_eq!(c.new_value, json!("Treasurer"));
        assert!(c.old_value.is_null());
    }

    #[test]
    fn link_view_reads_relation_and_direction() {
        let l: LinkView = serde_json::from_value(json!({
            "_id":"n1","title":"Weekly meeting","labels":["meeting"],
            "relation":"meeting","direction":"outgoing"
        }))
        .unwrap();
        assert_eq!(l.id, "n1");
        assert_eq!(l.relation.as_deref(), Some("meeting"));
        assert_eq!(l.direction.as_deref(), Some("outgoing"));
    }

    #[test]
    fn agent_view_reads_name_and_kind() {
        let a: AgentView = serde_json::from_value(json!({
            "_id":"a1","profile":{"fullName":"Collab"},"bot":true,"assistant":true
        }))
        .unwrap();
        assert_eq!(a.name(), "Collab");
        assert_eq!(a.kind(), "assistant");
        let bare: AgentView = serde_json::from_value(json!({"_id":"a2"})).unwrap();
        assert_eq!(bare.name(), "");
        assert_eq!(bare.kind(), "agent");
    }

    #[test]
    fn connector_view_target_is_url_or_command() {
        let mcp: ConnectorView =
            serde_json::from_value(json!({"_id":"k1","config":{"url":"https://mcp.test"}}))
                .unwrap();
        assert_eq!(mcp.target(), "https://mcp.test");
        let cli: ConnectorView =
            serde_json::from_value(json!({"_id":"k2","config":{"command":"gh"}})).unwrap();
        assert_eq!(cli.target(), "gh");
    }

    #[test]
    fn connection_view_reads_owner_type() {
        let c: ConnectionView = serde_json::from_value(json!({
            "connectionId":"c1","connectorName":"Xero","owner":{"type":"role-connector","id":"d1"}
        }))
        .unwrap();
        assert_eq!(c.id, "c1");
        assert_eq!(c.owner_type(), "role-connector");
    }

    #[test]
    fn agent_reach_view_reads_connector_title_and_older_domain_title() {
        let now: AgentReachView = serde_json::from_value(json!({
            "connectionId":"c1","connectorName":"Gmail","source":"role-connector",
            "roleTitle":"Office","connectorTitle":"Mailbox"
        }))
        .unwrap();
        assert_eq!(now.connector_title.as_deref(), Some("Mailbox"));
        let older: AgentReachView = serde_json::from_value(json!({
            "connectionId":"c1","connectorName":"Gmail","source":"role-domain",
            "roleTitle":"Office","domainTitle":"Mailbox"
        }))
        .unwrap();
        assert_eq!(older.connector_title.as_deref(), Some("Mailbox"));
    }

    #[test]
    fn insight_view_reads_numbers_and_renames_type() {
        let i: InsightView = serde_json::from_value(json!({
            "type":"role_count","title":"Roles","currentValue":12,"compareValue":10.0,"goal":"high"
        }))
        .unwrap();
        assert_eq!(i.type_.as_deref(), Some("role_count"));
        assert_eq!(i.current_value, Some(12.0));
        assert_eq!(i.compare_value, Some(10.0));
        let empty: InsightView = serde_json::from_value(json!({})).unwrap();
        assert!(empty.current_value.is_none());
    }

    #[test]
    fn webhook_view_renames_type_and_counts() {
        let w: WebhookView = serde_json::from_value(json!({
            "_id":"wh1","url":"https://x.test/hook","type":"nest","event":"create","triggerCount":3
        }))
        .unwrap();
        assert_eq!(w.id, "wh1");
        assert_eq!(w.type_.as_deref(), Some("nest"));
        assert_eq!(w.trigger_count, Some(3));
        let empty: WebhookView = serde_json::from_value(json!({})).unwrap();
        assert!(empty.url.is_none());
    }

    #[test]
    fn status_view_reads_responses() {
        let s: StatusView = serde_json::from_value(json!({
            "status":"proposed",
            "responses":[{"userId":"u1","response":"accepted","votedAt":"2026-06-04T00:00:00Z"}]
        }))
        .unwrap();
        assert_eq!(s.status.as_deref(), Some("proposed"));
        assert_eq!(s.responses.len(), 1);
        assert_eq!(s.responses[0].user_id.as_deref(), Some("u1"));
    }
}

/// A direct-message or queue thread. The listings name the id `id`; a single thread
/// comes back as a nest, which names it `_id`, so one view reads both.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct DmThreadView {
    #[serde(default, alias = "_id")]
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub users: Vec<String>,
    #[serde(default)]
    pub ques: Vec<String>,
    // A nest's `completed` can be a bool or a date, so read it loosely.
    #[serde(default)]
    pub completed: Option<Value>,
    #[serde(default, rename = "lastPostAt")]
    pub last_post_at: Option<String>,
}

impl DmThreadView {
    pub fn is_closed(&self) -> bool {
        match &self.completed {
            None | Some(Value::Null) | Some(Value::Bool(false)) => false,
            Some(_) => true,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct QueueView {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, rename = "workspaceId")]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub subscribed: bool,
}

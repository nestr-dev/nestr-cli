pub mod activity;
pub mod auth;
pub mod me;
pub mod profiles;
// Uncommented by later tasks as each module is created:
pub mod agents;
pub mod circles;
pub mod comments;
pub mod connectors;
pub mod dm;
pub mod docs;
pub mod export;
pub mod files;
pub mod groups;
pub mod hints;
pub mod inbox;
pub mod insights;
pub mod labels;
pub mod links;
pub mod members;
pub mod nests;
pub mod notifications;
pub mod plan;
pub mod projects;
pub mod queues;
pub mod recurrence;
pub mod roles;
pub mod scheduled;
pub mod search;
pub mod series;
pub mod templates;
pub mod tensions;
pub mod users;
pub mod webhooks;
pub mod work;
pub mod workspaces;

use anyhow::Result;

use crate::api_client::NestrClient;
use crate::config::{self, OutputFormat, ResolvedConfig};

/// The global flags every command shares (built once in `main`).
#[derive(Debug, Clone, Default)]
pub struct GlobalArgs {
    pub profile: Option<String>,
    pub api_key: Option<String>,
    pub host: Option<String>,
    pub workspace: Option<String>,
    pub output: Option<OutputFormat>,
    pub yes: bool,
    pub read_only: bool,
}

/// Resolve the active profile and build a ready client (with reactive refresh).
pub async fn resolve_client(g: &GlobalArgs) -> Result<(ResolvedConfig, NestrClient)> {
    let cfg = config::resolve(
        g.profile.as_deref(),
        g.api_key.as_deref(),
        g.host.as_deref(),
        g.workspace.as_deref(),
        g.output,
    )
    .await?;
    let client = NestrClient::with_refresh(cfg.api_base.clone(), &cfg.bearer, cfg.refresh.clone())?
        .print_notices(cfg.output);
    Ok((cfg, client))
}

/// `--unread` / `--read`: the read-marker filter the posts, DM and queue routes share.
/// Neither flag means no filter.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct ReadFilter {
    /// Only what you have not read yet.
    #[arg(long, conflicts_with = "read")]
    pub unread: bool,
    /// Only what you have already read.
    #[arg(long)]
    pub read: bool,
}

/// `--limit` / `--page` on the lists the API pages by number, 50 rows at most.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct PageArgs {
    /// Rows per page (default and maximum 50).
    #[arg(long)]
    pub limit: Option<u32>,
    /// Page number, 1-based.
    #[arg(long)]
    pub page: Option<u32>,
}

impl PageArgs {
    /// The `limit` and `page` query values that were given.
    pub fn params(&self) -> Vec<(&'static str, String)> {
        [("limit", self.limit), ("page", self.page)]
            .into_iter()
            .filter_map(|(k, v)| Some((k, v?.to_string())))
            .collect()
    }
}

/// The page size the server uses on the lists that send no `meta` (`dm list`,
/// `notifications list`): 50 unless asked, 200 at most.
pub fn page_size(limit: Option<u32>) -> u32 {
    match limit {
        None | Some(0) => 50,
        Some(n) => n.min(200),
    }
}

/// Ask for a fixed order (oldest first) on a list the API doesn't sort by itself.
///
/// Without a sort those routes return rows in whatever order the database finds them,
/// and that can differ per page: reading page after page then repeats some rows and
/// never shows others. Nothing is added when an order is already set: by `--sort`, by
/// a `sort:` operator in the `search` text, or by the server for the `unread` filter.
pub fn stable_order<'a>(params: &mut Vec<(&'a str, &'a str)>, search: Option<&str>) {
    let in_search = search.is_some_and(|s| {
        s.split(' ')
            .any(|term| term.to_ascii_lowercase().starts_with("sort:"))
    });
    if !in_search && !params.iter().any(|(k, _)| matches!(*k, "sort" | "unread")) {
        params.push(("sort", "createdAt"));
    }
}

/// Borrow owned query values as the pairs the client takes.
pub fn as_params<'a>(owned: &'a [(&'a str, String)]) -> impl Iterator<Item = (&'a str, &'a str)> {
    owned.iter().map(|(k, v)| (*k, v.as_str()))
}

impl ReadFilter {
    /// The `unread` query value, if a filter was asked for.
    pub fn param(&self) -> Option<&'static str> {
        match (self.unread, self.read) {
            (true, _) => Some("true"),
            (_, true) => Some("false"),
            _ => None,
        }
    }
}

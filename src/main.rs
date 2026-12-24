use clap::{Parser, Subcommand};

use nestr_cli::commands::{
    agents, auth, circles, comments, connectors, dm, export, groups, inbox, insights, labels,
    links, me, nests, notifications, plan, profiles, projects, queues, roles, scheduled, search,
    tensions, users, webhooks, work, workspaces,
};
use nestr_cli::config::OutputFormat;

/// Nestr CLI — fast, composable access to Nestr for terminals and agents.
#[derive(Parser)]
#[command(
    name = "nestr",
    version,
    about,
    long_about = None,
    help_template = "{before-help}{about-with-newline}\n{usage-heading} {usage}{after-help}\n\n\x1b[1m\x1b[4mGlobal Options:\x1b[0m\n{options}",
    after_help = "\
\x1b[1m\x1b[4mAuth & Profiles:\x1b[0m
  \x1b[1mauth\x1b[0m       Log in/out and check authentication status
  \x1b[1mprofiles\x1b[0m   Manage profiles (add, list, use, remove)
  \x1b[1mme\x1b[0m         Show the authenticated user
  \x1b[1mversion\x1b[0m    Print the CLI version

\x1b[1m\x1b[4mCore:\x1b[0m
  \x1b[1msearch\x1b[0m     Search nests across the workspace
  \x1b[1mnests\x1b[0m      Get, list, create, update, delete nests
  \x1b[1mcomments\x1b[0m   List, add, edit, delete comments
  \x1b[1minbox\x1b[0m      Capture and manage inbox items
  \x1b[1mplan\x1b[0m       Show/manage today's plan
  \x1b[1mwaiting\x1b[0m    What you are waiting on others for
  \x1b[1mdue\x1b[0m        What is overdue, due or snoozed
  \x1b[1msnooze\x1b[0m     Take an item off Today/Waiting until a day or time
  \x1b[1munsnooze\x1b[0m   End a snooze now: the item is back on its list
  \x1b[1mscheduled\x1b[0m  Scheduled label changes (snoozes included)
  \x1b[1mnotifications\x1b[0m  List and clear notifications
  \x1b[1mdm\x1b[0m         Direct messages: list, read, post, close
  \x1b[1mqueues\x1b[0m     Support queues and their threads
  \x1b[1mlabels\x1b[0m     List and manage labels (nests and people)
  \x1b[1mprojects\x1b[0m   List workspace projects
  \x1b[1mwork\x1b[0m       Show open projects and todos

\x1b[1m\x1b[4mOrg & People:\x1b[0m
  \x1b[1mworkspaces\x1b[0m List workspaces; manage apps
  \x1b[1mcircles\x1b[0m    List/manage circles + their roles/projects/posts
  \x1b[1mroles\x1b[0m      List/manage roles
  \x1b[1musers\x1b[0m      List/manage workspace users (admin)
  \x1b[1mgroups\x1b[0m     List/manage groups (admin)
  \x1b[1mtemplates\x1b[0m  List templates; capture an item as one

\x1b[1m\x1b[4mGovernance:\x1b[0m
  \x1b[1mtensions\x1b[0m   Governance tensions: propose, vote, enact

\x1b[1m\x1b[4mGraph & Insights:\x1b[0m
  \x1b[1mlinks\x1b[0m      List/add/remove graph links
  \x1b[1minsights\x1b[0m   Organizational health metrics (BETA)
  \x1b[1mexport\x1b[0m     Dump governance/work as JSON

\x1b[1m\x1b[4mIntegrations:\x1b[0m
  \x1b[1mwebhooks\x1b[0m   List/create/delete workspace webhooks (admin)
  \x1b[1magents\x1b[0m     Create and run agents; set their mode on a nest
  \x1b[1mconnectors\x1b[0m Connector catalog, bindings and connect links"
)]
struct Cli {
    /// Profile to use (overrides the default).
    #[arg(
        long,
        short = 'p',
        global = true,
        env = "NESTR_PROFILE",
        help_heading = "Global Options"
    )]
    profile: Option<String>,

    /// API key (overrides the profile credential). Prefer NESTR_API_KEY: a key
    /// passed here is visible in shell history and process listings.
    #[arg(
        long,
        global = true,
        env = "NESTR_API_KEY",
        hide_env_values = true,
        help_heading = "Global Options"
    )]
    api_key: Option<String>,

    /// Host override (overrides the profile host).
    #[arg(
        long,
        global = true,
        env = "NESTR_HOST",
        help_heading = "Global Options"
    )]
    host: Option<String>,

    /// Workspace to act on (overrides the profile's; useful for full-account profiles).
    #[arg(long, short = 'w', global = true, help_heading = "Global Options")]
    workspace: Option<String>,

    /// Output format: text or json.
    #[arg(long, short = 'o', global = true, help_heading = "Global Options")]
    output: Option<OutputFormat>,

    /// Skip confirmation prompts for destructive operations.
    #[arg(long, global = true, help_heading = "Global Options")]
    yes: bool,

    /// Block all write operations.
    #[arg(
        long,
        global = true,
        env = "NESTR_READ_ONLY",
        value_parser = clap::builder::BoolishValueParser::new(),
        help_heading = "Global Options"
    )]
    read_only: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Log in/out and check authentication status.
    Auth {
        #[command(subcommand)]
        cmd: AuthCmd,
    },
    /// Manage profiles.
    Profiles {
        #[command(subcommand)]
        cmd: ProfilesCmd,
    },
    /// Show the authenticated user.
    Me,
    /// Print the CLI version.
    Version,
    /// Search nests in the workspace (or within a nest with --in).
    Search(nestr_cli::commands::search::SearchArgs),
    /// Read and manage nests (the core Nestr object).
    Nests {
        #[command(subcommand)]
        cmd: nestr_cli::commands::nests::NestsCmd,
    },
    /// Read and write comments on nests.
    Comments {
        #[command(subcommand)]
        cmd: nestr_cli::commands::comments::CommentsCmd,
    },
    /// Your personal inbox.
    Inbox {
        #[command(subcommand)]
        cmd: nestr_cli::commands::inbox::InboxCmd,
    },
    /// Your daily plan (the `now` list).
    Plan {
        #[command(subcommand)]
        cmd: nestr_cli::commands::plan::PlanCmd,
    },
    /// Your Waiting list: what you are waiting on others for (OAuth login only).
    Waiting,
    /// Your Due list: overdue, due and snoozed items, soonest first (OAuth login only).
    /// A due date never puts an item on Today. Dates are in UTC; for a snoozed item SET
    /// FOR says whether it comes back at a chosen time or at the start of a day.
    Due(nestr_cli::commands::scheduled::DueArgs),
    /// Snooze an item off Today or Waiting until a day or time; it comes back on its own.
    /// A snooze is a scheduled change, never a due-date move (OAuth login only).
    Snooze(nestr_cli::commands::scheduled::SnoozeArgs),
    /// End a snooze now: the label goes back on and the item returns to its list.
    Unsnooze(nestr_cli::commands::scheduled::UnsnoozeArgs),
    /// Scheduled label changes, snoozes included: list, add, move, apply, cancel
    /// (OAuth login only).
    Scheduled {
        #[command(subcommand)]
        cmd: nestr_cli::commands::scheduled::ScheduledCmd,
    },
    /// Your notifications.
    Notifications {
        #[command(subcommand)]
        cmd: nestr_cli::commands::notifications::NotificationsCmd,
    },
    /// Direct messages: list, read, post, close.
    Dm {
        #[command(subcommand)]
        cmd: nestr_cli::commands::dm::DmCmd,
    },
    /// Support queues and their threads.
    Queues {
        #[command(subcommand)]
        cmd: nestr_cli::commands::queues::QueuesCmd,
    },
    /// Workspace and personal labels.
    Labels {
        #[command(subcommand)]
        cmd: nestr_cli::commands::labels::LabelsCmd,
    },
    /// List workspace projects.
    Projects {
        #[command(subcommand)]
        cmd: nestr_cli::commands::projects::ProjectsCmd,
    },
    /// Your open work (projects + todos).
    Work,
    /// Recent activity: yours, or another user's with --user.
    Activity(nestr_cli::commands::activity::ActivityArgs),
    /// Workspaces and their apps.
    Workspaces {
        #[command(subcommand)]
        cmd: nestr_cli::commands::workspaces::WorkspacesCmd,
    },
    /// Circles (governance) and their sub-resources.
    Circles {
        #[command(subcommand)]
        cmd: nestr_cli::commands::circles::CirclesCmd,
    },
    /// Roles (governance).
    Roles {
        #[command(subcommand)]
        cmd: nestr_cli::commands::roles::RolesCmd,
    },
    /// Workspace users (admin operations).
    Users {
        #[command(subcommand)]
        cmd: nestr_cli::commands::users::UsersCmd,
    },
    /// Workspace groups.
    Groups {
        #[command(subcommand)]
        cmd: nestr_cli::commands::groups::GroupsCmd,
    },
    /// Templates: what a nest offers, and capturing an item as one.
    Templates {
        #[command(subcommand)]
        cmd: nestr_cli::commands::templates::TemplatesCmd,
    },
    /// Governance tensions (propose, vote, enact).
    Tensions {
        #[command(subcommand)]
        cmd: nestr_cli::commands::tensions::TensionsCmd,
    },
    /// Graph links between nests.
    Links {
        #[command(subcommand)]
        cmd: nestr_cli::commands::links::LinksCmd,
    },
    /// Count hints (health signals) across a circle or the workspace.
    Hints(nestr_cli::commands::hints::HintsArgs),
    /// Organizational-health insights (BETA).
    Insights {
        #[command(subcommand)]
        cmd: nestr_cli::commands::insights::InsightsCmd,
    },
    /// Export governance/work as JSON.
    Export {
        #[command(subcommand)]
        cmd: nestr_cli::commands::export::ExportCmd,
    },
    /// Workspace webhooks (admin).
    Webhooks {
        #[command(subcommand)]
        cmd: nestr_cli::commands::webhooks::WebhooksCmd,
    },
    /// Agents: create, run, and set how they operate on a nest.
    Agents {
        #[command(subcommand)]
        cmd: nestr_cli::commands::agents::AgentsCmd,
    },
    /// Connectors: the catalog, its bindings, and connect links.
    Connectors {
        #[command(subcommand)]
        cmd: nestr_cli::commands::connectors::ConnectorsCmd,
    },
}

#[derive(Subcommand)]
enum AuthCmd {
    /// Run the browser OAuth login for a profile.
    Login { profile: Option<String> },
    /// Log out a profile (server-side + local).
    Logout { profile: Option<String> },
    /// Show authentication status for a profile.
    Status { profile: Option<String> },
}

#[derive(Subcommand)]
enum ProfilesCmd {
    /// Add a new profile (interactive).
    Add { name: Option<String> },
    /// List profiles.
    List,
    /// Set the default profile.
    Use { name: String },
    /// Remove a profile.
    Remove { name: String },
}

#[tokio::main]
async fn main() {
    // reqwest is built with `rustls-no-provider`, so a process-wide crypto
    // provider must be installed before any reqwest client is constructed.
    // oauth.rs builds its own client during token exchange/refresh (before any
    // NestrClient exists), so install here at startup. Idempotent: first wins.
    // Ring provider: no post-quantum key exchange, and since rustls 0.23.48 it offers P-384 before X25519; moving to aws-lc-rs is a later option.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    if let Err(e) = run().await {
        // Some errors quote the server's reply.
        eprintln!("Error: {}", nestr_cli::render::sanitize(&format!("{e:#}")));
        let code = match e.downcast_ref::<nestr_cli::error::NestrError>() {
            Some(nestr_cli::error::NestrError::AnchorNotFound(_)) => {
                nestr_cli::commands::activity::EXIT_ANCHOR_NOT_FOUND
            }
            _ => 1,
        };
        std::process::exit(code);
    }
}

async fn run() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let g = nestr_cli::commands::GlobalArgs {
        profile: cli.profile.clone(),
        api_key: cli.api_key.clone(),
        host: cli.host.clone(),
        workspace: cli.workspace.clone(),
        output: cli.output,
        yes: cli.yes,
        read_only: cli.read_only,
    };

    match cli.command {
        Commands::Auth { cmd } => match cmd {
            AuthCmd::Login { profile } => auth::run_login(profile).await,
            AuthCmd::Logout { profile } => auth::run_logout(profile, cli.yes).await,
            AuthCmd::Status { profile } => auth::run_status(profile).await,
        },
        Commands::Profiles { cmd } => match cmd {
            ProfilesCmd::Add { name } => profiles::run_add(name, cli.host.clone()).await,
            ProfilesCmd::List => profiles::run_list(),
            ProfilesCmd::Use { name } => profiles::run_use(name),
            ProfilesCmd::Remove { name } => profiles::run_remove(name, cli.yes),
        },
        Commands::Me => me::run(&g).await,
        Commands::Search(args) => search::run(args, &g).await,
        Commands::Nests { cmd } => nests::run(cmd, &g).await,
        Commands::Comments { cmd } => comments::run(cmd, &g).await,
        Commands::Inbox { cmd } => inbox::run(cmd, &g).await,
        Commands::Plan { cmd } => plan::run(cmd, &g).await,
        Commands::Waiting => scheduled::run_waiting(&g).await,
        Commands::Due(args) => scheduled::run_due(args, &g).await,
        Commands::Snooze(args) => scheduled::run_snooze(args, &g).await,
        Commands::Unsnooze(args) => scheduled::run_unsnooze(args, &g).await,
        Commands::Scheduled { cmd } => scheduled::run_scheduled(cmd, &g).await,
        Commands::Notifications { cmd } => notifications::run(cmd, &g).await,
        Commands::Dm { cmd } => dm::run(cmd, &g).await,
        Commands::Queues { cmd } => queues::run(cmd, &g).await,
        Commands::Labels { cmd } => labels::run(cmd, &g).await,
        Commands::Projects { cmd } => projects::run(cmd, &g).await,
        Commands::Work => work::run(&g).await,
        Commands::Activity(args) => nestr_cli::commands::activity::run(args, &g).await,
        Commands::Workspaces { cmd } => workspaces::run(cmd, &g).await,
        Commands::Circles { cmd } => circles::run(cmd, &g).await,
        Commands::Roles { cmd } => roles::run(cmd, &g).await,
        Commands::Users { cmd } => users::run(cmd, &g).await,
        Commands::Groups { cmd } => groups::run(cmd, &g).await,
        Commands::Templates { cmd } => nestr_cli::commands::templates::run(cmd, &g).await,
        Commands::Tensions { cmd } => tensions::run(cmd, &g).await,
        Commands::Links { cmd } => links::run(cmd, &g).await,
        Commands::Hints(args) => nestr_cli::commands::hints::run(args, &g).await,
        Commands::Insights { cmd } => insights::run(cmd, &g).await,
        Commands::Export { cmd } => export::run(cmd, &g).await,
        Commands::Webhooks { cmd } => webhooks::run(cmd, &g).await,
        Commands::Agents { cmd } => agents::run(cmd, &g).await,
        Commands::Connectors { cmd } => connectors::run(cmd, &g).await,
        Commands::Version => {
            println!("nestr {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
    }
}

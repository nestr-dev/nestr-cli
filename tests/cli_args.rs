//! COR-4 / COR-9 / COR-14: clap must reject these invocations at parse time,
//! before any profile/config is consulted. NESTR_HOME points at an empty temp
//! dir so a parse *success* would fail later on "profile not found" instead.
use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    let tmp = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_nestr"))
        .args(args)
        .env("NESTR_HOME", tmp.path())
        .env_remove("NESTR_API_KEY")
        .output()
        .unwrap()
}

#[test]
fn groups_set_requires_at_least_one_name() {
    let out = run(&["users", "groups", "set", "u1"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("required") || stderr.contains("<NAMES>"),
        "expected a clap arity error, got: {stderr}"
    );
}

#[test]
fn search_page_conflicts_with_in() {
    let out = run(&["search", "q", "--in", "n9", "--page", "2"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("cannot be used with") || stderr.contains("conflicts"),
        "expected a clap conflict error, got: {stderr}"
    );
}

#[test]
fn notifications_type_rejects_unknown_value() {
    let out = run(&["notifications", "list", "--type", "unread"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("invalid value") || stderr.contains("possible values"),
        "expected a clap value error, got: {stderr}"
    );
}

#[test]
fn agents_mode_set_autonomous_requires_recheck() {
    let out = run(&[
        "agents",
        "mode",
        "set",
        "a1",
        "--nest",
        "n1",
        "--mode",
        "autonomous",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("--recheck"),
        "expected a missing --recheck error, got: {stderr}"
    );
}

#[test]
fn connectors_register_template_conflicts_with_type() {
    let out = run(&[
        "connectors",
        "register",
        "--template",
        "xero",
        "--type",
        "mcp",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("cannot be used with"),
        "expected a clap conflict error, got: {stderr}"
    );
}

#[test]
fn connectors_bind_rejects_unknown_owner_type() {
    let out = run(&[
        "connectors",
        "bind",
        "k1",
        "--owner-type",
        "team",
        "--owner",
        "x",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("invalid value") || stderr.contains("possible values"),
        "expected a clap value error, got: {stderr}"
    );
}

#[test]
fn dm_update_requires_a_change() {
    let out = run(&["dm", "update", "t1"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("required"),
        "expected a clap missing-argument error, got: {stderr}"
    );
}

#[test]
fn unread_conflicts_with_read() {
    for args in [
        &["dm", "posts", "t1", "--unread", "--read"][..],
        &["queues", "threads", "support", "--unread", "--read"][..],
        &["comments", "list", "n1", "--unread", "--read"][..],
    ] {
        let out = run(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success());
        assert!(
            stderr.contains("cannot be used with"),
            "expected a clap conflict for {args:?}, got: {stderr}"
        );
    }
}

#[test]
fn nests_get_bare_hints_flag_still_precedes_the_id() {
    // `--hints` takes its level only as `--hints=summary`, so a bare `--hints`
    // before the id keeps parsing the way it did when it was a boolean.
    let out = run(&["nests", "get", "--hints", "n1"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("not found") || stderr.contains("profile"),
        "expected to get past parsing, got: {stderr}"
    );
    let bad = run(&["nests", "get", "n1", "--hints=everything"]);
    assert!(String::from_utf8_lossy(&bad.stderr).contains("possible values"));
}

#[test]
fn read_only_env_accepts_one_and_zero() {
    // The read-only-key error tells people to set NESTR_READ_ONLY=1, so it must parse.
    for value in ["1", "0", "true", "false"] {
        let tmp = tempfile::tempdir().unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_nestr"))
            .args(["auth", "status"])
            .env("NESTR_HOME", tmp.path())
            .env("NESTR_READ_ONLY", value)
            .env_remove("NESTR_API_KEY")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !stderr.contains("invalid value"),
            "NESTR_READ_ONLY={value} was rejected: {stderr}"
        );
    }
}

#[test]
fn nests_update_clear_due_conflicts_with_due() {
    let out = run(&[
        "nests",
        "update",
        "n1",
        "--due",
        "2026-07-01",
        "--clear-due",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("cannot be used with"),
        "expected a clap conflict error, got: {stderr}"
    );
}

#[test]
fn nests_update_clear_proxy_assign_conflicts_with_proxy_assign() {
    let out = run(&[
        "nests",
        "update",
        "n1",
        "--proxy-assign",
        "role-1",
        "--clear-proxy-assign",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("cannot be used with"),
        "expected a clap conflict error, got: {stderr}"
    );
}

#[test]
fn nests_activity_depth_is_a_number_or_all() {
    let out = run(&["nests", "activity", "n1", "--depth", "deep"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("invalid value"),
        "expected a clap value error, got: {stderr}"
    );
}

#[test]
fn nests_activity_interval_needs_follow() {
    let out = run(&["nests", "activity", "n1", "--interval", "30"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("--follow"),
        "expected a clap requires error, got: {stderr}"
    );
}

#[test]
fn nests_activity_limit_is_capped_at_200() {
    let out = run(&["nests", "activity", "n1", "--limit", "201"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("invalid value"),
        "expected a clap range error, got: {stderr}"
    );
}

/// Parsed fine, then stopped for want of a profile: clap exits 2 on a usage error.
fn assert_parses(args: &[&str]) {
    let out = run(args);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_ne!(
        out.status.code(),
        Some(2),
        "expected {args:?} to parse, got: {stderr}"
    );
    assert!(!stderr.contains("Usage:"), "{args:?}: {stderr}");
}

#[test]
fn insights_list_nest_conflicts_with_user() {
    let out = run(&["insights", "list", "--nest", "c1", "--user", "me"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("cannot be used with"),
        "expected a clap conflict error, got: {stderr}"
    );
}

#[test]
fn insights_history_nest_conflicts_with_user() {
    let out = run(&[
        "insights", "history", "comments", "--nest", "c1", "--user", "me",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("cannot be used with"),
        "expected a clap conflict error, got: {stderr}"
    );
}

#[test]
fn insights_list_keeps_its_old_flags_as_aliases() {
    assert_parses(&["insights", "list", "--end-date", "2026-11-01"]);
    assert_parses(&["insights", "list", "--circle", "c1"]);
    assert_parses(&["insights", "list", "--include-sub-circles", "false"]);
    assert_parses(&["insights", "list", "--include-sub-circles"]);
}

#[test]
fn insights_end_date_is_hidden_from_help() {
    let out = run(&["insights", "list", "--help"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("--to"), "{stdout}");
    assert!(!stdout.contains("--end-date"), "{stdout}");
}

#[test]
fn insights_end_date_cannot_be_given_with_to() {
    let out = run(&[
        "insights",
        "list",
        "--to",
        "2026-11-01",
        "--end-date",
        "2026-10-01",
    ]);
    assert!(!out.status.success());
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn series_edit_takes_a_negative_value() {
    assert_parses(&[
        "nests",
        "series",
        "edit",
        "n1",
        "metric-data",
        "p1",
        "--value",
        "-3.5",
    ]);
}

#[test]
fn series_points_order_rejects_unknown_value() {
    let out = run(&["nests", "series", "points", "n1", "k", "--order", "newest"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(stderr.contains("invalid value"), "{stderr}");
}

#[test]
fn insights_compare_takes_a_bare_include_sub_circles_after_the_metric() {
    assert_parses(&[
        "insights",
        "compare",
        "tactical_completed",
        "--include-sub-circles",
    ]);
    assert_parses(&[
        "insights",
        "compare",
        "tactical_completed",
        "--include-sub-circles=false",
    ]);
}

#[test]
fn users_labels_activity_points_to_labels_activity() {
    // The trail is read by label since Nestr web 2026-12-03. The old command is kept
    // hidden so a script calling it is told where it went, before any profile is read.
    let out = run(&["users", "labels", "activity", "u1", "--limit", "5"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("nestr labels activity <labelId> --user <userId>"),
        "{stderr}"
    );
    let help = run(&["users", "labels", "--help"]);
    assert!(!String::from_utf8_lossy(&help.stdout).contains("activity"));
}

fn assert_usage_error(args: &[&str]) {
    let out = run(args);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(2),
        "expected {args:?} to be refused by clap, got: {stderr}"
    );
}

#[test]
fn nests_create_title_is_optional_only_with_a_template() {
    assert_usage_error(&["nests", "create", "--parent", "c1"]);
    assert_parses(&["nests", "create", "--parent", "c1", "--template", "t1"]);
    assert_parses(&["nests", "create", "--title", "Task"]);
}

#[test]
fn nests_create_template_needs_a_parent_and_no_labels() {
    assert_usage_error(&["nests", "create", "--template", "t1"]);
    assert_usage_error(&[
        "nests",
        "create",
        "--parent",
        "c1",
        "--template",
        "t1",
        "--label",
        "role",
    ]);
}

#[test]
fn nests_create_dry_run_and_follow_template_need_a_template() {
    assert_usage_error(&["nests", "create", "--title", "T", "--dry-run"]);
    assert_usage_error(&["nests", "create", "--title", "T", "--follow-template"]);
    assert_parses(&[
        "nests",
        "create",
        "--parent",
        "c1",
        "--template",
        "facilitator",
        "--follow-template",
        "--dry-run",
    ]);
}

#[test]
fn nests_members_after_conflicts_with_all_and_limit_is_capped() {
    assert_usage_error(&["nests", "members", "c1", "--all", "--after", "u2"]);
    assert_usage_error(&["nests", "members", "c1", "--limit", "501"]);
    assert_parses(&[
        "nests",
        "members",
        "c1",
        "--include-sub-circles",
        "--include-suspended",
        "--limit",
        "500",
    ]);
}

#[test]
fn templates_capture_needs_into() {
    assert_usage_error(&["templates", "capture", "item1"]);
    assert_parses(&[
        "templates",
        "capture",
        "item1",
        "--into",
        "ws1",
        "--governance-only",
        "--include-users",
        "--include-comments",
        "--dry-run",
    ]);
}

#[test]
fn agents_usage_month_is_checked_and_role_conflicts_with_mine() {
    assert_usage_error(&["agents", "usage", "--month", "2026-13"]);
    assert_usage_error(&["agents", "usage", "--role", "r1", "--mine"]);
    assert_parses(&["agents", "usage", "--month", "2026-11", "--role", "r1"]);
}

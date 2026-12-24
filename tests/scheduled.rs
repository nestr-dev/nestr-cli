use nestr_cli::api_client::NestrClient;
use nestr_cli::commands::scheduled::{self, ChangeOp, DueReason, UnsnoozeTarget};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "status": "success", "data": data }))
}

fn change(id: &str, nest: &str, op: &str, label: &str) -> Value {
    json!({
        "_id": id, "nestId": nest, "op": op, "label": label,
        "at": "2026-12-20T23:00:00.000Z", "status": "pending",
        "createdAt": "2026-12-15T09:00:00.000Z"
    })
}

// ---- library: one call per endpoint ----------------------------------------

#[tokio::test]
async fn waiting_unwraps_the_list() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/waiting"))
        .respond_with(ok(
            json!([{ "_id": "w1", "title": "Numbers from finance" }]),
        ))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = scheduled::fetch_waiting(&client).await.unwrap();
    assert_eq!(data[0]["_id"], "w1");
}

#[tokio::test]
async fn due_keeps_reason_date_and_label() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/due"))
        .respond_with(ok(json!([
            { "_id": "d1", "title": "Report", "reason": "overdue", "date": "2026-12-10T23:59:59.000Z" },
            { "_id": "d2", "title": "Call", "reason": "snoozed", "date": "2026-12-20T23:00:00.000Z", "label": "now" }
        ])))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = scheduled::fetch_due(&client).await.unwrap();
    assert_eq!(data[1]["reason"], "snoozed");
    assert_eq!(data[1]["label"], "now");
    let snoozed = scheduled::filter_due(data.clone(), Some(DueReason::Snoozed));
    assert_eq!(snoozed.as_array().unwrap().len(), 1);
    assert_eq!(snoozed[0]["_id"], "d2");
    // No filter keeps every row, a nest listed twice included.
    assert_eq!(
        scheduled::filter_due(data, None).as_array().unwrap().len(),
        2
    );
}

#[tokio::test]
async fn list_changes_sends_the_filters() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/scheduled-changes"))
        .and(query_param("nestId", "n1"))
        .and(query_param("label", "now"))
        .and(query_param("status", "failed"))
        .and(query_param("before", "2027-01-01"))
        .respond_with(ok(json!([change("c1", "n1", "addLabel", "now")])))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = scheduled::list_changes(
        &client,
        &[
            ("nestId", "n1"),
            ("label", "now"),
            ("status", "failed"),
            ("before", "2027-01-01"),
        ],
    )
    .await
    .unwrap();
    assert_eq!(data[0]["_id"], "c1");
}

#[tokio::test]
async fn create_posts_a_snooze() {
    let server = MockServer::start().await;
    let body = json!({ "nestId": "n1", "op": "addLabel", "label": "now", "at": "2026-12-21", "snooze": true });
    Mock::given(method("POST"))
        .and(path("/users/me/scheduled-changes"))
        .and(body_json(body.clone()))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            json!({ "status": "success", "data": change("c1", "n1", "addLabel", "now") }),
        ))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let sent = scheduled::change_body("n1", ChangeOp::Add, "now", "2026-12-21", true).unwrap();
    assert_eq!(sent, body);
    let data = scheduled::create_change(&client, &sent).await.unwrap();
    assert_eq!(data["_id"], "c1");
}

#[test]
fn change_body_leaves_snooze_out_unless_asked_and_refuses_it_on_remove() {
    let b = scheduled::change_body("n1", ChangeOp::Remove, "waiting", "2026-12-21", false).unwrap();
    assert_eq!(
        b,
        json!({ "nestId": "n1", "op": "removeLabel", "label": "waiting", "at": "2026-12-21" })
    );
    let err = scheduled::change_body("n1", ChangeOp::Remove, "now", "2026-12-21", true)
        .unwrap_err()
        .to_string();
    assert!(err.contains("only works with --op add"), "{err}");
}

#[tokio::test]
async fn move_patches_the_day() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/users/me/scheduled-changes/c1"))
        .and(body_json(json!({ "at": "2026-12-24" })))
        .respond_with(ok(change("c1", "n1", "addLabel", "now")))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = scheduled::move_change(&client, "c1", "2026-12-24")
        .await
        .unwrap();
    assert_eq!(data["_id"], "c1");
}

#[tokio::test]
async fn apply_posts_to_apply() {
    let server = MockServer::start().await;
    let mut applied = change("c1", "n1", "addLabel", "now");
    applied["status"] = json!("applied");
    Mock::given(method("POST"))
        .and(path("/users/me/scheduled-changes/c1/apply"))
        .respond_with(ok(applied))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = scheduled::apply_change(&client, "c1").await.unwrap();
    assert_eq!(
        scheduled::applied_message(&data).unwrap(),
        "Applied: 'now' is back on nest n1."
    );
}

#[tokio::test]
async fn cancel_deletes_the_change() {
    let server = MockServer::start().await;
    let mut cancelled = change("c1", "n1", "addLabel", "waiting");
    cancelled["status"] = json!("cancelled");
    Mock::given(method("DELETE"))
        .and(path("/users/me/scheduled-changes/c1"))
        .respond_with(ok(cancelled))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = scheduled::cancel_change(&client, "c1").await.unwrap();
    let msg = scheduled::cancelled_message(&data);
    assert!(msg.contains("stays off its list"), "{msg}");
    assert!(msg.contains("nestr nests label add n1 waiting"), "{msg}");
}

// ---- library: the rules -------------------------------------------------------

#[test]
fn when_takes_a_day_or_a_date_time_as_typed() {
    for good in [
        "2026-12-21",
        "2028-02-29",
        "2000-02-29",
        "2026-04-30",
        "2026-12-21T15:00",
        "2026-12-21T00:00",
        "2026-12-21T23:59:59",
        "2026-12-21T15:00Z",
        "2026-12-21T15:00:00Z",
        // What the API answers can be sent back.
        "2026-12-21T15:00:00.000Z",
        "2026-12-21T15:00+02:00",
        "2026-12-21T15:00:30-05:30",
        "2026-12-21T15:00+14:00",
    ] {
        assert_eq!(scheduled::parse_when(good).unwrap(), good);
    }
    for bad in [
        "",
        "21-12-2026",
        "2026-13-01",
        "2026-12-32",
        "tomorrow",
        "2026-1-01",
        "2026-02-29",
        "2026-04-31",
        "2100-02-29",
        "2026-02-30T10:00",
        "2026-02-30T10:00Z",
        "2026-12-21T",
        "2026-12-21T15",
        "2026-12-21T9:00",
        "2026-12-21T24:00",
        "2026-12-21T23:60",
        "2026-12-21T15:00:60",
        "2026-12-21T15:00:00.",
        "2026-12-21T15:00:00.1xZ",
        "2026-12-21T15:00.5",
        "2026-12-21 15:00",
        "2026-12-21t15:00",
        "2026-12-21T15:00z",
        "2026-12-21T15:00+1",
        "2026-12-21T15:00+0100",
        "2026-12-21T15:00+15:00",
        "2026-12-21T15:00+01:60",
        "2026-12-21T15:00+01:00Z",
        "2026-12-21T15:00 ",
        "2026-12-21T15:00\n",
        "T15:00",
        "15:00",
        "2026-12-21T15:0\u{0660}",
    ] {
        assert!(scheduled::parse_when(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn snooze_label_defaults_to_the_list_the_nest_is_on() {
    let on = |labels: Value| json!({ "_id": "n1", "labels": labels });
    assert_eq!(
        scheduled::default_snooze_label(&on(json!(["project", "now"])), "n1").unwrap(),
        "now"
    );
    assert_eq!(
        scheduled::default_snooze_label(&on(json!(["waiting"])), "n1").unwrap(),
        "waiting"
    );
    let both = scheduled::default_snooze_label(&on(json!(["now", "waiting"])), "n1")
        .unwrap_err()
        .to_string();
    assert!(both.contains("--label now or --label waiting"), "{both}");
    let neither = scheduled::default_snooze_label(&on(json!(["project"])), "n1")
        .unwrap_err()
        .to_string();
    assert!(neither.contains("nothing to snooze"), "{neither}");
    assert!(neither.contains("scheduled list --nest n1"), "{neither}");
}

#[test]
fn not_applied_is_an_error_naming_the_status() {
    let mut failed = change("c1", "n1", "addLabel", "now");
    failed["status"] = json!("failed");
    failed["error"] = json!("No rights on this nest");
    let err = scheduled::applied_message(&failed).unwrap_err().to_string();
    assert_eq!(
        err,
        "Not applied: the change is now failed (No rights on this nest)."
    );
}

#[test]
fn cancelling_a_removal_says_the_label_stays() {
    let c = change("c1", "n1", "removeLabel", "now");
    let msg = scheduled::cancelled_message(&c);
    assert!(msg.contains("'now' stays on nest n1"), "{msg}");
    assert!(!msg.contains("off its list"), "{msg}");
}

#[tokio::test]
async fn unsnooze_resolves_the_one_snooze_on_a_nest() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/scheduled-changes"))
        .and(query_param("nestId", "n1"))
        .respond_with(ok(json!([
            change("c1", "n1", "addLabel", "now"),
            change("c2", "n1", "removeLabel", "waiting")
        ])))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    match scheduled::resolve_unsnooze(&client, "n1").await.unwrap() {
        UnsnoozeTarget::Change(c) => assert_eq!(c["_id"], "c1"),
        other => panic!("expected one change, got {other:?}"),
    }
}

#[tokio::test]
async fn unsnooze_does_not_guess_between_two_snoozes() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/scheduled-changes"))
        .and(query_param("nestId", "n1"))
        .respond_with(ok(json!([
            change("c1", "n1", "addLabel", "now"),
            change("c2", "n1", "addLabel", "waiting")
        ])))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    match scheduled::resolve_unsnooze(&client, "n1").await.unwrap() {
        UnsnoozeTarget::Ambiguous(rows) => assert_eq!(rows.len(), 2),
        other => panic!("expected ambiguity, got {other:?}"),
    }
}

#[tokio::test]
async fn unsnooze_falls_back_to_a_change_id() {
    let server = MockServer::start().await;
    // Read as a nest, none of the targets has a pending change.
    Mock::given(method("GET"))
        .and(path("/users/me/scheduled-changes"))
        .and(wiremock::matchers::query_param_is_missing("nestId"))
        .respond_with(ok(json!([
            change("c8", "n2", "removeLabel", "now"),
            change("c9", "n3", "addLabel", "waiting")
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/users/me/scheduled-changes"))
        .respond_with(ok(json!([])))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    match scheduled::resolve_unsnooze(&client, "c9").await.unwrap() {
        UnsnoozeTarget::Change(c) => assert_eq!(c["nestId"], "n3"),
        other => panic!("expected the change, got {other:?}"),
    }
    let not_a_snooze = scheduled::resolve_unsnooze(&client, "c8")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        not_a_snooze.contains("scheduled apply c8"),
        "{not_a_snooze}"
    );
    let unknown = scheduled::resolve_unsnooze(&client, "zz")
        .await
        .unwrap_err()
        .to_string();
    assert!(unknown.starts_with("Nothing to unsnooze"), "{unknown}");
}

// ---- the binary: text and json output, safety --------------------------------

/// A NESTR_HOME holding a file-stored profile pointed at `server` (paths under `/api`).
fn profile_home(server: &MockServer) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let profiles = home.path().join(".nestr").join("profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(
        profiles.join("default.toml"),
        format!(
            "auth = \"api_key\"\ncredential_storage = \"file\"\nhost = \"{}\"\n\
             workspace_id = \"ws1\"\napi_key = \"test-key\"\n",
            server.uri()
        ),
    )
    .unwrap();
    home
}

struct Out {
    ok: bool,
    stdout: String,
    stderr: String,
}

/// Run `nestr <args>` against that profile, as an agent (so prompts never block).
async fn nestr(home: &tempfile::TempDir, args: &[&str]) -> Out {
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_nestr"))
        .args(args)
        .env("NESTR_HOME", home.path())
        .env("NESTR_AGENT_MODE", "1")
        .env_remove("NESTR_API_KEY")
        .env_remove("NESTR_HOST")
        .env_remove("NESTR_PROFILE")
        .env_remove("NESTR_READ_ONLY")
        .output()
        .await
        .unwrap();
    Out {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

#[tokio::test]
async fn waiting_prints_a_nest_table() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/waiting"))
        .respond_with(ok(
            json!([{ "_id": "w1", "title": "Numbers from finance", "labels": ["waiting"] }]),
        ))
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(&home, &["waiting"]).await;
    assert!(out.ok, "{}", out.stderr);
    assert!(
        out.stdout.contains("Numbers from finance"),
        "{}",
        out.stdout
    );
    let json_out = nestr(&home, &["waiting", "-o", "json"]).await;
    let v: Value = serde_json::from_str(&json_out.stdout).unwrap();
    assert_eq!(v[0]["_id"], "w1");
}

#[tokio::test]
async fn due_prints_reasons_and_filters() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/due"))
        .respond_with(ok(json!([
            { "_id": "d1", "title": "Report", "reason": "overdue", "date": "2026-12-10T23:59:59.000Z" },
            { "_id": "d2", "title": "Call", "reason": "snoozed", "date": "2026-12-20T23:00:00.000Z", "label": "now" }
        ])))
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(&home, &["due"]).await;
    assert!(out.ok, "{}", out.stderr);
    assert!(out.stdout.contains("overdue") && out.stdout.contains("snoozed"));
    // The day the snooze ends is printed as the server sent it, never cut to a date.
    assert!(
        out.stdout.contains("2026-12-20T23:00:00.000Z"),
        "{}",
        out.stdout
    );
    let filtered = nestr(&home, &["due", "--reason", "overdue", "-o", "json"]).await;
    let v: Value = serde_json::from_str(&filtered.stdout).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["_id"], "d1");
}

#[tokio::test]
async fn snooze_takes_the_label_the_nest_carries() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/nests/n1"))
        .respond_with(ok(
            json!({ "_id": "n1", "title": "Budget", "labels": ["waiting"] }),
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/users/me/scheduled-changes"))
        .and(body_json(json!({
            "nestId": "n1", "op": "addLabel", "label": "waiting", "at": "2026-12-21", "snooze": true
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            json!({ "status": "success", "data": change("c1", "n1", "addLabel", "waiting") }),
        ))
        .expect(1)
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(&home, &["snooze", "n1", "--until", "2026-12-21"]).await;
    assert!(out.ok, "{}", out.stderr);
    assert!(
        out.stdout
            .contains("Snoozed: 'waiting' is off nest n1 now and comes back on 2026-12-21"),
        "{}",
        out.stdout
    );
}

#[tokio::test]
async fn snooze_with_a_label_skips_the_lookup_and_prints_json() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/users/me/scheduled-changes"))
        .and(body_json(json!({
            "nestId": "n1", "op": "addLabel", "label": "now", "at": "2026-12-21", "snooze": true
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            json!({ "status": "success", "data": change("c1", "n1", "addLabel", "now") }),
        ))
        .expect(1)
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(
        &home,
        &[
            "snooze",
            "n1",
            "--until",
            "2026-12-21",
            "--label",
            "now",
            "-o",
            "json",
        ],
    )
    .await;
    assert!(out.ok, "{}", out.stderr);
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(v["_id"], "c1");
}

#[tokio::test]
async fn snooze_refuses_a_day_that_is_not_iso() {
    let server = MockServer::start().await;
    let home = profile_home(&server);
    let out = nestr(&home, &["snooze", "n1", "--until", "next monday"]).await;
    assert!(!out.ok);
    assert!(out.stderr.contains("use YYYY-MM-DD"), "{}", out.stderr);
}

#[tokio::test]
async fn writes_are_blocked_in_read_only_mode() {
    let server = MockServer::start().await;
    let home = profile_home(&server);
    for args in [
        &["snooze", "n1", "--until", "2026-12-21", "--label", "now"][..],
        &["unsnooze", "n1"],
        &[
            "scheduled",
            "add",
            "n1",
            "--op",
            "add",
            "--label",
            "now",
            "--at",
            "2026-12-21",
        ],
        &["scheduled", "move", "c1", "--at", "2026-12-21"],
        &["scheduled", "apply", "c1"],
        &["scheduled", "cancel", "c1", "--yes"],
        &[
            "labels",
            "personal",
            "update",
            "now",
            "--snoozable",
            "false",
        ],
    ] {
        let mut a = vec!["--read-only"];
        a.extend_from_slice(args);
        let out = nestr(&home, &a).await;
        assert!(!out.ok, "{args:?} ran in read-only mode");
        assert!(out.stderr.contains("read-only mode"), "{}", out.stderr);
    }
    // No API call reached the server (profile resolution may probe the host).
    let api_calls: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().starts_with("/api"))
        .map(|r| format!("{} {}", r.method, r.url))
        .collect();
    assert!(api_calls.is_empty(), "{api_calls:?}");
}

#[tokio::test]
async fn unsnooze_applies_the_one_snooze() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/scheduled-changes"))
        .and(query_param("nestId", "n1"))
        .respond_with(ok(json!([change("c1", "n1", "addLabel", "now")])))
        .mount(&server)
        .await;
    let mut applied = change("c1", "n1", "addLabel", "now");
    applied["status"] = json!("applied");
    Mock::given(method("POST"))
        .and(path("/api/users/me/scheduled-changes/c1/apply"))
        .respond_with(ok(applied))
        .expect(1)
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(&home, &["unsnooze", "n1"]).await;
    assert!(out.ok, "{}", out.stderr);
    assert!(
        out.stdout.contains("Applied: 'now' is back on nest n1."),
        "{}",
        out.stdout
    );
}

#[tokio::test]
async fn unsnooze_lists_the_snoozes_and_applies_none_when_there_are_two() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/scheduled-changes"))
        .and(query_param("nestId", "n1"))
        .respond_with(ok(json!([
            change("c1", "n1", "addLabel", "now"),
            change("c2", "n1", "addLabel", "waiting")
        ])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(&home, &["unsnooze", "n1"]).await;
    assert!(!out.ok);
    assert!(
        out.stderr.contains("2 pending snoozes") && out.stderr.contains("c1"),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains("c2"), "{}", out.stderr);
    assert!(
        out.stderr.contains("nestr unsnooze <change-id>"),
        "{}",
        out.stderr
    );
}

#[tokio::test]
async fn apply_that_did_not_apply_exits_non_zero() {
    let server = MockServer::start().await;
    let mut failed = change("c1", "n1", "addLabel", "now");
    failed["status"] = json!("failed");
    failed["error"] = json!("No rights on this nest");
    Mock::given(method("POST"))
        .and(path("/api/users/me/scheduled-changes/c1/apply"))
        .respond_with(ok(failed))
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(&home, &["scheduled", "apply", "c1", "-o", "json"]).await;
    assert!(!out.ok);
    // stdout stays the change as JSON; the reason goes to stderr.
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(v["status"], "failed");
    assert!(
        out.stderr.contains("Not applied: the change is now failed"),
        "{}",
        out.stderr
    );
}

#[tokio::test]
async fn cancel_needs_yes_as_an_agent_and_says_the_item_stays_off() {
    let server = MockServer::start().await;
    let mut cancelled = change("c1", "n1", "addLabel", "now");
    cancelled["status"] = json!("cancelled");
    Mock::given(method("DELETE"))
        .and(path("/api/users/me/scheduled-changes/c1"))
        .respond_with(ok(cancelled))
        .expect(2)
        .mount(&server)
        .await;
    let home = profile_home(&server);

    let refused = nestr(&home, &["scheduled", "cancel", "c1"]).await;
    assert!(!refused.ok);
    assert!(refused.stderr.contains("--yes"), "{}", refused.stderr);

    let out = nestr(&home, &["scheduled", "cancel", "c1", "--yes"]).await;
    assert!(out.ok, "{}", out.stderr);
    assert!(out.stdout.contains("stays off its list"), "{}", out.stdout);
    assert!(out.stdout.contains("nestr plan add n1"), "{}", out.stdout);

    // Under -o json stdout is only the change; the note moves to stderr.
    let json_out = nestr(&home, &["scheduled", "cancel", "c1", "--yes", "-o", "json"]).await;
    assert!(json_out.ok, "{}", json_out.stderr);
    let v: Value = serde_json::from_str(&json_out.stdout).unwrap();
    assert_eq!(v["status"], "cancelled");
    // The last stderr line; `--yes` logs the auto-approval above it.
    let note: Value = serde_json::from_str(json_out.stderr.trim().lines().last().unwrap()).unwrap();
    assert!(note["note"]
        .as_str()
        .unwrap()
        .contains("stays off its list"));
}

#[tokio::test]
async fn scheduled_add_list_and_move_print_text() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/users/me/scheduled-changes"))
        .and(body_json(json!({
            "nestId": "n1", "op": "removeLabel", "label": "waiting", "at": "2026-12-21"
        })))
        .respond_with(ok(change("c3", "n1", "removeLabel", "waiting")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/scheduled-changes"))
        .and(query_param("status", "pending"))
        .respond_with(ok(json!([change("c3", "n1", "removeLabel", "waiting")])))
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/users/me/scheduled-changes/c3"))
        .and(body_json(json!({ "at": "2026-12-28" })))
        .respond_with(ok(change("c3", "n1", "removeLabel", "waiting")))
        .expect(1)
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let add = nestr(
        &home,
        &[
            "scheduled",
            "add",
            "n1",
            "--op",
            "remove",
            "--label",
            "waiting",
            "--at",
            "2026-12-21",
        ],
    )
    .await;
    assert!(add.ok, "{}", add.stderr);
    assert!(
        add.stdout
            .contains("Scheduled for 2026-12-21: 'waiting' comes off nest n1. Change c3."),
        "{}",
        add.stdout
    );
    let list = nestr(&home, &["scheduled", "list", "--status", "pending"]).await;
    assert!(list.ok, "{}", list.stderr);
    assert!(
        list.stdout.contains("c3") && list.stdout.contains("remove"),
        "{}",
        list.stdout
    );
    let mv = nestr(&home, &["scheduled", "move", "c3", "--at", "2026-12-28"]).await;
    assert!(mv.ok, "{}", mv.stderr);
    assert!(mv.stdout.contains("Moved to 2026-12-28"), "{}", mv.stdout);
}

#[tokio::test]
async fn scheduled_add_refuses_snooze_with_remove_before_any_request() {
    let server = MockServer::start().await;
    let home = profile_home(&server);
    let out = nestr(
        &home,
        &[
            "scheduled",
            "add",
            "n1",
            "--op",
            "remove",
            "--label",
            "now",
            "--at",
            "2026-12-21",
            "--snooze",
        ],
    )
    .await;
    assert!(!out.ok);
    assert!(
        out.stderr.contains("only works with --op add"),
        "{}",
        out.stderr
    );
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn scheduled_list_maps_each_flag_to_its_query_param() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/scheduled-changes"))
        .and(query_param("nestId", "n1"))
        .and(query_param("label", "waiting"))
        .and(query_param("status", "failed"))
        .and(query_param("before", "2027-01-01"))
        .respond_with(ok(json!([{
            "_id": "c4", "nestId": "n1", "op": "addLabel", "label": "waiting",
            "at": "2026-12-20T23:00:00.000Z", "status": "failed", "error": "No access"
        }])))
        .expect(1)
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(
        &home,
        &[
            "scheduled",
            "list",
            "--nest",
            "n1",
            "--label",
            "waiting",
            "--status",
            "failed",
            "--before",
            "2027-01-01",
        ],
    )
    .await;
    assert!(out.ok, "{}", out.stderr);
    // A failed change shows why it failed.
    assert!(
        out.stdout.contains("ERROR") && out.stdout.contains("No access"),
        "{}",
        out.stdout
    );
}

/// `change`, set for a time.
fn timed(id: &str, nest: &str, op: &str, label: &str, at: &str) -> Value {
    let mut c = change(id, nest, op, label);
    c["at"] = json!(at);
    c["hasTime"] = json!(true);
    c
}

/// The table line holding `needle`.
fn line<'a>(out: &'a str, needle: &str) -> &'a str {
    out.lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle}:\n{out}"))
}

#[tokio::test]
async fn snooze_sends_a_time_as_typed_and_says_the_moment() {
    // Without an offset, with Z, and with an offset: none is converted.
    for (typed, spoken) in [
        ("2026-12-21T15:00", "2026-12-21 at 15:00"),
        ("2026-12-21T14:00:00Z", "2026-12-21 at 14:00:00Z"),
        ("2026-12-21T15:00+01:00", "2026-12-21 at 15:00+01:00"),
    ] {
        let server = MockServer::start().await;
        let row = timed("c1", "n1", "addLabel", "now", "2026-12-21T14:00:00.000Z");
        Mock::given(method("POST"))
            .and(path("/api/users/me/scheduled-changes"))
            .and(body_json(json!({
                "nestId": "n1", "op": "addLabel", "label": "now", "at": typed, "snooze": true
            })))
            .respond_with(
                ResponseTemplate::new(201)
                    .set_body_json(json!({ "status": "success", "data": row })),
            )
            .expect(2)
            .mount(&server)
            .await;
        let home = profile_home(&server);
        let args = ["snooze", "n1", "--until", typed, "--label", "now"];
        let out = nestr(&home, &args).await;
        assert!(out.ok, "{}", out.stderr);
        let want = format!("comes back on {spoken} (2026-12-21T14:00:00.000Z). Change c1");
        assert!(out.stdout.contains(&want), "{}", out.stdout);

        let json_out = nestr(&home, &[&args[..], &["-o", "json"]].concat()).await;
        let v: Value = serde_json::from_str(&json_out.stdout).unwrap();
        assert_eq!(v, row);
    }
}

#[tokio::test]
async fn scheduled_add_and_move_send_a_time_as_typed() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/users/me/scheduled-changes"))
        .and(body_json(json!({
            "nestId": "n1", "op": "addLabel", "label": "now", "at": "2026-12-21T09:30"
        })))
        .respond_with(ok(timed(
            "c1",
            "n1",
            "addLabel",
            "now",
            "2026-12-21T08:30:00.000Z",
        )))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/users/me/scheduled-changes/c1"))
        .and(body_json(json!({ "at": "2026-12-22T16:00" })))
        .respond_with(ok(timed(
            "c1",
            "n1",
            "addLabel",
            "now",
            "2026-12-22T15:00:00.000Z",
        )))
        .expect(1)
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let add = nestr(
        &home,
        &[
            "scheduled",
            "add",
            "n1",
            "--op",
            "add",
            "--label",
            "now",
            "--at",
            "2026-12-21T09:30",
        ],
    )
    .await;
    assert!(add.ok, "{}", add.stderr);
    assert!(
        add.stdout.contains(
            "Scheduled for 2026-12-21 at 09:30 (2026-12-21T08:30:00.000Z): 'now' goes on nest n1."
        ),
        "{}",
        add.stdout
    );
    let mv = nestr(
        &home,
        &["scheduled", "move", "c1", "--at", "2026-12-22T16:00"],
    )
    .await;
    assert!(mv.ok, "{}", mv.stderr);
    assert!(
        mv.stdout
            .contains("Moved to 2026-12-22 at 16:00 (2026-12-22T15:00:00.000Z). Change c1."),
        "{}",
        mv.stdout
    );
}

#[tokio::test]
async fn scheduled_list_tells_a_time_from_a_day() {
    let server = MockServer::start().await;
    // The same instant each time: the start of a day (hasTime missing, then false), and
    // midnight chosen as a time.
    let mut explicit = change("cfalse", "n3", "addLabel", "now");
    explicit["hasTime"] = json!(false);
    let rows = json!([
        change("cday", "n1", "addLabel", "now"),
        explicit,
        timed("ctime", "n2", "addLabel", "now", "2026-12-20T23:00:00.000Z")
    ]);
    Mock::given(method("GET"))
        .and(path("/api/users/me/scheduled-changes"))
        .respond_with(ok(rows.clone()))
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(&home, &["scheduled", "list"]).await;
    assert!(out.ok, "{}", out.stderr);
    assert!(out.stdout.contains("SET FOR"), "{}", out.stdout);
    let words = |id| -> Vec<&str> { line(&out.stdout, id).split_whitespace().collect() };
    assert!(words("cday").contains(&"day"), "{}", out.stdout);
    assert!(words("cfalse").contains(&"day"), "{}", out.stdout);
    assert!(words("ctime").contains(&"time"), "{}", out.stdout);
    assert!(words("ctime").contains(&"2026-12-20T23:00:00.000Z"));

    let json_out = nestr(&home, &["scheduled", "list", "-o", "json"]).await;
    let v: Value = serde_json::from_str(&json_out.stdout).unwrap();
    assert_eq!(v, rows);
}

#[tokio::test]
async fn due_tells_a_snooze_to_a_time_from_one_to_a_day() {
    let server = MockServer::start().await;
    let rows = json!([
        { "_id": "d1", "title": "Report", "reason": "overdue", "date": "2026-12-10T23:59:59.000Z" },
        { "_id": "d2", "title": "Call", "reason": "snoozed", "date": "2026-12-20T23:00:00.000Z", "label": "now" },
        { "_id": "d3", "title": "Mail", "reason": "snoozed", "date": "2026-12-21T14:00:00.000Z", "label": "now", "hasTime": true },
        { "_id": "d4", "title": "Plan", "reason": "snoozed", "date": "2026-12-21T23:00:00.000Z", "label": "now", "hasTime": false }
    ]);
    Mock::given(method("GET"))
        .and(path("/api/users/me/due"))
        .respond_with(ok(rows.clone()))
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(&home, &["due"]).await;
    assert!(out.ok, "{}", out.stderr);
    let words = |id| -> Vec<&str> { line(&out.stdout, id).split_whitespace().collect() };
    assert!(words("d2").contains(&"day"), "{}", out.stdout);
    assert!(words("d3").contains(&"time"), "{}", out.stdout);
    assert!(words("d4").contains(&"day"), "{}", out.stdout);
    assert!(words("d3").contains(&"2026-12-21T14:00:00.000Z"));
    // A due date is neither, and a list without snoozes has no such column.
    assert!(!words("d1").contains(&"day") && !words("d1").contains(&"time"));
    let overdue = nestr(&home, &["due", "--reason", "overdue"]).await;
    assert!(!overdue.stdout.contains("SET FOR"), "{}", overdue.stdout);

    let json_out = nestr(&home, &["due", "-o", "json"]).await;
    let v: Value = serde_json::from_str(&json_out.stdout).unwrap();
    assert_eq!(v, rows);
}

#[tokio::test]
async fn an_impossible_time_is_refused_before_any_request() {
    let server = MockServer::start().await;
    let home = profile_home(&server);
    for args in [
        &["snooze", "n1", "--until", "2026-12-21T25:00"][..],
        &["scheduled", "move", "c1", "--at", "2026-02-30T10:00"],
        &[
            "scheduled",
            "add",
            "n1",
            "--op",
            "add",
            "--label",
            "now",
            "--at",
            "2026-12-21T23:60",
        ],
    ] {
        let out = nestr(&home, args).await;
        assert!(!out.ok);
        assert!(
            out.stderr.contains("is not a valid day or time"),
            "{}",
            out.stderr
        );
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

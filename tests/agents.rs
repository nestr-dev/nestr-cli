use nestr_cli::api_client::NestrClient;
use nestr_cli::commands::agents::{self, AgentMode};
use serde_json::json;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn list_unwraps_envelope() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/agents"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success",
            "data":[{"_id":"a1","profile":{"fullName":"Collab"},"bot":true,"assistant":false}]
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = agents::fetch_list(&client, "ws1").await.unwrap();
    assert_eq!(data[0]["_id"], "a1");
}

#[tokio::test]
async fn get_unwraps_envelope() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/agents/a1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success","data":{"_id":"a1","profile":{"fullName":"Collab"}}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = agents::fetch_get(&client, "ws1", "a1").await.unwrap();
    assert_eq!(data["profile"]["fullName"], "Collab");
}

#[test]
fn create_body_omits_unset_fields() {
    let body = agents::create_body("Collab".into(), None, false, None);
    assert_eq!(body, json!({"name":"Collab"}));
}

#[test]
fn create_body_assistant_sends_role_assignable_false() {
    let body = agents::create_body(
        "Helper".into(),
        Some("Careful with money".into()),
        true,
        Some(json!({"tokenTtlSeconds":300})),
    );
    assert_eq!(
        body,
        json!({
            "name":"Helper",
            "description":"Careful with money",
            "roleAssignable":false,
            "agentConfig":{"tokenTtlSeconds":300}
        })
    );
}

#[test]
fn parse_json_object_rejects_non_objects() {
    assert!(agents::parse_json_object("--config", "{\"a\":1}").is_ok());
    let err = agents::parse_json_object("--config", "[1]").unwrap_err();
    assert!(err.to_string().contains("--config"));
    assert!(agents::parse_json_object("--config", "not json").is_err());
}

#[tokio::test]
async fn create_posts_body_and_unwraps() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/workspaces/ws1/agents"))
        .and(body_json(json!({"name":"Collab","roleAssignable":false})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success","data":{"_id":"a9","profile":{"fullName":"Collab"},"bot":true}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = agents::create_body("Collab".into(), None, true, None);
    let data = agents::create_agent(&client, "ws1", &body).await.unwrap();
    assert_eq!(data["_id"], "a9");
}

#[tokio::test]
async fn run_sends_nest_and_message_and_returns_watch_url() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/workspaces/ws1/agents/a1/run"))
        .and(body_json(json!({"nestId":"n1","message":"draft the report"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success",
            "data":{"agentUserId":"a1","nestId":"n1","dispatched":true,"watchUrl":"https://app.test/n/n1"},
            "hints":[{"type":"watch","url":"https://app.test/n/n1"}]
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = agents::run_agent(&client, "ws1", "a1", "n1", Some("draft the report"))
        .await
        .unwrap();
    assert_eq!(data["dispatched"], true);
    assert_eq!(data["watchUrl"], "https://app.test/n/n1");
}

#[tokio::test]
async fn run_without_message_sends_only_nest() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/workspaces/ws1/agents/a1/run"))
        .and(body_json(json!({"nestId":"n1"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success","data":{"agentUserId":"a1","nestId":"n1","dispatched":true}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = agents::run_agent(&client, "ws1", "a1", "n1", None)
        .await
        .unwrap();
    assert_eq!(data["nestId"], "n1");
}

#[tokio::test]
async fn reach_unwraps_envelope() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/agents/a1/connectors"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success",
            "data":[{"connectionId":"c1","connectorName":"Xero","source":"role-connector",
                     "available":false,"reason":"no-credential"}]
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = agents::fetch_reach(&client, "ws1", "a1").await.unwrap();
    assert_eq!(data[0]["reason"], "no-credential");
}

#[tokio::test]
async fn mode_get_hits_nest_scoped_route() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/nests/n1/agents/a1/mode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success",
            "data":{"agentUserId":"a1","nestId":"n1","mode":"autonomous","recheck":"FREQ=DAILY",
                    "start":"2026-10-15T09:00:00.000Z","tzid":"Europe/Amsterdam",
                    "nextRunAt":"2026-10-16T07:00:00.000Z","source":"inherited"}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = agents::fetch_mode(&client, "n1", "a1").await.unwrap();
    assert_eq!(data["source"], "inherited");
    assert_eq!(data["recheck"], "FREQ=DAILY");
}

#[test]
fn mode_body_reactive_sends_mode_only() {
    let body = agents::mode_body(Some(AgentMode::Reactive), None, None, None, None).unwrap();
    assert_eq!(body, json!({"mode":"reactive"}));
}

#[test]
fn mode_body_reactive_rejects_a_cadence() {
    assert!(agents::mode_body(
        Some(AgentMode::Reactive),
        Some("FREQ=DAILY".into()),
        None,
        None,
        None
    )
    .is_err());
}

#[test]
fn mode_body_autonomous_requires_recheck() {
    assert!(agents::mode_body(Some(AgentMode::Autonomous), None, None, None, None).is_err());
}

#[test]
fn mode_body_autonomous_carries_cadence_start_and_tz() {
    let body = agents::mode_body(
        Some(AgentMode::Autonomous),
        Some("FREQ=WEEKLY;BYDAY=MO,WE,FR".into()),
        Some("2026-10-19T09:00:00".into()),
        Some("Europe/Amsterdam".into()),
        None,
    )
    .unwrap();
    assert_eq!(
        body,
        json!({
            "mode":"autonomous",
            "recheck":"FREQ=WEEKLY;BYDAY=MO,WE,FR",
            "start":"2026-10-19T09:00:00",
            "tzid":"Europe/Amsterdam"
        })
    );
}

#[test]
fn mode_body_clear_sends_null_mode() {
    let body = agents::clear_mode_body();
    assert_eq!(body, json!({"mode":null}));
}

#[tokio::test]
async fn set_mode_puts_body_and_returns_hints() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/nests/n1/agents/a1/mode"))
        .and(body_json(
            json!({"mode":"autonomous","recheck":"hourly"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success",
            "data":{"agentUserId":"a1","nestId":"n1","mode":"autonomous","recheck":"FREQ=HOURLY;INTERVAL=1",
                    "start":null,"tzid":null,"nextRunAt":null},
            "hints":[{"type":"agent_prefer_scheduled_task","severity":"info",
                      "label":"Prefer a repeating task for a recurring job."}]
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = agents::mode_body(
        Some(AgentMode::Autonomous),
        Some("hourly".into()),
        None,
        None,
        None,
    )
    .unwrap();
    let data = agents::set_mode(&client, "n1", "a1", &body).await.unwrap();
    assert_eq!(data["recheck"], "FREQ=HOURLY;INTERVAL=1");
    assert_eq!(
        client.notices()[0]["hints"][0]["label"],
        "Prefer a repeating task for a recurring job."
    );
}

#[tokio::test]
async fn clear_mode_returns_cleared() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/nests/n1/agents/a1/mode"))
        .and(body_json(json!({"mode":null})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success","data":{"agentUserId":"a1","nestId":"n1","cleared":true}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = agents::clear_mode_body();
    let data = agents::set_mode(&client, "n1", "a1", &body).await.unwrap();
    assert_eq!(data["cleared"], true);
    assert!(client.notices().is_empty());
}

#[tokio::test]
async fn api_key_run_surfaces_server_refusal() {
    // A workspace API key carries no user scope, and the run route refuses it.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/workspaces/ws1/agents/a1/run"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "status":"error",
            "message":"A user-scoped token is required to run an agent, so the run has a requester"
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    assert!(agents::run_agent(&client, "ws1", "a1", "n1", None)
        .await
        .is_err());
}

// --read-only must stop a write before any request: expect(0) fails the test if
// the PUT fires. An api-key file profile keeps client resolution off the network.
#[tokio::test]
async fn read_only_blocks_mode_set_and_clear_before_writing() {
    use nestr_cli::commands::GlobalArgs;
    use nestr_cli::config::{save_profile, AuthKind, CredentialStorage, Profile};

    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let tmp = tempfile::tempdir().unwrap();
    std::env::set_var("NESTR_HOME", tmp.path());
    let profile = Profile {
        auth: AuthKind::ApiKey,
        credential_storage: CredentialStorage::File,
        host: server.uri(),
        workspace_id: "ws".into(),
        api_key: Some("k".into()),
        oauth_client_id: None,
        oauth_token_url: None,
        oauth_authorize_url: None,
        oauth_tokens: None,
        client_instance_id: None,
        default_output_format: None,
    };
    save_profile("ro", &profile).unwrap();

    let g = GlobalArgs {
        profile: Some("ro".into()),
        read_only: true,
        yes: true,
        ..Default::default()
    };
    let set = agents::ModeCmd::Set {
        agent_id: "a1".into(),
        nest: "n1".into(),
        mode: None,
        recheck: None,
        start: None,
        tz: None,
        complexity: Some("easy".into()),
    };
    let clear = agents::ModeCmd::Clear {
        agent_id: "a1".into(),
        nest: "n1".into(),
    };
    for (cmd, name) in [(set, "agents mode set"), (clear, "agents mode clear")] {
        let err = agents::run(agents::AgentsCmd::Mode { cmd }, &g)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("read-only") && err.contains(name),
            "expected a read-only error for {name}, got: {err}"
        );
    }

    std::env::remove_var("NESTR_HOME");
}

fn no_changes() -> agents::AgentChanges {
    agents::AgentChanges {
        name: None,
        description: None,
        assistant: false,
        assignable: false,
        web_search: None,
        status: None,
        config: None,
    }
}

#[test]
fn update_body_sends_only_what_was_passed() {
    let changes = agents::AgentChanges {
        description: Some("Careful with money".into()),
        ..no_changes()
    };
    assert_eq!(
        agents::update_body(changes).unwrap(),
        json!({"description":"Careful with money"})
    );
}

#[test]
fn update_body_maps_every_flag() {
    let changes = agents::AgentChanges {
        name: Some("Collab".into()),
        description: Some("Calm".into()),
        assistant: true,
        web_search: Some(false),
        status: Some("paused".into()),
        config: Some("{\"tokenTtlSeconds\":300}".into()),
        ..no_changes()
    };
    assert_eq!(
        agents::update_body(changes).unwrap(),
        json!({
            "name":"Collab",
            "description":"Calm",
            "roleAssignable":false,
            "webSearch":false,
            "status":"paused",
            "agentConfig":{"tokenTtlSeconds":300}
        })
    );
}

#[test]
fn update_body_assignable_sends_role_assignable_true() {
    let changes = agents::AgentChanges {
        assignable: true,
        ..no_changes()
    };
    assert_eq!(
        agents::update_body(changes).unwrap(),
        json!({"roleAssignable":true})
    );
}

#[test]
fn update_body_refuses_an_empty_update() {
    let err = agents::update_body(no_changes()).unwrap_err();
    assert!(err.to_string().contains("Nothing to update"), "{err}");
}

#[test]
fn update_body_rejects_a_config_that_is_not_an_object() {
    let changes = agents::AgentChanges {
        config: Some("[1]".into()),
        ..no_changes()
    };
    let err = agents::update_body(changes).unwrap_err();
    assert!(err.to_string().contains("--config"), "{err}");
}

#[tokio::test]
async fn update_patches_agent_and_unwraps() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/workspaces/ws1/agents/a1"))
        .and(body_json(json!({"description":"Calm"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success","data":{"_id":"a1","profile":{"fullName":"Collab"}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = agents::update_agent(&client, "ws1", "a1", &json!({"description":"Calm"}))
        .await
        .unwrap();
    assert_eq!(data["_id"], "a1");
}

/// Run the real binary against the mock server with an api-key profile written into
/// its own temp dir, so it doesn't race the tests here that set NESTR_HOME.
fn run_cli(host: &str, args: &[&str]) -> std::process::Output {
    use nestr_cli::config::{config_dir_in, AuthKind, CredentialStorage, Profile};
    let tmp = tempfile::tempdir().unwrap();
    let profile = Profile {
        auth: AuthKind::ApiKey,
        credential_storage: CredentialStorage::File,
        host: host.into(),
        workspace_id: "ws".into(),
        api_key: Some("k".into()),
        oauth_client_id: None,
        oauth_token_url: None,
        oauth_authorize_url: None,
        oauth_tokens: None,
        client_instance_id: None,
        default_output_format: None,
    };
    let profiles = config_dir_in(Some(tmp.path().into())).join("profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(
        profiles.join("t.toml"),
        toml::to_string_pretty(&profile).unwrap(),
    )
    .unwrap();
    std::process::Command::new(env!("CARGO_BIN_EXE_nestr"))
        .args(["--profile", "t", "--yes"])
        .args(args)
        .env("NESTR_HOME", tmp.path())
        .env("NO_COLOR", "1")
        .env_remove("NESTR_API_KEY")
        .env_remove("NESTR_PROFILE")
        .env_remove("NESTR_HOST")
        .env_remove("NESTR_READ_ONLY")
        .env_remove("NESTR_AGENT_MODE")
        .output()
        .unwrap()
}

// An empty update is refused before any request: expect(0) fails the test if it fires.
#[tokio::test(flavor = "multi_thread")]
async fn update_with_no_flags_sends_nothing() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let out = run_cli(&server.uri(), &["agents", "update", "a1"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Nothing to update"), "stderr: {stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn update_sends_the_patch_and_prints_the_agent() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/api/workspaces/ws/agents/a1"))
        .and(body_json(json!({"status":"paused","webSearch":true})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success","data":{"_id":"a1","profile":{"fullName":"Collab"}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let out = run_cli(
        &server.uri(),
        &[
            "agents",
            "update",
            "a1",
            "--status",
            "paused",
            "--web-search",
        ],
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr: {stderr}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Collab"));
}

#[tokio::test(flavor = "multi_thread")]
async fn assistant_and_assignable_conflict() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let out = run_cli(
        &server.uri(),
        &["agents", "update", "a1", "--assistant", "--assignable"],
    );
    assert!(!out.status.success());
}

// ── agents usage ──

fn usage_fixture() -> serde_json::Value {
    let zero = json!({"aiTokens": 0, "inputLlmTokens": 0, "outputLlmTokens": 0, "runs": 0});
    json!({
        "month": "2026-11", "asOf": "2026-12-15T09:00:00.000Z", "daysElapsed": 30,
        "daysInMonth": 30, "perRoleCompleteFrom": "2026-11-03",
        "dataLag": "Usage is counted when a run finishes.",
        "roles": [
            {"roleId": "r1", "roleName": "Bookkeeper", "circleName": "Finance",
             "aiTokens": 1250, "inputLlmTokens": 400000, "outputLlmTokens": 9000, "runs": 12,
             "perDay": [{"date": "2026-11-01", "aiTokens": 50}]}
        ],
        "otherRoles": {"aiTokens": 300, "inputLlmTokens": 1, "outputLlmTokens": 1, "runs": 2},
        "noRole": zero,
        "beforeTracking": {"aiTokens": 20, "inputLlmTokens": 1, "outputLlmTokens": 1, "runs": 1},
        "workspaceTotal": {"aiTokens": 1570, "inputLlmTokens": 400002, "outputLlmTokens": 9002,
                           "runs": 15}
    })
}

#[tokio::test]
async fn usage_reads_one_month_for_one_role() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/ai-usage"))
        .and(wiremock::matchers::query_param("month", "2026-11"))
        .and(wiremock::matchers::query_param("roleId", "r1"))
        .and(wiremock::matchers::query_param_is_missing("mine"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"status": "success", "data": usage_fixture()})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let q = agents::UsageQuery {
        month: Some("2026-11".into()),
        role: Some("r1".into()),
        ..Default::default()
    };
    let data = agents::fetch_usage(&client, "ws1", &q).await.unwrap();
    assert_eq!(data["roles"][0]["roleId"], "r1");
    assert_eq!(data["workspaceTotal"]["aiTokens"], 1570);
}

#[tokio::test]
async fn usage_sends_no_params_by_default_and_mine_when_asked() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/ai-usage"))
        .and(wiremock::matchers::query_param_is_missing("month"))
        .and(wiremock::matchers::query_param_is_missing("roleId"))
        .and(wiremock::matchers::query_param("mine", "true"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"status": "success", "data": usage_fixture()})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let q = agents::UsageQuery {
        mine: true,
        ..Default::default()
    };
    agents::fetch_usage(&client, "ws1", &q).await.unwrap();
}

#[test]
fn usage_text_lists_roles_buckets_and_the_total() {
    let text = agents::usage_text(&usage_fixture());
    for want in [
        "2026-11",
        "Bookkeeper",
        "Finance",
        "1250",
        "Other roles",
        "Before tracking",
        "Workspace total",
        "1570",
        "2026-11-03",
        "counted when a run finishes",
    ] {
        assert!(text.contains(want), "missing {want}: {text}");
    }
    // A bucket with nothing in it is left out.
    assert!(!text.contains("No role"), "{text}");
}

#[test]
fn usage_month_must_be_yyyy_mm() {
    assert!(agents::parse_month("2026-11").is_ok());
    for bad in ["2026-13", "2026-1", "26-11", "2026/11", "2026-00"] {
        assert!(agents::parse_month(bad).is_err(), "{bad} should be refused");
    }
}

fn circle_usage_fixture() -> serde_json::Value {
    // Two roles, so no row has the same numbers as the circle total.
    let mut data = usage_fixture();
    data["roles"].as_array_mut().unwrap().push(json!({
        "roleId": "r2", "roleName": "Payer", "circleName": "Payments",
        "aiTokens": 250, "inputLlmTokens": 100000, "outputLlmTokens": 2000, "runs": 3,
        "perDay": [{"date": "2026-11-01", "aiTokens": 10}]
    }));
    data["otherRoles"]["aiTokens"] = json!(50);
    data["workspaceTotal"] = json!({
        "aiTokens": 1570, "inputLlmTokens": 500002, "outputLlmTokens": 11002, "runs": 18
    });
    data["circle"] = json!({
        "circleId": "c1", "circleName": "Finance", "aiTokens": 1500,
        "inputLlmTokens": 500000, "outputLlmTokens": 11000, "runs": 15,
        "shareOfWorkspace": 0.955,
        "perDay": [{"date": "2026-11-01", "aiTokens": 60}]
    });
    data
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_of_a_circle_shows_its_total_and_share() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/workspaces/ws/ai-usage"))
        .and(wiremock::matchers::query_param("circleId", "c1"))
        .and(wiremock::matchers::query_param_is_missing("roleId"))
        .and(wiremock::matchers::query_param_is_missing("mine"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"status": "success", "data": circle_usage_fixture()})),
        )
        .expect(2)
        .mount(&server)
        .await;
    let args = ["agents", "usage", "--circle", "c1"];

    let out = run_cli(&server.uri(), &args);
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let total = text.lines().find(|l| l.contains("Circle total")).unwrap();
    for want in ["Finance", "1500", "15", "500000", "11000"] {
        assert!(
            total.split_whitespace().any(|cell| cell == want),
            "missing {want}: {text}"
        );
    }
    assert!(
        text.contains("Finance used 95.5% of the workspace"),
        "{text}"
    );

    let out = run_cli(&server.uri(), &[&["-o", "json"], &args[..]].concat());
    assert!(out.status.success(), "{out:?}");
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data, circle_usage_fixture());
}

#[test]
fn usage_text_names_a_circle_without_a_name_by_its_id() {
    let mut data = circle_usage_fixture();
    data["circle"]["circleName"] = serde_json::Value::Null;
    let text = agents::usage_text(&data);
    let total = text.lines().find(|l| l.contains("Circle total")).unwrap();
    assert!(total.split_whitespace().any(|cell| cell == "c1"), "{text}");
    assert!(text.contains("\nc1 used 95.5% of the workspace"), "{text}");
}

#[test]
fn usage_text_without_a_circle_has_no_circle_row() {
    let text = agents::usage_text(&usage_fixture());
    assert!(!text.contains("Circle total"), "{text}");
    assert!(!text.contains('%'), "{text}");
}

// The server refuses a circle together with a role or mine, so neither is sent.
#[tokio::test(flavor = "multi_thread")]
async fn usage_circle_is_refused_with_role_or_mine() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    for extra in [&["--role", "r1"][..], &["--mine"][..]] {
        let args = [&["agents", "usage", "--circle", "c1"], extra].concat();
        assert!(!run_cli(&server.uri(), &args).status.success(), "{args:?}");
    }
    // An unset shell variable must not read as the whole workspace.
    let out = run_cli(&server.uri(), &["agents", "usage", "--circle", ""]);
    assert!(!out.status.success());
}

// ── agents mode: the complexity ceiling ──

#[test]
fn mode_body_carries_complexity_with_either_mode() {
    let hard = || Some("hard".to_string());
    assert_eq!(
        agents::mode_body(Some(AgentMode::Reactive), None, None, None, hard()).unwrap(),
        json!({"mode":"reactive","complexity":"hard"})
    );
    assert_eq!(
        agents::mode_body(
            Some(AgentMode::Autonomous),
            Some("daily".into()),
            None,
            None,
            hard()
        )
        .unwrap(),
        json!({"mode":"autonomous","recheck":"daily","complexity":"hard"})
    );
}

// The retired word is no longer offered, but what the user types still goes out.
#[test]
fn mode_body_leaves_the_cadence_to_the_server() {
    let body = agents::mode_body(
        Some(AgentMode::Autonomous),
        Some("continuous".into()),
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(body["recheck"], "continuous");
}

// auto is the only way to drop just the ceiling, so it has to go out as typed.
#[tokio::test(flavor = "multi_thread")]
async fn mode_set_complexity_alone_sends_only_the_ceiling() {
    for level in ["auto", "easy", "medium", "hard"] {
        let server = MockServer::start().await;
        let stored = json!({"agentUserId":"a1","nestId":"n1","complexity":level});
        Mock::given(method("PUT"))
            .and(path("/api/nests/n1/agents/a1/mode"))
            .and(body_json(json!({"complexity":level})))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"status": "success", "data": stored.clone()})),
            )
            .expect(2)
            .mount(&server)
            .await;
        let args = [
            &["agents", "mode", "set", "a1", "--nest", "n1"][..],
            &["--complexity", level],
        ]
        .concat();

        let out = run_cli(&server.uri(), &args);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("complexity: {level}\nThe mode and schedule are unchanged.\n")
        );

        let out = run_cli(&server.uri(), &[&["-o", "json"], &args[..]].concat());
        assert!(out.status.success(), "{out:?}");
        let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(data, stored);
    }
}

// Resolving the client can refresh an expired login. This profile can't be resolved at
// all, so a flag error proves the flags were checked first.
#[tokio::test]
async fn mode_set_checks_flags_before_resolving_the_client() {
    let g = nestr_cli::commands::GlobalArgs {
        profile: Some("a-profile-that-does-not-exist".into()),
        yes: true,
        ..Default::default()
    };
    let set =
        |start: Option<&str>, tz: Option<&str>, complexity: Option<&str>| agents::AgentsCmd::Mode {
            cmd: agents::ModeCmd::Set {
                agent_id: "a1".into(),
                nest: "n1".into(),
                mode: None,
                recheck: None,
                start: start.map(Into::into),
                tz: tz.map(Into::into),
                complexity: complexity.map(Into::into),
            },
        };
    let err = agents::run(set(None, None, None), &g).await.unwrap_err();
    assert!(err.to_string().contains("Nothing to set"), "{err}");
    for (start, tz) in [
        (Some("2026-10-19T09:00:00"), None),
        (None, Some("Europe/Amsterdam")),
    ] {
        let err = agents::run(set(start, tz, Some("easy")), &g)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("--mode autonomous"), "{err}");
    }
    // Valid flags get as far as the client, which this profile can't provide.
    let err = agents::run(set(None, None, Some("easy")), &g)
        .await
        .unwrap_err();
    assert!(!err.to_string().contains("--mode"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn mode_set_autonomous_sends_the_whole_schedule() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/api/nests/n1/agents/a1/mode"))
        .and(body_json(json!({
            "mode":"autonomous","recheck":"daily","start":"2026-10-19T09:00:00",
            "tzid":"Europe/Amsterdam","complexity":"medium"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success",
            "data":{"agentUserId":"a1","nestId":"n1","mode":"autonomous",
                    "recheck":"FREQ=DAILY;INTERVAL=1","start":"2026-10-19T07:00:00.000Z",
                    "tzid":"Europe/Amsterdam","nextRunAt":"2026-10-20T07:00:00.000Z",
                    "complexity":"medium"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let out = run_cli(
        &server.uri(),
        &[
            &["agents", "mode", "set", "a1", "--nest", "n1"][..],
            &["--mode", "autonomous", "--recheck", "daily"],
            &["--start", "2026-10-19T09:00:00", "--tz", "Europe/Amsterdam"],
            &["--complexity", "medium"],
        ]
        .concat(),
    );
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    for want in ["mode: autonomous", "FREQ=DAILY", "complexity: medium"] {
        assert!(text.contains(want), "missing {want}: {text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mode_get_shows_the_ceiling() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/nests/n1/agents/a1/mode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status":"success",
            "data":{"agentUserId":"a1","nestId":"n1","mode":"reactive","recheck":null,
                    "start":null,"tzid":null,"nextRunAt":null,"complexity":"medium",
                    "source":"default"}
        })))
        .mount(&server)
        .await;
    let out = run_cli(
        &server.uri(),
        &["agents", "mode", "get", "a1", "--nest", "n1"],
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "mode: reactive  (default)\ncomplexity: medium\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mode_set_refuses_what_it_cannot_set() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    for (extra, want) in [
        (&[][..], "Nothing to set"),
        (&["--recheck", "daily"][..], "--mode autonomous"),
        (
            &["--complexity", "easy", "--recheck", "daily"][..],
            "--mode autonomous",
        ),
        (
            &["--complexity", "easy", "--start", "2026-10-19T09:00:00"][..],
            "--mode autonomous",
        ),
        (
            &["--complexity", "easy", "--tz", "Europe/Amsterdam"][..],
            "--mode autonomous",
        ),
        (&["--mode", "autonomous"][..], "--recheck"),
        (&["--complexity", "extreme"][..], "medium"),
    ] {
        let args = [&["agents", "mode", "set", "a1", "--nest", "n1"], extra].concat();
        let out = run_cli(&server.uri(), &args);
        assert!(!out.status.success(), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(err.contains(want), "{args:?}: {err}");
    }
}

use nestr_cli::api_client::NestrClient;
use nestr_cli::commands::plan;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn today_unwraps_list() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/today"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status":"success","data":[{"_id":"t1","title":"Focus"}]
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = plan::fetch_today(&client).await.unwrap();
    assert_eq!(data[0]["_id"], "t1");
}

#[tokio::test]
async fn add_labels_now_on_each() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/nests/a/add_label/now"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status":"success","data":{"_id":"a"}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = plan::set_now(&client, "a", true).await.unwrap();
    assert_eq!(data["_id"], "a");
}

// ---- the binary -------------------------------------------------------------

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
    code: Option<i32>,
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
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

#[tokio::test]
async fn plan_today_mentions_what_is_due_on_stderr() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/today"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success", "dueOrOverdue": 3, "data": [{ "_id": "t1", "title": "Focus" }]
        })))
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(&home, &["plan", "today", "-o", "json"]).await;
    assert!(out.ok, "{}", out.stderr);
    let v: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(v[0]["_id"], "t1");
    assert!(
        out.stderr
            .contains("3 of your items are due today or overdue"),
        "{}",
        out.stderr
    );
}

/// Mount the bulk reorder, expecting `calls` requests with the ids as a bare array.
async fn mount_reorder(server: &MockServer, calls: u64) {
    Mock::given(method("PATCH"))
        .and(path("/api/users/me/today/reorder"))
        .and(body_json(serde_json::json!(["t2", "t1"])))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success", "data": [
                { "_id": "t2", "title": "Second task", "searchOrder": -2 },
                { "_id": "t1", "title": "First task", "searchOrder": -1 }
            ]
        })))
        .expect(calls)
        .mount(server)
        .await;
}

/// Mount the single move of `t1` to `position` of `t2`, expecting `calls` requests.
async fn mount_move(server: &MockServer, position: &str, calls: u64) {
    Mock::given(method("PATCH"))
        .and(path(format!(
            "/api/users/me/today/t1/reorder/{position}/t2"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success",
            "data": { "_id": "t1", "title": "First task", "searchOrder": 3 }
        })))
        .expect(calls)
        .mount(server)
        .await;
}

#[tokio::test]
async fn plan_reorder_sends_the_ids_and_prints_the_items_in_order() {
    let server = MockServer::start().await;
    mount_reorder(&server, 2).await;
    let home = profile_home(&server);

    let json = nestr(&home, &["plan", "reorder", "t2", "t1", "-o", "json"]).await;
    assert!(json.ok, "{}", json.stderr);
    let v: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(v[0]["_id"], "t2");
    assert_eq!(v[1]["_id"], "t1");
    assert_eq!(v[0]["searchOrder"], -2);

    let text = nestr(&home, &["plan", "reorder", "t2", "t1", "-o", "text"]).await;
    assert!(text.ok, "{}", text.stderr);
    let second = text.stdout.find("Second task").expect("lists t2");
    let first = text.stdout.find("First task").expect("lists t1");
    assert!(second < first, "{}", text.stdout);
}

#[tokio::test]
async fn plan_move_places_one_item_before_or_after_another() {
    for position in ["before", "after"] {
        let server = MockServer::start().await;
        mount_move(&server, position, 2).await;
        let home = profile_home(&server);

        let json = nestr(&home, &["plan", "move", "t1", position, "t2", "-o", "json"]).await;
        assert!(json.ok, "{}", json.stderr);
        let v: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
        assert_eq!(v["_id"], "t1");
        assert_eq!(v["searchOrder"], 3);

        let text = nestr(&home, &["plan", "move", "t1", position, "t2", "-o", "text"]).await;
        assert!(text.ok, "{}", text.stderr);
        assert!(text.stdout.contains("First task"), "{}", text.stdout);
    }
}

#[tokio::test]
async fn plan_reorder_and_move_are_blocked_in_read_only_mode() {
    let server = MockServer::start().await;
    mount_reorder(&server, 0).await;
    mount_move(&server, "after", 0).await;
    let home = profile_home(&server);
    for (args, action) in [
        (
            vec!["--read-only", "plan", "reorder", "t2", "t1"],
            "plan reorder",
        ),
        (
            vec!["--read-only", "plan", "move", "t1", "after", "t2"],
            "plan move",
        ),
    ] {
        let out = nestr(&home, &args).await;
        assert!(!out.ok);
        assert!(
            out.stderr
                .contains(&format!("'{action}' is blocked in read-only mode")),
            "{}",
            out.stderr
        );
    }
}

#[tokio::test]
async fn plan_move_rejects_another_position_before_any_request() {
    let server = MockServer::start().await;
    let home = profile_home(&server);
    let out = nestr(&home, &["plan", "move", "t1", "above", "t2"]).await;
    assert!(!out.ok);
    assert!(out.stderr.contains("before"), "{}", out.stderr);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn plan_reorder_without_ids_is_refused_before_any_request() {
    let server = MockServer::start().await;
    let home = profile_home(&server);
    let out = nestr(&home, &["plan", "reorder"]).await;
    assert!(!out.ok);
    assert!(out.stderr.contains("<IDS>"), "{}", out.stderr);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_workspace_api_key_is_told_these_lists_need_a_user() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
            "description":
                "You can only access your own user data on a single user scoped api key"
        })))
        .expect(2)
        .mount(&server)
        .await;
    let home = profile_home(&server);
    for args in [
        vec!["plan", "reorder", "t2", "t1", "-o", "json"],
        vec!["plan", "move", "t1", "after", "t2", "-o", "json"],
    ] {
        let out = nestr(&home, &args).await;
        assert_eq!(out.code, Some(1), "{}", out.stderr);
        assert!(out.stdout.is_empty(), "{}", out.stdout);
        // `auth login` refuses an API-key profile, so a key needs a new profile.
        for part in [
            "workspace API key: add a browser-login profile with `nestr profiles add`",
            "NESTR_API_KEY",
            "`nestr auth login <profile>`",
        ] {
            assert!(out.stderr.contains(part), "{part}: {}", out.stderr);
        }
    }
}

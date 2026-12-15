use nestr_cli::api_client::NestrClient;
use nestr_cli::commands::plan;
use wiremock::matchers::{method, path};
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

use nestr_cli::api_client::NestrClient;
use nestr_cli::commands::labels;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn list_workspace_labels() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/labels"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status":"success","data":[{"_id":"l1","title":"urgent"}]
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = labels::fetch_workspace(&client, "ws1", &[]).await.unwrap();
    assert_eq!(data[0]["_id"], "l1");
}

#[tokio::test]
async fn personal_create_posts_title() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/users/me/labels"))
        .and(wiremock::matchers::body_json(
            serde_json::json!({"title":"reading"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status":"success","data":{"_id":"u1:reading","title":"reading"}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = serde_json::json!({"title":"reading"});
    let data = labels::create_personal(&client, &body).await.unwrap();
    assert_eq!(data["title"], "reading");
}

fn opts(applies: &[&str], fields: Option<&str>) -> labels::UserLabelOpts {
    labels::UserLabelOpts {
        applies_to: applies.iter().map(|s| s.to_string()).collect(),
        user_fields: fields.map(String::from),
    }
}

#[tokio::test]
async fn create_posts_applicable_to_and_user_fields() {
    let server = MockServer::start().await;
    let expected = serde_json::json!({
        "title":"Legal rep",
        "applicableTo":["nests","users"],
        "userFields":[{"id":"url","code":"url","title":"Register","type":"url"}]
    });
    Mock::given(method("POST"))
        .and(path("/workspaces/ws1/labels"))
        .and(wiremock::matchers::body_json(expected.clone()))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status":"success","data":{"_id":"legal_rep","applicableTo":["nests","users"]}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let o = opts(
        &["nests", "users"],
        Some(r#"[{"id":"url","code":"url","title":"Register","type":"url"}]"#),
    );
    let body =
        labels::label_body(Some("Legal rep".into()), None, None, None, &o, false, false).unwrap();
    assert_eq!(body, expected);
    let data = labels::create_workspace(&client, "ws1", &body)
        .await
        .unwrap();
    assert_eq!(data["_id"], "legal_rep");
}

#[tokio::test]
async fn update_patches_and_null_resets() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/workspaces/ws1/labels/legal_rep"))
        .and(wiremock::matchers::body_json(
            serde_json::json!({"applicableTo":null,"userFields":null}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status":"success","data":{"_id":"legal_rep"}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = labels::label_body(None, None, None, None, &opts(&[], None), true, true).unwrap();
    let data = labels::update_workspace(&client, "ws1", "legal_rep", &body)
        .await
        .unwrap();
    assert_eq!(data["_id"], "legal_rep");
}

#[test]
fn user_fields_must_be_a_json_array() {
    assert!(labels::parse_user_fields(r#"{"id":"x"}"#).is_err());
    assert!(labels::parse_user_fields("nope").is_err());
    assert!(labels::parse_user_fields("[]").is_ok());
}

#[tokio::test]
async fn get_returns_applicable_to_and_user_fields() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/labels/legal_rep"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status":"success","data":{"_id":"legal_rep","applicableTo":["users"],
            "userFields":[{"id":"url","code":"url","type":"url"}]}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = labels::fetch_workspace_one(&client, "ws1", "legal_rep")
        .await
        .unwrap();
    assert_eq!(data["applicableTo"][0], "users");
    assert_eq!(data["userFields"][0]["code"], "url");
}

#[test]
fn null_list_fields_read_as_empty_instead_of_failing_the_row() {
    let label: nestr_cli::views::LabelView =
        serde_json::from_value(serde_json::json!({"_id": "legal_rep", "applicableTo": null}))
            .unwrap();
    assert!(label.applicable_to.is_empty());
    let user: nestr_cli::views::UserView =
        serde_json::from_value(serde_json::json!({"_id": "u1", "labels": null, "fields": null}))
            .unwrap();
    assert!(user.labels.is_empty() && user.fields.is_empty());
}

// POST stores the body as the label document, which keeps colour and icon under
// `properties`; a top-level `color` would be dropped. PATCH takes them as shortcuts.
#[tokio::test]
async fn create_nests_color_and_icon_under_properties() {
    let server = MockServer::start().await;
    let expected = serde_json::json!({
        "_id": "review",
        "title": "Review",
        "group": "flow",
        "properties": {"color": "#ff5733", "icon": "eye"}
    });
    Mock::given(method("POST"))
        .and(path("/workspaces/ws1/labels"))
        .and(wiremock::matchers::body_json(expected.clone()))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status":"success","data":{"_id":"review","title":"Review"}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = labels::create_body(
        "Review".into(),
        Some("review".into()),
        Some("#ff5733".into()),
        Some("eye".into()),
        Some("flow".into()),
        &opts(&[], None),
    )
    .unwrap();
    assert_eq!(body, expected);
    let data = labels::create_workspace(&client, "ws1", &body)
        .await
        .unwrap();
    assert_eq!(data["_id"], "review");
}

#[test]
fn create_without_color_or_icon_sends_no_properties() {
    let body =
        labels::create_body("Review".into(), None, None, None, None, &opts(&[], None)).unwrap();
    assert_eq!(body, serde_json::json!({"title": "Review"}));
}

#[test]
fn update_keeps_color_icon_shortcuts_and_sends_group() {
    let body = labels::label_body(
        None,
        Some("#00ff00".into()),
        Some("eye".into()),
        Some("flow".into()),
        &opts(&[], None),
        false,
        false,
    )
    .unwrap();
    assert_eq!(
        body,
        serde_json::json!({"color": "#00ff00", "icon": "eye", "group": "flow"})
    );
}

#[tokio::test]
async fn delete_workspace_label_returns_the_deleted_id() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/workspaces/ws1/labels/review"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status":"success","data":{"_id":"review","deleted":true}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = labels::delete_workspace(&client, "ws1", "review")
        .await
        .unwrap();
    assert_eq!(data["_id"], "review");
    assert_eq!(data["deleted"], true);
}

// A single-label read keeps colour and icon under `display`, not at the top level.
#[test]
fn label_view_reads_color_and_icon_from_display() {
    let label: nestr_cli::views::LabelView = serde_json::from_value(serde_json::json!({
        "_id": "review", "display": {"color": "#ff5733", "icon": "eye"}
    }))
    .unwrap();
    assert_eq!(label.shown_color(), "#ff5733");
    assert_eq!(label.shown_icon(), "eye");
    let flat: nestr_cli::views::LabelView =
        serde_json::from_value(serde_json::json!({"_id": "x", "color": "#000000"})).unwrap();
    assert_eq!(flat.shown_color(), "#000000");
    assert_eq!(flat.shown_icon(), "");
}

// --read-only must stop the delete before any request: expect(0) fails the test if
// the DELETE fires. An api-key file profile keeps client resolution off the network.
#[tokio::test]
async fn read_only_blocks_label_delete_before_writing() {
    use nestr_cli::commands::GlobalArgs;
    use nestr_cli::config::{save_profile, AuthKind, CredentialStorage, Profile};

    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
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
    let cmd = labels::LabelsCmd::Delete {
        label_id: "review".into(),
    };
    let err = labels::run(cmd, &g).await.unwrap_err();
    assert!(
        err.to_string().contains("read-only"),
        "expected a read-only error, got: {err}"
    );

    std::env::remove_var("NESTR_HOME");
}

// ---- label activity: GET /workspaces/:ws/labels/:labelId/activity (Nestr web
// 2026-12-03 and later), with an optional userId to narrow it to one member.

fn activity_entry() -> serde_json::Value {
    serde_json::json!({
        "_id": "a1",
        "date": "2026-11-07T10:00:00.000Z",
        "verb": "userLabel.fieldsUpdated",
        "label": "legal_rep",
        "subjectUserId": "member1",
        "actor": "tokens:t1:api",
        "apiTokenId": "t1",
        "before": {"fields": {"f-url": "a"}},
        "after": {"fields": {"f-url": "b"}}
    })
}

#[tokio::test]
async fn label_activity_reads_the_label_trail_without_a_user_filter() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/labels/legal_rep/activity"))
        .and(wiremock::matchers::query_param_is_missing("userId"))
        .and(wiremock::matchers::query_param_is_missing("limit"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success", "data": [activity_entry()]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = labels::fetch_activity(&client, "ws1", "legal_rep", None, None)
        .await
        .unwrap();
    assert_eq!(data[0]["verb"], "userLabel.fieldsUpdated");
    assert_eq!(data[0]["subjectUserId"], "member1");
}

#[tokio::test]
async fn label_activity_narrows_to_one_member_and_passes_limit() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/labels/legal_rep/activity"))
        .and(wiremock::matchers::query_param("userId", "member1"))
        .and(wiremock::matchers::query_param("limit", "5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success", "data": [activity_entry()]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = labels::fetch_activity(&client, "ws1", "legal_rep", Some("member1"), Some(5))
        .await
        .unwrap();
    assert_eq!(data.as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn label_activity_sends_a_qualified_label_id_short() {
    // `<ws>:legal_rep` is how a label is qualified with its workspace; the path takes it short.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/labels/legal_rep/activity"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success", "data": []
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let data = labels::fetch_activity(&client, "ws1", "ws1:legal_rep", None, None)
        .await
        .unwrap();
    assert_eq!(data, serde_json::json!([]));
}

#[tokio::test]
async fn label_activity_on_an_older_server_needs_a_newer_one() {
    // A Nestr server from before 2026-12-03 has no such route and answers the GET
    // with its web page.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/workspaces/ws1/labels/legal_rep/activity"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html")
                .set_body_string("<!DOCTYPE html><html><body>Nestr</body></html>"),
        )
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let e = labels::fetch_activity(&client, "ws1", "legal_rep", None, None)
        .await
        .unwrap_err();
    assert!(
        matches!(e, nestr_cli::error::NestrError::Unsupported { .. }),
        "{e}"
    );
    assert!(e.to_string().contains("newer Nestr server"), "{e}");
}

#[test]
fn label_activity_takes_a_label_and_an_optional_user() {
    use clap::Parser;
    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        cmd: labels::LabelsCmd,
    }
    let cli = Cli::try_parse_from([
        "nestr",
        "activity",
        "legal_rep",
        "--user",
        "member1",
        "--limit",
        "20",
    ])
    .unwrap();
    match cli.cmd {
        labels::LabelsCmd::Activity {
            label_id,
            user,
            limit,
        } => {
            assert_eq!(label_id, "legal_rep");
            assert_eq!(user.as_deref(), Some("member1"));
            assert_eq!(limit, Some(20));
        }
        _ => panic!("expected labels activity"),
    }
    assert!(Cli::try_parse_from(["nestr", "activity"]).is_err());
    assert!(Cli::try_parse_from(["nestr", "activity", "legal_rep", "--limit", "101"]).is_err());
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

fn ok(data: serde_json::Value) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_json(serde_json::json!({ "status": "success", "data": data }))
}

#[tokio::test]
async fn labels_personal_update_patches_only_what_was_given() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/api/users/me/labels/now"))
        .and(body_json(serde_json::json!({ "snoozable": false })))
        .respond_with(ok(
            serde_json::json!({ "_id": "now", "title": "Now", "snoozable": false }),
        ))
        .expect(1)
        .mount(&server)
        .await;
    let home = profile_home(&server);
    let out = nestr(
        &home,
        &[
            "labels",
            "personal",
            "update",
            "now",
            "--snoozable",
            "false",
        ],
    )
    .await;
    assert!(out.ok, "{}", out.stderr);
    assert!(out.stdout.contains("SNOOZABLE"), "{}", out.stdout);
    assert!(out.stdout.contains("no"), "{}", out.stdout);

    let empty = nestr(&home, &["labels", "personal", "update", "now"]).await;
    assert!(!empty.ok);
    assert!(
        empty.stderr.contains("nothing to change"),
        "{}",
        empty.stderr
    );
}

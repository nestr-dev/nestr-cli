//! Runs the binary against mock servers: what may reach the terminal, where a
//! credential may go, and which deletes ask first.
use serde_json::json;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Home(tempfile::TempDir, String);

/// A NESTR_HOME with one file-stored profile that belongs to `host`.
fn home(host: &str, credential: &str) -> Home {
    let dir = tempfile::tempdir().unwrap();
    let profiles = dir.path().join(".nestr/profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    let name = format!("hardening-test-{}", std::process::id());
    std::fs::write(
        profiles.join(format!("{name}.toml")),
        format!(
            "host = \"{host}\"\nworkspace_id = \"w1\"\ncredential_storage = \"file\"\n{credential}"
        ),
    )
    .unwrap();
    Home(dir, name)
}

const API_KEY: &str = "auth = \"api_key\"\napi_key = \"stored\"\n";
const OAUTH: &str =
    "auth = \"o_auth\"\n[oauth_tokens]\naccess_token = \"stored\"\nexpiry = 99999999999\n";

async fn nestr(home: &Home, args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_nestr"))
        .args(args)
        .env("NESTR_HOME", home.0.path())
        .env("NESTR_PROFILE", &home.1)
        .env_remove("NESTR_API_KEY")
        .env_remove("NESTR_HOST")
        .env_remove("NESTR_READ_ONLY")
        .envs(env.iter().copied())
        .output()
        .await
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn has_controls(s: &str) -> bool {
    s.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

const DIRTY: &str = "x\u{1b}[2J\u{9b}31m\u{7f}y";

#[tokio::test]
async fn server_text_reaches_the_terminal_without_control_characters() {
    let server = MockServer::start().await;
    let nest = json!({"_id": DIRTY, "title": DIRTY, "due": DIRTY, "start": DIRTY,
        "parentId": DIRTY, "labels": []});
    let status = json!({"status": "success", "warnings": [DIRTY], "data": {"status": DIRTY,
        "responses": [{"userId": DIRTY, "response": DIRTY, "votedAt": DIRTY}]}});
    let hook = json!({"_id": DIRTY, "url": DIRTY, "ancestorId": DIRTY, "createdAt": DIRTY});
    let user = json!({"_id": DIRTY, "username": DIRTY, "profile": {"fullName": DIRTY}});
    for (p, body) in [
        ("/api/nests/n1", nest),
        ("/api/nests/n1/tensions/t1/status", status),
        ("/api/workspaces/w1/webhooks/h1", hook),
        ("/api/users/me", user),
    ] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/api/nests/bad"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"message": DIRTY})))
        .mount(&server)
        .await;
    let home = home(&server.uri(), API_KEY);
    for cmd in [
        &["nests", "get", "n1"][..],
        &["tensions", "status", "n1", "t1"],
        &["webhooks", "get", "h1"],
        &["me"],
        &["nests", "get", "bad"],
    ] {
        for format in ["text", "json"] {
            let args = [cmd, &["-o", format]].concat();
            let (ok, out, err) = nestr(&home, &args, &[]).await;
            assert_eq!(ok, !cmd.contains(&"bad"), "{args:?}: {err}");
            assert!(!has_controls(&out), "{args:?} stdout: {out:?}");
            assert!(!has_controls(&err), "{args:?} stderr: {err:?}");
        }
    }
}

#[tokio::test]
async fn a_loopback_host_is_reached_directly_despite_a_proxy_setting() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"_id": "u1"})))
        .expect(1)
        .mount(&server)
        .await;
    let proxy = MockServer::start().await;
    let uri = proxy.uri();
    let home = home(&server.uri(), API_KEY);
    let env = [
        ("HTTP_PROXY", uri.as_str()),
        ("http_proxy", uri.as_str()),
        ("NO_PROXY", ""),
        ("no_proxy", ""),
    ];
    let (ok, _, err) = nestr(&home, &["me"], &env).await;
    assert!(ok, "{err}");
    assert!(proxy.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn logout_ends_the_profiles_own_session_not_the_env_keys() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/users/me/logout"))
        .and(header("Authorization", "Bearer stored"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "success"})))
        .expect(1)
        .mount(&server)
        .await;
    let home = home(&server.uri(), OAUTH);
    let args = ["auth", "logout", home.1.as_str(), "--yes"];
    let (ok, _, err) = nestr(&home, &args, &[("NESTR_API_KEY", "other")]).await;
    assert!(ok, "{err}");
    assert!(!err.contains("could not end the session"), "{err}");
}

#[tokio::test]
async fn logout_says_when_the_server_did_not_end_the_session() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let home = home(&server.uri(), OAUTH);
    let args = ["auth", "logout", home.1.as_str(), "--yes"];
    let (ok, _, err) = nestr(&home, &args, &[]).await;
    assert!(ok, "{err}");
    assert!(err.contains("could not end the session"), "{err}");
    let file = home
        .0
        .path()
        .join(format!(".nestr/profiles/{}.toml", home.1));
    assert!(!std::fs::read_to_string(file).unwrap().contains("stored"));
}

#[tokio::test]
async fn logout_is_quiet_when_there_is_no_session_left_to_end() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"})))
        .mount(&server)
        .await;
    let expired = "auth = \"o_auth\"\n[oauth_tokens]\naccess_token = \"a\"\nexpiry = 1\n";
    let dead_refresh = format!("{expired}refresh_token = \"r\"\n");
    for credential in [OAUTH, "auth = \"o_auth\"\n", expired, &dead_refresh] {
        let home = home(&server.uri(), credential);
        let args = ["auth", "logout", home.1.as_str(), "--yes"];
        let (ok, _, err) = nestr(&home, &args, &[]).await;
        assert!(ok && !err.contains("could not end"), "{err}");
    }
}

#[tokio::test]
async fn deleting_a_proposal_item_needs_confirmation() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/api/nests/n1/tensions/t1/parts/p1/children/c1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "success"})))
        .expect(1)
        .mount(&server)
        .await;
    let home = home(&server.uri(), API_KEY);
    let mut args = vec![
        "tensions", "parts", "children", "delete", "n1", "t1", "p1", "c1",
    ];
    let agent = [("CLAUDECODE", "1")];
    let (ok, _, err) = nestr(&home, &args, &agent).await;
    assert!(!ok && err.contains("--yes"), "{err}");
    args.push("--yes");
    let (ok, _, err) = nestr(&home, &args, &agent).await;
    assert!(ok, "{err}");
}

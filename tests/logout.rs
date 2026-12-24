//! `nestr auth logout` against a mock server: when it may say the session is over, when
//! it must warn, and that the local login goes either way.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use keyring::credential::{Credential, CredentialApi, CredentialBuilderApi};
use nestr_cli::oauth::unix_now_secs;
use serde_json::json;
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const WARNING: &str = "could not end the session on the server";

/// Answer the logout route for one bearer, `calls` times exactly.
async fn logout_route(server: &MockServer, bearer: &str, status: u16, calls: u64) {
    Mock::given(method("GET"))
        .and(path("/api/users/me/logout"))
        .and(header("Authorization", format!("Bearer {bearer}").as_str()))
        .respond_with(ResponseTemplate::new(status).set_body_json(json!({"message": "m"})))
        .expect(calls)
        .mount(server)
        .await;
}

/// Answer the refresh of `old-refresh`, `calls` times exactly.
async fn token_route(server: &MockServer, reply: ResponseTemplate, calls: u64) {
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("refresh_token=old-refresh"))
        .respond_with(reply)
        .expect(calls)
        .mount(server)
        .await;
}

fn new_pair() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "access_token": "new-access", "refresh_token": "new-refresh", "expires_in": 3600
    }))
}

fn oauth(expiry: u64, refresh: bool) -> String {
    let refresh = if refresh {
        "refresh_token = \"old-refresh\"\n"
    } else {
        ""
    };
    format!(
        "auth = \"o_auth\"\n[oauth_tokens]\naccess_token = \"old-access\"\nexpiry = {expiry}\n{refresh}"
    )
}

fn write_profile(home: &std::path::Path, name: &str, host: &str, storage: &str, rest: &str) {
    let profiles = home.join(".nestr/profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(
        profiles.join(format!("{name}.toml")),
        format!(
            "host = \"{host}\"\nworkspace_id = \"w1\"\ncredential_storage = \"{storage}\"\n{rest}"
        ),
    )
    .unwrap();
}

/// Log a file-stored profile out with the binary; returns stdout and stderr. Checks
/// what holds for every logout: it succeeds, the profile file keeps no credential, old
/// or new, none is printed, and stdout agrees with stderr about the outcome.
async fn logout(host: &str, credential: &str) -> (String, String) {
    let home = tempfile::tempdir().unwrap();
    let name = format!("logout-test-{}", std::process::id());
    write_profile(home.path(), &name, host, "file", credential);
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_nestr"))
        .args(["auth", "logout", &name, "--yes"])
        .env("NESTR_HOME", home.path())
        // Neither may play a part: logout is about the profile's own session.
        .env("NESTR_API_KEY", "env-key")
        .env("NESTR_HOST", "http://127.0.0.1:9")
        .env_remove("NESTR_READ_ONLY")
        .output()
        .await
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{stderr}");
    let file = home.path().join(format!(".nestr/profiles/{name}.toml"));
    let left = std::fs::read_to_string(file).unwrap();
    assert!(left.contains("workspace_id"), "{left}");
    // The failure messages leave the values out, as any log should.
    for value in [
        "old-access",
        "old-refresh",
        "new-access",
        "new-refresh",
        "old-key",
    ] {
        assert!(!left.contains(value), "a credential is still stored");
        assert!(
            !stdout.contains(value) && !stderr.contains(value),
            "a credential was printed"
        );
    }
    assert_eq!(
        stdout.contains("Logged out"),
        !stderr.contains(WARNING),
        "{stdout}{stderr}"
    );
    (stdout, stderr)
}

const LATER: u64 = 99_999_999_999;

#[tokio::test]
async fn a_live_session_ends_with_its_own_token() {
    let server = MockServer::start().await;
    logout_route(&server, "old-access", 200, 1).await;
    token_route(&server, new_pair(), 0).await;
    let (_, err) = logout(&server.uri(), &oauth(LATER, true)).await;
    assert!(!err.contains(WARNING), "{err}");
}

#[tokio::test]
async fn a_refused_access_token_is_refreshed_once_to_end_the_session() {
    let server = MockServer::start().await;
    logout_route(&server, "old-access", 401, 1).await;
    token_route(&server, new_pair(), 1).await;
    logout_route(&server, "new-access", 200, 1).await;
    let (_, err) = logout(&server.uri(), &oauth(LATER, true)).await;
    assert!(!err.contains(WARNING), "{err}");
}

#[tokio::test]
async fn a_refusal_after_the_refresh_warns_and_is_not_retried() {
    let server = MockServer::start().await;
    logout_route(&server, "old-access", 401, 1).await;
    token_route(&server, new_pair(), 1).await;
    logout_route(&server, "new-access", 401, 1).await;
    let (_, err) = logout(&server.uri(), &oauth(LATER, true)).await;
    assert!(err.contains(WARNING), "{err}");
    assert!(err.contains("nestr auth login"), "{err}");
}

#[tokio::test]
async fn a_dead_refresh_token_means_the_session_is_over() {
    let server = MockServer::start().await;
    logout_route(&server, "old-access", 401, 1).await;
    let dead = ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"}));
    token_route(&server, dead, 1).await;
    let (_, err) = logout(&server.uri(), &oauth(LATER, true)).await;
    assert!(!err.contains(WARNING), "{err}");
}

#[tokio::test]
async fn a_dead_refresh_token_is_recognised_behind_a_long_description() {
    let server = MockServer::start().await;
    logout_route(&server, "old-access", 401, 1).await;
    let body = format!(
        r#"{{"error_description": "{}", "error": "invalid_grant"}}"#,
        "long ".repeat(60)
    );
    let dead = ResponseTemplate::new(400).set_body_raw(body, "application/json");
    token_route(&server, dead, 1).await;
    let (_, err) = logout(&server.uri(), &oauth(1, true)).await;
    assert!(!err.contains(WARNING), "{err}");
}

#[tokio::test]
async fn a_refresh_that_fails_for_another_reason_warns() {
    // The second only names the code in its description, so it is not that code.
    for (status, body) in [
        (503, json!({"error": "server_error"})),
        (
            400,
            json!({"error": "invalid_client", "error_description": "not invalid_grant\u{1b}[2J"}),
        ),
    ] {
        let server = MockServer::start().await;
        logout_route(&server, "old-access", 401, 1).await;
        let reply = ResponseTemplate::new(status).set_body_json(body);
        token_route(&server, reply, 1).await;
        let (_, err) = logout(&server.uri(), &oauth(LATER, true)).await;
        assert!(err.contains(WARNING), "{err}");
        assert!(err.contains("refresh tokens may stay valid"), "{err}");
        assert!(!err.contains('\u{1b}'), "{err:?}");
    }
}

#[tokio::test]
async fn an_almost_expired_token_without_a_refresh_token_is_still_used() {
    // Accepted: over. Refused: it had ended already. Anything else: say so.
    for (status, warns) in [(200, false), (401, false), (503, true)] {
        let server = MockServer::start().await;
        logout_route(&server, "old-access", status, 1).await;
        let (_, err) = logout(&server.uri(), &oauth(unix_now_secs() + 10, false)).await;
        assert_eq!(err.contains(WARNING), warns, "{status}: {err}");
    }
}

#[tokio::test]
async fn an_api_key_profile_ends_with_its_own_key() {
    for (status, warns) in [(200, false), (401, false), (403, true)] {
        let server = MockServer::start().await;
        logout_route(&server, "old-key", status, 1).await;
        let (_, err) = logout(&server.uri(), "auth = \"api_key\"\napi_key = \"old-key\"\n").await;
        assert_eq!(err.contains(WARNING), warns, "{status}: {err}");
        assert_eq!(err.contains("API key may still be valid"), warns, "{err}");
    }
}

#[tokio::test]
async fn an_unreachable_server_still_clears_the_local_login() {
    // Port 9 (discard) has no listener.
    let (_, err) = logout("http://127.0.0.1:9", &oauth(LATER, true)).await;
    assert!(err.contains(WARNING), "{err}");
}

/// An in-memory keyring that records every write, so the test never touches the real one.
#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Entries>>);

/// The stored secrets by profile, and how many writes there were.
type Entries = (HashMap<String, Vec<u8>>, usize);

struct Slot(Memory, String);

impl CredentialBuilderApi for Memory {
    fn build(&self, _: Option<&str>, _: &str, user: &str) -> keyring::Result<Box<Credential>> {
        Ok(Box::new(Slot(self.clone(), user.into())))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl CredentialApi for Slot {
    fn set_secret(&self, secret: &[u8]) -> keyring::Result<()> {
        let mut store = self.0 .0.lock().unwrap();
        store.0.insert(self.1.clone(), secret.into());
        store.1 += 1;
        Ok(())
    }
    fn get_secret(&self) -> keyring::Result<Vec<u8>> {
        let store = self.0 .0.lock().unwrap();
        store.0.get(&self.1).cloned().ok_or(keyring::Error::NoEntry)
    }
    fn delete_credential(&self) -> keyring::Result<()> {
        let mut store = self.0 .0.lock().unwrap();
        store
            .0
            .remove(&self.1)
            .map(|_| ())
            .ok_or(keyring::Error::NoEntry)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Runs in this process, because the binary would open the real keyring. The other
/// tests here only start the binary, so the process-wide settings touch nothing else.
#[tokio::test]
async fn a_keyring_login_is_refreshed_ended_and_removed_without_a_new_write() {
    let server = MockServer::start().await;
    logout_route(&server, "old-access", 401, 1).await;
    token_route(&server, new_pair(), 1).await;
    logout_route(&server, "new-access", 200, 1).await;
    logout_route(&server, "old-key", 200, 1).await;

    let store = Memory::default();
    keyring::set_default_credential_builder(Box::new(store.clone()));
    let home = tempfile::tempdir().unwrap();
    std::env::set_var("NESTR_HOME", home.path());

    let tokens =
        json!({"access_token": "old-access", "refresh_token": "old-refresh", "expiry": LATER});
    for (name, auth, key, secret) in [
        ("kr-oauth", "o_auth", "oauth_tokens", tokens.to_string()),
        ("kr-key", "api_key", "api_key", "old-key".into()),
    ] {
        let auth = format!("auth = \"{auth}\"\n");
        write_profile(home.path(), name, &server.uri(), "os_store", &auth);
        let entry = json!({ key: secret }).to_string();
        store
            .0
            .lock()
            .unwrap()
            .0
            .insert(name.into(), entry.into_bytes());
        nestr_cli::commands::auth::run_logout(Some(name.into()), true)
            .await
            .unwrap();
        let file = home.path().join(format!(".nestr/profiles/{name}.toml"));
        let left = std::fs::read_to_string(file).unwrap();
        assert!(!left.contains("new-"), "{left}");
    }
    let store = store.0.lock().unwrap();
    assert!(store.0.is_empty(), "a credential stayed in the keyring");
    assert_eq!(store.1, 0, "logout wrote to the keyring");
}

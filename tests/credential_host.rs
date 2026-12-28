//! Runs the binary: a profile's stored credential goes to that profile's host only.
use serde_json::json;
use wiremock::matchers::{header, method};
use wiremock::{Mock, MockServer, ResponseTemplate};

const API_KEY: &str = "auth = \"api_key\"\napi_key = \"stored\"\n";
const OAUTH: &str =
    "auth = \"o_auth\"\n[oauth_tokens]\naccess_token = \"stored\"\nexpiry = 99999999999\n";

/// Run `nestr me --read-only` with one file-stored profile that belongs to `profile_host`.
async fn me(profile_host: &str, credential: &str, env: &[(&str, &str)]) -> (bool, String) {
    let profile = format!("credential_storage = \"file\"\n{credential}");
    run(profile_host, &profile, &["me", "--read-only"], env).await
}

async fn run(
    profile_host: &str,
    profile: &str,
    args: &[&str],
    env: &[(&str, &str)],
) -> (bool, String) {
    let name = format!("credential-host-test-{}", std::process::id());
    let home = tempfile::tempdir().unwrap();
    let profiles = home.path().join(".nestr/profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(
        profiles.join(format!("{name}.toml")),
        format!(
            "host = \"{profile_host}\"
workspace_id = \"w1\"
{profile}"
        ),
    )
    .unwrap();
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_nestr"))
        .args(args)
        .env("NESTR_HOME", home.path())
        .env("NESTR_PROFILE", &name)
        .env("NO_PROXY", "127.0.0.1")
        .env_remove("NESTR_API_KEY")
        .env_remove("NESTR_HOST")
        .envs(env.iter().copied())
        .output()
        .await
        .unwrap();
    (out.status.success(), String::from_utf8(out.stderr).unwrap())
}

/// A server that answers only requests carrying `bearer`.
async fn server(bearer: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(header("authorization", format!("Bearer {bearer}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"_id": "u1"})))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn another_host_gets_no_stored_credential() {
    for credential in [API_KEY, OAUTH] {
        let other = server("stored").await;
        let env = [("NESTR_HOST", &*other.uri())];
        let (ok, err) = me("https://profile-host.invalid", credential, &env).await;
        assert!(!ok && err.contains("is not sent there"), "{err}");
        assert!(other.received_requests().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn another_host_gets_an_explicit_key() {
    for credential in [API_KEY, OAUTH] {
        let other = server("explicit").await;
        let env = [("NESTR_HOST", &*other.uri()), ("NESTR_API_KEY", "explicit")];
        let (ok, err) = me("https://profile-host.invalid", credential, &env).await;
        assert!(ok, "{err}");
    }
}

#[tokio::test]
async fn another_port_or_scheme_is_another_host() {
    let server = server("stored").await;
    let port = server.address().port();
    for profile_host in [
        "http://127.0.0.1:1".to_string(),
        format!("https://127.0.0.1:{port}"),
    ] {
        for credential in [API_KEY, OAUTH] {
            let env = [("NESTR_HOST", &*server.uri())];
            let (ok, err) = me(&profile_host, credential, &env).await;
            assert!(!ok && err.contains("is not sent there"), "{err}");
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn the_flags_follow_the_same_rule() {
    let other = server("explicit").await;
    let uri = other.uri();
    let profile = format!("credential_storage = \"file\"\n{API_KEY}");
    let host = "https://profile-host.invalid";
    let (ok, err) = run(host, &profile, &["me", "--host", &uri], &[]).await;
    assert!(
        !ok && err.contains("NESTR_API_KEY") && err.contains("profiles add"),
        "{err}"
    );
    let args = ["me", "--host", &uri, "--api-key", "explicit"];
    let (ok, err) = run(host, &profile, &args, &[]).await;
    assert!(ok, "{err}");
    assert_eq!(other.received_requests().await.unwrap().len(), 1);
}

/// The refusal comes before the keyring is read, so this needs no keyring.
#[tokio::test]
async fn a_keyring_profile_follows_the_same_rule() {
    let other = server("stored").await;
    for auth in ["api_key", "o_auth"] {
        let profile = format!("credential_storage = \"os_store\"\nauth = \"{auth}\"\n");
        let env = [("NESTR_HOST", &*other.uri())];
        let (ok, err) = run("https://profile-host.invalid", &profile, &["me"], &env).await;
        assert!(!ok && err.contains("is not sent there"), "{err}");
    }
    assert!(other.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn naming_the_profiles_own_host_still_works() {
    for credential in [API_KEY, OAUTH] {
        let own = server("stored").await;
        let env = [("NESTR_HOST", &*format!("{}/", own.uri()))];
        let (ok, err) = me(&own.uri(), credential, &env).await;
        assert!(ok, "{err}");
    }
}

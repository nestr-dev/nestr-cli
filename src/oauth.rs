use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::seq::SliceRandom;
use rand::RngExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use crate::config::CredentialStorage;

/// Placeholder public client id. Replace once the `nestr-cli` OAuth client is
/// registered in Nestr; profiles may override per environment.
pub const DEFAULT_CLIENT_ID: &str = "nestr-cli";

const CLIENT_CONSUMER: &str = "nestr-cli";
const CALLBACK_PORTS: &[u16] = &[21783, 24861, 27654, 31847, 38129];
const SCOPES: &str = "user nest";
/// How long one connection to the callback port may take to send its request line,
/// and how long that line may be.
const CALLBACK_READ_TIMEOUT: Duration = Duration::from_secs(2);
const CALLBACK_MAX_LINE: u64 = 16 * 1024;

/// Raw token response from the token endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub id_token: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// Persisted token set (file TOML or keyring).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct StoredOAuthTokens {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    /// Unix timestamp (seconds) when the access token expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiry: Option<u64>,
}

impl StoredOAuthTokens {
    /// Valid if we have >30s of life left. Nestr tokens are opaque (not JWTs),
    /// so we rely solely on the stored expiry.
    pub fn is_valid(&self) -> bool {
        match self.expiry {
            Some(exp) => exp > unix_now_secs() + 30,
            None => false,
        }
    }
}

pub fn tokens_to_stored(t: &TokenResponse) -> StoredOAuthTokens {
    StoredOAuthTokens {
        access_token: t.access_token.clone(),
        refresh_token: t.refresh_token.clone(),
        id_token: t.id_token.clone(),
        expiry: t.expires_in.map(|s| unix_now_secs() + s),
    }
}

pub fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn generate_pkce() -> (String, String) {
    let mut rng = rand::rng();
    let verifier_bytes: [u8; 32] = rng.random();
    let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    let challenge = pkce_challenge(&verifier);
    (verifier, challenge)
}

/// S256 code challenge: base64url (no padding) of SHA-256(verifier), RFC 7636 §4.2.
fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn generate_state() -> String {
    let mut rng = rand::rng();
    let bytes: [u8; 32] = rng.random();
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Percent-encode a string for use as a query parameter value.
/// Uses RFC 3986 unreserved characters; space → %20 (not +).
fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
            }
        }
    }
    out
}

fn build_auth_url(
    authorize_url: &str,
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    state: &str,
    client_instance_id: &str,
) -> String {
    // Identify this install on the authorize request so a login here doesn't sign out
    // the same account's other installs. Servers that don't support these params
    // ignore them.
    format!(
        "{authorize_url}?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}&client_consumer={}&client_version={}&client_instance_id={}",
        pct_encode(client_id),
        pct_encode(redirect_uri),
        pct_encode(SCOPES),
        pct_encode(code_challenge),
        pct_encode(state),
        pct_encode(CLIENT_CONSUMER),
        pct_encode(env!("CARGO_PKG_VERSION")),
        pct_encode(client_instance_id),
    )
}

fn bind_callback_listener() -> Result<(TcpListener, u16)> {
    let mut ports = CALLBACK_PORTS.to_vec();
    ports.shuffle(&mut rand::rng());
    for port in ports {
        if let Ok(listener) = TcpListener::bind(format!("127.0.0.1:{port}")) {
            return Ok((listener, port));
        }
    }
    bail!("Could not bind any OAuth callback port (all in use).")
}

/// Wait for the browser to come back with this login's code. Anything else that
/// reaches the port (a browser's speculative connection, a page guessing at it) is
/// answered and ignored, so it can neither end the login nor hold it up.
fn wait_for_callback_blocking(listener: TcpListener, expected_state: String) -> Result<String> {
    loop {
        let (stream, _) = listener.accept()?;
        if let Some(code) = extract_and_respond(stream, &expected_state) {
            return Ok(code);
        }
    }
}

fn extract_and_respond(stream: TcpStream, expected_state: &str) -> Option<String> {
    stream.set_read_timeout(Some(CALLBACK_READ_TIMEOUT)).ok()?;
    let mut request_line = String::new();
    BufReader::new((&stream).take(CALLBACK_MAX_LINE))
        .read_line(&mut request_line)
        .ok()?;

    let path = request_line.split_whitespace().nth(1)?;
    let Some(query) = path.split('?').nth(1) else {
        send_http_response(&stream, 204, "");
        return None;
    };
    let params: std::collections::HashMap<String, String> =
        url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();

    let (code, returned_state) = match (params.get("code"), params.get("state")) {
        (Some(c), Some(s)) => (c.clone(), s.clone()),
        _ => {
            send_http_response(&stream, 204, "");
            return None;
        }
    };
    if returned_state != expected_state {
        send_http_response(&stream, 400, "State mismatch.");
        eprintln!("Ignored a login callback that doesn't belong to this login (state mismatch).");
        return None;
    }
    send_http_response(
        &stream,
        200,
        "<html><body><h2>Authentication successful</h2><p>You may close this tab.</p></body></html>",
    );
    Some(code)
}

fn send_http_response(mut stream: &TcpStream, status: u16, body: &str) {
    let status_text = match status {
        200 => "200 OK",
        204 => "204 No Content",
        400 => "400 Bad Request",
        _ => "200 OK",
    };
    let response = if body.is_empty() {
        format!("HTTP/1.1 {status_text}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    } else {
        format!(
            "HTTP/1.1 {status_text}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
    };
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// The token endpoint refused a request. `code` is the OAuth error code from the body
/// (RFC 6749 §5.2); the message is a short, cleaned excerpt that may not show it.
#[derive(Debug, thiserror::Error)]
#[error("Token endpoint failed ({status}){snippet}")]
struct TokenEndpointError {
    status: reqwest::StatusCode,
    code: Option<String>,
    snippet: String,
}

/// Whether a failed refresh means the refresh token itself is expired or revoked.
pub(crate) fn is_invalid_grant(e: &anyhow::Error) -> bool {
    e.downcast_ref::<TokenEndpointError>()
        .is_some_and(|e| e.code.as_deref() == Some("invalid_grant"))
}

async fn post_token_form(token_url: &str, form: &[(&str, &str)]) -> Result<TokenResponse> {
    // The token exchange / refresh POSTs the auth code or refresh token and receives
    // fresh tokens; refuse to do so over cleartext http to a non-loopback host
    // (SEC: non-https url). This covers both browser_login and refresh().
    crate::validation::require_secure_credential_url(token_url).map_err(anyhow::Error::msg)?;
    let client = crate::validation::client_builder_for(token_url)
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(60))
        // Don't follow redirects: a redirect from the (validated) token endpoint could
        // otherwise re-POST the auth code / refresh token to another host past the guard
        // above. Matches NestrClient's policy.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .context("building token client")?;
    let resp = client
        .post(token_url)
        .header("X-Client-Consumer", CLIENT_CONSUMER)
        .form(form)
        .send()
        .await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(String::from);
        let body = resp.text().await.unwrap_or_default();
        let code = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v["error"].as_str().map(String::from));
        return Err(TokenEndpointError {
            status,
            code,
            snippet: crate::error::body_snippet(content_type.as_deref(), &body),
        }
        .into());
    }
    resp.json::<TokenResponse>()
        .await
        .context("parsing token response")
}

/// Run the full browser PKCE login. Returns the raw token response.
pub async fn browser_login(
    authorize_url: &str,
    token_url: &str,
    client_id: &str,
    client_instance_id: &str,
) -> Result<TokenResponse> {
    // The browser is sent to authorize_url carrying the PKCE challenge + state, and the
    // code comes back the same way; refuse a non-loopback cleartext http login leg.
    crate::validation::require_secure_credential_url(authorize_url).map_err(anyhow::Error::msg)?;
    let (verifier, challenge) = generate_pkce();
    let state = generate_state();
    let (listener, port) = bind_callback_listener()?;
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let auth_url = build_auth_url(
        authorize_url,
        client_id,
        &redirect_uri,
        &challenge,
        &state,
        client_instance_id,
    );

    println!("Opening browser for authentication…");
    if open::that(&auth_url).is_err() {
        println!("Could not open a browser. Visit:\n  {auth_url}");
    }

    let code = tokio::time::timeout(
        Duration::from_secs(300),
        tokio::task::spawn_blocking(move || wait_for_callback_blocking(listener, state)),
    )
    .await
    .context("OAuth login timed out after 5 minutes")?
    .context("OAuth callback task failed")??;

    println!("Authorization code received; exchanging for tokens…");
    post_token_form(
        token_url,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", &code),
            ("redirect_uri", &redirect_uri),
            ("code_verifier", &verifier),
        ],
    )
    .await
}

/// Trade a refresh token for a new pair. Nothing is stored: that is up to the caller.
pub(crate) async fn refresh(
    token_url: &str,
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenResponse> {
    post_token_form(
        token_url,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", refresh_token),
        ],
    )
    .await
}

pub fn store_tokens_keyring(profile: &str, t: &TokenResponse) -> Result<()> {
    let stored = tokens_to_stored(t);
    let json = serde_json::to_string(&stored)?;
    crate::keyring_store::store_secret(profile, "oauth_tokens", &json)
}

/// Persist an already-built token set to the OS keyring.
pub(crate) fn store_stored_tokens_keyring(profile: &str, stored: &StoredOAuthTokens) -> Result<()> {
    let json = serde_json::to_string(stored)?;
    crate::keyring_store::store_secret(profile, "oauth_tokens", &json)
}

pub(crate) fn load_tokens_keyring(profile: &str) -> Result<Option<StoredOAuthTokens>> {
    match crate::keyring_store::get_secret(profile, "oauth_tokens")? {
        Some(json) => crate::keyring_store::parse_entry(profile, &json).map(Some),
        None => Ok(None),
    }
}

/// Return a usable bearer token, refreshing if expired. A refresh is persisted
/// before this returns; the refreshed set comes back as `Some` so the caller can
/// keep its in-memory profile in step.
pub async fn resolve_token(
    profile_name: &str,
    token_url: &str,
    client_id: &str,
    storage: CredentialStorage,
    file_tokens: Option<&StoredOAuthTokens>,
    host_overridden: bool,
) -> Result<(String, Option<StoredOAuthTokens>)> {
    let current: StoredOAuthTokens = match storage {
        CredentialStorage::OsStore => load_tokens_keyring(profile_name)?.ok_or_else(|| {
            anyhow::anyhow!("No OAuth session for '{profile_name}'. Run `nestr auth login`.")
        })?,
        CredentialStorage::File => file_tokens.cloned().ok_or_else(|| {
            anyhow::anyhow!("No OAuth session for '{profile_name}'. Run `nestr auth login`.")
        })?,
    };

    if current.is_valid() {
        return Ok((current.access_token, None));
    }
    if host_overridden {
        anyhow::bail!(
            "Cannot refresh OAuth tokens while --host/NESTR_HOST overrides the profile host; \
             use --api-key or a profile created for that host"
        );
    }
    let stored = refresh_serialized(
        profile_name,
        token_url,
        client_id,
        storage,
        &current.access_token,
    )
    .await?;
    Ok((stored.access_token.clone(), Some(stored)))
}

/// Refresh a profile's token pair with the profiles lock held across the token
/// POST, so concurrent `nestr` processes rotate it one at a time, and persist the
/// result before releasing the lock. Nestr revokes the old pair on every refresh,
/// so a refreshed pair that isn't stored leaves the profile logged out.
///
/// `stale_access` is the access token that just stopped working. If the store now
/// holds a different, unexpired one, another process refreshed first: that pair is
/// returned as is, since refreshing again with the old refresh token would fail.
async fn refresh_serialized(
    profile_name: &str,
    token_url: &str,
    client_id: &str,
    storage: CredentialStorage,
    stale_access: &str,
) -> Result<StoredOAuthTokens> {
    let _lock = crate::config::lock_profiles()?;
    let current = match storage {
        CredentialStorage::OsStore => load_tokens_keyring(profile_name)?,
        CredentialStorage::File => crate::config::load_profile(profile_name)?.oauth_tokens,
    }
    .ok_or_else(|| {
        anyhow::anyhow!("No OAuth session for '{profile_name}'. Run `nestr auth login`.")
    })?;
    if current.access_token != stale_access && current.is_valid() {
        return Ok(current);
    }
    let refresh_token = current.refresh_token.ok_or_else(|| {
        anyhow::anyhow!("OAuth session expired for '{profile_name}'. Run `nestr auth login`.")
    })?;

    let refreshed = refresh(token_url, client_id, &refresh_token).await?;
    let mut stored = tokens_to_stored(&refreshed);
    // RFC 6749 §6: a refresh response MAY omit refresh_token, meaning "keep the old one".
    if stored.refresh_token.is_none() {
        stored.refresh_token = Some(refresh_token);
    }
    match storage {
        CredentialStorage::OsStore => store_stored_tokens_keyring(profile_name, &stored)?,
        CredentialStorage::File => {
            crate::config::write_profile_oauth_tokens_locked(profile_name, &stored)?
        }
    }
    Ok(stored)
}

/// Read the current refresh token for a profile, from whichever store it uses.
pub fn current_refresh_token(
    profile_name: &str,
    storage: CredentialStorage,
    file_tokens: Option<&StoredOAuthTokens>,
) -> anyhow::Result<Option<String>> {
    let tokens = match storage {
        CredentialStorage::OsStore => load_tokens_keyring(profile_name)?,
        CredentialStorage::File => file_tokens.cloned(),
    };
    Ok(tokens.and_then(|t| t.refresh_token))
}

/// Carries everything the client needs to refresh-and-persist on a 401. The token
/// pair itself is read from the profile's store at refresh time, never cached here,
/// so a rotation by another process is picked up.
#[derive(Debug, Clone)]
pub struct ReactiveRefresh {
    token_url: String,
    client_id: String,
    profile_name: String,
    storage: CredentialStorage,
    /// Queues refreshes from clones in this process; other processes queue on the
    /// profiles lock.
    gate: Arc<Mutex<()>>,
}

impl ReactiveRefresh {
    pub fn new(
        token_url: String,
        client_id: String,
        profile_name: String,
        storage: CredentialStorage,
    ) -> Self {
        Self {
            token_url,
            client_id,
            profile_name,
            storage,
            gate: Arc::default(),
        }
    }

    /// Replace `stale_access` (the bearer the server just rejected) with a live
    /// access token: refreshed and persisted, or the one another refresh already stored.
    pub async fn perform(&self, stale_access: &str) -> anyhow::Result<String> {
        let _gate = self.gate.lock().await;
        let stored = refresh_serialized(
            &self.profile_name,
            &self.token_url,
            &self.client_id,
            self.storage,
            stale_access,
        )
        .await?;
        Ok(stored.access_token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use sha2::{Digest, Sha256};

    #[test]
    fn challenge_is_s256_of_verifier() {
        let (verifier, challenge) = generate_pkce();
        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        assert_eq!(challenge, expected);
        assert!(!verifier.is_empty());
    }

    #[test]
    fn challenge_matches_rfc7636_appendix_b() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn auth_url_contains_required_params() {
        let url = build_auth_url(
            "https://app.nestr.io/dialog/oauth",
            "nestr-cli",
            "http://127.0.0.1:21783/callback",
            "CHALLENGE",
            "STATE",
            "INSTANCE",
        );
        assert!(url.starts_with("https://app.nestr.io/dialog/oauth?"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("client_id=nestr-cli"));
        assert!(url.contains("code_challenge=CHALLENGE"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=STATE"));
        assert!(url.contains("scope=user%20nest"));
    }

    #[test]
    fn auth_url_identifies_the_client_install() {
        let url = build_auth_url(
            "https://app.nestr.io/dialog/oauth",
            "nestr-cli",
            "http://127.0.0.1:21783/callback",
            "CHALLENGE",
            "STATE",
            "3f2b8c1e-9d4a-4e7b-8a6c-0b1d2e3f4a5b",
        );
        assert!(url.contains("&client_consumer=nestr-cli"));
        assert!(url.contains(&format!("&client_version={}", env!("CARGO_PKG_VERSION"))));
        assert!(url.contains("&client_instance_id=3f2b8c1e-9d4a-4e7b-8a6c-0b1d2e3f4a5b"));
    }

    #[test]
    fn auth_url_percent_encodes_instance_id() {
        let url = build_auth_url(
            "https://x/a",
            "c",
            "http://127.0.0.1:1/cb",
            "C",
            "S",
            "a b&c",
        );
        assert!(url.contains("&client_instance_id=a%20b%26c"));
    }

    #[tokio::test]
    async fn resolve_token_refuses_refresh_under_host_override() {
        let expired = StoredOAuthTokens {
            access_token: "old".into(),
            refresh_token: Some("r".into()),
            id_token: None,
            expiry: Some(0),
        };
        let err = resolve_token(
            "p",
            "https://override.example/oauth/token",
            "client",
            CredentialStorage::File,
            Some(&expired),
            true, // host_overridden
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("overrides the profile host"));
    }

    #[tokio::test]
    async fn resolve_token_allows_valid_token_under_host_override() {
        let valid = StoredOAuthTokens {
            access_token: "valid_tok".into(),
            refresh_token: Some("r".into()),
            id_token: None,
            expiry: Some(unix_now_secs() + 3600),
        };
        let (tok, refreshed) = resolve_token(
            "p",
            "https://override.example/oauth/token",
            "client",
            CredentialStorage::File,
            Some(&valid),
            true, // host_overridden — a still-valid token needs no refresh, so OK
        )
        .await
        .unwrap();
        assert_eq!(tok, "valid_tok");
        assert!(refreshed.is_none());
    }

    #[test]
    fn stored_tokens_validity_uses_expiry() {
        let now = unix_now_secs();
        let valid = StoredOAuthTokens {
            access_token: "t".into(),
            refresh_token: None,
            id_token: None,
            expiry: Some(now + 600),
        };
        let expired = StoredOAuthTokens {
            access_token: "t".into(),
            refresh_token: None,
            id_token: None,
            expiry: Some(now.saturating_sub(10)),
        };
        assert!(valid.is_valid());
        assert!(!expired.is_valid());
    }

    #[test]
    fn callback_ignores_strays_and_still_takes_the_real_code() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(wait_for_callback_blocking(listener, "right".into()));
        });
        // Opened and closed without a request, then one left open and silent.
        drop(TcpStream::connect(addr).unwrap());
        let _silent = TcpStream::connect(addr).unwrap();
        for query in ["code=forged&state=wrong", "code=real&state=right"] {
            let mut s = TcpStream::connect(addr).unwrap();
            write!(s, "GET /callback?{query} HTTP/1.1\r\n\r\n").unwrap();
        }
        let code = rx
            .recv_timeout(Duration::from_secs(20))
            .expect("a stray connection must not hold up the login")
            .expect("a stray connection must not end the login");
        assert_eq!(code, "real");
    }

    #[tokio::test]
    async fn token_endpoint_error_is_cleaned_for_the_terminal() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .respond_with(
                wiremock::ResponseTemplate::new(400)
                    .set_body_string("invalid_grant\u{1b}]0;x\u{07}\u{9b}31m"),
            )
            .mount(&server)
            .await;
        let err = post_token_form(&server.uri(), &[]).await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "Token endpoint failed (400 Bad Request): invalid_grant"
        );
    }
}

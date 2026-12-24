use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::{header, Client, Method, StatusCode};
use rustls;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::RwLock;

use crate::config::OutputFormat;
use crate::error::{
    body_excerpt, extract_error_detail, is_web_page, non_json, opens_with_tag, NestrError, Result,
    REPLY_EMPTY_405, REPLY_WEB_PAGE,
};
use crate::notices;
use crate::oauth::ReactiveRefresh;

const CLIENT_CONSUMER: &str = "nestr-cli";

/// Defensively unwrap Nestr's `{status, data, meta?, links?}` envelope.
/// Only unwraps when `data` sits alongside an envelope sibling (`status`/`meta`/`links`);
/// otherwise returns the value untouched. Call per-endpoint — never blindly on `/users/me`.
pub fn unwrap_data(v: Value) -> (Value, Option<Value>, Option<Value>) {
    if let Value::Object(mut map) = v {
        let wrapped = map.contains_key("data")
            && (map.contains_key("status")
                || map.contains_key("meta")
                || map.contains_key("links"));
        if wrapped {
            let data = map.remove("data").unwrap_or(Value::Null);
            let meta = map.remove("meta");
            let links = map.remove("links");
            return (data, meta, links);
        }
        return (Value::Object(map), None, None);
    }
    (v, None, None)
}

/// The API refuses every write from a read-only API key with one 403 message
/// (`restivus.js`, the read-only gate). Recognise it so the error says what to do
/// instead of suggesting the token or its scopes are wrong.
fn read_only_key_error(body: &str) -> Option<NestrError> {
    let msg = extract_error_detail(body)?;
    msg.contains("API key is read-only").then(|| {
        NestrError::Permission(
            "this API key is read-only, so Nestr refused the write. Use a key without the \
             read-only setting to make changes, or pass --read-only (NESTR_READ_ONLY=1) to have \
             the CLI stop before attempting writes."
                .into(),
        )
    })
}

/// Nestr answers 403 "only available for single user scoped access" on the routes
/// about the caller's own account (`users/me/...`) when the token's grant doesn't
/// name the user, e.g. a grant for a workspace only. The token is fine; a refresh
/// keeps the same grant, so say what the grant lacks instead.
/// A credential that names no user at all, such as a workspace API key, is refused
/// earlier with its own message ("... on a single user scoped api key"). The way out
/// differs: `auth login` refuses an API-key profile, and a key passed by flag or
/// environment wins over a login.
/// `body` is matched too: `msg` may be a shortened excerpt of a plain-text body.
fn user_scope_error(msg: &str, body: &str) -> Option<NestrError> {
    const NO_USER: &str = "single user scoped api key";
    if msg.contains(NO_USER) || body.contains(NO_USER) {
        return Some(NestrError::Permission(format!(
            "{msg}. This command needs your own user account. With a workspace API key: add \
             a browser-login profile with `nestr profiles add`, use it with `--profile \
             <name>`, and drop --api-key / NESTR_API_KEY, which override it. With a login \
             that covers only a workspace: run `nestr auth login <profile>` and grant access \
             to your own user account."
        )));
    }
    const PHRASE: &str = "single user scoped access";
    (msg.contains(PHRASE) || body.contains(PHRASE)).then(|| {
        NestrError::Permission(format!(
            "{msg}. This login's grant covers a workspace, not your own user account, \
             and this command needs your own user account. Run `nestr auth login` and grant \
             access to your own user account."
        ))
    })
}

/// The 401 text once the bearer is dead for good: no refresh possible, the refresh
/// failed, or the refreshed token was rejected too.
fn session_rejected(oauth: bool, detail: &str) -> NestrError {
    NestrError::Auth(if oauth {
        format!(
            "the OAuth session is expired or revoked ({detail}). \
             Run `nestr auth login` to sign in again."
        )
    } else {
        format!(
            "Nestr rejected the credentials ({detail}): the API key or OAuth session \
             is invalid, expired or revoked. Check the API key, or run `nestr auth login` \
             for an OAuth profile."
        )
    })
}

/// Reject path traversal, query/fragment injection, and out-of-alphabet segments
/// in an API request path, and empty segments: an id left empty (an unset shell
/// variable, say) would shorten the path to the parent's route. Every request flows
/// through `request_text`, and IDs are interpolated into `path` by callers, so this single chokepoint stops a crafted
/// ID (e.g. one copied by an agent from attacker-authored API content) from
/// retargeting the request to a different route, injecting a query, or escaping
/// via `..`. Allowed per segment: ASCII alphanumerics plus `_`, `-`, and `,`
/// (comma for the multi-id `/nests/{ids}` route). Query params are added separately
/// via reqwest `.query()`, never here. (SEC-2, SEC-16)
fn validate_path(path: &str) -> Result<()> {
    for seg in path.strip_prefix('/').unwrap_or(path).split('/') {
        if seg.is_empty() {
            return Err(NestrError::Validation(format!(
                "empty id in request path '{path}'"
            )));
        }
        if seg == "." || seg == ".." {
            return Err(NestrError::Validation(format!(
                "illegal path segment '{seg}' in request path '{path}'"
            )));
        }
        if !seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b','))
        {
            return Err(NestrError::Validation(format!(
                "illegal characters in id/path segment '{seg}' (request path '{path}')"
            )));
        }
    }
    Ok(())
}

/// A checked reply: its status, content type and body text.
struct Reply {
    status: u16,
    content_type: Option<String>,
    body: String,
}

fn content_type_of(resp: &reqwest::Response) -> Option<String> {
    resp.headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(String::from)
}

/// Thin reqwest wrapper. The bearer lives in a shared cell so a reactive refresh
/// can swap it mid-flight; consumer + content-type headers are baked in.
#[derive(Clone)]
pub struct NestrClient {
    inner: Client,
    api_base: String,
    auth: Arc<RwLock<String>>,
    refresh: Option<ReactiveRefresh>,
    /// Every response's notices (see `notices`), shared across clones.
    notices: Arc<Mutex<Vec<serde_json::Map<String, Value>>>>,
    /// When set, notices also go to stderr as they arrive, in this format.
    print_notices: Option<OutputFormat>,
}

impl NestrClient {
    /// No reactive refresh (API-key profiles, tests).
    pub fn new(api_base: impl Into<String>, bearer: &str) -> Result<Self> {
        Self::with_refresh(api_base, bearer, None)
    }

    /// With an optional reactive-refresh context (OAuth profiles).
    pub fn with_refresh(
        api_base: impl Into<String>,
        bearer: &str,
        refresh: Option<ReactiveRefresh>,
    ) -> Result<Self> {
        // Refuse to build a client that would send the bearer token over a
        // non-confidential channel. This single construction chokepoint covers every
        // request `send` makes (SEC: cleartext transmission). Loopback http stays
        // allowed for local dev.
        let api_base = api_base.into();
        crate::validation::require_secure_credential_url(&api_base)
            .map_err(NestrError::Validation)?;
        let mut headers = header::HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("application/json"),
        );
        headers.insert(
            "X-Client-Consumer",
            header::HeaderValue::from_static(CLIENT_CONSUMER),
        );
        // Tells the API an agent, not a person, is driving the CLI, so usage
        // reports can tell the two apart. A fixed name from a short list.
        if let Some(agent) = crate::safety::agent_name() {
            headers.insert("X-Client-Agent", header::HeaderValue::from_static(agent));
        }
        // Ring provider: no post-quantum key exchange, and since rustls 0.23.48 it offers P-384 before X25519; moving to aws-lc-rs is a later option.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let inner = crate::validation::client_builder_for(&api_base)
            .default_headers(headers)
            .user_agent(concat!("nestr-cli/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            inner,
            api_base,
            auth: Arc::new(RwLock::new(bearer.to_string())),
            refresh,
            notices: Arc::default(),
            print_notices: None,
        })
    }

    /// Print each response's notices to stderr as it arrives. Commands get this
    /// from `resolve_client`; tests leave it off and read `notices()` instead.
    pub fn print_notices(mut self, output: OutputFormat) -> Self {
        self.print_notices = Some(output);
        self
    }

    /// A copy that collects notices without printing them, for a request the CLI makes
    /// for itself.
    pub fn quiet(&self) -> Self {
        Self {
            print_notices: None,
            ..self.clone()
        }
    }

    /// The notices collected so far, one map per response that carried any.
    pub fn notices(&self) -> Vec<serde_json::Map<String, Value>> {
        self.notices.lock().map(|n| n.clone()).unwrap_or_default()
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str, params: &[(&str, &str)]) -> Result<T> {
        self.request(Method::GET, path, params, None).await
    }

    pub async fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        self.request(Method::POST, path, &[], Some(body)).await
    }

    pub async fn patch<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        self.request(Method::PATCH, path, &[], Some(body)).await
    }

    pub async fn put<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        self.request(Method::PUT, path, &[], Some(body)).await
    }

    pub async fn delete<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.request(Method::DELETE, path, &[], None).await
    }

    /// DELETE with query params (e.g. `scope=following` on an occurrence).
    pub async fn delete_with_params<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, &str)],
    ) -> Result<T> {
        self.request(Method::DELETE, path, params, None).await
    }

    /// DELETE with a JSON body (e.g. propose-delete sends `{_id}`).
    pub async fn delete_body<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        self.request(Method::DELETE, path, &[], Some(body)).await
    }

    /// Send a request (with one 401-refresh-retry) and return the checked reply.
    async fn request_text(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<Reply> {
        validate_path(path)?;
        let url = format!("{}{path}", self.api_base);
        // The bearer this request goes out with, so a 401 names the token that
        // was actually rejected even if a clone swaps the shared cell meanwhile.
        let sent_with = self.auth.read().await.clone();
        let resp = self.send(&method, &url, query, body, &sent_with).await?;
        // Nestr answers 401 when it doesn't accept the bearer (expired, revoked) and
        // 403 when it accepts it but refuses the request (rights, grant scope, the
        // read-only gate). Only a 401 is worth a refresh: a refreshed token carries the
        // same grant, and Nestr revokes the old pair on every refresh.
        let resp = match (resp.status(), &self.refresh) {
            (StatusCode::UNAUTHORIZED, Some(r)) => {
                let new_token = r
                    .perform(&sent_with)
                    .await
                    .map_err(|e| session_rejected(true, &format!("token refresh failed: {e}")))?;
                *self.auth.write().await = new_token.clone();
                self.send(&method, &url, query, body, &new_token).await?
            }
            _ => resp,
        };
        self.checked_text(resp, &method, path).await
    }

    async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<T> {
        let reply = self.request_text(method, path, query, body).await?;
        let value = self.parse_with_notices(&reply)?;
        Ok(serde_json::from_value(value)?)
    }

    /// Parse a checked body as JSON and collect (and maybe print) its notices.
    /// A body that isn't JSON is an error naming the status and content type.
    fn parse_with_notices(&self, reply: &Reply) -> Result<Value> {
        let text = reply.body.as_str();
        let json = if text.trim().is_empty() { "{}" } else { text };
        let value: Value = serde_json::from_str(json)
            .map_err(|_| non_json(reply.status, reply.content_type.as_deref(), text))?;
        if let Some(n) = notices::extract(&value) {
            if let Some(output) = self.print_notices {
                notices::emit(&n, output);
            }
            if let Ok(mut all) = self.notices.lock() {
                all.push(n);
            }
        }
        Ok(value)
    }

    /// POST raw bytes to an absolute URL the API handed out (a single-use upload URL).
    ///
    /// The URL is the credential, so no bearer goes along, and the URL never shows up
    /// in an error: reqwest's error text includes it, so it is stripped. The URL must
    /// be https (or http to loopback), like the API host itself. `len` is sent as the
    /// Content-Length, so the server can refuse an oversize body before reading it.
    pub async fn post_raw_to_url(
        &self,
        url: &str,
        body: reqwest::Body,
        len: u64,
        content_type: &str,
    ) -> Result<Value> {
        crate::validation::require_secure_credential_url(url).map_err(|_| {
            NestrError::Validation(
                "the server handed out an upload URL that is not https, so the file would \
                 travel unencrypted; refusing to send it"
                    .into(),
            )
        })?;
        let content_type = header::HeaderValue::from_str(content_type).map_err(|_| {
            NestrError::Validation(format!("'{content_type}' is not a valid content type"))
        })?;
        let resp = self
            .inner
            .post(url)
            .header(header::CONTENT_TYPE, content_type)
            .header(header::CONTENT_LENGTH, len)
            // A slow link should not cut a large upload at the client's 60 s default.
            .timeout(Duration::from_secs(10 * 60))
            .body(body)
            .send()
            .await
            .map_err(|e| NestrError::Http(e.without_url()))?;
        let status = resp.status();
        let content_type = content_type_of(&resp);
        let body = resp
            .text()
            .await
            .map_err(|e| NestrError::Http(e.without_url()));
        if status.is_success() {
            // No route goes in the error: the URL is the credential.
            let reply = Reply {
                status: status.as_u16(),
                content_type,
                body: body?,
            };
            if opens_with_tag(&reply.body) {
                return Err(non_json(reply.status, reply.content_type.as_deref(), ""));
            }
            return self.parse_with_notices(&reply);
        }
        let body = body.unwrap_or_default();
        // Only a JSON detail is shown: a body without one may be a proxy's HTML page.
        let detail = extract_error_detail(&body);
        let has_detail = detail.is_some();
        let msg = detail.unwrap_or_else(|| format!("HTTP {} with no details.", status.as_u16()));
        Err(match status {
            // No credential of the user's went along, so this is not their login failing.
            StatusCode::UNAUTHORIZED => NestrError::Api {
                status: 401,
                message: format!("the upload URL was not accepted: {msg}"),
            },
            _ => self.status_error(status, &body, msg, has_detail),
        })
    }

    /// DELETE returning the raw checked body (no JSON parse) — for routes that
    /// respond with a bare string like `"success"`.
    pub async fn delete_text(&self, path: &str) -> Result<String> {
        Ok(self
            .request_text(Method::DELETE, path, &[], None)
            .await?
            .body)
    }

    async fn send(
        &self,
        method: &Method,
        url: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
        token: &str,
    ) -> Result<reqwest::Response> {
        let mut rb = self
            .inner
            .request(method.clone(), url)
            .query(query)
            .bearer_auth(token);
        if let Some(b) = body {
            rb = rb.json(b);
        }
        Ok(rb.send().await?)
    }

    /// Validate status and return the reply, mapping Nestr's status codes.
    ///
    /// An older Nestr answers a route it doesn't have with its web page (GET, on
    /// 200) or with an empty 405 (writes). Both become [`NestrError::Unsupported`],
    /// so the page is never parsed or printed. A web page on any other status (a
    /// gateway's 502, say) is a non-JSON reply, not a missing route.
    async fn checked_text(
        &self,
        resp: reqwest::Response,
        method: &Method,
        path: &str,
    ) -> Result<Reply> {
        let status = resp.status();
        let content_type = content_type_of(&resp);
        let body = if status.is_success() {
            resp.text().await?
        } else {
            resp.text().await.unwrap_or_default()
        };
        // On a success only the body decides, so an empty or bare-string answer
        // labelled text/html still counts as the route's own. On an error, a JSON
        // reason wins over the label, so a real not-found keeps its message.
        let detail = extract_error_detail(&body);
        let web_page = if status.is_success() {
            opens_with_tag(&body)
        } else {
            detail.is_none() && is_web_page(content_type.as_deref(), &body)
        };
        let unsupported = |reply| NestrError::Unsupported {
            method: method.to_string(),
            path: path.to_string(),
            reply,
        };
        if web_page
            && (status.is_success()
                || matches!(
                    status,
                    StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
                ))
        {
            return Err(unsupported(REPLY_WEB_PAGE));
        }
        if status == StatusCode::METHOD_NOT_ALLOWED && body.trim().is_empty() {
            return Err(unsupported(REPLY_EMPTY_405));
        }
        if status.is_success() {
            return Ok(Reply {
                status: status.as_u16(),
                content_type,
                body,
            });
        }
        let has_detail = detail.is_some();
        if web_page && !matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(non_json(status.as_u16(), content_type.as_deref(), &body));
        }
        let msg = match detail {
            Some(d) => d,
            None if web_page => format!("HTTP {} with a web page", status.as_u16()),
            None => body_excerpt(&body),
        };
        Err(self.status_error(status, &body, msg, has_detail))
    }

    /// Map a non-success status to its error, with `msg` as the detail shown.
    /// `has_detail` says whether the body carried a JSON reason.
    fn status_error(
        &self,
        status: StatusCode,
        body: &str,
        msg: String,
        has_detail: bool,
    ) -> NestrError {
        let code = status.as_u16();
        if status == StatusCode::FORBIDDEN {
            if let Some(e) = read_only_key_error(body).or_else(|| user_scope_error(&msg, body)) {
                return e;
            }
            // A refusal thrown inside the server (a write guard's) answers 403 with the
            // framework's plain-text body, "Server error." in production. Passing that on
            // makes a refusal read as a fault.
            if !has_detail {
                return NestrError::Permission(
                    "Nestr refused this request without saying why. Usually this login \
                     doesn't have the rights for it; check that you can do the same in the \
                     app."
                        .into(),
                );
            }
        }
        match status {
            StatusCode::UNAUTHORIZED => session_rejected(self.refresh.is_some(), &msg),
            StatusCode::FORBIDDEN => NestrError::Permission(msg),
            StatusCode::NOT_FOUND => NestrError::NotFound(msg),
            StatusCode::PAYMENT_REQUIRED => NestrError::PlanRequired(msg),
            StatusCode::UNPROCESSABLE_ENTITY | StatusCode::BAD_REQUEST => {
                NestrError::Validation(msg)
            }
            _ => NestrError::Api {
                status: code,
                message: msg,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unwrap_data_pulls_data_when_wrapped() {
        let v = json!({"status":"ok","data":[{"_id":"a"}],"meta":{"total":1},"links":{"next":"x"}});
        let (data, meta, links) = unwrap_data(v);
        assert_eq!(data, json!([{"_id":"a"}]));
        assert_eq!(meta, Some(json!({"total":1})));
        assert_eq!(links, Some(json!({"next":"x"})));
    }

    #[test]
    fn unwrap_data_passes_through_bare_object() {
        let v = json!({"_id":"u1","profile":{"fullName":"A"}});
        let (data, meta, links) = unwrap_data(v.clone());
        assert_eq!(data, v);
        assert!(meta.is_none() && links.is_none());
    }

    #[test]
    fn unwrap_data_passes_through_bare_array() {
        let v = json!([{"_id":"a"},{"_id":"b"}]);
        let (data, _, _) = unwrap_data(v.clone());
        assert_eq!(data, v);
    }

    #[test]
    fn unwrap_data_keeps_object_that_only_has_data_key() {
        // A real nest could legitimately have a `data` field with no envelope siblings.
        let v = json!({"data":{"k":1}});
        let (data, _, _) = unwrap_data(v.clone());
        assert_eq!(data, v);
    }

    #[test]
    fn validate_path_accepts_normal_routes() {
        assert!(validate_path("/nests/abc/search").is_ok());
        assert!(validate_path("/workspaces/ws1/users/u-1/groups").is_ok());
        assert!(validate_path("/nests/a,b,c").is_ok()); // multi-id route
        assert!(validate_path("/users/me/notifications/mark-all-read").is_ok());
    }

    #[test]
    fn validate_path_rejects_traversal_and_injection() {
        assert!(validate_path("/nests/../workspaces/W/webhooks/X").is_err()); // SEC-2
        assert!(validate_path("/nests/abc?x=1").is_err()); // query injection
        assert!(validate_path("/nests/abc#frag").is_err());
        assert!(validate_path("/nests/a b").is_err()); // space
        assert!(validate_path("/nests/.").is_err());
    }

    #[test]
    fn validate_path_rejects_an_empty_id() {
        assert!(validate_path("/nests/").is_err());
        assert!(validate_path("/nests/n1/files/").is_err());
        assert!(validate_path("/nests//files/f1").is_err());
    }
}

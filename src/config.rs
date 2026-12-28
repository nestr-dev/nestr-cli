use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::oauth::StoredOAuthTokens;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    #[default]
    OAuth,
    ApiKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialStorage {
    #[default]
    File,
    OsStore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    #[default]
    Text,
    Json,
}

impl OutputFormat {
    pub fn as_str(&self) -> &'static str {
        match self {
            OutputFormat::Text => "text",
            OutputFormat::Json => "json",
        }
    }
}

/// A named profile. `workspace = profile`: each profile pins one identity and
/// one workspace. `host` is the single source of truth for all URLs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub auth: AuthKind,
    #[serde(default)]
    pub credential_storage: CredentialStorage,
    /// e.g. "https://app.nestr.io" (prod), "http://localhost:4001" (local dev).
    pub host: String,
    pub workspace_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_token_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_authorize_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_tokens: Option<StoredOAuthTokens>,
    /// Random per-profile install id, sent as `client_instance_id` on the OAuth
    /// authorize request so the server can tell installs apart: without it, every
    /// install presents the same client identity, and logging in on a second machine
    /// (or a second profile for the same account) can sign out the first. Minted on the
    /// first OAuth login and reused afterwards; per profile rather than per machine, so
    /// two profiles on one machine also stay logged in side by side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_instance_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_output_format: Option<OutputFormat>,
}

impl Profile {
    fn host_trimmed(&self) -> &str {
        self.host.trim_end_matches('/')
    }
    /// `{host}/api`
    pub fn api_base(&self) -> String {
        format!("{}/api", self.host_trimmed())
    }
    /// `{host}/oauth/token` unless overridden.
    pub fn token_url(&self) -> String {
        self.oauth_token_url
            .clone()
            .unwrap_or_else(|| format!("{}/oauth/token", self.host_trimmed()))
    }
    /// `{host}/dialog/oauth` unless overridden.
    pub fn authorize_url(&self) -> String {
        self.oauth_authorize_url
            .clone()
            .unwrap_or_else(|| format!("{}/dialog/oauth", self.host_trimmed()))
    }
    /// Resolved OAuth client id: profile override, else the built-in default.
    pub fn client_id(&self) -> String {
        self.oauth_client_id
            .clone()
            .unwrap_or_else(|| crate::oauth::DEFAULT_CLIENT_ID.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_profile")]
    pub default_profile: String,
    #[serde(default)]
    pub default_output_format: OutputFormat,
}

fn default_profile() -> String {
    "default".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_profile: default_profile(),
            default_output_format: OutputFormat::default(),
        }
    }
}

/// Pure helper so the dir logic is testable without touching the real HOME.
pub fn config_dir_in(nestr_home: Option<PathBuf>) -> PathBuf {
    let base = nestr_home
        .or_else(|| std::env::var_os("NESTR_HOME").map(PathBuf::from))
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(".nestr")
}

pub fn config_dir() -> PathBuf {
    config_dir_in(None)
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn profiles_dir() -> PathBuf {
    config_dir().join("profiles")
}

pub fn profile_file(name: &str) -> PathBuf {
    profiles_dir().join(format!("{name}.toml"))
}

pub fn load_config() -> Result<Config> {
    let path = config_file();
    if !path.exists() {
        return Ok(Config::default());
    }
    let raw =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&raw).context("parsing config.toml")
}

pub fn save_config(config: &Config) -> Result<()> {
    std::fs::create_dir_all(config_dir())?;
    let path = config_file();
    let content = toml::to_string_pretty(config).context("serializing config")?;
    std::fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

pub fn load_profile(name: &str) -> Result<Profile> {
    validate_profile_name(name)?;
    let path = profile_file(name);
    let raw = std::fs::read_to_string(&path).with_context(|| {
        format!("Profile '{name}' not found. Run `nestr profiles add` to set it up.")
    })?;
    toml::from_str(&raw).map_err(|e| profile_parse_error(name, &path, &raw, &e))
}

/// Say where a profile file is wrong without repeating anything from it: it can hold
/// credentials. The parser's `Display` quotes the line and its `message()` can quote the
/// value, so neither is used, nor kept as a source that `{:#}` or `{:?}` would print.
fn profile_parse_error(name: &str, path: &Path, raw: &str, e: &toml::de::Error) -> anyhow::Error {
    let missing = ["host", "workspace_id", "access_token"]
        .into_iter()
        .find(|field| e.message() == format!("missing field `{field}`"));
    let problem = if raw.parse::<toml::Table>().is_err() {
        "it is not valid TOML".to_string()
    } else if let Some(field) = missing {
        format!("`{field}` is missing")
    } else {
        "a value has the wrong type or is not one of the allowed values".to_string()
    };
    let place = match e.span().and_then(|span| raw.get(..span.start)) {
        Some(before) if missing.is_none() => {
            let line = before.matches('\n').count() + 1;
            let column = before.chars().rev().take_while(|c| *c != '\n').count() + 1;
            format!(", at line {line}, column {column}")
        }
        _ => String::new(),
    };
    anyhow::anyhow!(
        "Can't read profile '{name}' ({}): {problem}{place}. Fix the file, or set the \
         profile up again with `nestr profiles add`.",
        path.display()
    )
}

/// Reject profile names that could escape the profiles directory or create stray
/// files. Allowed: ASCII alphanumerics plus `_`, `-`, `.` — no path separators,
/// no `..`. (COR-8)
pub fn validate_profile_name(name: &str) -> Result<()> {
    if name.is_empty() || name == "." || name == ".." {
        anyhow::bail!("invalid profile name '{name}'");
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        anyhow::bail!("invalid profile name '{name}': use letters, digits, '_', '-', '.' only");
    }
    Ok(())
}

/// Create a directory (recursively) with mode 0700 on unix. (SEC-9)
fn create_dir_secure(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .with_context(|| format!("creating {}", dir.display()))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    Ok(())
}

/// Atomically write `bytes` to `path` with mode 0600 (unix): write a temp file in
/// the same directory created 0600, then rename over the target. Secrets never
/// exist world-readable and a crash can't leave a half-written/permissive file.
/// (SEC-8)
fn write_secure_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().expect("profile path has a parent");
    let stem = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("profile");
    let tmp = dir.join(format!(".{stem}.{}.tmp", std::process::id()));
    // A leftover from a killed run would keep its own mode, and a symlink would be
    // followed, so clear the name and insist on creating the file.
    match std::fs::remove_file(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(e).with_context(|| format!("removing stale {}", tmp.display()));
        }
        _ => {}
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&tmp)
        .with_context(|| format!("creating {}", tmp.display()))?;
    // Don't leak the temp file if write/sync/rename fails partway.
    let write_res: std::io::Result<()> = (|| {
        f.write_all(bytes)?;
        f.sync_all()
    })();
    drop(f);
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(anyhow::Error::new(e).context(format!("writing {}", tmp.display())));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(anyhow::Error::new(e).context(format!(
            "renaming {} -> {}",
            tmp.display(),
            path.display()
        )));
    }
    Ok(())
}

pub fn save_profile(name: &str, profile: &Profile) -> Result<()> {
    validate_profile_name(name)?;
    create_dir_secure(&profiles_dir())?;
    let path = profile_file(name);
    let content = toml::to_string_pretty(profile).context("serializing profile")?;
    write_secure_atomic(&path, content.as_bytes())?;
    Ok(())
}

/// Hold an exclusive advisory lock on the profiles dir for the duration of a
/// read-modify-write of profile tokens, so two concurrent `nestr` processes
/// (scripted/agent use) can't interleave a refresh. Released when the returned
/// File drops. Uses `std::fs::File::lock` (stable since Rust 1.89). (SEC-10)
pub(crate) fn lock_profiles() -> Result<std::fs::File> {
    create_dir_secure(&profiles_dir())?;
    let f = std::fs::File::create(profiles_dir().join(".lock")).context("opening profiles lock")?;
    f.lock().context("locking profiles dir")?;
    Ok(f)
}

/// Update just the OAuth token set on a stored profile, under the profiles lock.
pub fn update_profile_oauth_tokens(
    name: &str,
    tokens: &crate::oauth::StoredOAuthTokens,
) -> Result<()> {
    let _lock = lock_profiles()?;
    write_profile_oauth_tokens_locked(name, tokens)
}

/// Reload the profile from disk and overwrite its token set. The caller must hold
/// `lock_profiles()`. Always writes: Nestr revokes the old pair on every refresh, so
/// a pair that came back from a successful refresh is the only live one.
pub(crate) fn write_profile_oauth_tokens_locked(
    name: &str,
    tokens: &crate::oauth::StoredOAuthTokens,
) -> Result<()> {
    validate_profile_name(name)?;
    let mut profile = load_profile(name)?;
    profile.oauth_tokens = Some(tokens.clone());
    save_profile(name, &profile)
}

/// A fresh random UUID v4 (lowercase hex), used as a profile's `client_instance_id`.
pub fn generate_client_instance_id() -> String {
    use rand::RngExt;
    let mut b: [u8; 16] = rand::rng().random();
    b[6] = (b[6] & 0x0f) | 0x40; // version 4
    b[8] = (b[8] & 0x3f) | 0x80; // RFC 4122 variant
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Return the profile's `client_instance_id`, minting and persisting one first if the
/// profile has none (profiles created before the field existed).
pub fn ensure_profile_client_instance_id(name: &str) -> Result<String> {
    validate_profile_name(name)?;
    let _lock = lock_profiles()?;
    let mut profile = load_profile(name)?;
    if let Some(id) = &profile.client_instance_id {
        return Ok(id.clone());
    }
    let id = generate_client_instance_id();
    profile.client_instance_id = Some(id.clone());
    save_profile(name, &profile)?;
    Ok(id)
}

pub fn delete_profile_file(name: &str) -> Result<()> {
    validate_profile_name(name)?;
    let path = profile_file(name);
    if path.exists() {
        std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
    }
    Ok(())
}

pub fn list_profile_names() -> Result<Vec<String>> {
    let dir = profiles_dir();
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()?.to_str()? != "toml" {
                return None;
            }
            Some(path.file_stem()?.to_str()?.to_string())
        })
        .collect();
    names.sort();
    Ok(names)
}

/// Bearer precedence: explicit flag > env var > profile value.
pub fn resolve_bearer_precedence(
    flag: Option<&str>,
    env: Option<&str>,
    profile_val: Option<&str>,
) -> Option<String> {
    flag.or(env).or(profile_val).map(|s| s.to_string())
}

/// Everything a command needs to talk to Nestr for one profile.
#[derive(Debug, Clone)]
pub struct ResolvedConfig {
    pub profile_name: String,
    pub bearer: String,
    pub host: String,
    pub api_base: String,
    pub workspace_id: String,
    pub output: OutputFormat,
    pub refresh: Option<crate::oauth::ReactiveRefresh>,
}

impl ResolvedConfig {
    /// The active workspace id, or a clear error when none is set — i.e. a
    /// full-account profile that hasn't selected a workspace. Workspace-scoped
    /// commands call this so they fail with guidance instead of a malformed path.
    pub fn require_workspace(&self) -> Result<&str> {
        if self.workspace_id.is_empty() {
            anyhow::bail!(
                "profile '{}' has no active workspace. Select one with \
                 `nestr workspaces use <id>` (list them with `nestr workspaces list`), \
                 or pass --workspace <id>.",
                self.profile_name
            );
        }
        Ok(&self.workspace_id)
    }
}

/// The profile name that would be used: CLI override > `NESTR_PROFILE` > default.
pub fn active_profile_name(profile_override: Option<&str>) -> String {
    profile_override
        .map(str::to_string)
        .or_else(|| std::env::var("NESTR_PROFILE").ok())
        .unwrap_or_else(|| load_config().unwrap_or_default().default_profile)
}

/// Same scheme, host and port. A URL that doesn't parse matches nothing but itself.
fn same_origin(a: &str, b: &str) -> bool {
    a == b
        || matches!((url::Url::parse(a), url::Url::parse(b)), (Ok(a), Ok(b)) if a.origin() == b.origin())
}

/// Resolve the active profile into a ready-to-use config.
/// `--api-key` / `NESTR_API_KEY` / `--host` / `--workspace` overrides are applied.
pub async fn resolve(
    profile_override: Option<&str>,
    api_key_flag: Option<&str>,
    host_flag: Option<&str>,
    workspace_flag: Option<&str>,
    output_flag: Option<OutputFormat>,
) -> Result<ResolvedConfig> {
    let global = load_config().unwrap_or_default();
    let env_profile = std::env::var("NESTR_PROFILE").ok();
    let name = profile_override
        .map(str::to_string)
        .or(env_profile)
        .unwrap_or_else(|| global.default_profile.clone());

    let mut profile = load_profile(&name)?;
    let profile_host = profile.host.clone();
    if let Some(h) = host_flag {
        profile.host = h.to_string();
    }
    let host_overridden = host_flag.is_some();

    let env_api_key = std::env::var("NESTR_API_KEY").ok();
    // A stored credential belongs to the profile's host. Only a key given explicitly
    // for this call may go to another one.
    if api_key_flag.is_none() && env_api_key.is_none() && !same_origin(&profile.host, &profile_host)
    {
        anyhow::bail!(
            "--host/NESTR_HOST ({}) is not the host of profile '{name}' ({profile_host}), so its \
             stored credential is not sent there. Set NESTR_API_KEY to a key for that host, or \
             add a profile for it with `nestr --host <url> profiles add`.",
            profile.host
        );
    }
    let bearer = match profile.auth {
        AuthKind::ApiKey => {
            let profile_key = match profile.credential_storage {
                CredentialStorage::OsStore => crate::keyring_store::get_secret(&name, "api_key")?,
                CredentialStorage::File => profile.api_key.clone(),
            };
            resolve_bearer_precedence(api_key_flag, env_api_key.as_deref(), profile_key.as_deref())
                .ok_or_else(|| {
                    anyhow::anyhow!("No API key for profile '{name}'. Run `nestr profiles add`.")
                })?
        }
        AuthKind::OAuth => {
            // A flag/env API key still overrides OAuth if explicitly provided.
            if let Some(k) = resolve_bearer_precedence(api_key_flag, env_api_key.as_deref(), None) {
                k
            } else {
                let (bearer, refreshed) = crate::oauth::resolve_token(
                    &name,
                    &profile.token_url(),
                    &profile.client_id(),
                    profile.credential_storage,
                    profile.oauth_tokens.as_ref(),
                    host_overridden,
                )
                .await?;
                // resolve_token already persisted a refreshed set; keep ours in step.
                if let Some(new_tokens) = refreshed {
                    profile.oauth_tokens = Some(new_tokens);
                }
                bearer
            }
        }
    };

    let output = output_flag
        .or(profile.default_output_format)
        .unwrap_or(global.default_output_format);

    // Build the reactive-refresh context for OAuth profiles that still hold a
    // refresh token (so a 401 can refresh-and-retry once). API-key profiles: None.
    let refresh = if profile.auth == AuthKind::OAuth && !host_overridden {
        crate::oauth::current_refresh_token(
            &name,
            profile.credential_storage,
            profile.oauth_tokens.as_ref(),
        )?
        .map(|_| {
            crate::oauth::ReactiveRefresh::new(
                profile.token_url(),
                profile.client_id(),
                name.clone(),
                profile.credential_storage,
            )
        })
    } else {
        None
    };

    Ok(ResolvedConfig {
        profile_name: name,
        bearer,
        host: profile.host.clone(),
        api_base: profile.api_base(),
        workspace_id: workspace_flag
            .map(str::to_string)
            .unwrap_or_else(|| profile.workspace_id.clone()),
        output,
        refresh,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Serialize tests that mutate the NESTR_HOME env var so they don't race.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn config_dir_uses_nestr_home_override() {
        let dir = config_dir_in(Some("/tmp/fake".into()));
        assert_eq!(dir, std::path::PathBuf::from("/tmp/fake/.nestr"));
    }

    #[test]
    fn api_base_derives_from_host_and_trims_slash() {
        let p = test_profile("https://app.nestr.io/");
        assert_eq!(p.api_base(), "https://app.nestr.io/api");
    }

    #[test]
    fn oauth_urls_derive_with_defaults() {
        let p = test_profile("https://app.nestr.io");
        assert_eq!(p.token_url(), "https://app.nestr.io/oauth/token");
        assert_eq!(p.authorize_url(), "https://app.nestr.io/dialog/oauth");
    }

    #[test]
    fn oauth_urls_honor_overrides() {
        let mut p = test_profile("https://app.nestr.io");
        p.oauth_token_url = Some("https://x/t".into());
        p.oauth_authorize_url = Some("https://x/a".into());
        assert_eq!(p.token_url(), "https://x/t");
        assert_eq!(p.authorize_url(), "https://x/a");
    }

    #[test]
    fn require_workspace_errors_when_empty() {
        let mut cfg = ResolvedConfig {
            profile_name: "p".to_string(),
            bearer: "b".to_string(),
            host: "https://x".to_string(),
            api_base: "https://x/api".to_string(),
            workspace_id: String::new(),
            output: OutputFormat::Text,
            refresh: None,
        };
        assert!(cfg.require_workspace().is_err());
        cfg.workspace_id = "ws1".to_string();
        assert_eq!(cfg.require_workspace().unwrap(), "ws1");
    }

    #[test]
    fn a_profile_parse_error_quotes_nothing_in_any_form() {
        let top = "host = \"h\"\nworkspace_id = \"w\"\n";
        for line in [
            "api_key = \"Zq7Xv9Kw",
            "auth = \"Zq7Xv9Kw\"",
            "oauth_tokens = \"Zq7Xv9Kw\"",
        ] {
            let raw = format!("{top}{line}");
            let e = toml::from_str::<Profile>(&raw).unwrap_err();
            let e = profile_parse_error("p", Path::new("p.toml"), &raw, &e);
            for text in [format!("{e}"), format!("{e:#}"), format!("{e:?}")] {
                assert!(text.contains("line 3") && !text.contains("Zq7X"), "{text}");
            }
        }
    }

    fn test_profile(host: &str) -> Profile {
        Profile {
            auth: AuthKind::ApiKey,
            credential_storage: CredentialStorage::File,
            host: host.to_string(),
            workspace_id: "ws1".to_string(),
            api_key: None,
            oauth_client_id: None,
            oauth_token_url: None,
            oauth_authorize_url: None,
            oauth_tokens: None,
            client_instance_id: None,
            default_output_format: None,
        }
    }

    #[test]
    fn generated_instance_id_is_a_uuid_v4_in_the_server_charset() {
        let id = generate_client_instance_id();
        assert!(id.len() <= 128);
        assert!(id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')));
        let groups: Vec<&str> = id.split('-').collect();
        assert_eq!(
            groups.iter().map(|g| g.len()).collect::<Vec<_>>(),
            vec![8, 4, 4, 4, 12]
        );
        assert!(groups[2].starts_with('4'), "version nibble: {id}");
        assert!(
            matches!(groups[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'),
            "variant nibble: {id}"
        );
        assert_ne!(id, generate_client_instance_id());
    }

    #[test]
    fn profile_without_instance_id_still_loads() {
        let raw = r#"
auth = "o_auth"
credential_storage = "file"
host = "https://app.nestr.io"
workspace_id = "ws1"
"#;
        let p: Profile = toml::from_str(raw).unwrap();
        assert_eq!(p.client_instance_id, None);
    }

    #[test]
    fn instance_id_roundtrips_through_profile_toml() {
        let mut p = test_profile("https://app.nestr.io");
        p.client_instance_id = Some("abc-123".into());
        let raw = toml::to_string_pretty(&p).unwrap();
        assert!(raw.contains("client_instance_id = \"abc-123\""));
        let back: Profile = toml::from_str(&raw).unwrap();
        assert_eq!(back.client_instance_id.as_deref(), Some("abc-123"));
    }

    #[test]
    fn ensure_instance_id_is_stable_per_profile_and_distinct_across_profiles() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("NESTR_HOME", tmp.path());
        save_profile("a", &test_profile("https://app.nestr.io")).unwrap();
        save_profile("b", &test_profile("https://app.nestr.io")).unwrap();

        let first = ensure_profile_client_instance_id("a").unwrap();
        let again = ensure_profile_client_instance_id("a").unwrap();
        let other = ensure_profile_client_instance_id("b").unwrap();
        assert_eq!(first, again);
        assert_ne!(first, other);
        assert_eq!(
            load_profile("a").unwrap().client_instance_id.as_deref(),
            Some(first.as_str())
        );
        std::env::remove_var("NESTR_HOME");
    }

    #[test]
    fn update_profile_oauth_tokens_roundtrips() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("NESTR_HOME", tmp.path());
        let mut p = test_profile("https://app.nestr.io");
        p.auth = AuthKind::OAuth;
        save_profile("oauthp", &p).unwrap();

        let toks = crate::oauth::StoredOAuthTokens {
            access_token: "acc".into(),
            refresh_token: Some("ref".into()),
            id_token: None,
            expiry: Some(crate::oauth::unix_now_secs() + 99),
        };
        update_profile_oauth_tokens("oauthp", &toks).unwrap();
        let loaded = load_profile("oauthp").unwrap();
        assert_eq!(loaded.oauth_tokens.unwrap().access_token, "acc");
        std::env::remove_var("NESTR_HOME");
    }

    #[test]
    fn precedence_flag_beats_env_beats_profile() {
        assert_eq!(
            resolve_bearer_precedence(Some("flag"), Some("env"), Some("prof")),
            Some("flag".to_string())
        );
        assert_eq!(
            resolve_bearer_precedence(None, Some("env"), Some("prof")),
            Some("env".to_string())
        );
        assert_eq!(
            resolve_bearer_precedence(None, None, Some("prof")),
            Some("prof".to_string())
        );
        assert_eq!(resolve_bearer_precedence(None, None, None), None);
    }

    #[test]
    fn rejects_profile_names_with_traversal() {
        assert!(validate_profile_name("prod").is_ok());
        assert!(validate_profile_name("local-2.dev").is_ok());
        assert!(validate_profile_name("../evil").is_err());
        assert!(validate_profile_name("a/b").is_err());
        assert!(validate_profile_name("").is_err());
    }

    #[test]
    fn save_profile_rejects_traversal_name() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("NESTR_HOME", tmp.path());
        let p = test_profile("https://app.nestr.io");
        assert!(save_profile("../escape", &p).is_err());
        std::env::remove_var("NESTR_HOME");
    }

    #[test]
    #[cfg(unix)]
    fn profiles_dir_is_0700_after_save() {
        use std::os::unix::fs::PermissionsExt;
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("NESTR_HOME", tmp.path());
        let p = test_profile("https://app.nestr.io");
        save_profile("p", &p).unwrap();
        let mode = std::fs::metadata(profiles_dir())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
        std::env::remove_var("NESTR_HOME");
    }

    #[test]
    fn save_then_load_profile_roundtrips_and_is_0600() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("NESTR_HOME", tmp.path());

        let p = test_profile("https://app.nestr.io");
        save_profile("prod", &p).unwrap();

        let loaded = load_profile("prod").unwrap();
        assert_eq!(loaded.host, "https://app.nestr.io");
        assert_eq!(loaded.workspace_id, "ws1");
        assert_eq!(list_profile_names().unwrap(), vec!["prod".to_string()]);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(profile_file("prod"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::env::remove_var("NESTR_HOME");
    }

    #[test]
    #[cfg(unix)]
    fn secure_write_does_not_reuse_a_leftover_temp_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir
            .path()
            .join(format!(".p.toml.{}.tmp", std::process::id()));
        let path = dir.path().join("p.toml");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;

        std::fs::write(&tmp, "old").unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_secure_atomic(&path, b"new").unwrap();
        assert_eq!(mode(&path), 0o600);

        let elsewhere = dir.path().join("elsewhere");
        std::fs::write(&elsewhere, "untouched").unwrap();
        std::os::unix::fs::symlink(&elsewhere, &tmp).unwrap();
        write_secure_atomic(&path, b"newer").unwrap();
        assert_eq!(std::fs::read(&elsewhere).unwrap(), b"untouched");
        assert_eq!(std::fs::read(&path).unwrap(), b"newer");
    }
}

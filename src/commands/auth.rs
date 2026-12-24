use anyhow::{bail, Context, Result};

use crate::api_client::NestrClient;
use crate::config::{self, AuthKind, CredentialStorage, Profile};
use crate::error::NestrError;
use crate::{keyring_store, oauth};

/// `nestr auth login [profile]` — (re)run the browser PKCE flow for a profile.
pub async fn run_login(profile: Option<String>) -> Result<()> {
    let global = config::load_config().unwrap_or_default();
    let name = profile.unwrap_or(global.default_profile);
    let mut p = config::load_profile(&name)?;
    if p.auth != AuthKind::OAuth {
        bail!("Profile '{name}' uses API-key auth. Use `nestr profiles add` to switch to OAuth.");
    }
    // Persisted before the browser leg (and independent of credential storage) so the
    // install keeps one id across logins even if this attempt fails.
    let instance_id = config::ensure_profile_client_instance_id(&name)?;
    p.client_instance_id = Some(instance_id.clone());
    let tokens = oauth::browser_login(
        &p.authorize_url(),
        &p.token_url(),
        &p.client_id(),
        &instance_id,
    )
    .await?;
    match p.credential_storage {
        CredentialStorage::OsStore => {
            keyring_store::delete_profile_or_warn(&name);
            oauth::store_tokens_keyring(&name, &tokens)?;
        }
        CredentialStorage::File => {
            p.oauth_tokens = Some(oauth::tokens_to_stored(&tokens));
            config::save_profile(&name, &p)?;
        }
    }
    println!("Logged in to profile '{name}'.");
    Ok(())
}

/// Ask the server to end the session `bearer` belongs to. `false` means it refused the
/// bearer (401). Any 2xx reply counts as done, JSON or not.
async fn request_logout(p: &Profile, bearer: &str) -> Result<bool> {
    let reply = NestrClient::new(p.api_base(), bearer)?
        .get::<serde_json::Value>("/users/me/logout", &[])
        .await;
    match reply {
        Ok(_)
        | Err(NestrError::NonJson {
            status: 200..=299, ..
        }) => Ok(true),
        Err(NestrError::Auth(_)) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// End the profile's session on the server. `Ok` means no session is left; an error
/// means it may still be alive.
///
/// Uses the profile's own credential and host: `config::resolve` would let
/// `NESTR_API_KEY` win, and logout would then end that key's session instead.
async fn end_session(name: &str, p: &Profile) -> Result<()> {
    if p.auth == AuthKind::ApiKey {
        let key = match p.credential_storage {
            CredentialStorage::File => p.api_key.clone(),
            CredentialStorage::OsStore => keyring_store::get_secret(name, "api_key")?,
        };
        if let Some(key) = key {
            // Nothing can renew a key, so a refused one is dead.
            request_logout(p, &key).await?;
        }
        return Ok(());
    }

    let tokens = match p.credential_storage {
        CredentialStorage::File => p.oauth_tokens.clone(),
        CredentialStorage::OsStore => oauth::load_tokens_keyring(name)?,
    };
    let Some(tokens) = tokens else {
        return Ok(());
    };
    // The stored expiry is not consulted: only the server knows whether it still
    // takes the token.
    if request_logout(p, &tokens.access_token).await? {
        return Ok(());
    }
    // A refused access token says nothing about the refresh token, which can keep the
    // session alive. The new pair is used once and never stored.
    let Some(refresh_token) = tokens.refresh_token else {
        return Ok(());
    };
    let fresh = match oauth::refresh(&p.token_url(), &p.client_id(), &refresh_token).await {
        Ok(fresh) => fresh,
        Err(e) if oauth::is_invalid_grant(&e) => return Ok(()),
        Err(e) => return Err(e.context("the access token was refused and refreshing it failed")),
    };
    if !request_logout(p, &fresh.access_token).await? {
        bail!("the server refused the access token, also after a refresh");
    }
    Ok(())
}

/// Remove the profile's credentials from this machine. An error means they, or some of
/// them, may still be here. A profile file that can't be read is left as it is.
fn remove_local_login(name: &str) -> Result<()> {
    let keyring = keyring_store::delete_profile(name);
    let path = config::profile_file(name);
    let in_file = || {
        format!(
            "Could not remove the local login of profile '{name}': its credentials may still \
             be in {}",
            path.display()
        )
    };
    let loaded = config::load_profile(name).ok();
    match (&loaded, keyring) {
        (Some(p), Err(e)) if p.credential_storage == CredentialStorage::OsStore => {
            return Err(e.context(format!(
                "Could not remove the local login of profile '{name}': its credentials may \
                 still be in the OS keyring"
            )));
        }
        // The login isn't known to live there; a machine without a keyring ends up here.
        (_, Err(e)) => {
            eprintln!("Warning: failed to delete keyring entry for {name}: {e:#}");
        }
        (_, Ok(())) => {}
    }
    let Some(mut p) = loaded else {
        bail!(
            "{}. That file can't be read as a profile, so it was left as it is; fix or \
             delete it.",
            in_file()
        );
    };
    if p.oauth_tokens.is_some() || p.api_key.is_some() {
        p.oauth_tokens = None;
        p.api_key = None;
        config::save_profile(name, &p).with_context(in_file)?;
    }
    Ok(())
}

/// `nestr auth logout [profile]` — invalidate server-side and clear local creds.
pub async fn run_logout(profile: Option<String>, yes: bool) -> Result<()> {
    let global = config::load_config().unwrap_or_default();
    let name = profile.unwrap_or(global.default_profile);
    config::validate_profile_name(&name)?;
    if !config::profile_file(&name).try_exists().unwrap_or(true) {
        bail!("Profile '{name}' not found.");
    }
    crate::safety::confirm_destructive(&format!("Log out profile '{name}'?"), yes)?;

    // Held until the local credentials are gone, so another `nestr` can't refresh the
    // session in between and leave a live pair behind. Without the lock, carry on.
    let _lock = config::lock_profiles().ok();

    // Best effort: the local credentials go either way.
    let ended = match config::load_profile(&name) {
        Ok(p) => end_session(&name, &p).await,
        Err(_) => Err(anyhow::anyhow!("the profile file can't be read")),
    };
    if let Err(e) = &ended {
        eprintln!(
            "warning: could not end the session on the server: {}",
            crate::render::sanitize(&format!("{e:#}"))
        );
        eprintln!(
            "The session or API key may still be valid. To end it, revoke it in the list of \
             API keys and connections in Nestr."
        );
    }

    remove_local_login(&name)?;
    if ended.is_ok() {
        println!("Logged out of profile '{name}'.");
    } else {
        println!("Removed the local login of profile '{name}'.");
    }
    Ok(())
}

/// `nestr auth status [profile]` — show the resolved profile + token validity.
pub async fn run_status(profile: Option<String>) -> Result<()> {
    let global = config::load_config().unwrap_or_default();
    let name = profile.unwrap_or(global.default_profile);
    let p = config::load_profile(&name)?;
    println!("profile:   {name}");
    println!("host:      {}", p.host);
    println!("api_base:  {}", p.api_base());
    let ws = if p.workspace_id.is_empty() {
        "(none — full account; set with `nestr workspaces use <id>`)"
    } else {
        &p.workspace_id
    };
    println!("workspace: {ws}");
    match p.auth {
        AuthKind::ApiKey => println!("auth:      api-key ({:?})", p.credential_storage),
        AuthKind::OAuth => {
            let tokens = match p.credential_storage {
                CredentialStorage::File => p.oauth_tokens.clone(),
                CredentialStorage::OsStore => keyring_store::get_secret(&name, "oauth_tokens")?
                    .and_then(|j| serde_json::from_str(&j).ok()),
            };
            match tokens {
                // Local expiry only: the server may still have revoked the token.
                Some(t) if t.is_valid() => println!("auth:      oauth (token not expired)"),
                Some(_) => println!("auth:      oauth (token expired — `nestr auth login` or it will refresh on next call)"),
                None => println!("auth:      oauth (not logged in — run `nestr auth login`)"),
            }
        }
    }
    Ok(())
}

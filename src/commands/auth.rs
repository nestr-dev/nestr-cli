use anyhow::{bail, Result};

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
            keyring_store::delete_profile(&name);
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

/// The profile's own credential. `config::resolve` would let `NESTR_API_KEY` win, and
/// logout would then end that key's session instead of the profile's.
async fn stored_bearer(name: &str, p: &Profile) -> Result<Option<String>> {
    Ok(match (p.auth, p.credential_storage) {
        (AuthKind::ApiKey, CredentialStorage::File) => p.api_key.clone(),
        (AuthKind::ApiKey, CredentialStorage::OsStore) => {
            keyring_store::get_secret(name, "api_key")?
        }
        (AuthKind::OAuth, storage) => {
            let tokens = match storage {
                CredentialStorage::File => p.oauth_tokens.clone(),
                CredentialStorage::OsStore => oauth::load_tokens_keyring(name)?,
            };
            let Some(tokens) = tokens else {
                return Ok(None);
            };
            if !tokens.is_valid() && tokens.refresh_token.is_none() {
                return Ok(None);
            }
            let resolved = oauth::resolve_token(
                name,
                &p.token_url(),
                &p.client_id(),
                storage,
                Some(&tokens),
                false,
            )
            .await;
            match resolved {
                Ok((bearer, _)) => Some(bearer),
                // The refresh token is dead too, so there is no session left.
                Err(e) if e.to_string().contains("invalid_grant") => None,
                Err(e) => return Err(e),
            }
        }
    })
}

/// End the profile's session on the server. A session the server already rejects is
/// over, and any 2xx reply counts, JSON or not.
async fn end_session(name: &str) -> Result<()> {
    let p = config::load_profile(name)?;
    if let Some(bearer) = stored_bearer(name, &p).await? {
        let reply = NestrClient::new(p.api_base(), &bearer)?
            .get::<serde_json::Value>("/users/me/logout", &[])
            .await;
        match reply {
            Ok(_)
            | Err(
                NestrError::Auth(_)
                | NestrError::NonJson {
                    status: 200..=299, ..
                },
            ) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// `nestr auth logout [profile]` — invalidate server-side and clear local creds.
pub async fn run_logout(profile: Option<String>, yes: bool) -> Result<()> {
    let global = config::load_config().unwrap_or_default();
    let name = profile.unwrap_or(global.default_profile);
    crate::safety::confirm_destructive(&format!("Log out profile '{name}'?"), yes)?;

    // Best effort: the local credentials go either way.
    if let Err(e) = end_session(&name).await {
        eprintln!(
            "warning: could not end the session on the server, so it may stay valid until it \
             expires: {}",
            crate::render::sanitize(&format!("{e:#}"))
        );
    }

    keyring_store::delete_profile(&name);
    if let Ok(mut p) = config::load_profile(&name) {
        if p.oauth_tokens.is_some() || p.api_key.is_some() {
            p.oauth_tokens = None;
            p.api_key = None;
            config::save_profile(&name, &p)?;
        }
    }
    println!("Logged out of profile '{name}'.");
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

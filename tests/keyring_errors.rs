//! A damaged keyring entry gives an error that names the profile and quotes nothing
//! from the entry. Uses an in-memory keyring, so the real one is never touched.
use std::any::Any;
use std::sync::Once;

use keyring::credential::{Credential, CredentialApi, CredentialBuilderApi};
use nestr_cli::config::CredentialStorage;
use nestr_cli::{keyring_store, oauth};

/// Read-only: the profile name picks the entry.
fn entry_of(profile: &str) -> Option<&'static str> {
    Some(match profile {
        "entry-is-a-string" => r#""Zq7Xv9Kw""#,
        "key-is-a-number" => r#"{"api_key": 73918264, "oauth_tokens": 73918264}"#,
        "tokens-are-a-string" => r#"{"oauth_tokens": "\"Zq7Xv9Kw\""}"#,
        "token-is-a-number" => r#"{"oauth_tokens": "{\"access_token\": 73918264}"}"#,
        "intact" => {
            r#"{"api_key": "k", "oauth_tokens": "{\"access_token\": \"t\", \"expiry\": 99999999999}"}"#
        }
        _ => return None,
    })
}

struct Entry(String);

impl CredentialApi for Entry {
    fn set_secret(&self, _: &[u8]) -> keyring::Result<()> {
        unreachable!("these tests only read")
    }
    fn get_secret(&self) -> keyring::Result<Vec<u8>> {
        let entry = entry_of(&self.0).ok_or(keyring::Error::NoEntry)?;
        Ok(entry.as_bytes().to_vec())
    }
    fn delete_credential(&self) -> keyring::Result<()> {
        unreachable!("these tests only read")
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

struct Memory;

impl CredentialBuilderApi for Memory {
    fn build(&self, _: Option<&str>, _: &str, user: &str) -> keyring::Result<Box<Credential>> {
        Ok(Box::new(Entry(user.to_string())))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn use_memory_keyring() {
    static SET: Once = Once::new();
    SET.call_once(|| keyring::set_default_credential_builder(Box::new(Memory)));
}

async fn token(profile: &str) -> anyhow::Result<String> {
    let url = "https://h.invalid/oauth/token";
    oauth::resolve_token(profile, url, "c", CredentialStorage::OsStore, None, false)
        .await
        .map(|(bearer, _)| bearer)
}

fn assert_quotes_nothing(profile: &str, e: &anyhow::Error) {
    for text in [format!("{e}"), format!("{e:#}"), format!("{e:?}")] {
        assert!(!text.contains("Zq7X") && !text.contains("7391"), "{text}");
        assert!(text.contains(&format!("profile '{profile}'")), "{text}");
    }
}

#[tokio::test]
async fn a_damaged_entry_is_not_quoted() {
    use_memory_keyring();
    for profile in ["entry-is-a-string", "key-is-a-number"] {
        let e = keyring_store::get_secret(profile, "api_key").unwrap_err();
        assert_quotes_nothing(profile, &e);
        assert_quotes_nothing(profile, &token(profile).await.unwrap_err());
    }
}

#[tokio::test]
async fn damaged_tokens_in_an_intact_entry_are_not_quoted() {
    use_memory_keyring();
    for profile in ["tokens-are-a-string", "token-is-a-number"] {
        assert_quotes_nothing(profile, &token(profile).await.unwrap_err());
    }
}

/// Shows the errors above come from the damage, not from the stand-in keyring.
#[tokio::test]
async fn an_intact_entry_is_read() {
    use_memory_keyring();
    let key = keyring_store::get_secret("intact", "api_key").unwrap();
    assert_eq!(key.as_deref(), Some("k"));
    assert_eq!(token("intact").await.unwrap(), "t");
}

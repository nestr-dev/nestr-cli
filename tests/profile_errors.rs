//! Runs the binary with a broken profile file: the error says where it is wrong and
//! repeats nothing from the file, which can hold credentials.

const TEXT: &str = "Zq7Xv9KwPb3Ty8Rn";
const NUMBER: &str = "7391826450173926";

/// Run `args` with one profile file; stdout and stderr together, and the exit status.
fn nestr(file: &str, args: &[&str]) -> (bool, String) {
    let home = tempfile::tempdir().unwrap();
    let profiles = home.path().join(".nestr/profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(profiles.join("broken.toml"), file).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_nestr"))
        .args(args)
        .env("NESTR_HOME", home.path())
        .env("NESTR_PROFILE", "broken")
        .env("RUST_BACKTRACE", "1")
        .env_remove("NESTR_API_KEY")
        .env_remove("NESTR_HOST")
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8(text).unwrap())
}

/// Every command that reads the file fails, says `expected` and names profile and file,
/// and shows no four characters in a row of either made-up credential.
fn check(file: &str, expected: &str) {
    for args in [
        &["me"][..],
        &["me", "-o", "json"],
        &["auth", "status", "broken"],
        &["auth", "login", "broken"],
        &["profiles", "list"],
    ] {
        let (ok, text) = nestr(file, args);
        assert!(!ok, "{args:?} should fail on {file}");
        for secret in [TEXT, NUMBER] {
            for i in 0..=secret.len() - 4 {
                assert!(!text.contains(&secret[i..i + 4]), "{args:?}: {text}");
            }
        }
        for part in ["profile 'broken'", "broken.toml", expected] {
            assert!(text.contains(part), "{args:?}: no {part:?} in {text}");
        }
    }
}

const TOP: &str = "host = \"https://h.invalid\"\nworkspace_id = \"w1\"\n";

#[test]
fn an_unclosed_string_is_not_shown() {
    for before in [
        format!("api_key = \"{TEXT}"),
        format!("[oauth_tokens]\naccess_token = \"{TEXT}"),
        format!("[oauth_tokens]\naccess_token = \"a\"\nrefresh_token = \"{TEXT}"),
    ] {
        let file = format!("{TOP}{before}\nexpiry = 1\n");
        let line = file.lines().count() - 1;
        check(&file, &format!("not valid TOML, at line {line}, column "));
    }
}

#[test]
fn an_unquoted_value_is_not_shown() {
    check(
        &format!("{TOP}api_key = {TEXT}\n"),
        "not valid TOML, at line 3",
    );
    check(&format!("{TOP}{TEXT}\n"), "not valid TOML, at line 3");
}

#[test]
fn a_duplicate_key_is_not_shown() {
    let file = format!("{TOP}api_key = \"{TEXT}\"\napi_key = \"{TEXT}\"\n");
    check(&file, "not valid TOML, at line 4, column 1.");
}

#[test]
fn a_wrong_type_is_not_shown() {
    for line in [
        format!("api_key = {NUMBER}"),
        format!("api_key = [\"{TEXT}\"]"),
        format!("oauth_tokens = \"{TEXT}\""),
        format!("oauth_tokens = {{ access_token = {NUMBER} }}"),
        format!("oauth_tokens = {{ access_token = \"a\", refresh_token = {NUMBER} }}"),
    ] {
        check(
            &format!("{TOP}{line}\n"),
            "wrong type or is not one of the allowed values, at line 3",
        );
    }
}

#[test]
fn an_unknown_variant_is_not_shown() {
    for key in ["auth", "credential_storage", "default_output_format"] {
        let file = format!("{key} = \"{TEXT}\"\n{TOP}");
        check(&file, "not one of the allowed values, at line 1, column ");
    }
}

/// The parser points a missing field at the start of the table it belongs in, so the
/// line it would quote can hold a credential.
#[test]
fn a_missing_field_is_named() {
    let key_first = format!("api_key = \"{TEXT}\"\nworkspace_id = \"w1\"\n");
    check(&key_first, "`host` is missing");
    for tokens in [
        format!("oauth_tokens = {{ refresh_token = \"{TEXT}\" }}"),
        format!("[oauth_tokens]\nrefresh_token = \"{TEXT}\""),
    ] {
        check(&format!("{TOP}{tokens}\n"), "`access_token` is missing");
    }
}

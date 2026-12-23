//! Secret references: where a secret lives, never its value.

use std::process::Command;

use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;

use crate::keychain::Keychain;
use crate::store::Store;

/// How the value is sent to the server.
#[derive(Debug, Clone, Copy, PartialEq, Default, clap::ValueEnum)]
pub enum Auth {
    #[default]
    Basic,
    Bearer,
}

impl Auth {
    pub fn as_str(self) -> &'static str {
        match self {
            Auth::Basic => "basic",
            Auth::Bearer => "bearer",
        }
    }
}

/// A reference to a Keychain item. It holds no secret value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Secret {
    pub name: String,
    pub hosts: Vec<String>,
    pub account: String,
    pub service: String,
    pub auth: Auth,
    pub description: String,
    pub scopes: String,
    pub expires: String,
}

pub fn validate(s: &Secret) -> Result<()> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    if !s.name.starts_with(plain) || !s.name.chars().all(|c| plain(c) || c == '_' || c == '-') {
        bail!("secret name '{}' must use lowercase letters, digits, '-' and '_'", s.name);
    }
    if s.hosts.is_empty() {
        bail!("a secret needs at least one --host");
    }
    for host in &s.hosts {
        if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
            bail!("'{host}' is not a host name; give it without https://, port or path (like api.example.com)");
        }
    }
    for (what, value) in [("account", &s.account), ("key name", &s.service)] {
        if value.is_empty() || value.chars().any(|c| c == '"' || c == '\\' || c.is_control()) {
            bail!("the {what} must not be empty or contain quotes, backslashes or control characters");
        }
    }
    Ok(())
}

/// Forgets a reference and, with `delete_value`, its Keychain item. Returns what to tell the user.
pub fn remove(store: &Store, kc: &dyn Keychain, name: &str, delete_value: bool) -> Result<String> {
    let s = require(store, name)?;
    if delete_value && !kc.delete(&s.service, &s.account)? {
        bail!(
            "no Keychain item for key name '{}' and account '{}', so nothing was removed; check them, or remove without --delete-value",
            s.service,
            s.account
        );
    }
    store.remove_secret(name)?;
    let fate = if delete_value { "was deleted" } else { "was left in place" };
    Ok(format!("Removed secret '{name}'. Its Keychain item {fate}."))
}

/// Like [`require`] for each name, but never repeats an unknown one: it may be a value that was
/// typed on the command line by mistake.
pub fn require_for_set(store: &Store, names: &[String]) -> Result<Vec<Secret>> {
    let all = store.list_secrets()?;
    names
        .iter()
        .map(|name| {
            all.iter().find(|s| &s.name == name).cloned().with_context(|| {
                let known: Vec<_> = all.iter().map(|s| s.name.as_str()).collect();
                format!(
                    "a name given to secret set is not registered (registered: {}). Type values at the prompt, never on the command line",
                    known.join(", ")
                )
            })
        })
        .collect()
}

const MAX_VALUE: usize = 1024;

pub fn validate_value(value: &str) -> Result<()> {
    let ok = |c: char| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '\\');
    if value.is_empty() || value.len() > MAX_VALUE || !value.chars().all(ok) {
        bail!("the value must be 1 to {MAX_VALUE} printable ASCII characters with no spaces, quotes or backslashes");
    }
    Ok(())
}

/// Replaces the stored value: delete, then add, then read back. (`add-generic-password -U` has
/// been seen to leave the old value in place.) Nothing is deleted unless the new value is usable.
pub fn rotate(kc: &dyn Keychain, s: &Secret, value: &str) -> Result<()> {
    validate_value(value)?;
    kc.delete(&s.service, &s.account)?;
    let stored = kc.add(&s.service, &s.account, value).and_then(|()| kc.find(&s.service, &s.account));
    let gone = format!("the old value was removed; run `knowledge-bae secret set {}` again", s.name);
    match stored.with_context(|| gone.clone())? {
        Some(v) if v == value => Ok(()),
        _ => bail!("what the Keychain holds does not match what you entered; {gone}"),
    }
}

/// The stored value, for handing to a tool. It may have been put in the Keychain by hand, so it is
/// checked again for characters that would break a line.
fn value(kc: &dyn Keychain, s: &Secret) -> Result<String> {
    let value = kc.find(&s.service, &s.account)?.filter(|v| !v.is_empty()).with_context(|| {
        format!("no Keychain value for '{0}'; run `knowledge-bae secret set {0}` in your own terminal", s.name)
    })?;
    if value.chars().any(char::is_control) {
        bail!("the Keychain value for '{}' contains control characters", s.name);
    }
    Ok(value)
}

/// One netrc line per host, for `curl --netrc-file`.
pub fn netrc(kc: &dyn Keychain, s: &Secret) -> Result<String> {
    let instead = format!("use `knowledge-bae secret header {}` instead", s.name);
    if s.auth == Auth::Bearer {
        bail!("netrc cannot send a bearer token; {instead}");
    }
    if s.account.contains(char::is_whitespace) {
        bail!("netrc cannot hold an account with spaces; {instead}");
    }
    let value = value(kc, s)?;
    if value.contains(|c: char| c.is_whitespace() || c == '"') {
        bail!("netrc cannot hold this value; {instead}");
    }
    Ok(s.hosts.iter().map(|host| format!("machine {host} login {} password {value}\n", s.account)).collect())
}

/// An `Authorization` header line, for `curl -H @-`.
pub fn header(kc: &dyn Keychain, s: &Secret) -> Result<String> {
    let value = value(kc, s)?;
    Ok(match s.auth {
        Auth::Basic => format!("Authorization: Basic {}\n", STANDARD.encode(format!("{}:{value}", s.account))),
        Auth::Bearer => format!("Authorization: Bearer {value}\n"),
    })
}

/// Runs `command` with the value in `var`, set for that process only. Returns its exit code.
pub fn run(kc: &dyn Keychain, s: &Secret, var: &str, command: &[String]) -> Result<i32> {
    let valid = var.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        bail!("'{var}' is not a valid environment variable name");
    }
    let (program, args) = command.split_first().context("no command to run")?;
    let status = Command::new(program)
        .args(args)
        .env(var, value(kc, s)?)
        .status()
        .with_context(|| format!("running {program}"))?;
    Ok(status.code().unwrap_or(1))
}

pub fn require(store: &Store, name: &str) -> Result<Secret> {
    let mut all = store.list_secrets()?;
    if let Some(i) = all.iter().position(|s| s.name == name) {
        return Ok(all.swap_remove(i));
    }
    let known: Vec<_> = all.iter().map(|s| s.name.as_str()).collect();
    let known = if known.is_empty() { "none".to_string() } else { known.join(", ") };
    bail!("no secret named '{name}' (registered: {known})")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn secret(name: &str) -> Secret {
        Secret {
            name: name.into(),
            hosts: vec!["x.example.com".into()],
            account: "me".into(),
            service: format!("svc-{name}"),
            ..Secret::default()
        }
    }

    #[test]
    fn hosts_must_be_bare_names() {
        for bad in ["https://x.example.com", "x.example.com/", "a b", ""] {
            let s = Secret { hosts: vec![bad.into()], ..secret("jira") };
            assert!(validate(&s).is_err(), "{bad}");
        }
        assert!(validate(&Secret { hosts: vec![], ..secret("jira") }).is_err());
        assert!(validate(&secret("jira")).is_ok());
    }

    #[test]
    fn names_and_keychain_fields_reject_unsafe_characters() {
        for bad in ["Jira", "a b", "", "-a"] {
            assert!(validate(&secret(bad)).is_err(), "name {bad:?}");
        }
        for bad in ["a\"b", "a\\b", "a\nb", ""] {
            assert!(validate(&Secret { account: bad.into(), ..secret("jira") }).is_err(), "account {bad:?}");
            assert!(validate(&Secret { service: bad.into(), ..secret("jira") }).is_err(), "service {bad:?}");
        }
    }

    #[test]
    fn unknown_names_list_the_known_ones() {
        let store = crate::store::Store::open_in_memory().unwrap();
        store.add_secret(&secret("jira")).unwrap();
        assert_eq!(require(&store, "jira").unwrap(), secret("jira"));
        let err = require(&store, "nope").unwrap_err().to_string();
        assert!(err.contains("nope") && err.contains("jira"), "{err}");
    }

    use crate::keychain::{FakeKeychain, Keychain};

    fn holding(value: &str) -> FakeKeychain {
        let kc = FakeKeychain::default();
        kc.add("svc-jira", "me", value).unwrap();
        kc
    }

    fn stored(kc: &FakeKeychain) -> Option<String> {
        kc.find("svc-jira", "me").unwrap()
    }

    #[test]
    fn rotate_replaces_the_value() {
        let kc = holding("old");
        rotate(&kc, &secret("jira"), "new").unwrap();
        assert_eq!(stored(&kc).as_deref(), Some("new"));
    }

    #[test]
    fn bad_value_leaves_the_old_item_alone() {
        let long = "x".repeat(1025);
        let kc = holding("old");
        for bad in ["", "a b", "a\"b", "a'b", "a\\b", "a\n", "é", long.as_str()] {
            assert!(rotate(&kc, &secret("jira"), bad).is_err(), "{bad:?}");
            assert_eq!(stored(&kc).as_deref(), Some("old"));
        }
        assert!(validate_value(&"x".repeat(1024)).is_ok());
    }

    #[test]
    fn failed_add_says_the_old_value_is_gone() {
        let kc = FakeKeychain { fail_add: true, ..holding("old") };
        let err = format!("{:#}", rotate(&kc, &secret("jira"), "newvalue").unwrap_err());
        assert!(err.contains("old value was removed") && err.contains("secret set jira"), "{err}");
        assert!(!err.contains("newvalue"), "{err}");
    }

    #[test]
    fn mismatch_is_an_error_that_shows_no_value() {
        let kc = FakeKeychain { corrupt_add: true, ..FakeKeychain::default() };
        let err = format!("{:#}", rotate(&kc, &secret("jira"), "newvalue").unwrap_err());
        assert!(err.contains("does not match"), "{err}");
        assert!(!err.contains("newvalue") && !err.contains("stale"), "{err}");
    }

    fn two_hosts() -> Secret {
        Secret { hosts: vec!["a.example.com".into(), "b.example.com".into()], ..secret("jira") }
    }

    #[test]
    fn netrc_has_one_line_per_host() {
        assert_eq!(
            netrc(&holding("tok"), &two_hosts()).unwrap(),
            "machine a.example.com login me password tok\nmachine b.example.com login me password tok\n"
        );
    }

    #[test]
    fn header_forms() {
        let kc = holding("tok");
        assert_eq!(header(&kc, &secret("jira")).unwrap(), "Authorization: Basic bWU6dG9r\n");
        let bearer = Secret { auth: Auth::Bearer, ..secret("jira") };
        assert_eq!(header(&kc, &bearer).unwrap(), "Authorization: Bearer tok\n");
    }

    #[test]
    fn netrc_refuses_bearer_and_names_header() {
        let bearer = Secret { auth: Auth::Bearer, ..secret("jira") };
        let err = netrc(&holding("tok"), &bearer).unwrap_err().to_string();
        assert!(err.contains("secret header"), "{err}");
    }

    #[test]
    fn netrc_refuses_an_account_with_spaces() {
        let s = Secret { account: "my user".into(), ..secret("jira") };
        let kc = FakeKeychain::default();
        kc.add("svc-jira", "my user", "tok").unwrap();
        let err = netrc(&kc, &s).unwrap_err().to_string();
        assert!(err.contains("secret header"), "{err}");
    }

    #[test]
    fn missing_item_is_an_error_naming_secret_set() {
        let kc = FakeKeychain::default();
        for result in [netrc(&kc, &secret("jira")), header(&kc, &secret("jira"))] {
            let err = result.unwrap_err().to_string();
            assert!(err.contains("secret set jira"), "{err}");
        }
    }

    fn sh(script: &str) -> Vec<String> {
        vec!["sh".into(), "-c".into(), script.into()]
    }

    #[test]
    fn run_sets_the_variable_for_the_child_only() {
        let kc = holding("tok");
        let s = secret("jira");
        assert_eq!(run(&kc, &s, "KB_T", &sh("test \"$KB_T\" = tok")).unwrap(), 0);
        assert!(std::env::var("KB_T").is_err());
        assert_eq!(run(&kc, &s, "KB_T", &sh("exit 3")).unwrap(), 3);
        for bad in ["", "1A", "A-B", "A=B"] {
            assert!(run(&kc, &s, bad, &sh("true")).is_err(), "{bad:?}");
        }
    }

    fn registered() -> Store {
        let store = Store::open_in_memory().unwrap();
        store.add_secret(&secret("jira")).unwrap();
        store
    }

    #[test]
    fn delete_value_with_no_item_keeps_the_reference_and_says_so() {
        let store = registered();
        let kc = FakeKeychain::default();
        let err = remove(&store, &kc, "jira", true).unwrap_err().to_string();
        assert!(err.contains("svc-jira") && err.contains("nothing was removed"), "{err}");
        assert!(require(&store, "jira").is_ok());

        assert!(remove(&store, &holding("tok"), "jira", true).unwrap().contains("was deleted"));
        assert!(require(&store, "jira").is_err());
    }

    #[test]
    fn set_never_repeats_an_unknown_name() {
        let names = ["jira".to_string(), "PastedToken123".to_string()];
        let err = require_for_set(&registered(), &names).unwrap_err().to_string();
        assert!(!err.contains("PastedToken123"), "{err}");
        assert!(err.contains("at the prompt") && err.contains("jira"), "{err}");
    }
}

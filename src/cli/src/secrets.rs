//! Secret references: where a secret lives, never its value.

use anyhow::{bail, Context, Result};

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
    for (what, value) in [("account", &s.account), ("service", &s.service)] {
        if value.is_empty() || value.chars().any(|c| c == '"' || c == '\\' || c.is_control()) {
            bail!("the {what} must not be empty or contain quotes, backslashes or control characters");
        }
    }
    Ok(())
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
}

//! Secret references: where a secret lives, never its value.

use anyhow::{bail, Result};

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
}

//! Access to the values themselves, through the macOS `security` tool.

use std::io::Write;
use std::process::{Command, Output, Stdio};

use anyhow::{bail, Context, Result};

pub trait Keychain {
    fn find(&self, service: &str, account: &str) -> Result<Option<String>>;
    fn add(&self, service: &str, account: &str, value: &str) -> Result<()>;
    /// False when there was nothing to delete.
    fn delete(&self, service: &str, account: &str) -> Result<bool>;
}

const SECURITY: &str = "/usr/bin/security";
/// `security`'s exit status for "no such item".
const NOT_FOUND: i32 = 44;

pub struct SecurityCli;

impl SecurityCli {
    fn require_macos() -> Result<()> {
        if !cfg!(target_os = "macos") {
            bail!("secrets need macOS for now; Windows is tracked in issue #14");
        }
        Ok(())
    }

    /// Runs a subcommand that takes no secret. `None` when the item does not exist.
    fn run(subcommand: &str, service: &str, account: &str, extra: &[&str]) -> Result<Option<Output>> {
        Self::require_macos()?;
        let out = Command::new(SECURITY)
            .args([subcommand, "-s", service, "-a", account])
            .args(extra)
            .output()
            .context("running /usr/bin/security")?;
        if out.status.code() == Some(NOT_FOUND) {
            return Ok(None);
        }
        if !out.status.success() {
            bail!("security {subcommand} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(Some(out))
    }
}

impl Keychain for SecurityCli {
    fn find(&self, service: &str, account: &str) -> Result<Option<String>> {
        let Some(out) = Self::run("find-generic-password", service, account, &["-w"])? else {
            return Ok(None);
        };
        let mut value = String::from_utf8(out.stdout).map_err(|_| anyhow::anyhow!("the Keychain item is not text"))?;
        if value.ends_with('\n') {
            value.pop();
        }
        Ok(Some(value))
    }

    /// The command goes to `security -i` on stdin, so the value is never in a process's arguments.
    /// Callers must have rejected quotes, backslashes and newlines in all three strings.
    fn add(&self, service: &str, account: &str, value: &str) -> Result<()> {
        Self::require_macos()?;
        let mut child = Command::new(SECURITY)
            .arg("-i")
            .stdin(Stdio::piped())
            // Captured and dropped: `security` can echo the command, which holds the value.
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("running /usr/bin/security")?;
        let command = format!("add-generic-password -s \"{service}\" -a \"{account}\" -w \"{value}\"\n");
        child.stdin.take().context("no stdin for security")?.write_all(command.as_bytes())?;
        if !child.wait_with_output()?.status.success() {
            bail!("security could not add the item");
        }
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool> {
        Ok(Self::run("delete-generic-password", service, account, &[])?.is_some())
    }
}

#[cfg(test)]
mod fake {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// An in-memory keychain with switches for the ways the real one can fail.
    #[derive(Default)]
    pub struct FakeKeychain {
        pub items: RefCell<HashMap<(String, String), String>>,
        pub fail_add: bool,
        pub corrupt_add: bool,
    }

    impl Keychain for FakeKeychain {
        fn find(&self, service: &str, account: &str) -> Result<Option<String>> {
            Ok(self.items.borrow().get(&(service.into(), account.into())).cloned())
        }
        fn add(&self, service: &str, account: &str, value: &str) -> Result<()> {
            if self.fail_add {
                anyhow::bail!("the keychain is locked");
            }
            let value = if self.corrupt_add { "stale".to_string() } else { value.to_string() };
            self.items.borrow_mut().insert((service.into(), account.into()), value);
            Ok(())
        }
        fn delete(&self, service: &str, account: &str) -> Result<bool> {
            Ok(self.items.borrow_mut().remove(&(service.into(), account.into())).is_some())
        }
    }
}

#[cfg(test)]
pub use fake::FakeKeychain;

#[cfg(all(test, target_os = "macos"))]
mod real_keychain {
    use super::*;

    #[test]
    #[ignore = "writes a dummy item to the login Keychain"]
    fn add_find_delete_round_trip() {
        let (service, account) = ("knowledge-bae test item", "kb test");
        let kc = SecurityCli;
        kc.delete(service, account).unwrap();
        assert_eq!(kc.find(service, account).unwrap(), None);
        for value in ["dummy", &"d".repeat(1024), "a$b`c;d|e&f(g)*h?i~j#k{l}"] {
            kc.delete(service, account).unwrap();
            kc.add(service, account, value).unwrap();
            assert_eq!(kc.find(service, account).unwrap().as_deref(), Some(value));
        }
        assert!(kc.delete(service, account).unwrap());
        assert!(!kc.delete(service, account).unwrap());
    }
}

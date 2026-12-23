//! Finding keys a person already has, in shell profiles and `.envrc` files. Never reports a value.

use std::path::{Path, PathBuf};

use regex::Regex;

use crate::repos;
use crate::secrets::Secret;

const PROFILES: &[&str] = &[".zshrc", ".zprofile", ".zshenv", ".zlogin", ".bashrc", ".bash_profile", ".profile"];
const SECRET_WORDS: &[&str] = &["TOKEN", "KEY", "SECRET", "PASSWORD", "PASSWD"];
/// Variables with these endings hold where something is, not the thing itself.
const NOT_SECRET_ENDINGS: &[&str] = &["_PATH", "_FILE", "_DIR", "_URL"];
const NAME_ENDINGS: &[&str] = &["-api-token", "-api-key", "-token", "-key", "-secret", "-password", "-passwd"];

/// Something found on one line. It holds no value, so none can be printed.
#[derive(Debug, PartialEq)]
pub struct Finding {
    line: usize,
    var: Option<String>,
    exported: bool,
    kind: Kind,
}

#[derive(Debug, PartialEq)]
enum Kind {
    /// Read from the Keychain. `None` where the script uses a variable instead of a literal.
    Keychain { key_name: Option<String>, account: Option<String> },
    Plaintext,
}

pub fn scan_text(text: &str) -> Vec<Finding> {
    let assignment = Regex::new(r"^\s*(export\s+)?([A-Za-z_][A-Za-z0-9_]*)=(.*)$").expect("valid regex");
    let flag = Regex::new(r#"(?:^|\s)-([sa])\s*(?:"([^"]*)"|'([^']*)'|([^\s"'()|;&<>]+))"#).expect("valid regex");
    let mut found = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let parts = assignment.captures(line);
        let var = parts.as_ref().map(|c| c[2].to_string());
        let exported = parts.as_ref().is_some_and(|c| c.get(1).is_some());
        let kind = if let Some((_, after)) = line.split_once("find-generic-password") {
            let (mut key_name, mut account) = (None, None);
            for c in flag.captures_iter(after) {
                let value = c.get(2).or_else(|| c.get(3)).or_else(|| c.get(4)).map_or("", |m| m.as_str());
                let literal = (!value.is_empty() && !value.contains('$')).then(|| value.to_string());
                match &c[1] {
                    "s" => key_name = literal,
                    _ => account = literal,
                }
            }
            Kind::Keychain { key_name, account }
        } else {
            match &parts {
                Some(c) if is_secret_name(&c[2]) && is_literal(&c[3]) => Kind::Plaintext,
                _ => continue,
            }
        };
        found.push(Finding { line: i + 1, var, exported, kind });
    }
    found
}

fn is_secret_name(var: &str) -> bool {
    let var = var.to_ascii_uppercase();
    SECRET_WORDS.iter().any(|w| var.contains(w)) && !NOT_SECRET_ENDINGS.iter().any(|e| var.ends_with(e))
}

/// Whether the right-hand side is a value written out, not a reference, a command or a path.
fn is_literal(rhs: &str) -> bool {
    let rhs = rhs.trim();
    if let Some(quoted) = rhs.strip_prefix('\'') {
        return !quoted.starts_with('\'') && !quoted.is_empty();
    }
    let value = rhs.strip_prefix('"').unwrap_or(rhs);
    !value.is_empty() && !value.starts_with(['"', '$', '`', '/', '~', '(', '#', ';'])
}

/// The profiles in `home`, then `.envrc` in each folder and the repos beneath it. Existing files only.
pub fn files(home: &Path, dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = PROFILES.iter().map(|f| home.join(f)).collect();
    for dir in dirs {
        candidates.push(dir.join(".envrc"));
        candidates.extend(repos::find_repos(dir).into_iter().map(|repo| dir.join(repo).join(".envrc")));
    }
    let mut found: Vec<PathBuf> = Vec::new();
    for file in candidates {
        if file.is_file() && !found.contains(&file) {
            found.push(file);
        }
    }
    found
}

fn suggested_name(from: &str) -> String {
    let dashed = dashed(from);
    let short = NAME_ENDINGS.iter().find_map(|e| dashed.strip_suffix(e)).unwrap_or(&dashed);
    if short.is_empty() { dashed.clone() } else { short.to_string() }
}

/// Lowercase with only letters, digits and dashes, which `secret add` accepts as a name.
fn dashed(text: &str) -> String {
    let mapped: String =
        text.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    mapped.trim_matches('-').to_string()
}

fn quoted(value: &str) -> String {
    if value.chars().all(|c| c.is_ascii_alphanumeric() || "@._-+".contains(c)) {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', r"'\''"))
    }
}

pub fn report(results: &[(PathBuf, Vec<Finding>)], registered: &[Secret]) -> String {
    let mut out = String::new();
    for (file, findings) in results {
        for f in findings {
            let var = f.var.as_deref().unwrap_or("(no variable)");
            let at = format!("{}:{}  {var}", file.display(), f.line);
            match &f.kind {
                Kind::Keychain { key_name, account } => {
                    out.push_str(&format!("{at}  in Keychain\n"));
                    let known = registered.iter().find(|s| {
                        Some(&s.service) == key_name.as_ref() && account.as_ref().is_none_or(|a| *a == s.account)
                    });
                    if let Some(s) = known {
                        out.push_str(&format!("    already registered as {}\n", s.name));
                        continue;
                    }
                    let name = suggested_name(f.var.as_deref().or(key_name.as_deref()).unwrap_or("name"));
                    let key = key_name.as_deref().map_or("<key-name>".to_string(), quoted);
                    let account = account.as_deref().map_or("<account>".to_string(), quoted);
                    out.push_str(&format!(
                        "    knowledge-bae secret add {name} --key-name {key} --account {account} --host <host>\n"
                    ));
                }
                Kind::Plaintext => {
                    let name = suggested_name(var);
                    let key = dashed(var);
                    let export = if f.exported { "export " } else { "" };
                    out.push_str(&format!(
                        "{at}  PLAINTEXT\n    \
                         knowledge-bae secret add {name} --key-name {key} --account <account> --host <host>\n    \
                         knowledge-bae secret set {name}\n    \
                         then replace line {line} with:\n    \
                         {export}{var}=\"$(security find-generic-password -s {key} -a <account> -w)\"\n",
                        line = f.line
                    ));
                }
            }
        }
    }
    if out.is_empty() {
        return "No keys found.\n".to_string();
    }
    if results.iter().any(|(_, f)| f.iter().any(|f| f.kind == Kind::Plaintext)) {
        out.push_str(
            "\nFor plaintext keys: run `secret set` before editing the line, and paste a newly issued token if you can, \
             since the old one has been sitting in a file. After editing an .envrc, run `direnv allow`.\n",
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::Secret;

    fn report_of(text: &str, registered: &[Secret]) -> String {
        report(&[(PathBuf::from("/h/.zshrc"), scan_text(text))], registered)
    }

    #[test]
    fn keychain_lookups_give_the_add_command() {
        for line in [
            r#"export JIRA_API_TOKEN="$(security find-generic-password -s my-jira -a me@x.com -w)""#,
            r#"JIRA_API_TOKEN=$(/usr/bin/security find-generic-password -w -a 'me@x.com' -s "my-jira" 2>/dev/null)"#,
        ] {
            let out = report_of(line, &[]);
            assert!(out.contains("/h/.zshrc:1") && out.contains("in Keychain"), "{out}");
            assert!(out.contains("secret add jira --key-name my-jira --account me@x.com --host <host>"), "{out}");
        }
    }

    #[test]
    fn keychain_placeholders_and_registered_keys() {
        let out = report_of(r#"export A_TOKEN="$(security find-generic-password -s a-key -a "$USER" -w)""#, &[]);
        assert!(out.contains("--account <account>"), "{out}");

        let known = Secret { name: "mine".into(), service: "a-key".into(), account: "me".into(), ..Secret::default() };
        let out = report_of("A_TOKEN=$(security find-generic-password -s a-key -a me -w)", &[known]);
        assert!(out.contains("already registered as mine") && !out.contains("secret add"), "{out}");
    }

    #[test]
    fn plaintext_is_reported_with_commands_and_never_shown() {
        let text = "# comment\nexport NPM_TOKEN=abc123secret\n  DB_PASSWORD='p$ss word'\n";
        let out = report_of(text, &[]);
        assert!(!out.contains("abc123secret") && !out.contains("p$ss"), "{out}");
        for needle in [
            "/h/.zshrc:2",
            "PLAINTEXT",
            "secret add npm --key-name npm-token --account <account> --host <host>",
            "secret set npm",
            r#"export NPM_TOKEN="$(security find-generic-password -s npm-token -a <account> -w)""#,
            "/h/.zshrc:3",
            "secret set db",
        ] {
            assert!(out.contains(needle), "{needle}\n{out}");
        }
    }

    #[test]
    fn lines_that_are_not_secrets_are_skipped() {
        for line in [
            "# export OLD_TOKEN=abc",
            "export EDITOR=vim",
            "export API_TOKEN=$OTHER",
            "export API_TOKEN=\"${OTHER}\"",
            "export API_TOKEN=$(pass show x)",
            "export API_TOKEN=",
            "export API_TOKEN=\"\"",
            "export SSH_KEY_PATH=id_rsa",
            "export TOKEN_URL=https://x",
            "export GPG_KEY=~/.gnupg/key",
        ] {
            assert!(scan_text(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn nothing_found_says_so() {
        assert!(report(&[], &[]).contains("No keys found"));
    }

    #[test]
    fn files_cover_profiles_and_envrc_in_folders_and_their_repos() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(".zshrc"), "").unwrap();
        std::fs::create_dir_all(project.path().join("repo/.git")).unwrap();
        for f in [".envrc", "repo/.envrc"] {
            std::fs::write(project.path().join(f), "").unwrap();
        }
        let found = files(home.path(), &[project.path().to_path_buf(), project.path().to_path_buf()]);
        assert_eq!(found, vec![
            home.path().join(".zshrc"),
            project.path().join(".envrc"),
            project.path().join("repo/.envrc"),
        ]);
    }
}

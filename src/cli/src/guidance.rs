//! The section `secret setup` keeps in CLAUDE.md / AGENTS.md.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::secrets::Secret;

const START: &str = "<!-- knowledge-bae:secrets:start -->";
const END: &str = "<!-- knowledge-bae:secrets:end -->";

const HOW_TO: &str = r#"```sh
curl --netrc-file <(knowledge-bae secret netrc NAME) https://HOST/...
knowledge-bae secret header NAME | curl -H @- https://HOST/...
```

For tools that read an environment variable: `knowledge-bae secret run NAME --env VAR -- <command>`.

**Hard rules for secrets**

1. Never run `knowledge-bae secret netrc` or `secret header` on its own. Use it only as `<( ... )` or piped straight into the tool that consumes it. Never redirect it to a file, capture it in a variable or `$( ... )`, or pipe it to `cat`, `tee` or `head`.
2. Never add `curl -v`, `--trace` or `set -x` to these commands; they print the header.
3. Never use `curl -u` or `--user`, or write a token into a `-H` argument.
4. Never run `knowledge-bae secret set`. Ask the user to run it in their own terminal.
5. Never use `secret run` with a command that prints its environment. Never expand that variable into a command's arguments (`sh -c 'curl -H "... $VAR"'` exposes it); the program must read it from its environment.
6. For more than one call (loops, pagination, several requests), write a script file containing the piped commands and run it. The file holds secret names, never values.
"#;

/// The whole section, markers included. It names secrets but not where they are kept, because a
/// project's CLAUDE.md may be committed.
pub fn block(secrets: &[Secret]) -> String {
    // One line each, and nothing that could be mistaken for a marker.
    let clean = |text: &str| text.replace(['\n', '\r'], " ").replace("<!--", "");
    let list: String = secrets
        .iter()
        .map(|s| {
            let about = if s.description.is_empty() { String::new() } else { format!(": {}", clean(&s.description)) };
            format!("- `{}`{about} ({} auth, {})\n", s.name, s.auth.as_str(), s.hosts.join(", "))
        })
        .collect();
    let list = if list.is_empty() { "- none registered yet\n".to_string() } else { list };
    format!(
        "{START}\n## Secrets\n\nWhen a command needs one of these secrets, get it through `knowledge-bae`. \
         Never read or print the value.\n\n{list}\n{HOW_TO}{END}\n"
    )
}

/// Replaces the section between the markers, or appends it. Refuses a file whose markers are unpaired.
pub fn upsert(existing: &str, block: &str) -> Result<String> {
    let starts: Vec<_> = existing.match_indices(START).map(|(i, _)| i).collect();
    let ends: Vec<_> = existing.match_indices(END).map(|(i, _)| i).collect();
    match (starts.as_slice(), ends.as_slice()) {
        ([], []) => Ok(match existing.trim_end() {
            "" => block.to_string(),
            text => format!("{text}\n\n{block}"),
        }),
        (&[start], &[end]) if start < end => {
            let after = &existing[end + END.len()..];
            let after = after.strip_prefix('\n').unwrap_or(after);
            Ok(format!("{}{block}{after}", &existing[..start]))
        }
        _ => bail!("the knowledge-bae secrets markers are unpaired or repeated; fix them by hand first"),
    }
}

/// The files to write: the user's CLAUDE.md, or whichever of CLAUDE.md and AGENTS.md a folder has.
pub fn targets(dir: Option<&Path>) -> Result<Vec<PathBuf>> {
    let Some(dir) = dir else {
        let home = dirs::home_dir().context("could not find your home directory")?;
        return Ok(vec![home.join(".claude").join("CLAUDE.md")]);
    };
    if !dir.is_dir() {
        bail!("{} is not a directory", dir.display());
    }
    let found: Vec<_> = ["CLAUDE.md", "AGENTS.md"].iter().map(|f| dir.join(f)).filter(|p| p.exists()).collect();
    Ok(if found.is_empty() { vec![dir.join("CLAUDE.md")] } else { found })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::tests::secret;
    use crate::secrets::Secret;

    #[test]
    fn block_has_names_and_rules_but_no_keychain_details() {
        let s = Secret {
            account: "private-account".into(),
            service: "private-service".into(),
            description: "Issue tracker".into(),
            ..secret("jira")
        };
        let b = block(&[s]);
        for needle in [START, END, "## Secrets", "jira", "Issue tracker", "x.example.com", "Never run", "script file", "--netrc-file <(knowledge-bae secret netrc NAME)", "Never expand that variable"] {
            assert!(b.contains(needle), "{needle}");
        }
        assert!(!b.contains("private-account") && !b.contains("private-service"));
    }

    #[test]
    fn upsert_appends_then_replaces_in_place() {
        let first = block(&[secret("one")]);
        let appended = upsert("# Mine\n", &first).unwrap();
        assert_eq!(appended, format!("# Mine\n\n{first}"));
        assert_eq!(upsert(&appended, &first).unwrap(), appended);
        assert_eq!(upsert("", &first).unwrap(), first);

        let second = block(&[secret("two")]);
        let edited = format!("{appended}\n## After\n");
        assert_eq!(upsert(&edited, &second).unwrap(), format!("# Mine\n\n{second}\n## After\n"));
    }

    #[test]
    fn upsert_refuses_a_lone_marker() {
        let b = block(&[]);
        for broken in [format!("{START}\ntext\n"), format!("text\n{END}\n"), format!("{END}\n{START}\n"), format!("{b}{b}")] {
            assert!(upsert(&broken, &b).is_err(), "{broken}");
        }
    }

    #[test]
    fn targets_for_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("CLAUDE.md");
        let agents = dir.path().join("AGENTS.md");
        assert_eq!(targets(Some(dir.path())).unwrap(), vec![claude.clone()]);
        std::fs::write(&agents, "").unwrap();
        assert_eq!(targets(Some(dir.path())).unwrap(), vec![agents.clone()]);
        std::fs::write(&claude, "").unwrap();
        assert_eq!(targets(Some(dir.path())).unwrap(), vec![claude, agents]);
        assert!(targets(Some(&dir.path().join("missing"))).is_err());
    }
}

//! Installs the bundled Claude Code skill, so one `cargo install` covers both.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// The skill is compiled into the binary, so it always matches the commands in this build.
const SKILL: &str = include_str!("../../../skills/knowledge-bae/SKILL.md");
const NAME: &str = "knowledge-bae";

/// `~/.claude/skills`, where Claude Code looks for personal skills.
pub fn personal_skills_dir() -> Result<PathBuf> {
    Ok(dirs::home_dir().context("could not find your home directory")?.join(".claude").join("skills"))
}

/// Writes `<skills_dir>/knowledge-bae/SKILL.md`. Returns the file and whether it replaced an older copy.
pub fn install(skills_dir: &Path) -> Result<(PathBuf, bool)> {
    let dir = skills_dir.join(NAME);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let file = dir.join("SKILL.md");
    let replaced = file.exists();
    std::fs::write(&file, SKILL).with_context(|| format!("writing {}", file.display()))?;
    Ok((file, replaced))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_skill_has_valid_frontmatter() {
        let rest = SKILL.strip_prefix("---\n").expect("starts with frontmatter");
        let (front, _body) = rest.split_once("\n---\n").expect("frontmatter is closed");
        assert!(front.lines().any(|l| l == "name: knowledge-bae"));
        let description = front.lines().find_map(|l| l.strip_prefix("description: ")).unwrap();
        assert!(description.len() > 100, "the description is what makes Claude pick this skill");
    }

    #[test]
    fn skill_covers_projects_summaries_and_the_export_prompt() {
        for needle in [
            "project add",
            "project summary-style",
            "project week-start",
            "project activity",
            "project export",
            "project import",
            "project repos",
            "--delete-note",
            "one project per product",
            "need not match",
            "Is this one project",
            "--exclude",
            "--include",
            "no commits:",
            "2-3 sentences",
            "Weekly Summaries/",
            "approv",
        ] {
            assert!(SKILL.contains(needle), "the skill should mention `{needle}`");
        }
        let (front, _) = SKILL.strip_prefix("---\n").unwrap().split_once("\n---\n").unwrap();
        assert!(front.contains("timesheet"), "the description is what makes Claude pick this skill for timesheet requests");
    }

    #[test]
    fn skill_covers_secrets_and_the_hard_rules() {
        for needle in [
            "secret add",
            "secret set",
            "secret netrc",
            "secret header",
            "secret run",
            "secret setup",
            "Never run `knowledge-bae secret netrc`",
            "Never expand that variable",
            "secret scan",
            "--key-name",
            "curl -u",
            "script file",
        ] {
            assert!(SKILL.contains(needle), "the skill should mention `{needle}`");
        }
    }

    #[test]
    fn installs_then_refreshes() {
        let dir = tempfile::tempdir().unwrap();
        let (file, replaced) = install(dir.path()).unwrap();
        assert!(!replaced);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SKILL);
        assert!(file.ends_with("knowledge-bae/SKILL.md"));

        std::fs::write(&file, "old").unwrap();
        let (_, replaced) = install(dir.path()).unwrap();
        assert!(replaced);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SKILL);
    }
}

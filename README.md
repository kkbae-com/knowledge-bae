# knowledge-bae

Local semantic search for an [Obsidian](https://obsidian.md) vault, for AI agents such as Claude Code, driven by a skill that runs the command line tool.

It also [tracks your projects](#projects-and-weekly-summaries) for weekly timesheet summaries, and [keeps agents from exposing your API tokens](#secrets).

A personal tool: one binary, no server, no cloud account, nothing leaves your machine.

> **Status:** early. Indexing, search and the git hooks work from the command line. The Claude Code skill is a first draft; progress is tracked in [issue #2](https://github.com/kkbae-com/knowledge-bae/issues/2).

## How it works

```
Obsidian vault (git) ──post-commit hook──▶ knowledge-bae ingest ──▶ local index (SQLite)
                                                                          ▲
Claude Code ──skill──▶ knowledge-bae search ───────────────────────────┘
```

One Rust binary: the CLI an agent (or you) runs, and the ingest that git hooks run. See [Commands](#commands).

- **Index:** a single SQLite file stored outside the vault. It is derived data and can always be rebuilt from the vault.
- **Embeddings:** a small quantized model (bge-small) run in-process. It loads on first use and takes about 175 MB of RAM; a session that never searches stays around 10 MB. No API keys.
- **Staying current:** the Obsidian Git plugin auto-commits the vault; git hooks re-index only the changed markdown files.
- **No chat completion:** the agent does the reasoning. knowledge-bae only stores and retrieves.
- **Secrets:** the index records where each one is kept, never its value. Values stay in the macOS Keychain.

## Onboarding

The skill walks an agent through setup (see [Use it with an agent](#get-started)):

- choosing and locating your vault
- installing prerequisites (git, the Obsidian Git plugin)
- installing the git hooks that send vault updates to the indexer
- running the initial ingestion

## Layout

- `src/cli` - the Rust command line tool

## Prerequisites

- **[Obsidian](https://obsidian.md)** with your notes as a vault.
- **git**, with the vault as a git repository (`git init` in the vault folder if it isn't one yet).
- **The [Obsidian Git](https://github.com/Vinzent03/obsidian-git) community plugin** (Settings > Community plugins > Browse > "Git"), enabled and set to commit automatically. knowledge-bae re-indexes on each commit, so uncommitted edits aren't searchable until the plugin commits them. After you install the plugin, `knowledge-bae obsidian setup` can enable it and turn on automatic commits for you.
- **Rust 1.88+** to build and install knowledge-bae from this repo.
- **macOS**, only for [secrets](#secrets). Windows support is [issue #14](https://github.com/kkbae-com/knowledge-bae/issues/14).

The index is kept current by git hooks in the vault, installed with `knowledge-bae hooks install` (see [Commands](#commands)).

## Get started

1. Install the tool and its Claude Code skill. The skill is built into the binary.

   ```bash
   cargo install --path src/cli      # installs `knowledge-bae`
   knowledge-bae skill install       # ~/.claude/skills, every project
   ```

   Use `knowledge-bae skill install --dir .claude/skills` instead to add it to just one project.

2. Start a new Claude Code session and ask it to set up your vault, or ask a question your notes might answer. The skill teaches the agent how to search and read results, and walks it through onboarding a vault, creating one from your stored structure instructions, and reorganizing one. The first search or index downloads the embedding model (about 65 MB).

Re-run `skill install` after upgrading to refresh the skill.

### Without an agent

Everything the skill does is a command, so you can do it by hand:

```bash
knowledge-bae vault add ~/path/to/vault
knowledge-bae ingest --vault <name> --all
knowledge-bae hooks install --vault <name>   # keep the index current from now on
knowledge-bae search "how do I deploy the api"
```

Any other agent that can run shell commands can use `knowledge-bae search "<query>"` the same way. An MCP server for clients without a shell (Copilot chat, the Claude desktop app) may follow if it is needed.

The index lives in your platform data directory (override with `KNOWLEDGE_BAE_DB`). It is derived data: delete it and run `ingest --all` to rebuild. See [Commands](#commands) for everything.

## Commands

Run `knowledge-bae <command> --help` for every flag.

### `vault`

Manages the vaults that get indexed. You can register several.

| Command | What it does |
|---|---|
| `vault add <path> [--name N] [--structure-file F]` | Registers the folder as a vault. The name defaults to the folder name. `--structure-file` stores instructions for how the vault should be organized, which the create/reorganize prompts will use. |
| `vault list` | Shows each registered vault, its path, and whether structure instructions are set. |
| `vault structure [name] [--set-file F \| --set-default]` | Shows the instructions for how the vault should be organized, or replaces them from a file or with the built-in developer layout (projects, stories, bugs, investigations; see `src/cli/defaults/vault-structure.md`). An agent reads these when creating or reorganizing a vault. |
| `vault remove <name>` | Unregisters the vault and deletes its index data. The vault's files are never touched. |

### `hooks`

Installs the git hooks that keep the index current, so you never run `ingest` by hand after the first time. The vault must be a git repository (run `git init` there first if not). Run `install` from the installed binary (`cargo install --path src/cli`), not a `cargo build` copy, because the hooks call the binary by absolute path.

| Command | What it does |
|---|---|
| `hooks install [--vault N]` | Adds a marked block to `post-commit`, `post-merge`, `post-checkout` and `post-rewrite`. Safe to re-run: it refreshes the block (for example after the binary moves). Existing hook content is kept, and a hook that isn't a shell script is refused. |
| `hooks uninstall [--vault N]` | Removes only the knowledge-bae block, and deletes a hook file that has nothing else in it. |
| `hooks status [--vault N]` | Shows which of the four hooks are installed. |

`post-commit` runs `ingest --changed`, which reads exactly what the commit changed. The other three run `ingest --all`, which is cheap when nothing changed because unchanged notes are skipped by hash and the model never loads. Together they cover commits, pulls, branch switches and rebases. Hooks run in the background so a commit never waits on them, and their output goes to `hooks.log` next to the index file.

### `ingest`

Brings the index up to date with a vault. Pass `--vault <name or path>`; if you leave it out, the vault containing the current directory is used (which is how git hooks run it), or the only registered vault.

| Command | What it does |
|---|---|
| `ingest --all` | Walks the whole vault. New and edited notes are re-chunked and embedded, unchanged notes are skipped, and notes that no longer exist are removed. Safe to run any time; it is also how you rebuild after deleting the index or switching models. |
| `ingest --changed` | Indexes only what the latest git commit changed: additions, edits, deletions and renames. Moving a note to another folder reuses its embeddings. This is what the `post-commit` hook runs. |
| `ingest --changed --from <rev> --to <rev>` | Same, for the changes between two revisions, e.g. `--from ORIG_HEAD --to HEAD` for a `post-merge` hook. |

Only markdown files are indexed. Hidden folders (`.obsidian`, `.trash`, `.git`) and anything matched by Obsidian's "Excluded files" setting are skipped. A file that can't be read is reported and skipped; it doesn't stop the run.

### `search "<query>"`

Finds the chunks closest in meaning to the query and prints each with its score, note title and headings, vault and path, and a short excerpt. `--vault <name>` limits it to one vault (default: all) and `-n <count>` sets how many results (default 5). The first search in a process loads the embedding model, which takes about a second.

### `doctor`

Checks that everything is wired up and says what to fix: git is installed; the Obsidian Git plugin is installed, enabled and committing; the index opens; each vault's folder exists; its hooks are installed and still point at a binary that exists (a moved or rebuilt binary is the usual cause of silent staleness); the notes on disk match what's indexed; and whether structure instructions are set. Exits non-zero if anything is broken, so an agent can run it to verify setup.

### `status`

Shows where the index file is, which embedding model it uses, and how many vaults, notes and chunks it holds. Chunks "without embeddings" means a run was interrupted or the model changed; run `ingest --all` to fill them in.

### `obsidian`

Checks and fixes the one part of Obsidian's configuration knowledge-bae depends on: the Obsidian Git plugin. Both take `--vault` (default: the vault containing the current directory).

| Command | What it does |
|---|---|
| `obsidian check` | Reports whether the vault has been opened in Obsidian, the plugin is installed and enabled, automatic commits are on, and whether the vault has a git remote and the plugin pushes and pulls on commit. |
| `obsidian setup [--interval N]` | Adds the plugin to `.obsidian/community-plugins.json` and, only if no automatic commit is configured, sets a commit interval (default 5 minutes). If the vault has no git remote it also turns off push and pull on commit (`disablePush`, `pullBeforePush`), which would only fail. Other settings and plugins, and any interval you already chose, are left untouched. It refuses (and changes nothing) if the plugin isn't installed or a config file isn't valid JSON. |

It can't install the plugin itself; do that in Obsidian (Settings > Community plugins > Browse). Restart Obsidian after `setup` changes anything, because Obsidian keeps its settings in memory and may overwrite a file edited behind its back. `doctor` reports the same checks.

### `skill install`

Copies the bundled Claude Code skill into `~/.claude/skills/knowledge-bae/` (or `--dir` for another skills folder). The skill is compiled into the binary, so it always matches the commands in the build you installed.

## Projects and weekly summaries

Track your projects and get a short timesheet entry for each one every week.

```bash
knowledge-bae project add billing --dir ~/code/billing-api --dir ~/code/billing-web \
  --vault work --location "projects/billing" --number P-1234 --description "Invoicing"
knowledge-bae project activity --week last     # commits + changed notes, per project
knowledge-bae project repos billing            # which of its repos had commits last week
knowledge-bae project summary-style billing    # how its summaries are written
knowledge-bae project week-start monday        # default is sunday (Sun-Sat weeks)
knowledge-bae project export                   # back the records up as notes in the vault
knowledge-bae project import                   # restore them after losing the index
```

- A project has a name, description, one or more folders (a repo, or a parent folder that holds repos; with the origin when it is a repo), one primary vault with optional locations in it, an optional time-tracker project number, free-form notes and its own summary instructions.
- A parent folder such as `~/Projects/fantasy-empire` is scanned for repos (three levels deep; `node_modules`, `target` and nested repos are skipped). All are included by default; leave some out with `--exclude <repo>` on `project add`/`edit` and take them back with `--include`. Repos are looked up on every report, so one cloned later is picked up without registering again. `project activity` lists only repos with commits (all branches) and collapses the rest into one `no commits: ...` line.
- A parent folder can hold several unrelated products. If so, register one project per product with `--dir` for each repo (a folder can belong to only one project); one summary entry is written per project, so the grouping decides how the weekly summary reads.
- `project remove <name>` leaves the project's exported note in the vault (and `project import` would restore it); add `--delete-note` to delete a note that `project export` wrote and re-index the vault.
- The commit email is not stored: `project activity` reads each repo's `user.email` and shows that author's commits for the week (`--author` overrides it).
- The default summary style is a timesheet entry: one paragraph of 2-3 sentences per project per week. Set your own per project with `project summary-style <name> --set-file <file>`.
- The CLI only gathers facts. With the skill installed, ask your agent for last week's timesheet: it drafts the entries, shows you, and writes `Weekly Summaries/<week start>.md` in the vault only after you approve.
- The index is the only source of truth for project records. `project export` writes a generated note per project to `<vault>/Projects/`, and `project import` restores records from those notes; neither runs automatically.

## Secrets

Commands such as `curl -u me@example.com:$TOKEN` put the token in the process arguments, where other processes and security logging can read it. knowledge-bae records where each secret lives and hands it to the tool that needs it without doing that. macOS only for now.

### Find the keys you already have

```bash
knowledge-bae secret scan                  # shell profiles, and .envrc in your project folders
knowledge-bae secret scan --dir ~/work/app
```

For keys already read from the Keychain it prints the `secret add` command. For plaintext ones it prints the commands and the line to put in the file. It never prints a value and never edits your files. It finds plaintext keys by variable name (`TOKEN`, `KEY`, `SECRET`, `PASSWORD`), so oddly named ones are missed, and it does not read `.env` files or shell history.

### Set one up

A key's **key name** is the name it is saved under in the Keychain (Apple calls it the "service").


```bash
# 1. Register where it lives (no value is asked for)
knowledge-bae secret add jira --host example.atlassian.net \
  --account me@example.com --key-name my-jira-token

# 2. Store or rotate the value, in your own terminal (hidden prompt)
knowledge-bae secret set jira

# 3. Tell your agents how to use it
knowledge-bae secret setup
```

Already have the token in the Keychain? Register it with its existing key name and account and skip step 2. For an API that takes a bearer token, add `--auth bearer`.

### Use it

```bash
curl --netrc-file <(knowledge-bae secret netrc jira) https://example.atlassian.net/rest/api/3/myself
knowledge-bae secret header jira | curl -H @- https://example.atlassian.net/rest/api/3/myself
knowledge-bae secret run jira --env API_TOKEN -- ./my-script.sh   # my-script.sh reads $API_TOKEN
```

`<( ... )` needs bash or zsh, not `sh`. Use `header` for bearer tokens. Don't add `curl -v` or `--trace`, which print the header.

### Commands

| Command | What it does |
|---|---|
| `secret add <name> --host H --account A --key-name K [--auth basic\|bearer]` | Registers a secret. Repeat `--host` for several. `--description`, `--scopes` and `--expires` are optional notes. |
| `secret scan [--dir D]` | Finds keys in shell profiles and `.envrc` files. |
| `secret list` | Shows what is registered, never values. |
| `secret set <name>...` | Stores or rotates values: deletes the old item, adds the new one and reads it back to check. |
| `secret netrc <name>` | Prints netrc lines, for `curl --netrc-file <( ... )`. |
| `secret header <name>` | Prints the `Authorization` header, for piping into `curl -H @-`. |
| `secret run <name> --env VAR -- <command>` | Runs a command with the value in an environment variable. |
| `secret setup [--dir D]` | Writes the secret names and safe-usage rules into `~/.claude/CLAUDE.md`, or a folder's `CLAUDE.md` / `AGENTS.md`. Safe to re-run. |
| `secret remove <name> [--delete-value]` | Forgets the registration; with `--delete-value`, deletes the Keychain item too. |

### Worth knowing

- **The rules are guidance, not enforcement.** `setup` tells an agent never to run `netrc` or `header` on their own, but nothing stops one that ignores it.
- **Any program running as you** can read these items through macOS's `security` tool.
- **`setup --dir` lists every registered secret's name and hosts**, so check the file before committing it.
- **Values** stored with `set` are up to 1,024 printable ASCII characters, without spaces, quotes or backslashes. `netrc` sends an empty password for a value starting with `#`; use `header`.
- **The registry is not exported** to your vault. If you delete the index, register your secrets again; the Keychain items are unaffected.

## Development

```bash
cd src/cli
cargo test
cargo test embedder -- --ignored --nocapture   # downloads the model; prints memory use
cargo test real_keychain -- --ignored          # macOS; writes and removes a dummy Keychain item
```

## License

This project is open source.

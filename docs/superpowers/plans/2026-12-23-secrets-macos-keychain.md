# Secrets (macOS Keychain) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `knowledge-bae secret ...` registers where secrets live, stores and rotates them in the macOS Keychain, feeds them to tools without exposing them, and writes agent guidance (issue #13).

**Architecture:** References live in a new `secrets` table in the existing SQLite index. Values are reached only through a `Keychain` trait, implemented with `/usr/bin/security` and faked in tests. Output rendering, rotation and the guidance block are plain functions; `main.rs` only parses and prints.

**Tech Stack:** Rust 2021, clap, rusqlite, `/usr/bin/security`; new crates `base64 = "0.22"`, `rpassword = "7"`.

**Spec:** `docs/superpowers/specs/2026-12-23-secrets-macos-keychain-design.md`

## Global Constraints

- No secret value in the index, the vault, a config file, process arguments, an error message or a log.
- There is no `get` command.
- Values: printable ASCII, no spaces, quotes or backslashes; at most 1024 characters (plan's limit).
- macOS only; on other platforms Keychain operations fail with `secrets need macOS for now; Windows is tracked in issue #14`. The crate must still compile there.
- Guidance markers: `<!-- knowledge-bae:secrets:start -->` and `<!-- knowledge-bae:secrets:end -->`.
- The guidance block holds no account names, service names or values.
- All commands run from `src/cli/`. Work on branch `feat/secrets-keychain`.

## Review Focus

1. Keychain add fails after the old item was deleted (locked keychain): the error says the old value is gone and to run `secret set` again. (Task 3)
2. Pasted value has a space or quote: rejected **before** the old item is deleted. (Task 3)
3. Keychain item missing during `netrc` / `header`: nothing on stdout, error on stderr, non-zero exit. (Task 4)
4. `--host https://x.example.com/` given: rejected at `add`, or the netrc entry would never match. (Task 2)
5. `CLAUDE.md` has a start marker but no end marker: refuse and leave the file untouched. (Task 5)

---

### Task 1: Verify the two assumptions

**Files:** none (throwaway, in a temp directory). Uses a dummy value only.

- [ ] **Step 1:** `git switch -c feat/secrets-keychain`, then commit the spec and this plan.
- [ ] **Step 2: Write through `security -i`.** With `V` set to 200 random alphanumerics, pipe `add-generic-password -s "kb-verify" -a "kb" -w "$V"` into `/usr/bin/security -i` using the shell's builtin `printf`.
  Expected: `security find-generic-password -s kb-verify -a kb -w` prints exactly `V`.
- [ ] **Step 3:** Repeat with 1024 characters after `security delete-generic-password -s kb-verify -a kb`. Expected: exact match.
- [ ] **Step 4: netrc from process substitution.** Start a local HTTP server that logs the `Authorization` header, then `curl --netrc-file <(printf 'machine 127.0.0.1 login kb password dummy\n') http://127.0.0.1:<port>/`.
  Expected: the server receives `Basic a2I6ZHVtbXk=`.
- [ ] **Step 5:** Delete the dummy item and stop the server.

**If any expectation fails, stop and take it back to the user.** The design depends on both.

---

### Task 2: Registry (`add`, `list`, `remove`)

**Files:**
- Create: `src/secrets.rs`
- Modify: `src/store.rs` (fourth migration, three methods), `src/main.rs` (`Secret` subcommand)

**Interfaces (Produces):**
```rust
// secrets.rs
pub enum Auth { Basic, Bearer }            // Default: Basic; stored as "basic" / "bearer"
pub struct Secret { pub name: String, pub hosts: Vec<String>, pub account: String, pub service: String,
                    pub auth: Auth, pub description: String, pub scopes: String, pub expires: String }
pub fn validate(s: &Secret) -> Result<()>
pub fn require(store: &Store, name: &str) -> Result<Secret>   // unknown name: error that lists known names
// store.rs
pub fn add_secret(&self, s: &Secret) -> Result<()>            // duplicate name is an error
pub fn list_secrets(&self) -> Result<Vec<Secret>>             // ordered by name
pub fn remove_secret(&self, name: &str) -> Result<bool>
```
Table `secrets`: `name TEXT PRIMARY KEY`, `hosts TEXT` (JSON array), the rest `TEXT NOT NULL DEFAULT ''`.

`validate` rules: name matches `[a-z0-9][a-z0-9_-]*`; at least one host, each only ASCII letters, digits, `.` and `-`; account and service non-empty with no `"`, `\` or control characters.

- [ ] **Step 1: Write the failing tests**

```rust
// store.rs
#[test] fn secrets_round_trip_and_names_are_unique() { /* add, list == [s]; second add is_err; remove == true, then false */ }
// secrets.rs
#[test] fn hosts_must_be_bare_names() {
    for bad in ["https://x.example.com", "x.example.com/", "a b", ""] { assert!(validate(&with_host(bad)).is_err(), "{bad}"); }
    assert!(validate(&with_host("x.example.com")).is_ok());
}
#[test] fn names_and_keychain_fields_reject_unsafe_characters() { /* "Jira", "a b" as name; "a\"b", "a\\b", "a\nb" as account and service: all is_err */ }
```
- [ ] **Step 2:** `cargo test secret` — Expected: FAIL to compile.
- [ ] **Step 3:** Implement the above, plus clap: `secret add <name> --host <host>... --account --service [--auth basic|bearer] [--description] [--scopes] [--expires]`, `secret list`, `secret remove <name>`. `add` and `remove` end by printing `Run 'knowledge-bae secret setup' to refresh the agent guidance.`
- [ ] **Step 4:** `cargo test` — Expected: all pass.
- [ ] **Step 5:** Commit `feat: secret registry (add, list, remove)`.

---

### Task 3: Keychain and `set`

**Files:**
- Create: `src/keychain.rs`
- Modify: `src/secrets.rs`, `src/main.rs`, `Cargo.toml`

**Interfaces:**
- Consumes: `Secret`, `require`.
- Produces:
```rust
// keychain.rs
pub trait Keychain {
    fn find(&self, service: &str, account: &str) -> Result<Option<String>>;
    fn add(&self, service: &str, account: &str, value: &str) -> Result<()>;
    fn delete(&self, service: &str, account: &str) -> Result<bool>;   // false: nothing there
}
pub struct SecurityCli;                     // implements Keychain
#[cfg(test)] pub struct FakeKeychain;       // in memory; flags to fail `add` or to store a different value
// secrets.rs
pub fn validate_value(value: &str) -> Result<()>
pub fn rotate(kc: &dyn Keychain, s: &Secret, value: &str) -> Result<()>
```
`SecurityCli::add` writes `add-generic-password -s "<service>" -a "<account>" -w "<value>"` to the stdin of `/usr/bin/security -i`. Capture its stdout and stderr and **never include them in an error**, since they can echo the command. `find` uses `find-generic-password ... -w`; exit status 44 means not found.

`rotate` order: `validate_value`, `delete`, `add`, `find`, compare. Do not trust the exit status of `add`; the read-back decides.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn rotate_replaces_the_value() { /* fake holds "old"; rotate "new"; find == Some("new") */ }
#[test] fn bad_value_leaves_the_old_item_alone() {
    for bad in ["", "a b", "a\"b", "a'b", "a\\b", "a\n", "é", &"x".repeat(1025)] {
        assert!(rotate(&kc, &s, bad).is_err()); assert_eq!(kc.find(..).unwrap().as_deref(), Some("old"));
    }
}
#[test] fn failed_add_says_the_old_value_is_gone() { /* error contains "old value was removed" and "secret set jira"; not "newvalue" */ }
#[test] fn mismatch_is_an_error_that_shows_no_value() { /* fake stores something else; error contains "does not match", neither value */ }
```
- [ ] **Step 2:** `cargo test -- rotate value` — Expected: FAIL to compile.
- [ ] **Step 3:** Implement, plus `secret set <name>...`: fail with `secret set reads from your terminal; run it yourself, not through an agent` unless `std::io::stdin().is_terminal()`; resolve all names before prompting; read with `rpassword::prompt_password`; print `<name>: stored` or `<name>: <error>` for each; exit 1 if any failed. Add `--delete-value` to `remove`, which calls `delete`.
- [ ] **Step 4:** `cargo test` — Expected: all pass. `printf x | cargo run -- secret set jira` — Expected: the terminal error, exit 1.
- [ ] **Step 5:** Commit `feat: store and rotate secrets in the macOS Keychain`.

---

### Task 4: `netrc`, `header`, `run`

**Files:**
- Modify: `src/secrets.rs`, `src/main.rs`, `Cargo.toml`

**Interfaces (Produces):**
```rust
pub fn netrc(kc: &dyn Keychain, s: &Secret) -> Result<String>    // one "machine H login A password V\n" per host
pub fn header(kc: &dyn Keychain, s: &Secret) -> Result<String>   // "Authorization: Basic <b64(A:V)>\n" or "Authorization: Bearer V\n"
pub fn run(kc: &dyn Keychain, s: &Secret, var: &str, command: &[String]) -> Result<i32>  // child's exit code
```

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn netrc_has_one_line_per_host() { assert_eq!(out, "machine a.example.com login me password tok\nmachine b.example.com login me password tok\n"); }
#[test] fn header_forms() { /* "Authorization: Basic bWU6dG9r\n" and "Authorization: Bearer tok\n" */ }
#[test] fn netrc_refuses_bearer_and_names_header() { /* error contains "secret header" */ }
#[test] fn netrc_refuses_an_account_with_spaces() { /* netrc cannot hold it; error contains "secret header" */ }
#[test] fn missing_item_is_an_error_naming_secret_set() { /* netrc and header: error contains "secret set jira" */ }
#[test] fn run_sets_the_variable_for_the_child_only() {
    // command: ["sh", "-c", "test \"$KB_T\" = tok"] -> 0; std::env::var("KB_T").is_err(); ["sh","-c","exit 3"] -> 3
}
```
- [ ] **Step 2:** `cargo test -- netrc header run_` — Expected: FAIL to compile.
- [ ] **Step 3:** Implement. Build the whole string before printing, so a failure prints nothing. `run` requires `var` to match `[A-Za-z_][A-Za-z0-9_]*`; clap takes the command after `--` (`#[arg(last = true, required = true)]`); `main` exits with the child's code.
- [ ] **Step 4:** `cargo test` — Expected: all pass.
- [ ] **Step 5:** Commit `feat: feed secrets to tools without exposing them`.

---

### Task 5: Guidance block, skill and README

**Files:**
- Create: `src/guidance.rs`
- Modify: `src/main.rs`, `src/skill.rs` (test), `../../skills/knowledge-bae/SKILL.md`, `../../README.md`

**Interfaces:**
- Consumes: `Secret`, `Store::list_secrets`.
- Produces:
```rust
pub fn block(secrets: &[Secret]) -> String                       // markers included
pub fn upsert(existing: &str, block: &str) -> Result<String>     // replace between markers, else append
pub fn targets(dir: Option<&Path>) -> Result<Vec<PathBuf>>       // None: ~/.claude/CLAUDE.md
```

The block has a `## Secrets` heading, one line per secret (name, description, hosts, auth), these two examples, and the rules below verbatim. The skill gets the same rules.

```sh
curl --netrc-file <(knowledge-bae secret netrc NAME) https://HOST/...
knowledge-bae secret header NAME | curl -H @- https://HOST/...
```

> **Hard rules for secrets**
> 1. Never run `knowledge-bae secret netrc` or `secret header` on its own. Use it only as `<( ... )` or piped straight into the tool that consumes it. Never redirect it to a file, capture it in a variable or `$( ... )`, or pipe it to `cat`, `tee` or `head`.
> 2. Never add `curl -v`, `--trace` or `set -x` to these commands; they print the header.
> 3. Never use `curl -u` or `--user`, or write a token into a `-H` argument.
> 4. Never run `knowledge-bae secret set`. Ask the user to run it in their own terminal.
> 5. Never use `secret run` with a command that prints its environment.
> 6. For more than one call (loops, pagination, several requests), write a script file containing the piped commands and run it. The file holds secret names, never values.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn block_has_names_and_rules_but_no_keychain_details() { /* contains "jira", "Never run", "script file"; not the account or service */ }
#[test] fn upsert_appends_then_replaces_in_place() { /* text before and after is byte-identical; upsert twice == once */ }
#[test] fn upsert_refuses_a_lone_marker() { /* start without end, and end without start: is_err */ }
#[test] fn targets_for_a_folder() { /* neither file: [CLAUDE.md]; only AGENTS.md: [AGENTS.md]; both: both */ }
// skill.rs
#[test] fn skill_covers_secrets_and_the_hard_rules() {
    for needle in ["secret add", "secret set", "secret netrc", "secret header", "secret run", "secret setup",
                   "Never run `knowledge-bae secret netrc`", "curl -u", "script file"] { assert!(SKILL.contains(needle), "{needle}"); }
}
```
- [ ] **Step 2:** `cargo test` — Expected: FAIL.
- [ ] **Step 3:** Implement, plus `secret setup [--dir <folder>]`, which computes every target's new text before writing any, then prints each path. Add a "Secrets" section to the skill (rules; onboarding: ask for name, host, account and Keychain service, `add`, have the user run `set`, then `setup`), mention secrets in its `description`, and add the commands to the README.
- [ ] **Step 4:** `cargo test` — Expected: all pass.
- [ ] **Step 5:** Commit `feat: secrets guidance for agents`.

---

### Task 6: End-to-end check on macOS

**Files:** none. Use a temporary `KNOWLEDGE_BAE_DB`, a dummy value, a local server and `setup --dir` on a temporary folder.

- [ ] **Step 1:** `secret add kb-e2e --host 127.0.0.1 --account kb --service kb-e2e`, then ask the user to run `secret set kb-e2e` in their terminal with the value `dummy123`.
- [ ] **Step 2:** Run both usage forms against the server. Expected: it receives the Basic and the header form.
- [ ] **Step 3:** While the server delays its response, run `ps -axww -o command | grep -c dummy123`, excluding the grep itself. Expected: 0.
- [ ] **Step 4:** `secret setup --dir <tmp>` twice. Expected: one block.
- [ ] **Step 5:** `secret remove kb-e2e --delete-value`. Expected: `security find-generic-password -s kb-e2e` finds nothing.

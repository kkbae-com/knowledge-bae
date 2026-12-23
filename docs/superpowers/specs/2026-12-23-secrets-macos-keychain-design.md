# Secrets management, step 1: macOS Keychain (issue #13)

## Intent

Agents write commands that need secrets, and the common `curl -u user:$TOKEN` form puts the token in process arguments, where other processes and endpoint logging can read it. knowledge-bae should know which secrets exist and where they are stored, so an agent can use one without ever seeing its value.

## Goals

- A registry of secret references.
- Store and rotate values in the macOS Keychain.
- Feed a secret into a tool without it appearing in process arguments, the transcript or a file.
- Write guidance into `CLAUDE.md` / `AGENTS.md` and the bundled skill.

## Non-goals

- Windows (issue #14).
- Scanning for plaintext secrets or `curl -u` usage.
- Expiry reminders.

## Anti-goals

- A secret value in the index, the vault or a config file.
- A command whose ordinary use is to print a bare token.

## Approaches

| | How it works | Trade-off |
|---|---|---|
| **A (chosen)** | knowledge-bae prints netrc or header text, piped into the tool | Works with any tool that reads a file or stdin. Running the print command alone exposes the value. |
| B | knowledge-bae runs curl itself | Never prints and can enforce the host, but only wraps the tools it knows. |
| C | Load secrets into the shell environment at startup | Already possible with direnv. Leaves values in every child process and does nothing about `curl -u`. |

A was chosen, with a hard rule in the skill to cover its weakness.

## Commands

```
knowledge-bae secret add <name> --host <host>... --account <account> --service <service>
                      [--auth basic|bearer] [--description <text>] [--scopes <text>] [--expires <date>]
knowledge-bae secret list
knowledge-bae secret remove <name> [--delete-value]
knowledge-bae secret set <name>...        # store or rotate
knowledge-bae secret netrc <name>         # netrc lines, one per host
knowledge-bae secret header <name>        # one Authorization header
knowledge-bae secret run <name> --env <VAR> -- <command>...
knowledge-bae secret setup [--dir <folder>]
```

- `add` records a reference only, so an existing Keychain item can be registered without re-entering it. `--auth` defaults to `basic`. `netrc` refuses a `bearer` secret and points to `header`.
- `set` refuses to run unless stdin is a terminal, reads with hidden input, deletes the old item, adds the new one, reads it back and compares. It reports success or mismatch and prints no part of the value. With several names, it reports each one and exits non-zero if any failed.
- `run` sets the variable for the child process only.
- There is no `get` command.

## Using a secret

```sh
curl --netrc-file <(knowledge-bae secret netrc jira) https://example.atlassian.net/...
knowledge-bae secret header jira | curl -H @- https://example.atlassian.net/...
```

## The hard rule (skill and guidance block)

1. **Never run `secret netrc` or `secret header` on its own.** Only as `<( ... )` or piped straight into the tool that consumes it. Never redirect it to a file, capture it in a variable or `$( ... )`, or pipe it to anything that echoes it (`cat`, `tee`, `head`).
2. No `curl -v`, `--trace` or `set -x` on these commands, because they print the header.
3. Never use `curl -u` or `--user`, or a token written into a `-H` argument.
4. Never run `secret set`. Ask the user to run it in their own terminal.
5. Never `run` a command that prints its environment, and never expand the variable into a command's arguments.
6. **For anything more than one call** (loops, pagination, several requests), write a script file that contains the piped commands, then run it. The file holds secret names, never values.

This is an instruction to the agent, not enforcement. The CLI cannot tell reliably whether its output is going to a tool or to a transcript.

## Guidance block

`secret setup` writes a section between `<!-- knowledge-bae:secrets:start -->` and `<!-- knowledge-bae:secrets:end -->`, replacing it on later runs and leaving the rest of the file alone.

- Default target: `~/.claude/CLAUDE.md`.
- `--dir`: the `CLAUDE.md` and `AGENTS.md` in that folder, whichever exist. If neither does, create `CLAUDE.md`.
- Contents: each secret's name, description, hosts and auth type; the usage examples; the hard rule. No account names, Keychain service names or values, since a project file may be committed.
- `add` and `remove` remind the user to re-run `setup`.

## Storage

- A `secrets` table in the existing SQLite index, added as a schema migration. It is not exported to the vault, so account names are not pushed with notes. **Consequence:** if the index is lost, secrets must be registered again. The Keychain items are unaffected.
- Keychain access goes through `/usr/bin/security`. Writes are fed to `security -i` on stdin, so the value is not in any process arguments. Items made by hand with `security` stay readable by it.
- Values must be printable ASCII with no spaces, quotes or backslashes. Anything else is rejected before writing.
- On other platforms, commands that touch the Keychain fail with a message pointing to #14.

**To verify first:** that `security -i` accepts the write without exposing the value or truncating a token of about 200 characters, and that `curl --netrc-file` reads from process substitution. If either fails, stop and revisit the design.

## Testing

- Keychain access sits behind a trait, with a fake for unit tests: registry, netrc and header output, rotation order and mismatch, block replacement.
- A test that the skill and the guidance block contain the hard rule.
- One manual run on macOS with a dummy item against a local server, checking process arguments and output.

## Left to the builder

Module layout, hidden-input crate, exact message wording.

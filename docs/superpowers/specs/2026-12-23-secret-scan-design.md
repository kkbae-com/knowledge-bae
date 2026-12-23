# `secret scan` and `--key-name` (follow-up to #13)

## Intent
Secrets setup should find the keys a person already has, so they can register them without hunting for names. The CLI does the reading, because an agent reading these files would put plaintext values in its transcript.

## Approaches
- **Report only (chosen):** list what is found and print the commands and the replacement line. The person edits their own files.
- Import and rewrite the files: less work, but a bad edit can break shell startup or lose a token.
- Skill tells the agent to grep: rejected, it exposes values.

## Design
- `secret scan [--dir <folder>]...` reads `~/.zshrc`, `.zprofile`, `.zshenv`, `.zlogin`, `.bashrc`, `.bash_profile`, `.profile`, and `.envrc` in registered project folders, `--dir` folders and the repos beneath them.
- **Keychain lookups** (`find-generic-password`): reports the key name and account, and the `secret add` command, or the name it is already registered under.
- **Plaintext values** in variables whose names contain `TOKEN`, `KEY`, `SECRET`, `PASSWORD` or `PASSWD`: reports file, line and variable, the `secret add` and `secret set` commands, and the replacement line. Variables ending `_PATH`, `_FILE`, `_DIR` or `_URL` and values that are references or paths are skipped.
- No value and no line content is ever printed.
- The skill runs the scan first when setting up secrets.
- `secret add --service` becomes `--key-name`: the name a key is saved under in the Keychain. `--service` still works. The stored column is unchanged.

## Non-goals
Editing files, moving values, `.env` files, shell history.

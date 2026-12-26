# Installing memotide as an agent

These instructions are for an AI agent that installs memotide on the computer of its user. memotide is a local memory server for AI agents. It is a single program that MCP clients start over stdio, and it needs no account or API key.

## Ground rules

- Ask the questions below and wait for the answers. Do not choose for the user, except where they tell you to use the defaults.
- Show the planned changes and get a clear yes before you make them.
- Leave configuration files to `memotide setup`. It edits them in place and keeps a backup of each.
- Do not use `sudo`, turn off security features or pipe a download into a shell.
- If a step fails, stop and show the error. Do not work around it without asking.

## 1. Look at the computer

Find out the operating system, the processor and whether memotide is already installed:

| System | Commands |
|---|---|
| Linux, macOS | `uname -sm` and `command -v memotide` |
| Windows (PowerShell) | `$env:PROCESSOR_ARCHITECTURE` and `Get-Command memotide` |

If `memotide --version` works, tell the user which version they have. Ask whether they want to update it or only change its setup. In the second case, skip step 3. For an update, run `memotide update --yes`, which takes the place of step 3. Versions up to 0.1.1 do not have this command and need step 3. If the command refuses, follow the advice it prints.

Then look for other memories, since two of them side by side lead to memories in different places:

- Another memory server may be listed in the configuration of the user's clients.
- Claude Code has a memory of its own that is on unless `autoMemoryEnabled` is `false` in its settings. Codex has one if `codex features list` shows `memories` as `true`, and Gemini CLI if `experimental.autoMemory` is `true` in its settings.
- Other clients, including the one you are running in, may have one too. GitHub Copilot in VS Code, for example, has the setting `chat.copilot.memory.enabled`.

Do not read the contents of these memories for this check.

## 2. Ask the user

Ask these together, with the default for each:

1. Which clients should use memotide? By default, the one you are running in. It supports Claude Code, Claude Desktop, Codex, Gemini CLI, Antigravity, Cursor, VS Code, Zed and OpenCode 1.x.
2. Where should the program go? By default, `~/.local/bin` on Linux and macOS, and `%LOCALAPPDATA%\Programs\memotide` on Windows. It has to stay there, because the clients start it from that place.
3. Should all clients share one memory in the default location? The alternative is a database file of their choice, on a local disk.
4. May a short note be added to the clients' global instructions, so that agents know when to use the memory? By default, yes.
5. Do they have memories from another tool to import, as JSON, JSONL, Markdown or text? By default, no.

If you found another memory, warn the user about the conflict and ask one more question for each. This one has no default, so do not go on without an answer:

- Should memotide replace it? For Claude Code, say that its notes are copied to memotide, that its own memory is then turned off, and that the original files are kept. For Codex and Gemini CLI, say that their memory is turned off and kept, but not copied. For anything else, explain how the user can turn it off, and leave that to them.

Mention the limit on search results only if they ask about tokens. It is 1500 by default and can be set with `--max-tokens`.

## 3. Get the program

Pick the archive for the computer:

| System | Archive |
|---|---|
| Linux, x86_64 | `memotide-x86_64-unknown-linux-gnu.tar.gz` |
| Linux, aarch64 | `memotide-aarch64-unknown-linux-gnu.tar.gz` |
| macOS, arm64 | `memotide-aarch64-apple-darwin.tar.gz` |
| macOS, x86_64 | `memotide-x86_64-apple-darwin.tar.gz` |
| Windows, AMD64 | `memotide-x86_64-pc-windows-msvc.zip` |

For other systems, for Alpine and for Linux with a glibc older than 2.35, ask whether to [build it from source](docs/INSTALL.md#build-it) instead.

Download the archive and `SHA256SUMS` into a new, empty folder. On Linux and macOS, with the archive's name in place of `ARCHIVE`:

```bash
base=https://github.com/sofyanox12/memotide/releases/latest/download
curl -fLO "$base/ARCHIVE"
curl -fLO "$base/SHA256SUMS"
```

On Windows:

```powershell
$base = "https://github.com/sofyanox12/memotide/releases/latest/download"
Invoke-WebRequest "$base/ARCHIVE" -OutFile ARCHIVE
Invoke-WebRequest "$base/SHA256SUMS" -OutFile SHA256SUMS
```

Compare the checksum before you unpack the archive, and stop if it differs:

| System | Command |
|---|---|
| Linux | `sha256sum --check --ignore-missing SHA256SUMS` |
| macOS | `shasum -a 256 --check --ignore-missing SHA256SUMS` |
| Windows | `(Get-FileHash ARCHIVE).Hash`, compared with the line in `SHA256SUMS` |

If the GitHub CLI is installed and signed in, also run `gh attestation verify ARCHIVE --repo sofyanox12/memotide`. It shows that the file was built by this repository.

Unpack the archive, move the program to the folder the user chose, and run it with `--version`. The programs are not signed with an Apple or Microsoft certificate. If the system blocks the program, explain this and let the user decide whether to allow it. The [installation guide](docs/INSTALL.md#download-it) describes how.

## 4. Show the plan

Use the full path of the program in this and the next step. Pass one `--client` per client, using the names from `memotide setup --help`. Add `--instructions` and `--db PATH` depending on the answers.

`--replace-memory` applies to all clients in the command. Add it only if the user agreed for each of them. If they agreed for some, run the command once for those with the option, and once for the others without it.

```bash
/full/path/to/memotide setup --client claude-code --client codex --instructions --dry-run
```

This changes nothing. Show the user the list it prints, and ask whether to go ahead.

## 5. Make the changes

After the user agrees, run the same command with `--yes` in place of `--dry-run`. It starts the server once before it changes anything, and prints the backup of each edited file.

If the user wants to import memories, preview them first, and import them after they have seen the numbers:

```bash
/full/path/to/memotide import PATH --dry-run
/full/path/to/memotide import PATH
```

If they chose their own database file, pass the same `--db PATH` here.

## 6. Check the result

Run the `setup --dry-run` command from step 4 again. Clients whose files it edits should no longer be listed. Claude Code and Codex are listed each time, since they manage their entries themselves, and `claude mcp list` or `codex mcp list` shows those.

If a memory of a client was replaced, check that a note about it can be found with `memotide recall --query`. If a step failed, setup leaves the client's own memory on.

Then tell the user:

- where the program and the database are
- which files were changed, and where their backups are
- which of the clients' own memories were turned off, and how to turn them on again
- that they need to restart the clients, which should then list six tools whose names begin with `memory_`
- that `memotide uninstall` undoes the setup and keeps their memories

Delete the folder with the downloaded files.

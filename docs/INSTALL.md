# Installation

## Get the program

### Download it

Each [release](https://github.com/sofyanox12/memotide/releases/latest) has an archive per system:

| System | Archive |
|---|---|
| Linux, Intel or AMD | `memotide-x86_64-unknown-linux-gnu.tar.gz` |
| Linux, ARM | `memotide-aarch64-unknown-linux-gnu.tar.gz` |
| macOS, Apple silicon | `memotide-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `memotide-x86_64-apple-darwin.tar.gz` |
| Windows, Intel or AMD | `memotide-x86_64-pc-windows-msvc.zip` |

The Linux programs need glibc 2.35 or newer, which comes with Ubuntu 22.04, Debian 12 and later. On older systems and on Alpine, [build it](#build-it) instead.

Unpack the archive and move the program to a folder where it can stay, since your clients will start it from there. `~/.local/bin` is common on Linux and macOS, and `%LOCALAPPDATA%\Programs\memotide` on Windows. If that folder is not in your `PATH`, run the program by its full path.

The programs are not signed with an Apple or Microsoft certificate, so the system may warn you or refuse to start them. You can check that a file was built by this repository before you allow it:

```bash
gh attestation verify memotide-aarch64-apple-darwin.tar.gz --repo sofyanox12/memotide
```

On macOS, `xattr -d com.apple.quarantine memotide` then lifts the block. On Windows, the warning has a "Run anyway" option under "More info". `SHA256SUMS` in the release lists the checksums.

### Build it

Install [Rust](https://rustup.rs) 1.89 or newer and a C compiler, which is needed to build SQLite. That is `gcc` or `clang` on Linux, `xcode-select --install` on macOS, and the C++ workload of the [Build Tools for Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/) on Windows. Then run:

```bash
cargo install --git https://github.com/sofyanox12/memotide --locked
```

## Connect your clients

```bash
memotide setup
```

The command looks for Claude Code, Claude Desktop, Codex, Gemini CLI, Antigravity, Cursor, VS Code, Zed and OpenCode 1.x. It asks which ones to connect and how, then lists the changes for you to confirm. Existing files are backed up and edited in place, and you can run it again to change your answers.

Restart the clients afterwards. They should list six tools whose names begin with `memory_`.

### Clients with a memory of their own

Claude Code, Codex and Gemini CLI can keep memories themselves. With two memories, an agent may save to either, so `setup` points this out for each client where it is turned on and asks whether memotide should take over. There is no default answer.

If you agree, the notes that Claude Code keeps are copied to memotide, with their project as the context. After that, the client's own memory is turned off. The original files are not deleted, and if a step before it fails, the client's memory stays on. What Codex and Gemini CLI hold is not copied, because it consists of logs and proposals rather than single memories.

To go back, use `/memory` in Claude Code, `codex features enable memories`, or `experimental.autoMemory` in the settings of Gemini CLI.

### Without questions

In scripts, options take the place of the questions. Without `--client`, all clients that are found are connected.

```bash
memotide setup --dry-run
memotide setup --yes --client cursor --client vs-code --instructions
memotide setup --yes --client claude-code --replace-memory
```

Without `--replace-memory`, a client's own memory is only reported.

### Other clients

Any client that can start a local MCP server over stdio should work. Many of them read this structure, and the others describe theirs in their documentation:

```json
{
  "mcpServers": {
    "memotide": {
      "command": "/path/to/memotide",
      "args": ["mcp"]
    }
  }
}
```

Use the full path, because desktop applications may not see the `PATH` of your shell. `command -v memotide` prints it on Linux and macOS, and `(Get-Command memotide).Source` in PowerShell. In JSON, write each backslash of a Windows path twice.

The server sends agents [a guide](../src/guide.md) on how to use its tools, so it always matches the installed version. You may also want to add [this short note](../src/setup/instructions.md) to the file your agent reads at the start of a session, because some agents do not use the memory otherwise. `setup` offers to do this for the clients it supports. Update Gemini CLI if it is as old as 0.23, which does not show the guide to the agent in a new session.

Up to 0.3.1, the note contained the whole guide. Run `memotide setup --instructions` to replace it, or replace the text by hand.

## Update or remove

A downloaded program can replace itself with the latest release:

```bash
memotide update
```

It asks before it installs anything, unless you pass `--yes`. With `--check`, it only tells you whether there is a newer version. Restart your clients afterwards, because running servers keep the old version.

Before the program is replaced, the download is compared with its checksum and the new version is tried with a copy of your memories. If the [GitHub CLI](https://cli.github.com) is signed in, the build attestation is verified as well. The command needs `curl` and `tar`, which macOS, Windows 10 and later, and most Linux distributions include.

Versions up to 0.1.1 have no `update` command and need to be replaced by hand. If you built memotide with cargo, repeat the `cargo install` command. Your memories are kept in each case.

To remove memotide, disconnect it from your clients first:

```bash
memotide uninstall
```

Then delete the program, or run `cargo uninstall memotide` if you built it.

The command takes out the entries and instructions that `setup` added, after showing them to you. It keeps your memories unless you choose to delete them or pass `--purge`, which cannot be undone. Entries that you added to other clients by hand, databases at other locations and the backups of edited files are left for you to delete.

## Troubleshooting

| Symptom | What to check |
|---|---|
| The client reports `ENOENT` or cannot find the command | Whether the configuration has the full path |
| The server disconnects right away | The error shown when you run the configured command in a terminal |
| Memories from another client are missing | Whether both clients use the same `--db` or `MEMOTIDE_DB` |

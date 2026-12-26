# Installation

## Build the program

Install [Rust](https://rustup.rs) 1.89 or newer and a C compiler, which is needed to build SQLite:

| System | C compiler |
|---|---|
| Linux | `gcc` or `clang`, for example from `build-essential` on Debian and Ubuntu |
| macOS | `xcode-select --install` |
| Windows | [Build Tools for Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the C++ workload |

Then run this in the source folder:

```bash
cargo install --path . --locked
```

## Connect your clients

```bash
memotide setup
```

The command looks for Claude Code, Claude Desktop, Codex, Gemini CLI, Antigravity, Cursor, VS Code, Zed and OpenCode 1.x. It asks which ones to connect and how, then lists the changes for you to confirm. Existing files are backed up and edited in place, and you can run it again to change your answers.

Restart the clients afterwards. They should list six tools whose names begin with `memory_`.

### Without questions

In scripts, options take the place of the questions. Without `--client`, all clients that are found are connected.

```bash
memotide setup --dry-run
memotide setup --yes --client cursor --client vs-code --instructions
```

An agent that can run commands can also do the installation. From the source folder, you could ask it:

```text
Install memotide by following docs/INSTALL.md. Show me the output of
"memotide setup --dry-run --instructions" before you run it with --yes.
```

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

You may also want to add [these instructions](../src/setup/instructions.md) to the file your agent reads at the start of a session, so that it knows when to use its memory. `setup` offers to do this for the clients it supports.

## Update or remove

To update, run the install command again with the new source. Your memories are kept.

To remove memotide, disconnect it from your clients first and then remove the program:

```bash
memotide uninstall
cargo uninstall memotide
```

The first command takes out the entries and instructions that `setup` added, after showing them to you. It keeps your memories unless you choose to delete them or pass `--purge`, which cannot be undone. Entries that you added to other clients by hand, databases at other locations and the backups of edited files are left for you to delete.

## Troubleshooting

| Symptom | What to check |
|---|---|
| The client reports `ENOENT` or cannot find the command | Whether the configuration has the full path |
| The server disconnects right away | The error shown when you run the configured command in a terminal |
| Memories from another client are missing | Whether both clients use the same `--db` or `MEMOTIDE_DB` |

# Usage

## Tools

| Tool | Purpose |
|---|---|
| `memory_recall` | Search by keyword |
| `memory_context` | Get search results as plain text, with contradictions listed |
| `memory_inspect` | Read one memory in full, see what was stored around it, or list the latest |
| `memory_store` | Save a memory and see similar ones |
| `memory_correct` | Replace a memory and retire those derived from it |
| `memory_review` | Add kinds and cues to memories that lack them |

### Session context

`memory_store`, `memory_recall` and `memory_context` accept a `context` that says what the session is about. It is stored with a memory and can be searched later. In a search, it moves related results up.

### Recent changes

By default, `memory_recall` returns the best matches, and their dates do not affect the order. With `newest`, it lists every match by date instead, which suits questions about what happened lately. The query should then name only the subject, because a word such as "latest" would match memories that contain it. A single fact is found sooner without `newest`.

`since` leaves out memories stored before a date, and `asOf` answers as the store stood at one. Both take a UTC date or instant, and a date means its start.

If results are left out, the reply says how many and which `after` continues the search. In the default order, continuing also shows weaker matches, up to the 50 best.

### Surrounding memories

A result can be on the subject and still lack the answer, because a detail was stored separately. With `around`, `memory_inspect` shows a memory between those stored before and after it, from all devices. If they do not all fit the token budget, the most distant ones are left out.

### Languages and synonyms

Search matches words and recognizes related forms only in English. Agents are therefore asked to turn a question into keywords with synonyms, in the language of the memories. This is English by default, and you can name another language in your agent's instructions.

If few words of a query occur in the memories, the result includes advice to rephrase it. `memory_context` returns the advice as `advice`, and the `recall` command prints it to standard error. It can also appear because nothing on the subject is stored.

### Cues

With `cues`, an agent stores words that the text does not contain but that a later search may use, such as synonyms or the category. They count for less than the words of the text and are not shown in results. A correction keeps them unless it brings new ones. `memory_review` hands out earlier memories that have none, so that the agent can add them.

### Core profile

Without a query, `memory_context` returns the memories that matter in most sessions, such as who the user is and how they like to work. These are the ones whose kind belongs to the core, with the most used first.

### Merging

If several memories say the same, an agent can store one that `replaces` them. The originals are kept as history until they expire.

## Devices

If a database holds memories from several devices, each can be given an id of your choice, such as `office-pc`, `phone` or `build-server`. New memories then record where they were stored, and search results show it after an `@`:

```bash
memotide setup --device DEVICE
memotide devices rename DEVICE "New name"
```

The id is permanent, while the name can be changed at any time and also applies to earlier memories. Searches always cover all devices. `memotide devices assign DEVICE` attributes the memories that name no device yet.

## Kinds and retention

Each memory has a kind, which the agent chooses freely. The kind decides how long an unused memory takes to fade and whether it is then deleted. A fading memory ranks lower, and its text is shortened in results.

| Kind | Fades over | Then deleted | Core |
|---|---|---|---|
| `identity`, `preference` | does not fade | | yes |
| `decision`, `procedure` | does not fade | | no |
| `fact`, `observation` | 180 active days | yes | no |
| `retired`: replaced versions | 180 active days | yes | no |
| `other`: any other kind | 180 active days | no | no |

These are the defaults. An active day is one on which the database was used. Using a memory restarts its period and extends it, by default up to six times. A memory that an active one depends on is not deleted.

## Commands

| Command | Purpose |
|---|---|
| `setup` | Connect MCP clients |
| `uninstall` | Disconnect MCP clients |
| `update` | Install the latest release, or look for one with `--check` |
| `mcp` | Run the server, as clients do |
| `recall --query TEXT` | Search and print JSON |
| `profile` | Print the core profile |
| `import PATH` | Add memories from a file or folder |
| `export` | Print the active memories as JSON lines |
| `backup FILE` | Copy the database |
| `expiring` | List memories that are about to be deleted |
| `forget ID` | Delete a memory, its versions and what was derived from it |
| `config` | Show or change the stored settings |
| `devices` | List devices, rename one or assign memories to it |

`memotide help COMMAND` lists the options of each.

## Options

These apply to one process. A flag takes precedence over its variable.

| Flag | Variable | Default |
|---|---|---|
| `--db` | `MEMOTIDE_DB` | See below |
| `--max-tokens` | `MEMOTIDE_MAX_TOKENS` | 1500, from 300 to 25000 |
| `--device` | `MEMOTIDE_DEVICE` | None |

`--max-tokens` limits the size of search results. The first results are kept, and the agent is told how many were left out. The count is an estimate based on text length.

The default database is shared by all clients of a user:

| System | Location |
|---|---|
| Linux | `~/.local/share/memotide/memory.sqlite` |
| macOS | `~/Library/Application Support/memotide/memory.sqlite` |
| Windows | `%LOCALAPPDATA%\memotide\memory.sqlite` |

Set `--db` to keep separate memories, for example per project. Choose a local disk, since SQLite's locking can fail on network drives.

## Settings

Ranking and retention are stored in the database and apply to every client that uses it. `memotide config` prints them with their allowed ranges.

```bash
memotide config set scoreDrop 0.8
memotide config retain fact --days 365 --delete
memotide config retain decision --core
```

`retain` replaces all values of a kind. Without `--days`, the kind does not fade.

## Import

| Input | Read as |
|---|---|
| JSON, JSONL | Objects with a `memory`, `text`, `content` or `fact` field, at any depth |
| Output of `memotide export` | The same memories with their kind, context, device and date |
| Knowledge graph JSON | One memory per observation and relation |
| Markdown with front matter | One memory per file |
| Other Markdown, plain text | One memory per list item or paragraph, optionally starting with `[date] -` |

Use `--dry-run` to preview the result, `--text-field` for a different JSON field, `--kind` to set the kind of all memories and `--context` to say what they are about. Importing the same data again adds only what is new.

To move memories to another database, export them and import the file there. The history of corrections and the links between memories are left out, so use `backup` for a complete copy.

```bash
memotide export > memories.jsonl
```

Chat messages, links between memories, and entries that the source marks as replaced, deleted or expired are skipped. Other tools' databases have to be exported to one of these formats first.

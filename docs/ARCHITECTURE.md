# Architecture

memotide is a single process that answers one request at a time over stdio. Several processes can share a database, coordinated by SQLite's write-ahead log.

## Code map

| Path | Responsibility |
|---|---|
| `src/main.rs`, `src/palette.rs` | Command line and its colors |
| `src/mcp.rs` | JSON-RPC and tool definitions |
| `src/devices.rs` | Devices that memories come from |
| `src/recall.rs` | Search and inspection |
| `src/context.rs`, `src/profile.rs` | Text packets and the core profile |
| `src/write.rs`, `src/review.rs` | Store, correct, merge, forget and complete |
| `src/usage.rs` | Usage tracking, fading and expiry |
| `src/budget.rs` | Token estimates and trimming |
| `src/settings.rs` | Stored settings and retention |
| `src/export.rs`, `src/import.rs`, `src/import/` | Writing exports, and reading them and those of other tools |
| `src/setup.rs`, `src/setup/` | Connecting MCP clients |
| `src/update.rs` | Replacing the program with a newer release |
| `src/db.rs`, `src/schema.sql`, `src/views.sql` | Connection, schema and defaults |
| `src/migrations/` | Steps from one database format to the next |
| `src/model.rs`, `src/input.rs` | Records and validated input types |

## Principles

A few ideas shape most of the code, and a change that departs from them should explain why.

The code does not interpret what a memory says. Instead, the agent expresses its judgement as a kind, and the `retention` and `settings` tables define what follows from it. This keeps behavior adjustable without a new build.

Corrections add a version and retire the old one, since repeated rewriting by a model can distort what was recorded.

Status and fading are computed by the `records` and `vitality` views from stored events, which avoids a second copy that would have to be kept in step. In a similar way, the types `Text<MAX>` and `Count<MIN, MAX, DEFAULT>` provide both the validation of input and the JSON schema that clients receive.

## Design choices

### Search

Search uses SQLite FTS5 with BM25 ranking. Results end where the score drops clearly, so a precise question returns fewer of them than a broad one. BM25 is less reliable in a nearly empty database, where there is little text to weigh words against.

Dates do not affect that ranking, since an old rule can matter more than a new remark. A question about what happened lately needs an order by date instead, which the agent requests with `newest`. The list then skips the cut-offs, because a recent memory often matches only one word.

A search continues after the id of a memory and not at an offset, so memories stored in the meantime do not shift a list by date.

Embeddings would find memories that share no words with the query, but they need a model at run time. Since the agent is a language model already, the tool descriptions ask it to translate a question and add synonyms instead. When it stores a memory, it adds such words as `cues`, which take no time during a search.

If few words of a query occur in the memories, the result includes advice to rephrase it. Counting known words needs no word lists or language detection. In a larger database, a word has to occur in more memories to count, because stray words from other languages are more likely there.

Each write adds a segment to the full-text index, which slows later searches. Segments are merged after an import and on the first use of a day.

### Output

Search results are lines of text instead of JSON, because field names repeated for every record take up tokens. A shortened memory can be read in full with `memory_inspect`, which can also show the memories stored around it. Searches do not add these by themselves, so the order of results stays the same and only agents that need them pay for them.

### Guide

Agents get the guide on using the tools from the server when they connect. A copy in their own instruction files would stay behind when the tools change, above all with a server that several computers share. Codex may only show the first 512 characters, and Claude Code cuts the text after 4,096, so the essentials come first.

### Writes

Changes to memories are synced to disk before they are confirmed. Usage is recorded at most once per memory and day and is not synced, since losing a day of it matters little.

### Devices

A device is recorded as the origin of a memory and is not used to filter or rank. Where something was learned says little about where it applies, and leaving memories out would defeat the purpose of sharing them. The agent sees the name of the device and can judge for itself. The name is kept out of the search index, so naming devices does not change any score.

The device comes from whoever starts the server and is not an argument of the tools, because an agent could get it wrong.

### Formats

A new database is created in the first format and then migrated like an existing one, so both end up with the same schema. The views are created again after a migration instead of being changed by it.

### Updates

Since the program runs for as long as its clients, `update` uses `curl` and `tar` instead of adding libraries for TLS and archives. It only runs on request, so that memotide does not contact a server without the user knowing.

A release may change the database format. For this reason, the new version is first started with a copy of the memories, and the current one stays in place if that fails.

### Borrowed from human memory

Fading, the effect of repeated use and recall by situation are loosely modelled on human memory. Reconstruction and emotional weight are left out, as the first would alter records and the second would require guessing.

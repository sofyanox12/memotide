# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/) as described in [Contributing](CONTRIBUTING.md#versions).

## [Unreleased]

## [0.3.3] - 2026-12-31

### Fixed

- Other programs that use the database, such as a backup, can no longer delete its log while a server has it open several times. This led to `disk I/O error` and could lose recent memories.

## [0.3.2] - 2026-12-27

### Changed

- The server sends agents the guide on using its tools, so that it always matches the version. The note that `setup` adds to their global instructions is now short and only refers to it.

## [0.3.1] - 2026-12-27

### Added

- `around` for `memory_inspect`, to see what was stored before and after a memory.

## [0.3.0] - 2026-12-27

### Added

- `cues` for `memory_store` and `memory_correct`: words that are not in a memory but that a later search may use for it. The database format changes to 3, and a copy from before is kept.
- `cues` for `memory_review`, which now also hands out memories that have none.

### Fixed

- Searches without `newest` are about as fast again as in 0.2.0.

## [0.2.1] - 2026-12-27

### Added

- `newest` and `since` for `memory_recall`, to list matches by date and to leave out older ones.
- `after` for `memory_recall`, to continue a search whose results were cut.

### Changed

- `asOf` also accepts a date.
- `memory_recall` counts the results left out by `limit` and not only those left out by the token budget.

## [0.2.0] - 2026-12-26

### Added

- The `export` command, whose output `import` can read.
- The `--device` option, to record where memories are stored from, and `devices` to rename a device or assign earlier memories to it.

### Changed

- The icon and the logo in the command line are simpler.
- The database format is now 2. Existing databases are migrated when they are first opened, after a copy is saved beside them. Version 0.1.2 and earlier cannot open a migrated database.

## [0.1.2] - 2026-12-26

### Added

- The `update` command, to look for the latest release and install it.
- Advice to rephrase a query when few of its words occur in the memories.

### Changed

- Agents are asked for keywords with synonyms in the language of the memories, whichever language the user speaks.
- `scoreDrop` is 0.6 instead of 0.7 in new databases, so searches return slightly more results. For an existing database, run `memotide config set scoreDrop 0.6`.

## [0.1.1] - 2026-12-26

### Added

- Programs for Linux, macOS and Windows to download, with checksums and build attestations.
- A warning in `setup` when a client keeps a memory of its own, and `--replace-memory` to copy its notes and turn it off.
- The `--context` option of `import`.
- Installation instructions for agents in `llms-install.md`.

## [0.1.0] - 2026-12-26

### Added

- MCP server with tools to search, store, correct and review memories.
- Retention by kind, with fading and expiry of unused memories.
- Import from JSON, JSONL, Markdown and plain text.
- Guided setup and removal for MCP clients on Linux, macOS and Windows.

[Unreleased]: https://github.com/sofyanox12/memotide/compare/v0.3.3...HEAD
[0.3.3]: https://github.com/sofyanox12/memotide/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/sofyanox12/memotide/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/sofyanox12/memotide/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/sofyanox12/memotide/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/sofyanox12/memotide/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/sofyanox12/memotide/compare/v0.1.2...v0.2.0
[0.1.2]: https://github.com/sofyanox12/memotide/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/sofyanox12/memotide/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/sofyanox12/memotide/releases/tag/v0.1.0

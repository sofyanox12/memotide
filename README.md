<img src="assets/icon.svg" alt="" width="96">

# memotide

A local memory for AI agents, served over the [Model Context Protocol](https://modelcontextprotocol.io) and stored in a single SQLite file.

Agents can save what they learn, search it in later sessions and correct it when it changes. Memories that go unused fade over time. The project is at an early stage, and the tools and database format may still change.

## Install

You need Rust 1.89 or newer and a C compiler. In the source folder, run:

```bash
cargo install --path . --locked
memotide setup
```

`setup` connects the MCP clients on your computer and asks before it changes anything. The [installation guide](docs/INSTALL.md) has the details for Linux, macOS and Windows.

## Use

Agents work with memotide through their MCP client. You can also use it from a terminal:

```bash
memotide import notes.md
memotide recall --query "release checklist"
```

[Usage](docs/USAGE.md) describes the tools, commands and settings.

## Limits

- Search compares words, not meaning. It handles English word forms but not synonyms.
- Agents that share a database see the same memories.
- The database is not encrypted. See [Security](SECURITY.md).
- So far, it has only been run on Linux.

## Contributing

See [Contributing](CONTRIBUTING.md) for how to propose a change and [Architecture](docs/ARCHITECTURE.md) for how the code is organized. Changes are listed in the [changelog](CHANGELOG.md).

## License

[MIT](LICENSE), Sofyan Pujas

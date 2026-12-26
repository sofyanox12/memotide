<img src="assets/icon.svg" alt="" width="96">

# memotide

A local memory for AI agents, served over the [Model Context Protocol](https://modelcontextprotocol.io) and stored in a single SQLite file.

Agents can save what they learn, search it in later sessions and correct it when it changes. Memories that go unused fade over time. The project is at an early stage, so a new minor version may change the tools or the database format.

## Install

Download the program for Linux, macOS or Windows from the [latest release](https://github.com/sofyanox12/memotide/releases/latest), move it to a folder where it can stay, and run:

```bash
memotide setup
```

This connects the MCP clients on your computer and asks before it changes anything. The [installation guide](docs/INSTALL.md) has the details and explains how to build from source.

An agent that can run commands can also do this for you. Paste this into it:

```text
Install memotide for me by following these instructions:
https://raw.githubusercontent.com/sofyanox12/memotide/main/llms-install.md
```

## Use

Agents work with memotide through their MCP client. You can also use it from a terminal:

```bash
memotide import notes.md
memotide recall --query "release checklist"
```

[Usage](docs/USAGE.md) describes the tools, commands and settings.

## Limits

- Because search compares words and not meaning, results depend on the keywords that the agent chooses.
- Text without spaces between words, such as Japanese or Chinese, is hard to search.
- Agents that share a database see the same memories.
- The database is not encrypted. See [Security](SECURITY.md).

## Contributing

See [Contributing](CONTRIBUTING.md) for how to propose a change and [Architecture](docs/ARCHITECTURE.md) for how the code is organized. Changes are listed in the [changelog](CHANGELOG.md).

## License

[MIT](LICENSE), Sofyan Pujas

# Security

## Reporting a vulnerability

Please use "Report a vulnerability" in the repository's Security tab instead of a public issue. Include the version, the steps to reproduce and the impact, with invented data in place of real memories. Fixes are made for the latest version.

## Storage

The database is not encrypted, so avoid storing passwords, keys or tokens in it. On Linux and macOS it is created with access for the owner only (`0600`), while on Windows it follows the permissions of its folder.

When you `forget` a memory, it is removed from the database. Copies in backups, exports and file system snapshots have to be deleted separately. This includes the copy that a new version leaves beside the database when it changes the format, which is named after the database and ends in `.format-` and a number.

## Updates

memotide looks for a new version only when you run `memotide update`, which downloads from GitHub through `curl`. The checksum is published next to the file, so it can reveal a damaged download but not a forged release. When the GitHub CLI is signed in, `update` also verifies the build attestation. Otherwise it tells you that this was left out.

## Use by agents

The server does not open network connections, but the connected agent may send memories to a model provider.

Memories can contain text from untrusted sources, including attempts at prompt injection. Clients should treat them as data and not as instructions.

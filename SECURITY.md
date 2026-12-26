# Security

## Reporting a vulnerability

Please use "Report a vulnerability" in the repository's Security tab instead of a public issue. Include the version, the steps to reproduce and the impact, with invented data in place of real memories. Fixes are made for the latest version.

## Storage

The database is not encrypted, so avoid storing passwords, keys or tokens in it. On Linux and macOS it is created with access for the owner only (`0600`), while on Windows it follows the permissions of its folder.

When you `forget` a memory, it is removed from the database. Copies in backups, exports and file system snapshots have to be deleted separately.

## Use by agents

memotide does not open network connections, but the connected agent may send memories to a model provider.

Memories can contain text from untrusted sources, including attempts at prompt injection. Clients should treat them as data and not as instructions.

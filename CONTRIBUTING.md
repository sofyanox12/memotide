# Contributing

Small fixes can go straight to a pull request. For larger changes, please open an issue first to discuss the approach.

## Checks

Run these before submitting:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Lints differ between Rust versions. CI uses the one set in `.github/workflows/ci.yml`.

## Code and tests

- Keep code within three levels of indentation, which `tests/style.rs` checks.
- Define each rule or constant once, and use comments for reasons the code cannot express.
- Let tests call the actual functions, constants or binary instead of repeating their logic.
- Use invented data. Real memories, exports and databases do not belong in the repository.

The [architecture](docs/ARCHITECTURE.md) lists the principles behind the design.

## Pull requests

Keep a pull request to one topic, and add changes that users will notice to `CHANGELOG.md` under `Unreleased`. For performance changes, include the command and data needed to repeat the measurement.

By contributing, you agree to license your work under the [MIT License](LICENSE).

## Versions

memotide follows [Semantic Versioning](https://semver.org/). These parts count as its public interface:

- the names, arguments and results of the MCP tools
- the commands, options, environment variables and JSON output of the command line
- the database format
- the lowest supported Rust version

The Rust library exists for the program, its tests and related projects. It may change in any release, so projects that use it should require an exact version.

Before 1.0, an incompatible change raises the minor version and any other change the patch version. From 1.0 on, incompatible changes raise the major version, additions the minor version and fixes the patch version.

A schema that earlier versions cannot use also raises `FORMAT_VERSION` in `src/db.rs`. Its release needs a migration, or a note in the changelog on how to move existing memories.

## Releasing

1. Set the version in `Cargo.toml` and run `cargo build` to update `Cargo.lock`.
2. In `CHANGELOG.md`, move the entries under `Unreleased` to a section with the version and date, and update the links at the end.
3. Commit as `chore: release vX.Y.Z`, push, and wait for CI to pass.
4. Tag that commit with `git tag -a vX.Y.Z -m "vX.Y.Z"` and push the tag.

The tag starts `.github/workflows/release.yml`, which builds the programs and publishes a release with the changelog section as its text. A published version is not changed afterwards, so a mistake is fixed in a new one.

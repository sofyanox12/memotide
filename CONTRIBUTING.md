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

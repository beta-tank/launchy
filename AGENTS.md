# Launchy repository guide

## Documentation

- [README](README.md) — Windows setup, CLI usage, and where to get a build.
- [Features](docs/features.md) — profile editing, execution, and Preview limits.
- [Development](docs/development.md) — workspace boundaries, Linux checks, MSVC builds, and CI artifacts.
- [Configuration](docs/config.md) — shared JSON schema, step IDs, and save revisions.
- [Audio](docs/audio.md) — Core Audio behavior, write ABI, and test limits.
- [Windows smoke test](docs/smoke-windows.md) — opt-in checks on an interactive Windows 11 PC.
- [Releasing](docs/releasing.md) — manual publication, CI run selection, and tag numbering.

## Entry points

- [Workspace](Cargo.toml) — crate membership, shared dependencies, and package version.
- [CLI](crates/launchy-cli/src/main.rs) and [desktop](crates/launchy-ui/src/main.rs) — executable entry points; the [Studio controller](crates/launchy-ui/src/controller.rs) handles editing and run state.
- [Store](crates/launchy-store/src/lib.rs) and [shared runner](crates/launchy-core/src/run.rs) — load the saved profile, lock the run, and execute steps.
- [Windows adapters](crates/launchy-windows/src/lib.rs) — native process and audio operations.
- [Windows build script](scripts/build-windows.sh), [Preview CI](.github/workflows/ci.yml), and [Release workflow](.github/workflows/release.yml) — build, verify, and publish.

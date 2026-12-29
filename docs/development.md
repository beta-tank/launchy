# Development

The [Rust workspace](../Cargo.toml) uses Rust 2024 and the toolchain pinned in [rust-toolchain.toml](../rust-toolchain.toml). The default members are Core, Store, and CLI.

| Crate | Responsibility |
| --- | --- |
| [`launchy-core`](../crates/launchy-core/src/lib.rs) | Profile model and validation, shared runner, and audio, process, and clock interfaces. The runner executes a saved profile snapshot in order and emits events and a report. |
| [`launchy-store`](../crates/launchy-store/src/lib.rs) | Versioned JSON, revision-checked saves, and a cross-process run lock. Both clients call `Store::run`, which loads the saved profile before invoking the Core runner. |
| [`launchy-cli`](../crates/launchy-cli/src/main.rs) | Argument parsing, text output, and exit codes. Has no GPUI dependency. |
| [`launchy-ui`](../crates/launchy-ui/src/lib.rs) | Profile editing, device and app pickers, and progress display. Uses GPUI Kit 1.1.0 (GPUI 0.3.0 in the lockfile). The [UI backend](../crates/launchy-ui/src/backend.rs) connects the shared runner to Windows or to test doubles. |
| [`launchy-windows`](../crates/launchy-windows/src/lib.rs) | Win32 process discovery and lifecycle, Core Audio, and a system clock. Native process and audio adapters are Windows-only. |

## Linux checks

Run from the repository root. The [Linux CI job](../.github/workflows/ci.yml) lists the Ubuntu 24.04 build, font, windowing, and Vulkan packages for GPUI tests.

```sh
python3 -B -m unittest discover -s scripts
cargo fmt --all -- --check
cargo test --locked
cargo test --locked -p launchy-windows
cargo test --locked -p launchy-ui
cargo clippy --locked --workspace --all-targets --features visual-tests -- -D warnings
cargo test --locked -p launchy-ui --features visual-tests --test rendering
```

The Linux Windows-crate tests cover portable process and audio logic with fakes. UI interaction tests exercise editing and runs with a test backend. The separate rendering test uses the GPUI renderer and writes PNGs for both themes to `target/frames/`; CI uploads them as `frames-<commit>-<attempt>`.

## Windows MSVC build and verification

On x86-64 Linux or WSL2, follow the [README setup](../README.md#local-build-in-wsl2) and run [`./scripts/build-windows.sh`](../scripts/build-windows.sh). It builds the current tree for `x86_64-pc-windows-msvc` using LLVM, an xwin SDK/CRT, and [precompiled GPUI shaders](../scripts/gpui-shaders/README.md). The executables are in `target/x86_64-pc-windows-msvc/release/`; the ZIP and SHA-256 file are in `dist/`. Use `./scripts/build-windows.sh --tests` for MSVC Clippy and cross-compiled test executables in `target/windows-tests/`.

[Preview CI](../.github/workflows/ci.yml) builds and cross-compiles on Linux. Windows Server runs the relocated native tests and checks the unpacked CLI and runtime dependencies. Find the ZIP, checksum, and `report.txt` in `preview-<commit>-<attempt>` after a successful full run. The earlier `windows-x64-unverified-<commit>-<attempt>` artifact is build-only evidence. On Windows job failure, available logs are uploaded as `windows-logs-<commit>-<attempt>`.

**Never change physical audio defaults in CI.** CI runs the read-only A2 enumeration and COM activation probe; it must skip A3. Report hardware audio and interactive Windows 11 checks separately using the [audio test notes](audio.md#checks) and [manual smoke test](smoke-windows.md).

Publishing is a separate [manual Release dispatch](releasing.md) using successful full CI from the same branch and commit. The workflow increments the patch of the numerically greatest matching `vMAJOR.MINOR.PATCH` Git tag for [`RELEASE_MAJOR`](../RELEASE_MAJOR), including tags without a GitHub Release.

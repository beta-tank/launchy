# Launchy Preview

Launchy prepares your **Windows 11 x64** desktop for a stream, a recording session or focused work. Save a profile to open apps in order, wait for their windows and switch your speakers and microphone. Give the same profile a separate **Shutdown** list for when you're done.

[Downloads](https://github.com/beta-tank/launchy/releases) · [Profile guide](docs/features.md) · [Development](docs/development.md) · [Documentation index](AGENTS.md)

![Live stream profile with five Launch steps and Open Chat skipped for the next run](docs/images/launchy.png)

*Example profile rendered by the GPUI visual test on Linux.*

## What Launchy does

- **Profiles:** create, rename, copy and delete profiles. Edit and reorder steps in a dark or light interface.
- **Applications:** pick a local EXE, skip it if already running or start another instance. Wait for a window or a fixed delay before the next step.
- **Audio:** choose default playback and recording devices independently for Launch and Shutdown. Optionally set each device's volume from 0 to 100%.
- **Execution:** skip steps once, stop or continue on errors, and inspect each result. The GUI and CLI share profiles and allow one run at a time.

In the **Live stream** example above, Launchy selects Headphones and USB Mic, opens OBS Studio, waits for its window, then pauses for two seconds. Chat is skipped this time. Shutdown can close OBS and chat and switch back to Speakers and Desk Mic. Review the close steps even when you skip an app at launch.

## Get started

1. Download the Windows ZIP, SHA-256 file and report from [GitHub Releases](https://github.com/beta-tank/launchy/releases) when available, or extract the `preview-<commit>-<attempt>` artifact from a successful [Actions run](https://github.com/beta-tank/launchy/actions/workflows/ci.yml). In PowerShell, run `Get-FileHash .\Launchy-*-windows-x64.zip -Algorithm SHA256` and compare the hash with the accompanying `.sha256` file.
2. Extract the ZIP and open `launchy-desktop.exe` for the graphical interface. `launchy.exe` is the separate command-line client; it does not require the window to be open.
3. Select **New profile**, enter a name, and save. Add Launch steps using **Add step**: choose an executable with **Browse…**, from running apps, or by entering its path. You can also add a wait or select playback and recording devices. Save your changes.
4. Review the **Shutdown** steps before using either command. Adding an app to Launch creates an automatic close step; you can edit or remove it. Add explicit Shutdown audio devices if you want to change sound back. Select **Launch** to run the saved Launch list.

**Shutdown is independent:** it runs its saved list even after Launchy or Windows has restarted, without relying on a previous Launch. Closing an app can close *all* matching instances belonging to your user and session, including ones you opened yourself; save your work first. Launchy requests a normal close and waits up to 10 seconds. Review each result and resolve failures yourself; there is no automatic rollback.

Use the **Steps** tabs to edit either list. The large **Launch** and **Shutdown** buttons run the corresponding list regardless of which tab is open. **Skip once** applies to the next accepted run of that list. Use **More** to reorder or remove steps and restore a removed automatic close. **Continue on error** runs the remaining steps; **Stop on error** leaves them unrun. Save pending changes with **Ctrl+S**.

Choose a local `.exe`. Launchy does not support application arguments or a custom working directory. **Wait for window** watches for a visible, unowned window of the selected process. Splash screens can count; a new process started by a launcher is outside that check. Use **Fixed delay** for these apps. Save prompts or elevated windows can prevent a normal close.

The archive includes both executables, this README, the license and third-party notices. If Windows reports a missing Microsoft runtime DLL, the Microsoft Visual C++ Redistributable for Visual Studio 2015–2022 **x64** may be required; install it from Microsoft. Do not assume the preview is signed.

## Command line

In PowerShell, from the extracted directory:

```powershell
.\launchy.exe --help
.\launchy.exe --version
.\launchy.exe list
.\launchy.exe show <profile-uuid>
.\launchy.exe launch <profile-uuid> [--skip <step-uuid>]...
.\launchy.exe shutdown <profile-uuid> [--skip <step-uuid>]...
```

Replace the placeholders and omit the brackets and ellipsis. `list` gives profile IDs; `show` gives step IDs. Repeat `--skip` for steps in the selected list to skip them for that invocation only. The CLI runs saved profiles; profile editing is done in the GUI. It does not prompt for confirmation. Results go to stdout and errors to stderr. Exit codes: `0` success, `1` step failure, `2` invalid arguments or ID, `3` another run is busy, `4` storage, configuration or platform error.

## Data and limitations

Profiles and theme are stored in `%LOCALAPPDATA%\Launchy\config.json`, shared by GUI and CLI. A missing file starts an empty library. Launchy preserves invalid or unsupported data and reports the problem. Back up this file if needed.

Audio steps select active devices by their Windows endpoint IDs. Refresh and reselect an unavailable device. Launchy writes the Console and Multimedia defaults only. These two changes can partly fail. The Windows interface used to set defaults is undocumented and may not work on every Windows build. Apps with their own device selection or already-open streams may ignore a system default change. Configure Shutdown explicitly to return to preferred devices.

Read `report.txt` for the exact revision and checks completed on CI. Switching physical audio devices, starting the GUI on Windows 11, focus, DPI and native dialogs require [manual testing on a dedicated PC](docs/smoke-windows.md). These checks can affect real apps and audio settings. This preview has no installer or system tray.

## Build options

The `windows-x64-unverified-<commit>-<attempt>` artifact is available as soon as the Linux build finishes. Tests may still be running or may have failed. See [Publishing a Release](docs/releasing.md) for how a maintainer publishes a tested ZIP.

Pushes to `main` and `dev`, and pull requests targeting any branch, trigger CI automatically. When a push and a same-repository PR share the same `main` or `dev` source commit, the second run skips builds and tests if the other run already passed full CI. If the push ran first, CI reuses its result for the source commit without testing the PR's trial merge.

Once the workflow is on the repository's default branch, choose **Actions → Launchy Preview → Run workflow** to run CI manually for any branch. Enable **Build the unverified Windows ZIP only** for a one-off build that uses one Linux runner and skips tests and Preview publication.

### Local build in WSL2

Use x86-64 Ubuntu 24.04 or newer, [rustup](https://rustup.rs/) and a checkout in the Linux filesystem. From the repository root:

```bash
sudo apt-get update
sudo apt-get install -y build-essential clang llvm lld python3 curl ca-certificates
./scripts/build-windows.sh
```

The script builds the current working tree, including uncommitted edits. It installs the pinned Rust toolchain and MSVC target through rustup. On first use, [xwin](https://github.com/Jake-Shadle/xwin) prompts for the [Microsoft license](https://go.microsoft.com/fwlink/?LinkId=2086102) and downloads the Windows SDK and CRT to the Linux user cache. To use an existing xwin `splat` directory, set `LAUNCHY_WINDOWS_SDK` to its absolute path without spaces. `/opt/windows-sdk` is detected automatically. The [precompiled GPUI shaders](scripts/gpui-shaders/README.md) are included in the repository.

Find the ZIP and SHA-256 in `dist/` (`explorer.exe dist` from WSL). The unpackaged EXEs are in `target/x86_64-pc-windows-msvc/release/`. This command checks the archive and embedded resources; native Windows tests run separately in CI.

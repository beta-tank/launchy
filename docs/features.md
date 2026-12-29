# Features

Launchy Preview runs saved profiles on Windows 11 x64. Use `launchy-desktop.exe` to edit and run profiles, or `launchy.exe` to inspect and run them without opening the desktop app.

## Profiles and runs

- Create, rename, copy, and delete profiles. Edit and reorder steps in separate **Launch** and **Shutdown** lists. The desktop app has light and dark themes.
- **Launch** and **Shutdown** run their respective saved lists in order, regardless of the open editor tab. Save or discard pending edits before running. Shutdown is independent and works after a restart. Adding a Launch app adds a linked automatic close step; you can edit, remove, or restore it.
- **Skip once** applies to the next accepted run of that list. Each profile can continue after a failed step or stop and leave later steps unrun. The desktop app shows progress and step results. There is no automatic rollback.
- The CLI supports `list`, `show`, `launch`, and `shutdown`. Use `list` for profile IDs and `show` for step IDs. Repeat `--skip <step-uuid>` to skip steps in the selected list for one invocation. See the [README](../README.md) for syntax and exit codes.
- Both clients share `%LOCALAPPDATA%\Launchy\config.json` and prevent simultaneous runs against that library. A missing file starts an empty library. Invalid or unsupported data is reported and preserved. See the [configuration format](config.md).

## Step types and limits

| Step | Behavior |
| --- | --- |
| Start app | Choose a local `.exe` by browsing, picking a running app, or entering its path. Skip starting it if it is already running or start another instance. Optionally wait a fixed time or wait for a visible, unowned window of the selected process. Splash screens can count; a window opened by a separate child process does not. App arguments and custom working directories are unsupported. |
| Close app | Requests a normal close of all matching instances in the current user and session, including apps opened outside Launchy. Waits up to 10 seconds and does not force termination. Save prompts or elevated windows can prevent closure. |
| Delay | Wait for a fixed interval before the next step. |
| Set playback / recording | Select an active Windows device for the Console and Multimedia roles. Enter a whole number from 0 to 100 in **Device volume** or leave it blank to keep the current level. The setting applies even if the device is already selected. Configure Shutdown devices and levels separately. See [audio behavior](audio.md) for routing and partial changes. |

The Preview ZIP includes both executables and their notices. There is no installer or system tray. See the [Windows smoke test](smoke-windows.md) for checks that require an interactive desktop or real audio hardware.

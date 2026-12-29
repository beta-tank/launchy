# Core Audio in Launchy Preview

`WindowsAudio` uses Core Audio in the current user's session. It lists playback (`eRender`) and recording (`eCapture`) separately, with the `DEVICE_STATE_ACTIVE` filter. A successful empty list means there are no active devices in that direction. COM or service errors are reported separately with an HRESULT.

Microsoft references: [`IMMDeviceEnumerator`](https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nn-mmdeviceapi-immdeviceenumerator), [`EnumAudioEndpoints`](https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-enumaudioendpoints), [`GetDefaultAudioEndpoint`](https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-getdefaultaudioendpoint), [`PKEY_Device_FriendlyName`](https://learn.microsoft.com/en-us/windows/win32/coreaudio/pkey-device-friendlyname), [device roles](https://learn.microsoft.com/en-us/windows/win32/coreaudio/device-roles), and [endpoint ID strings](https://learn.microsoft.com/en-us/windows/win32/coreaudio/endpoint-id-strings).

The friendly name is a display label. The endpoint ID is an opaque string, and devices with the same name can have different IDs. The adapter compares the full ID exactly, with case sensitivity and no normalization or name matching. Before changing a default, it lists the active endpoints in the requested direction again. A missing ID produces `DeviceUnavailable`; the saved label stays in the profile until the device is explicitly replaced. Configure Shutdown devices separately. Apps that select their own device, use their own routing, or already have an open stream may ignore a system default change.

## Device volume

After verifying both defaults, Launchy applies the optional volume to the saved endpoint ID, even if both roles already matched. A blank field skips volume access entirely. Launchy reads the endpoint's master volume and, if needed, calls [`IAudioEndpointVolume::SetMasterVolumeLevelScalar`](https://learn.microsoft.com/en-us/windows/win32/api/endpointvolume/nf-endpointvolume-iaudioendpointvolume-setmastervolumelevelscalar) with the percentage divided by 100. Hardware may round to a supported level.

This setting affects the whole device, including other apps using it. Launchy leaves the mute switch alone. If volume control fails after changing defaults, the step reports `AudioPartial` and the new defaults remain in place. Configure a separate Shutdown level to change the volume again.

## Default device write ABI

Microsoft does not support `IPolicyConfig` as a public API (see [windows-rs #1355](https://github.com/microsoft/windows-rs/issues/1355)). Launchy uses `windows` 0.62.2 for documented calls and basic COM types. For writes, [`policy.rs`](../crates/launchy-windows/src/audio/com/policy.rs) declares only the method it calls, under the exact IID.

The ABI was checked against two independent declarations: EarTrumpet's [`IPolicyConfigWin7`](https://github.com/File-New-Project/EarTrumpet/blob/cbb786862c25755b5fbbde574dd2423494583a8f/EarTrumpet/Interop/MMDeviceAPI/IPolicyConfig.cs) and [`PolicyConfigClient`](https://github.com/File-New-Project/EarTrumpet/blob/cbb786862c25755b5fbbde574dd2423494583a8f/EarTrumpet/Interop/MMDeviceAPI/PolicyConfigClient.cs), and AudioDeviceCmdlets' [`IPolicyConfig`](https://github.com/frgnca/AudioDeviceCmdlets/blob/26d08d30e9d804c016c994117f9b038b7d50da95/SOURCE/IPolicyConfig.cs) and [`PolicyConfigClient`](https://github.com/frgnca/AudioDeviceCmdlets/blob/26d08d30e9d804c016c994117f9b038b7d50da95/SOURCE/PolicyConfigClient.cs). [EarTrumpet's license](https://github.com/File-New-Project/EarTrumpet/blob/cbb786862c25755b5fbbde574dd2423494583a8f/LICENSE) is MIT with exceptions for listed organizations; [AudioDeviceCmdlets](https://github.com/frgnca/AudioDeviceCmdlets/blob/26d08d30e9d804c016c994117f9b038b7d50da95/LICENSE) is MIT. Launchy uses both as ABI references and does not depend on their code. The public cmdlets have their own policy for `eCommunications`; Launchy calls the low-level method for one role at a time.

| Field | Windows 11 x64 |
| --- | --- |
| Class CLSID | `870AF99C-171D-4F9E-AF0D-E63DF40C2BC9` |
| Interface IID | `F8679F50-850A-41CF-9C72-430F290290C8` |
| Activation | `CoCreateInstance`, `CLSCTX_INPROC_SERVER`, exact IID |
| Vtable, zero-based | 0–2: `QueryInterface`, `AddRef`, `Release`; 3–12: `GetMixFormat`, `GetDeviceFormat`, `ResetDeviceFormat`, `SetDeviceFormat`, `GetProcessingPeriod`, `SetProcessingPeriod`, `GetShareMode`, `SetShareMode`, `GetPropertyValue`, `SetPropertyValue`; 13: `SetDefaultEndpoint`; 14: `SetEndpointVisibility` |
| Write method | `HRESULT SetDefaultEndpoint(this, LPCWSTR endpointId, ERole role)`, `extern "system"`; `LPCWSTR` is null-terminated UTF-16 and `ERole` is a 32-bit value. |
| Roles | `eConsole = 0`, `eMultimedia = 1`, `eCommunications = 2`. The production write algorithm's role type excludes Communications. The endpoint ID determines the direction and is checked against the active list for that direction before writing. |

The `IPolicyConfigVista` interface discussed in windows-rs has a different IID and method layout. This adapter does not use that vtable or variants from individual Windows 10 releases. The exact IID and vtable offset check guard against using the wrong known layout. Successful activation does not establish that writes work on a given Windows build. The adapter returns `Unsupported` for a missing policy class or interface, or for `E_NOTIMPL` and equivalent Win32 errors when activating or writing.

Run adapter calls on a worker thread in a multithreaded COM apartment (MTA). Both `S_OK` and `S_FALSE` from `CoInitializeEx` require a matching `CoUninitialize` on the same thread after releasing the interfaces. Free strings from `GetId` and `PropVariantToStringAlloc` with `CoTaskMemFree`, and clear the `PROPVARIANT` from `GetValue` with `PropVariantClear`. COM interfaces stay inside the adapter.

The algorithm reads both ordinary roles, writes only those that differ (Console first, then Multimedia), and verifies both after writing. It checks immediately and then waits up to ten intervals of 50 ms between checks; synchronous COM calls add their own latency. `E_NOTFOUND` (`HRESULT_FROM_WIN32(ERROR_NOT_FOUND)`) while reading a default means no default is set. Other read errors are reported. `AudioPartial` identifies the writes Windows accepted and what failed to write or verify. Updating the two roles is not atomic, and Windows may change defaults at the same time. Launchy does not restore the previous defaults automatically.

## Checks

- **A1:** `cargo test --locked -p launchy-windows --lib a1_`. Nine portable tests use fake endpoints to verify role selection, optional volume changes and partial failures.
- **A2:** On Windows, run `cargo test --locked -p launchy-windows --lib a2_enumerates -- --nocapture`. Both directions must enumerate successfully (zero endpoints is valid), and the policy interface must activate. This probe makes no writes. Known service/RPC failures must map to `AudioService`; the test reports `A2 BLOCKED` and should be retried on Windows with the audio service available. Other probe errors report `A2 FAIL`. `cargo check --locked --target x86_64-pc-windows-msvc -p launchy-windows --all-targets` checks types only. See [Preview CI](../.github/workflows/ci.yml) and the run report for native A2 results.
- **A3 — `SKIP: hardware`:** This ignored test is opt-in on a dedicated interactive Windows 11 x64 PC and must never run in CI. It requires at least two active playback and two active recording endpoints, with active defaults for all six direction/role pairs. When prompted, unplug or disable only the named playback device within 60 seconds, then reconnect or enable it within 60 seconds of the next prompt. The test checks all six defaults before and after operations, repeat behavior (`AlreadySatisfied`), the unavailable endpoint (`DeviceUnavailable`), and explicit Shutdown through the runner. Shutdown selects each direction's original Console endpoint for both ordinary roles. The test then attempts to restore all six original defaults individually, even if a panic unwinds. Restore them manually if the test is forcibly stopped or restoration fails. This checks system defaults on real hardware; check third-party app routing separately. See the [manual smoke test](smoke-windows.md) for interactive checks.

```powershell
$env:LAUNCHY_TEST_AUDIO_HARDWARE = '1'
cargo test --locked -p launchy-windows --lib a3_hardware -- --ignored --nocapture
Remove-Item Env:LAUNCHY_TEST_AUDIO_HARDWARE
```

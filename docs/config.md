# Configuration format (version 1)

Launchy stores a UTF-8 JSON document at `%LOCALAPPDATA%\Launchy\config.json`. The GUI is the writer; the CLI reads the same library. A missing file starts an empty library. Invalid JSON, invalid profiles, and unknown schema versions are reported rather than overwritten. `revision` is used to detect conflicting saves; do not reset it when editing a configuration.

The following is illustrative test data, not a real installation or device:

```json
{
  "schema_version": 1,
  "revision": 1,
  "settings": { "theme": "Dark" },
  "profiles": [
    {
      "id": "11111111-1111-4111-8111-111111111111",
      "name": "Example",
      "on_error": "Continue",
      "launch": [
        {
          "id": "22222222-2222-4222-8222-222222222222",
          "action": { "type": "StartApp", "path": "C:\\Example\\App.exe", "if_running": "Skip", "wait": "None" },
          "origin": "Manual"
        },
        {
          "id": "33333333-3333-4333-8333-333333333333",
          "action": { "type": "SetPlayback", "endpoint_id": "example-output-id", "label": "Example speakers", "volume_percent": 35 },
          "origin": "Manual"
        }
      ],
      "shutdown": [
        {
          "id": "44444444-4444-4444-8444-444444444444",
          "action": { "type": "CloseApp", "path": "C:\\Example\\App.exe" },
          "origin": { "Auto": "22222222-2222-4222-8222-222222222222" }
        }
      ],
      "suppressed": []
    }
  ]
}
```

IDs are unique UUIDs. Step arrays preserve execution order. Every Launch `StartApp` has a linked Shutdown step (`Auto` or `Edited`), or its ID appears in `suppressed`. Manual steps use `"Manual"`. `theme` is `Dark` or `Light`; `on_error` is `Continue` or `Stop`. Other actions are `CloseApp`, `Delay` with milliseconds, and `SetRecording` with an endpoint ID and label. `StartApp` supports `Skip` or `StartAnother`; its wait is `"None"`, `{ "Delay": milliseconds }`, or `{ "Window": milliseconds }`. Device IDs and application paths are machine-specific; use the GUI to choose them on the target computer.

`SetPlayback` and `SetRecording` accept an optional `volume_percent` integer from 0 through 100. Omit it to keep the device's current volume. Existing profiles need no migration. Older builds reject unknown fields, so update both executables before saving a volume.

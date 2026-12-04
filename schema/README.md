# tavo daemon IPC schema

The daemon (`tavod`) speaks JSON-RPC 2.0 over a per-user named pipe. These files describe it:

| file | what |
|---|---|
| `tavo.openrpc.json` | OpenRPC 1.4.1 document: every method, the subscription and its notification |
| `tavo.schema.json` | JSON Schema (draft-07) for every wire type (`Event`, `Topic`, `DeviceInfo`, ...) |

Both are **generated** from the Rust types in `tavo-ipc` with `mise run schema`. Never edit them
by hand; a test fails when they are out of date. The daemon also serves the OpenRPC document live
via `rpc.discover`.

## Connecting

Windows named pipe `\\.\pipe\tavo-{sid}-{instance}`, where `{sid}` is your user account's SID
as a string (`whoami /user` shows it), e.g. `tavo-S-1-5-21-1111111111-2222222222-3333333333-1001-default`.
In PowerShell:

```powershell
"tavo-$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)-default"
```

Other instances are selected with the `TAVO_INSTANCE` environment variable (1-32 chars of
`[a-z0-9-]`) and replace `default` in the name. Only your account (and SYSTEM) may open the pipe.

## Framing

One compact JSON-RPC 2.0 message per line, terminated by `\n`, at most 1 MiB (`1 << 20` bytes) per
line. Requests, responses and notifications all use the same framing.

## Methods

| method | does |
|---|---|
| `rpc.discover` | returns the OpenRPC document |
| `daemon.info` | daemon version, protocol version, pid and uptime in seconds |
| `daemon.shutdown` | asks the daemon to stop |
| `devices.list` | known devices and whether G HUB is running |
| `device.dpi` / `device.set_dpi` | read or set the DPI |
| `device.report_rate` / `device.set_report_rate` | read or set the report rate in Hz |
| `device.mode` / `device.set_mode` | onboard or host mode |
| `device.set_lighting` | set one lighting zone |
| `device.battery` | battery reading |
| `device.onboard_profile` | the profile directory and one profile |
| `device.spy` | button reporting on or off |
| `debug.macro_write`, `debug.bind` | raw flash writes (wear the device's flash; use sparingly) |
| `profiles.list` | every profile, the active one and the app-wide settings |
| `profile.get` | one profile's settings merged over its parents, each with its source |
| `profile.use` | make a profile active until focus moves to another profile's app |
| `config.edit` / `config.undo` / `config.redo` | change the config files; undo and redo the changes |
| `config.problems` | what's wrong with the config files and profiles, by file and line |
| `subscribe` / `unsubscribe` | event subscription (below) |

## Subscriptions

`subscribe` with `{"topics": ["devices", "battery", "buttons", "profiles"]}` returns a subscription id: a JSON
**integer** between 0 and 2^53 - 1 (`SubscriptionId` in the schema). Events then arrive as
notifications with method `event`, carrying the same id. The first notifications are the current
state (a `device_added` per known device for `devices`; `active_profile` and `config_problems`
for `profiles`), followed by live events. To cancel, call
`unsubscribe` with the id as a number, **positionally**: `{"method":"unsubscribe","params":[id]}`.

If a notification carries an `error` instead of a `result`, the subscription has ended. Error code
`-32002` (lagged) means the subscriber fell behind and events were dropped: resubscribe. Other
codes: `-32001` the daemon is shutting down, `-32003` internal failure, `-32004` not available
yet, `-32005` the daemon refused the request, `-32006` no such device, `-32007` device offline,
`-32008` G HUB is running, `-32009` HID++ error. The OpenRPC document lists them under
`components.errors`.

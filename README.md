# win-battery-overlay

A light Windows 11 tray app. It shows the battery of your wireless devices in an overlay while you play.
It warns you below 20% and again below 5%.

![Overlay with demo devices](docs/overlay.png)

## Use

- Press `Ctrl+Alt+B`, or click the tray icon, to show or hide the overlay. It hides after 6 seconds.
- Right-click the tray icon for refresh, start with Windows, the config file and quit.
- A low battery shows a popup for 6 seconds. The app reads the value twice first, to prevent false alerts.

The overlay does not take focus, and clicks go through it.

## Devices

| Device | Battery |
|---|---|
| Bluetooth devices that report a level to Windows | Yes |
| Logitech devices on a Bolt receiver (`046D:C548`) | Yes |
| 8BitDo Ultimate 2 Wireless on its 2.4G dongle, XInput mode | Yes, but the level is not verified on all firmware versions |
| 8BitDo Ultimate 2 Wireless, D-input mode on the dongle | Not yet |
| Keychron keyboard on a cable | Shows "Wired". It sends no battery data. |

The app sends only read queries to devices. It changes no settings and no firmware.

## Limits

- The overlay does not show over games in exclusive full screen. Use borderless or windowed mode.
- The app does not inject code into games.

## Config

The first start makes `%APPDATA%\win-battery-overlay\config.toml`. Restart the app after you edit it.

| Key | Default | Meaning |
|---|---|---|
| `hotkey` | `Ctrl+Alt+B` | Shows or hides the overlay |
| `corner` | `top-right` | `top-left`, `top-right`, `bottom-left` or `bottom-right` |
| `hide_after_secs` | `6` | `0` keeps the overlay open |
| `poll_secs` | `300` | Time between battery reads, 60 to 3600 |
| `low_percent` | `20` | First alert |
| `critical_percent` | `5` | Second alert |

## Build

```
cargo build --release
cargo test
```

- `win-battery-overlay --list` prints the devices and exits.
- `win-battery-overlay --demo` runs with fake devices.

## Size

The exe is about 0.3 MB. It uses 2.5 to 6 MB of private memory and no measurable CPU when idle.

## Credits

The 8BitDo battery query comes from the protocol notes of
[8bitdo-ultimate2-linux](https://github.com/MiguelSanzBr/8bitdo-ultimate2-linux) and
[8bitdo4linux](https://github.com/hellwand/8bitdo4linux). This project is not affiliated with any device maker.

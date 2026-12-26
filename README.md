# Luma

**English** · [Português](README.pt-BR.md)

![Luma: the main window and the tray panel](docs/screenshots/hero.png)

A small Windows app that controls your smart bulb **from the tray**, without picking up your phone.
Made for the **Positivo Smart Bulb RGB+**, and it also works with other **Tuya** color bulbs. Built with **Rust** (Tauri 2).

**[Download the latest version](https://github.com/mechugo/Luma/releases/latest)** · Windows 10/11, 64-bit · free

[Features](#features) · [Install](#install) · [Connect your bulb](#connect-your-bulb) · [Shortcuts](#shortcuts) · [Privacy](#privacy) · [Build from source](#build-from-source)

## Features

![The White, Scenes, Mine and Schedule tabs](docs/screenshots/tabs.png)

- **One click from the clock.** Left-click the tray icon for a quick panel with your lights, brightness and power. Right-click for a menu with all your presets.
- **Color, white and scenes.** A color wheel, white from 2700 K to 6500 K, and 10 scenes that the bulb plays by itself.
- **Your lights.** Save the light you like, rename it, drag to reorder. Your presets show up in the tray too.
- **Schedule.** Pick a color for each part of the day, like cool white in the morning and warm white at night. If the bulb is off, the color changes when it turns on: Luma never turns it on by itself.
- **Local first.** Luma talks straight to the bulb over your Wi-Fi. The cloud is only a backup.
- **Quiet.** Closing the window keeps Luma in the tray, and it can start with Windows.
- **10 languages:** English, Portuguese, Spanish, French, German, Italian, Japanese, Korean, Russian and Chinese. It starts in the language of your system, or in English if yours is not on the list. Change it in the settings.

## Install

1. Download `Luma_x.y.z_x64-setup.exe` from the [latest release](https://github.com/mechugo/Luma/releases/latest).
2. Open it and follow the steps.

Prefer not to install? Download `Luma.exe` and just open it.

The app is not code-signed yet, so Windows may show "Windows protected your PC" the first time. Click **More info › Run anyway**.

## Connect your bulb

The bulb must already be on your Wi-Fi, and the PC on the same network.

**Positivo bulb:** click the gear and sign in with the email and password of the *Positivo Casa Inteligente* app. Luma finds the bulb and its local key for you.

**Other Tuya bulbs:** click the gear, open **Manual** and type the device ID and the local key. One way to get them is the [tinytuya wizard](https://github.com/jasonacox/tinytuya#setup-wizard---getting-local-keys). Leave the IP empty and Luma finds it. Tuya protocols 3.3, 3.4 and 3.5 are supported.

If Windows asks about the firewall, click **Allow**. Without it Luma still finds the bulb, it just takes a little longer.

## Shortcuts

| Where | Key | Action |
|---|---|---|
| Window | <kbd>Space</kbd> | Turn on/off |
| Window | <kbd>↑</kbd> <kbd>↓</kbd>, or the wheel over the slider | Brightness ±5% |
| Window | <kbd>1</kbd> to <kbd>5</kbd> | Color, White, Scenes, Mine, Schedule |
| Tray panel | <kbd>1</kbd> to <kbd>9</kbd> | Apply a preset |
| Tray panel | <kbd>Esc</kbd> | Close |

## Privacy

There is no telemetry. Luma goes online only to sign in to your Positivo account and, when the bulb can't be reached locally, to control it through the cloud.

Your password is never saved. The settings, the bulb's local key and the account session stay on your PC, in `%APPDATA%\Luma`. Don't share that folder.

## Build from source

You need [Rust](https://rustup.rs) with the [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) and [Node.js](https://nodejs.org).

```powershell
cargo test --workspace
cd app
npx @tauri-apps/cli@2 build
```

| Folder | What is inside |
|---|---|
| `core/` | The Tuya local protocol, the Positivo account API and network discovery, with no interface |
| `app/` | The Tauri app: tray, windows, presets and schedule. The interface is plain JavaScript in `app/ui` |
| `tests/` | A simulated Tuya bulb (3.3, 3.4 and 3.5), used by the CI before every release |

To look at the interface without a bulb, open `app/ui/index.html` in a browser: it runs in demo mode. Add `?lang=pt` to see another language.

## Credits

- [tinytuya](https://github.com/jasonacox/tinytuya): reference for the Tuya local protocol
- [unofficial-positivo-pcuirn](https://github.com/gabriellhuver/unofficial-positivo-pcuirn): the Positivo account API, ported to Rust ([MIT license](licenses/unofficial-positivo-pcuirn.txt))
- [homeassistant-positivo](https://github.com/rgsilva/homeassistant-positivo): the original research on Positivo devices

Unofficial project, not affiliated with Positivo or Tuya. Made by [@hugoeditor_](https://x.com/hugoeditor_).

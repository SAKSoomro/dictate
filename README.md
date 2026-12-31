# Dictate

A fast, minimal Windows desktop dictation app written in Rust using [Rune](https://github.com/anomalyco/rune) and Telegram's [TinyASR](https://github.com/dkaraush/tinyasr).

## Install (Windows)

1. Download **`Dictate-Setup-<version>.exe`** from the [Releases](../../releases) page.
2. Run the installer — no Administrator privileges required.
   - Installs to `%LOCALAPPDATA%\Programs\Dictate\`
   - Adds **Dictate** to the Windows Start Menu (searchable via the Windows key and pinnable to Taskbar)
   - Optionally starts Dictate automatically in the system tray on Windows login
   - Registers a standard uninstall entry in **Settings → Apps**

*(A single-file `dictate-*-windows-x64-portable.exe` is also provided on each release if you prefer running without installing.)*

## Features

- **Zero-wait local speech engine**: Packages Telegram's TinyASR (`en-es-it-pt`), Silero VAD, and 78-language `TinyLID` directly inside the app — works 100% offline immediately after install.
- **75 languages + Auto-detect**: Defaults to **Auto-detect**, with a searchable selector for all 75 TinyASR languages. Non-bundled language packs download once on demand into `%LOCALAPPDATA%\Dictate\models\` and remain cached offline.
- **Hold-to-talk global shortcut**: Set any keyboard shortcut (`Ctrl + Shift + Space`, `Alt + Space`, `F8`, `2× Right Alt`, or any custom combo). Hold anywhere on Windows to dictate, release to insert.
- **Works across Windows apps + clipboard fallback**:
  - Types Unicode text directly into browsers, editors, chat apps, Office, Electron, and Win32 apps via `SendInput (KEYEVENTF_UNICODE)`.
  - Automatically detects terminals (`Windows Terminal`, `PowerShell`, `cmd`, `conhost`, `Alacritty`, `WezTerm`, `Mintty`, etc.), elevated/Admin windows, or non-editable targets and copies the transcript to the clipboard (`"Copied to clipboard"`).
- **Non-activating floating HUD & system tray**: Bottom-center charcoal pill with a live 120 Hz waveform and streaming words without stealing focus; closing the window keeps Dictate active in the system tray.

## Build From Source (Windows)

```powershell
# 1. Fetch bundled TinyASR, Silero VAD, and TinyLID models into assets/models/
.\scripts\fetch-models.ps1

# 2. Build the release app + Windows installer (dist\Dictate-Setup-0.1.0.exe)
.\scripts\build-installer.ps1
```

## Releasing on GitHub

Push a version tag (for example `git tag v0.1.0 && git push origin v0.1.0`). The workflow in [.github/workflows/release.yml](.github/workflows/release.yml) automatically downloads the bundled models, runs `cargo test`, builds `dictate.exe`, packages `Dictate-Setup-<version>.exe` with Inno Setup, and publishes both artifacts to GitHub Releases.

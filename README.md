<div align="center">

<a href="assets/icon/sondalink-512.png"><img src="assets/icon/sondalink-512.png" alt="SondaLink logo" width="128"></a>

# SondaLink

**A lightweight, fast SSH, SFTP and FTP client in one window.**

English | [Polski](README.pl.md)

[![CI](https://github.com/Pascold/SondaLink/actions/workflows/ci.yml/badge.svg)](https://github.com/Pascold/SondaLink/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Pascold/SondaLink?sort=semver)](https://github.com/Pascold/SondaLink/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Pascold/SondaLink/total)](https://github.com/Pascold/SondaLink/releases)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)
[![Rust 1.95+](https://img.shields.io/badge/rust-1.95%2B-orange?logo=rust)](https://www.rust-lang.org)
[![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)](#installation)
[![PRs welcome](https://img.shields.io/badge/PRs-welcome-brightgreen)](CONTRIBUTING.md)

</div>

SondaLink is a small, single-file desktop app for working on remote
machines: a terminal and the files of the server side by side, and a
transfer queue that keeps going while you work. It needs no installer: its
window uses the web view the system already has.

> **SondaLink is in early development.** There is no release yet, and it
> cannot connect to a server yet. The features below are the plan for version
> 0.1.0; the [Roadmap](#roadmap) shows which parts are done.

## Features

Planned for version 0.1.0:

- **Sessions** in folders, with search. Passwords go to the system password
  store (Windows Credential Manager, macOS Keychain, Secret Service on
  Linux), never to a file.
- **SSH terminal** with tabs and split view. Log in with a password, a key,
  an SSH agent or a one-time code, also through a jump host.
- **Files next to the terminal**: the SFTP panel of the same server, or two
  panels, local and remote.
- **Transfer queue** that survives a restart: pause, resume and retry, many
  files at once, and no file replaced before its new version is complete.
- **FTP and FTPS** with the same panels and the same queue.
- **Host keys and certificates** are shown before you trust them, and a
  change is never accepted silently.
- **Import** of sessions from FileZilla, PuTTY, OpenSSH and MobaXterm.
- English and Polish UI, light and dark theme, one executable, no installer.

## Supported protocols

| Protocol | Status |
|---|---|
| SSH (terminal, tunnels) | Planned for 0.1.0 |
| SFTP | Planned for 0.1.0 |
| FTPS (explicit and implicit TLS) | Planned for 0.1.0 |
| FTP | Planned for 0.1.0, with a warning: the password is not encrypted |

## Requirements

- Windows 10 or newer with the Microsoft Edge WebView2 Runtime (part of
  Windows 11 and of current Windows 10), macOS 10.15 or newer, or Linux
  with WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Debian and Ubuntu,
  `webkit2gtk4.1` on Fedora).

## Installation

There is no release yet; until then, [build SondaLink from
source](#building-from-source). The
[releases](https://github.com/Pascold/SondaLink/releases) will have these
files:

| System | File |
|---|---|
| Windows x86_64 | `sondalink-vX.Y.Z-windows-x86_64.exe` |
| Linux x86_64 | `sondalink-vX.Y.Z-linux-x86_64.tar.gz` |
| macOS (Apple Silicon and Intel) | `sondalink-vX.Y.Z-macos-universal.dmg` |
| macOS, the app without a disk image | `sondalink-vX.Y.Z-macos-universal.app.tar.gz` |

There is no installer: put the executable anywhere and run it (on macOS,
drag **SondaLink** from the disk image to *Applications*). Checksums are in
`SHA256SUMS.txt`, the licenses of the libraries in the program in
`sondalink-vX.Y.Z-third-party-licenses.txt`. Every release file also has a
signed build provenance attestation, which proves it was built by this
repository's release workflow. To check a download with the
[GitHub CLI](https://cli.github.com/):

```sh
gh attestation verify sondalink-vX.Y.Z-windows-x86_64.exe --repo Pascold/SondaLink
```

- **Windows**: the binary is not code-signed, so SmartScreen may warn on the
  first start (*More info → Run anyway*).
- **macOS**: the app is not notarized. After copying it, remove the
  quarantine flag once: `xattr -dr com.apple.quarantine /Applications/SondaLink.app`.
- **Linux**: install WebKitGTK 4.1 (see [Requirements](#requirements)),
  then `tar xzf sondalink-*.tar.gz && ./sondalink-*/sondalink`.

## Usage

The window has a menu, a side panel for the sessions, tabs and a status bar.
It opens where it was closed. SondaLink cannot connect yet; this section
grows with the [Roadmap](#roadmap).

- **Settings** (*File → Settings*): the language, the theme (light, dark or
  the one of the system) and every keyboard shortcut. A change applies and is
  saved at once.
- **Program log** (*Help → Program log*): warnings and errors since the
  start, for bug reports. The log of the run before is kept next to it.

| Shortcut | Action |
|---|---|
| `Ctrl+Shift+T` | Open the start tab |
| `Ctrl+Shift+W` | Close the tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Next or previous tab |
| `Ctrl+1` … `Ctrl+8`, `Ctrl+9` | Tab 1 to 8, the last tab |
| `Ctrl+Shift+B` | Show or hide the side panel |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+Q` | Quit |

On macOS it is `Cmd` instead of `Ctrl`.

### Where are my files?

| System | Data folder |
|---|---|
| Windows | `%APPDATA%\SondaLink\config` |
| macOS | `~/Library/Application Support/SondaLink` |
| Linux | `~/.config/sondalink` |

| File | Contents |
|---|---|
| `config.toml` | Settings |
| `config.toml.bak` | A copy of settings that could not be read |
| `window.toml` | Size and position of the window |
| `sondalink.log`, `sondalink.old.log` | The log of this run and of the one before |

To keep these files somewhere else, for example on a USB stick, set the
environment variable `SONDALINK_HOME` to a folder.

The web view keeps a folder of its own, with the width of the side panel:

| System | Web view folder |
|---|---|
| Windows | `%LOCALAPPDATA%\io.github.pascold.sondalink` |
| macOS | `~/Library/WebKit/io.github.pascold.sondalink` |
| Linux | `~/.local/share/io.github.pascold.sondalink` |

### What SondaLink sends

SondaLink has no telemetry, no account and no server of its own. It makes no
connections yet; the links in the menu open in your browser.

On Windows the window is drawn by Microsoft Edge WebView2, a part of the
system that can send
[diagnostic data to Microsoft](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy),
as set in the privacy settings of Windows.

## FAQ / Troubleshooting

**Linux: the window does not open** — SondaLink needs WebKitGTK 4.1:
`sudo apt install libwebkit2gtk-4.1-0` on Debian and Ubuntu, `sudo dnf
install webkit2gtk4.1` on Fedora.

**Windows: the window stays empty** — the Microsoft Edge WebView2 Runtime
is missing or broken. Install it from Microsoft (the "Evergreen" runtime).

## Building from source

```sh
git clone https://github.com/Pascold/SondaLink.git
cd SondaLink
npm ci
npm run tauri build
```

The binary is `target/release/sondalink` (`sondalink.exe` on Windows), with
the user interface inside; on macOS the build also makes `SondaLink.app`
and a disk image. Rust 1.95 or newer and Node.js 20.19 or newer are
required. On Linux, install `libwebkit2gtk-4.1-dev librsvg2-dev` first.

The workspace has these crates:

| Crate | Purpose |
|---|---|
| `sondalink-core` | Everything that is neither user interface nor a protocol |
| `sondalink-ssh` | SSH: connections, terminals, SFTP and tunnels |
| `sondalink-ftp` | FTP and FTPS |
| `sondalink` | The desktop application (`src-tauri/`): a thin layer of [Tauri 2](https://tauri.app) commands over `sondalink-core`; its user interface is in `ui/` (React, TypeScript, Tailwind CSS) |

## Development

The tests need no server: `npm run build`, then `cargo test --workspace`.
See [CONTRIBUTING.md](CONTRIBUTING.md).

## Roadmap

- [x] Repository, CI and release workflow
- [x] Main window: menu, tabs, settings (language, theme)
- [ ] Session manager with passwords in the system password store, SSH login
- [ ] Terminal
- [ ] SFTP files in two panels and next to the terminal
- [ ] Transfer engine and queue
- [ ] FTP and FTPS
- [ ] Editing files on the server, tunnels, jump host, folder comparison
- [ ] Import from FileZilla, PuTTY, OpenSSH and MobaXterm
- [ ] First release `v0.1.0`

Later: S3.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and the
[Code of Conduct](CODE_OF_CONDUCT.md). Security issues: [SECURITY.md](SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

### Third-party assets and trademarks

Third-party parts are listed in [ATTRIBUTIONS.md](ATTRIBUTIONS.md).
FileZilla, PuTTY, OpenSSH and MobaXterm are names of their owners. SondaLink
is a separate project, not affiliated with or endorsed by them.

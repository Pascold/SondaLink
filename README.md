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

<a href="docs/screenshot.png"><img src="docs/screenshot.png" alt="SondaLink with the files of a server next to its terminal" width="820"></a>

</div>

SondaLink is a small, single-file desktop app for working on remote
machines: a terminal and the files of the server side by side, and a
transfer queue that keeps going while you work. It needs no installer: its
window uses the web view the system already has.

## Features

- **Sessions** in folders, with search. Passwords go to the system password
  store (Windows Credential Manager, macOS Keychain, Secret Service on
  Linux), never to a file.
- **SSH terminal** with tabs and split view. Log in with a password, a key,
  an SSH agent or a one-time code, also through a jump host.
- **Made for coming back**: a session has its start folders, a command after
  connecting and a colour, and the tabs of last time wait for a click.
- **Saved commands** that you find and insert, and that never run by
  themselves.
- **Files next to the terminal**: the SFTP panel of the same server, or two
  panels, local and remote.
- **Editing files of the server** in a program of your computer. SondaLink
  sends them back when you save, and asks if someone else changed them.
- **Folder comparison** that shows what is missing, newer or different.
- **Tunnels**: local, remote and SOCKS5, saved with the session.
- **Transfer queue** that survives a restart: pause, resume and retry, many
  files at once, and no file of yours replaced before its download is
  complete.
- **FTP and FTPS** with the same panels and the same queue.
- **Host keys and certificates** are shown before you trust them, and a
  change is never accepted silently.
- **Import** of sessions from FileZilla, PuTTY, OpenSSH and MobaXterm.
- English and Polish UI, light and dark theme, one executable, no installer.

## Supported protocols

| Protocol | Status |
|---|---|
| SSH (terminal, tunnels) | Works |
| SFTP | Works |
| FTPS (explicit and implicit TLS) | Works |
| FTP | Works, with a warning: the password is not encrypted |

## Requirements

- Windows 10 or newer with the Microsoft Edge WebView2 Runtime (part of
  Windows 11 and of current Windows 10), macOS 10.15 or newer, or Linux
  with WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Debian and Ubuntu,
  `webkit2gtk4.1` on Fedora).

## Installation

Download the file for your system from the
[latest release](https://github.com/Pascold/SondaLink/releases/latest), or
[build SondaLink from source](#building-from-source).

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
It opens where it was closed.

- **Sessions** are the saved servers in the side panel, in folders and with
  search. *File → New session* adds one. A double click or `Enter` opens a
  terminal, or the files of an FTP server, `Shift+Enter` the files, `F2` edits,
  `Delete` deletes; the rest is in the menu of the right mouse button. With
  *SFTP (files only)* as its connection, a session opens the files instead of
  a terminal, for accounts that have none.
  - *After connecting* in its form: the folders of the server and of this
    computer that its files open in, and a command typed into each of its
    new terminals, such as `tmux attach`. It waits for the prompt, so a
    question of the server at the login is left to you. `Ctrl+C` before it is
    typed stops it. It is kept readable in `config.toml`: no passwords there.
  - Its colour marks its tabs, to tell a production server from a test one.
- **Tabs of last time** come back when SondaLink starts, for saved sessions,
  with their folders. Each connects only when you click *Connect*. The
  settings can turn this off.
- **Quick connection** on the start tab opens a terminal on `user@server`,
  `user@server:port` or `ssh://user@server` without saving it, and the files
  for `sftp://user@server/folder`, `ftps://` (`ftps://user@server:990` for
  implicit TLS) and `ftp://`. A password in the address is used once and not
  kept.
- **FTP** servers open in a tab with two panels and use the same queue. *FTP
  with TLS (explicit)* is the usual choice; SondaLink never falls back to an
  unencrypted connection by itself. If names look wrong on an old server,
  choose its encoding in the session: Windows-1250 or ISO-8859-2.
- **Terminals** open in tabs. *Terminal → Split* puts a second one beside the
  first, on the same connection, so you log in only once. When the
  connection is lost the screen stays, and `Enter` connects again.
- **Files** of the server are beside its terminal, on the same connection
  (`Ctrl+Shift+E` hides them). *Open files* in the menu of a session opens a
  tab with this computer on the left and the server on the right.
  - `Enter` opens a folder, `Backspace` goes up, `Alt+←` and `Alt+→` go back
    and forward, `F5` refreshes, `F2` renames, `Delete` deletes. `Ctrl+L`
    types a path, `Ctrl+F` filters, letters jump to a name.
  - Files of the server are deleted for good, those of this computer go to
    the trash. SondaLink always asks and says how much it is.
  - The star keeps bookmarks: with the session for a server, in the settings
    for this computer.
  - *Go to the folder of the terminal* needs a shell that reports its folder.
    If yours does not, SondaLink shows the line that sets it up; it never runs
    it by itself.
  - Dragging files onto a folder of the same panel moves them there, after a
    question.
- **Transfers**: drag files from one panel to the other, or from the system
  into the window; onto a folder puts them into it. `Enter`, a double click
  on a file and the arrow button do the same without dragging. Beside a
  terminal, *Download…* asks for a folder, and *New → Upload files…* for the
  files.
  - The queue is at the bottom of the window (`Ctrl+Shift+J`), with what
    waits, what failed and what is complete. It can be paused, one file or
    all; `Alt+↑` and `Alt+↓` change the order, `Delete` cancels.
  - A file that exists is asked about: overwrite, only if newer or of
    another size, continue, keep both or skip, for one or for all. The other
    files go on meanwhile.
  - A lost connection is made again by itself, and a file goes on where it
    stopped if it has not changed since. The queue is kept when SondaLink
    closes; the next time it waits until you resume it.
  - A download is written to a `.part` file, which takes the place of the old
    file once it is complete. An upload writes to the file itself, so one
    that is cut off leaves it incomplete until it goes on.
  - Links to folders are not followed.
- **Editing**: `F4` or *Edit* on a file of the server opens a copy of it in
  a program of this computer. When you save it there, SondaLink offers to send
  it; a tick sends that file after every save.
  - If the file on the server changed since you opened it, SondaLink asks:
    overwrite it, save yours under a new name, or decide later.
  - *View → Files open in other programs* lists the copies. Those with changes
    that were not sent stay on this computer when SondaLink closes; the next
    time you can open them or show them in their folder.
  - Documents and images open in their usual program. Everything else,
    scripts included, opens in the text editor of the system or the one chosen
    in the settings, and is never run.
- **Comparing folders** (`Ctrl+Shift+K` in a tab with two panels) marks what
  is only on one side, newer, older or of another size. *Select missing and
  newer* prepares it for a transfer. Only the two open folders are compared,
  not the folders inside them, and not what is in the files.
- **Tunnels** (`Ctrl+Shift+U`) are saved with their session and stay open
  until you stop them or quit.
  - *Local*: a port here leads to a place the server can reach, such as a
    database that listens only there. *Remote*: a port of the server leads to a
    place this computer can reach. *SOCKS5*: a proxy for programs here that
    connects from the server.
  - They listen on `127.0.0.1`, so nobody else can use them. With another
    address SondaLink shows a warning. A remote tunnel that others should reach
    also needs `GatewayPorts` on the server.
- **Jump host**: choose another saved session in the form of a session, and
  every connection goes through its server. It can have a jump host of its own.
  If that session is gone, SondaLink does not connect directly instead.
- **Copy and paste** with `Ctrl+Shift+C` and `Ctrl+Shift+V` or the right mouse
  button; in a program that uses the mouse, hold `Shift`. SondaLink asks
  before it pastes several lines that the shell would run at once.
- **Saved commands** (`Ctrl+Shift+S` or the *Terminal* menu): type to find
  one, `Enter` puts it into the terminal, and it runs when you press `Enter`
  there. Several lines are asked about like any other paste. They are kept
  readable in `config.toml` too.
- **Links** in a terminal open with `Ctrl`+click, only `http` and `https`.
- **Login**: with a password, a key file (OpenSSH, PEM or PuTTY `.ppk`), an
  SSH agent, or answers to the questions of the server, such as a one-time
  code. A server may ask for two methods in a row.
- **Passwords** are saved only in the password store of the system, and only
  if you tick that option. Otherwise SondaLink asks at every connection.
- **Host keys**: the first connection shows the fingerprint of the server's
  key and asks if you trust it. If the key changes, SondaLink refuses to
  connect and shows both fingerprints.
- **Certificates** of FTPS servers are checked like those of web pages. If one
  does not pass, SondaLink says why, shows its fingerprint, and can trust just
  that certificate for that server. It asks again when the certificate
  changes.
- **Import from another program** (*File* menu, or the start tab): SondaLink
  lists the sessions of FileZilla, PuTTY, OpenSSH and MobaXterm, and you tick
  the ones you want. Those you have already are marked. Jump hosts and tunnels
  come along. Passwords can come only from FileZilla, only if you tick that
  option, and go straight to the password store of the system. See
  [below](#what-an-import-reads).
- **Export and import** (*File* menu): the settings and sessions in one file,
  without passwords. An import adds its sessions and saved commands to the
  ones you have. It leaves out the commands sessions type after connecting,
  as the file may come from someone else.
- **Settings** (*File → Settings*): the language, the theme (light, dark or
  the one of the system), the text editor, the font and colours of terminals,
  the number of connections and speed limits of transfers, every keyboard
  shortcut, whether the tabs of last time come back, and whether to look for
  new versions. A change applies and is
  saved at once.
- **New versions**: when there is one, its number shows in the status bar and
  opens the download page. SondaLink never downloads or installs anything by
  itself.
- **Program log** (*Help → Program log*): warnings and errors since the
  start, for bug reports. The log of the run before is kept next to it.

| Shortcut | Action |
|---|---|
| `Ctrl+Shift+N` | New session |
| `Ctrl+Shift+T` | Open the start tab |
| `Ctrl+Shift+W` | Close the tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Next or previous tab |
| `Ctrl+1` … `Ctrl+8`, `Ctrl+9` | Tab 1 to 8, the last tab |
| `Ctrl+Shift+C`, `Ctrl+Shift+V` | Copy from the terminal, paste into it |
| `Ctrl+Shift+F` | Find in the terminal |
| `Ctrl+Shift+D`, `Ctrl+Shift+O` | Split the terminal, go to the other one |
| `Ctrl+Shift+S` | Saved commands |
| `Ctrl+Shift+E` | Show or hide the files beside the terminal |
| `Ctrl+Shift+J` | Show or hide the transfer queue |
| `Ctrl+Shift+K` | Compare the two folders of a files tab |
| `Ctrl+Shift+U` | Tunnels |
| `F4` | Edit the selected file of the server |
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
| `config.toml` | Settings, sessions, bookmarks and saved commands, without passwords |
| `config.toml.bak` | A copy of settings that could not be read |
| `known_hosts.toml` | The servers you trust, with the fingerprints of their keys and certificates |
| `queue.json` | Transfers that are not complete: names, folders and servers, without passwords |
| `queue.lock` | Empty; keeps a second SondaLink from using the same queue |
| `queue.broken.json` | A queue that could not be read |
| `edits/` | Copies of the server files that are open in other programs, each in a folder with `edit.json` (where it belongs, without passwords) and an empty `lock`. Copies without unsent changes are removed when SondaLink starts |
| `window.toml` | Size and position of the window |
| `sondalink.log`, `sondalink.old.log` | The log of this run and of the one before |

To keep these files somewhere else, for example on a USB stick, set the
environment variable `SONDALINK_HOME` to a folder.

Passwords are in the store of the system, as `SondaLink` entries: in the
Windows Credential Manager, the macOS Keychain or the Secret Service on
Linux. Deleting a session deletes its password too.

The web view keeps a folder of its own, with the width of the side panel, the
size of the queue, the closed session folders, the look of the file panels,
the last folder of this computer, and the open tabs of saved sessions with
their folders:

| System | Web view folder |
|---|---|
| Windows | `%LOCALAPPDATA%\io.github.pascold.sondalink` |
| macOS | `~/Library/WebKit/io.github.pascold.sondalink` |
| Linux | `~/.local/share/io.github.pascold.sondalink` |

### What an import reads

Only when you choose *Show sessions* or a file, and without changing anything:

| Program | Read from | What stays behind |
|---|---|---|
| FileZilla | `sitemanager.xml` in its settings folder, or a file it exported | Cloud storage; passwords locked with a master password |
| PuTTY | `HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions`; on Linux and macOS `~/.config/putty/sessions` or `~/.putty/sessions` | Telnet, serial and raw connections, and proxies other than SSH |
| OpenSSH | `~/.ssh/config` and the files it includes, or a file you choose | Patterns such as `Host *.lan`, whose values apply but which are no sessions; other commands in `ProxyCommand` than `ssh`; `Match exec`, which would run a program |
| MobaXterm | `%APPDATA%\MobaXterm\MobaXterm.ini`, or an exported `.mxtsessions` file | Passwords, RDP, VNC and other kinds, and proxies other than SSH |

To see if there is anything to import, that window looks whether these places
exist. For OpenSSH hosts without `IdentityFile` it also looks which of the usual
keys in `~/.ssh` exists. Keys themselves are not read.

FileZilla can use FTP with TLS "if available". SondaLink does not go on without
TLS, so such a session insists on it.

### What SondaLink sends

SondaLink has no telemetry, no account and no server of its own. It connects to
the servers you enter, when you ask it to, to the SSH agent of your computer,
and to GitHub to look for a new version. Transfers use connections of their own
to the same servers, two unless you change it. With a jump host, each of these
connections goes through one of its own to that server. An open tunnel passes
on what programs send to its port. The links in the menu open in your browser.

To look for a new version, SondaLink asks `api.github.com` for the number of
the latest release, on start and once a day. GitHub sees your IP address and
the version of SondaLink (see its
[privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)),
and nothing about you, your servers or your files. *File → Settings →
General* switches it off.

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

**Linux: passwords cannot be saved** — a Secret Service is needed, such as
GNOME Keyring or KWallet. Without one SondaLink asks for the password at
every connection.

**The key of the server has changed** — ask the owner of the server if it was
replaced, for example by a new installation. Only then choose *Forget the
old key*.

**The server does not encrypt FTP** — ask its owner for FTPS or SFTP; many
hosts have one of them under another port or address. *FTP without
encryption* in the session is the last resort: everyone on the way can read
the password and the files.

**A tunnel does not open its port** — another program here, or on the server
for a remote tunnel, uses it already. Choose another number. Ports below 1024
often need administrator rights.

**tmux or vim does not copy to my clipboard** — that is off by default,
because any program on the server could do it. Allow it in *Settings →
Terminal*.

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
More of them run against real SSH and FTP servers in containers.
See [CONTRIBUTING.md](CONTRIBUTING.md).

## Roadmap

- [x] Repository, CI and release workflow
- [x] Main window: menu, tabs, settings (language, theme)
- [x] Session manager with passwords in the system password store, SSH login
- [x] Terminal
- [x] SFTP files in two panels and next to the terminal
- [x] Transfer engine and queue
- [x] FTP and FTPS
- [x] Editing files on the server, tunnels, jump host, folder comparison
- [x] Import from FileZilla, PuTTY, OpenSSH and MobaXterm
- [x] First release `v0.1.0`
- [x] Start folders, commands, colours, tabs of last time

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

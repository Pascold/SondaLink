# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.2] - 2027-01-02

### Changed

- Updated libraries, among them those for the menus and dialogs, the network
  and the calls of Windows.

### Fixed

- A tab whose session got another address takes it when it connects again. The
  status bar kept the old one, *Forget the old key* forgot the key of the old
  server, and the files beside a terminal could stay there.
- Comparing folders counts differences in files that are hidden or filtered
  out. It said that everything was the same.
- A new or renamed file that is hidden or does not match the filter is
  mentioned above the list, with a button that shows it. It seemed not to have
  been made.

## [0.2.1] - 2026-12-30

### Fixed

- The command after connecting is no longer typed as the answer to a question
  the server asks at the login, such as a menu or a second password. It waits
  for the prompt.
- Cancelling the connection of a tab of last time does not close the tab any
  more; it waits for a click again.
- `Enter` on a tab of last time connects it, also after a click on the tab.
- The files beside a terminal of last time open in the folder they showed.
- Open tabs take the new name when their session is renamed.

### Security

- Linux: updated `zbus` and `zvariant`, which talk to the password store of
  the system. A message of another program could use up the memory or cut the
  connection (RUSTSEC-2026-0740, RUSTSEC-2026-0741).

## [0.2.0] - 2026-12-29

### Added

- Start folders: a session can name the folder of the server and the one of
  this computer that its file panels open first.
- A command after connecting, such as `tmux attach` or `cd project`: a session
  can have one that is typed into each of its new terminals. An import of
  settings leaves it out and says so, as the file may come from someone else.
- A colour for a session, shown on its tabs, above its terminal and in the
  list, so that a production server is not taken for a test one.
- The tabs of saved sessions come back when SondaLink starts, with the folders
  they showed. Nothing connects by itself: each tab waits for a click. The
  settings can turn this off.
- Saved commands (`Ctrl+Shift+S`, *Terminal* menu): keep the commands you type
  often, find one and put it into the terminal. It runs only when you press
  `Enter` there.

### Fixed

- The question whether to trust a server opens in a window of its own when
  the panel is too small for all of it, such as in a small window with the
  transfer queue open.

### Security

- `zbus` 5.19.1, which reaches the password store on Linux: a crafted message
  could cut the program off from D-Bus (RUSTSEC-2026-0724).

## [0.1.0] - 2026-12-26

The first release.

### Added

- Cargo workspace with the crates `sondalink-core` (everything that is
  neither user interface nor a protocol), `sondalink-ssh` (SSH and SFTP),
  `sondalink-ftp` (FTP and FTPS) and `sondalink` (the desktop application).
- Main window, built with Tauri 2: a menu, a side panel that can be hidden,
  tabs and a status bar. It opens with the size and position it was closed
  with.
- Settings for the language (English or Polish), the theme (light, dark or
  the one of the system) and every keyboard shortcut, kept in `config.toml`.
  A settings file that cannot be read is copied before it is replaced.
- Program log in the window and in the data folder, which also keeps the log
  of the run before.
- Session manager: saved servers in folders with search, a form, and export
  and import together with the settings. Passwords are kept only in the
  password store of the system, and exports have none.
- Connection test over SSH with every login method: password, key file
  (OpenSSH, PEM and PuTTY), SSH agent and questions of the server, also two
  of them in a row.
- SSH terminals in tabs, two of them side by side on one connection: 256
  colours and truecolor, mouse, search, copy and paste, links, fonts and
  colour schemes. Heavy output neither fills the memory nor delays
  `Ctrl+C`. A lost connection keeps the screen, and `Enter` connects again.
- Safeguards in terminals: pasting several lines asks when the shell would
  run them at once, links open only `http` and `https` pages, and programs on
  the server cannot write to the clipboard unless allowed.
- Files of a server over SFTP: in a panel beside the terminal, on the same
  connection, or in a tab next to the files of this computer. Folders of
  any size, sorting, a filter, a path to click or type, back and forward,
  hidden files and bookmarks, all of it with the keyboard too.
- New folders, files and symbolic links, renaming, permissions with
  checkboxes or a number, and deleting. Deleting asks first and counts what
  goes. It never follows symbolic links, and files of this computer go to
  the trash of the system.
- Transfers over SFTP in both directions, files and whole folders, by
  dragging between the panels, from the system into the window or with the
  keyboard. They have connections of their own and send many requests at
  once, so a slow line stays full; many small files share a connection.
- A transfer queue with progress, speed and time left, that can be paused,
  reordered and retried, with speed limits. It survives closing the program
  and never contains passwords.
- A lost connection is made again, and files go on where they stopped if
  they are still the same. Downloads replace a file only once they are
  complete, and sizes are compared at the end.
- A question when a file exists already, with an answer for one file or for
  all, while the other files go on.
- FTP and FTPS, with explicit or implicit TLS, in the same panels and the
  same queue. SondaLink never gives up encryption by itself, and warns before
  a password goes over plain FTP. The encoding of file names can be chosen
  for old servers.
- A certificate that does not pass is shown with the reason and its
  fingerprint, and can be trusted for that one server. It asks again when the
  certificate changes.
- Quick connection to `ftps://` and `ftp://` addresses.
- Jump hosts: a session can go through the server of another saved session,
  also through several in a row. Terminals, files, transfers and tunnels all
  do. Each server on the way has its own login and its own trusted key.
- SSH tunnels, saved with the session: local, remote and SOCKS5. They listen
  only for this computer unless told otherwise.
- Files of a server open in a program of this computer, and SondaLink offers
  to send them when they are saved. If the file on the server changed
  meanwhile, it asks. Changes that were not sent survive closing the program.
- Comparing the two folders of a files tab by names, sizes and dates, and
  selecting what is missing or newer.
- Import of sessions from FileZilla, PuTTY, OpenSSH and MobaXterm, with a
  choice of what to take. Folders, keys, jump hosts and tunnels come along.
  Saved passwords come only from FileZilla and only when asked for, straight
  into the password store of the system.
- Moving files into another folder by dragging them onto it.
- File names that are not valid UTF-8 stay as they are on the server.
  Characters that could disguise a name are shown as a sign.
- The file panel can go to the folder of the terminal and follow it, when
  the shell reports it (OSC 7).
- Sessions for files only: with *SFTP (files only)* a session opens the files
  instead of a terminal, for accounts that have none.
- Quick connection on the start tab to `user@server:port`, `ssh://` or
  `sftp://` with a folder.
- Host keys are shown before they are trusted. A changed key is refused,
  with both fingerprints.
- The licenses of the libraries in *Help → About SondaLink*.
- Application icon, embedded into the Windows executable, and a social
  preview image.
- CI on Windows, macOS and Linux: formatting, clippy, tests, and checks of
  licenses and security advisories. Commit messages are checked for the
  Conventional Commits format.
- Release builds for Windows x86_64, Linux x86_64 and macOS (universal)
  with SHA-256 checksums, build provenance attestations and the licenses of
  the libraries.
- A notice about new versions: SondaLink asks GitHub for the latest release
  on start and once a day, which the settings can switch off. It downloads
  and installs nothing by itself.

[Unreleased]: https://github.com/Pascold/SondaLink/compare/v0.2.2...HEAD
[0.2.2]: https://github.com/Pascold/SondaLink/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/Pascold/SondaLink/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/Pascold/SondaLink/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Pascold/SondaLink/releases/tag/v0.1.0

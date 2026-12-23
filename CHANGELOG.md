# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Cargo workspace with the crates `sondalink-core` (everything that is
  neither user interface nor a protocol), `sondalink-ssh` (SSH and SFTP),
  `sondalink-ftp` (FTP and FTPS) and `sondalink` (the desktop application).
- An empty main window, built with Tauri 2, that follows the light or dark
  theme of the system.
- Application icon, embedded into the Windows executable, and a social
  preview image.
- CI on Windows, macOS and Linux: formatting, clippy, tests, and checks of
  licenses and security advisories. Commit messages are checked for the
  Conventional Commits format.
- Release builds for Windows x86_64, Linux x86_64 and macOS (universal)
  with SHA-256 checksums, build provenance attestations and the licenses of
  the libraries.

[Unreleased]: https://github.com/Pascold/SondaLink/commits/main

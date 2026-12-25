# Contributing to SondaLink

Thanks for taking the time to contribute! Bug reports, ideas and pull
requests are all welcome. By participating you agree to follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

## Reporting bugs and requesting features

- Search the [existing issues](https://github.com/Pascold/SondaLink/issues) first.
- Use the issue templates. For bugs, include your OS, the SondaLink version,
  the protocol, the server software and its version, and the steps that lead
  to the problem.
- Security problems go through a private report instead, see
  [SECURITY.md](SECURITY.md).

## Development setup

You need a stable Rust toolchain (see `rust-version` in `Cargo.toml`) and
Node.js 20.19 or newer. On Linux, install the WebKitGTK libraries:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev librsvg2-dev
```

The application is built with [Tauri 2](https://tauri.app). Its Rust side
is `src-tauri/`, a thin layer of commands over `sondalink-core`; everything
that is neither user interface nor a protocol lives in the core. The user
interface is in `ui/` (React, TypeScript, Tailwind CSS). Then:

```sh
npm ci
npm run tauri dev     # window with live reload of the user interface
npm run tauri build   # target/release/sondalink(.exe)
```

Set the environment variable `SONDALINK_HOME` to an empty folder to keep the
settings of a development build apart from your own.

The application embeds the built user interface, so `cargo clippy` and
`cargo test` of the whole workspace need `npm run build` first.
`npm run build` (and `npm run dev`) also runs `scripts/licenses.mjs`, which
collects the licenses of the Rust crates and npm packages for the releases;
it needs `cargo` and the installed `node_modules`. It stops at a package
that ships no license file: put the one of its repository into
`scripts/licenses`. Code or assets copied into this repository go into
[ATTRIBUTIONS.md](ATTRIBUTIONS.md) with their license.

Some tests are ignored because they need more than the source code: an
OpenSSH server in a container, the password store of the system, or, on
Windows, the pipe of the SSH agent, which must be free, or the Recycle Bin,
where one small file is left. The servers of the
container listen on `127.0.0.1` only, ports 2201 to 2203, for the user `me`
with the password `pw`:

```sh
docker compose -f tests/docker-compose.yml up -d --build
cargo test -p sondalink-ssh --test openssh -- --ignored
docker compose -f tests/docker-compose.yml down
```

Transfers are measured on a release build, a file of 2 GB or 10,000 small
ones, in both directions. The test prints the times. Compare `back` with the
original by checksum. The folder `/tmp/speed` in the container has to be there
and empty before each run:

```sh
docker compose -f tests/docker-compose.yml exec openssh su me -c "rm -rf /tmp/speed && mkdir /tmp/speed"
SONDALINK_SPEED_WHAT=big cargo test --release -p sondalink-ssh --test transfers -- --ignored --nocapture
SONDALINK_SPEED_WHAT=small cargo test --release -p sondalink-ssh --test transfers -- --ignored --nocapture
```

`SONDALINK_SPEED` is the folder for the files (a new one in the temporary
folder otherwise), `SONDALINK_SPEED_MB` another size of the large one. This
makes the line of the container 50 ms slow, and `del` instead of `add` ends
it:

```sh
docker compose -f tests/docker-compose.yml exec openssh \
  tc qdisc add dev eth0 root netem delay 50ms limit 100000
```

The container `ftp` has five FTP servers, all with the user `me` and the
password `pw`. The certificates are made when it is built:

| Port | Server |
|---|---|
| 2120 | vsftpd without TLS |
| 2121 | vsftpd, explicit TLS, must reuse the TLS session |
| 2990 | vsftpd, implicit TLS |
| 2122 | ProFTPD, explicit TLS, must reuse the TLS session |
| 2123 | Pure-FTPd, explicit TLS |

```sh
cargo test -p sondalink-ftp --test servers -- --ignored --skip speed
SONDALINK_SPEED_MB=1024 cargo test --release -p sondalink-ftp --test servers -- --ignored --nocapture speed
```

The SSH server also has vim, htop, tmux and mc, for trying the terminal by hand.

> Never point the tests or a development build at a production server.

## Before you open a pull request

Every commit must pass the same checks as CI:

```sh
npm ci && npm run build   # the Tauri crate embeds the web view
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
```

CI also runs `cargo deny check` (licenses, advisories, duplicate crates).
To run it locally: `cargo install cargo-deny`, then `cargo deny check`.
`node scripts/npm-licenses.mjs` checks the licenses of the npm packages.

## Guidelines

- **Commits** follow [Conventional Commits](https://www.conventionalcommits.org/)
  in English: `type(scope): subject`, imperative mood, lower case, no final
  period, at most 72 characters. Types: `feat`, `fix`, `refactor`, `test`,
  `docs`, `ci`, `build`, `chore`, `style`, `perf`. Explain the *why* in the
  body when it is not obvious, wrapped at 72 characters. One logical change
  per commit. A CI check rejects other formats and commits with
  co-author trailers. Examples:

  ```text
  feat(transfer): resume a download after the connection broke
  fix(ftp): read listings of servers without mlsd
  docs: describe the data folder
  ```

- **No `unwrap()`** or `expect()` in production code, and no indexing into
  data from a server without a check: a release build stops at a panic, and
  every running transfer with it. Show errors to the user instead.
- **The UI never waits** for the network or the disk. It sends commands to
  the background runtime over a channel and reacts to the events that come
  back. The bytes of files never go through the web view.
- **The UI only knows `sondalink-core`.** Code of a protocol lives in its
  crate (`sondalink-ssh`, `sondalink-ftp`).
- **Names from a server are not trusted.** A download never leaves the
  folder the user chose.
- **Passwords** live only in the system password store: never in a file, a
  log, a message or `Debug` output.
- **Texts are translated.** Every visible string exists in English and
  Polish, in `assets/i18n`; the tests compare the two files.
- Do not copy code, icons or texts from other clients. FileZilla is under
  the GPL, which does not fit the license of SondaLink.
- Update `CHANGELOG.md` under *Unreleased* for user-visible changes.

## Updating the icon and the social preview

`assets/icon/sondalink.svg` and `docs/social-preview.svg` are the sources.
After changing them, render the PNG and ICO files with
`scripts/render-assets.sh` (requires `cargo install resvg`) and commit the
results.

## Releasing (maintainers)

1. Move the *Unreleased* entries in `CHANGELOG.md` to a new version section
   and bump `version` in `[workspace.package]` of `Cargo.toml` and in
   `package.json`.
2. Commit, then tag and push: `git tag vX.Y.Z && git push origin vX.Y.Z`.
3. The `release` workflow builds all platforms, attaches SHA-256 checksums
   and publishes the GitHub release with the changelog section as notes.

## License

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in SondaLink by you, as defined in the Apache-2.0
license, shall be dual licensed as in [README.md](README.md#license),
without any additional terms or conditions.

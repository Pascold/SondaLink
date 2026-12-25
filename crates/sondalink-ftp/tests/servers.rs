//! Real FTP servers, see `tests/docker-compose.yml`:
//!
//! ```sh
//! docker compose -f tests/docker-compose.yml up -d --build
//! cargo test -p sondalink-ftp --test servers -- --ignored
//! ```

mod common;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use common::{bytes, get, put, session, transfer, Desk};
use sondalink_core::connect::{ErrorKind, Login, Question};
use sondalink_core::edit::{Choice, Clash, Edited, Editing, State};
use sondalink_core::files::tree::{self, Job};
use sondalink_core::files::{create, open, rename, FileErrorKind, Kind, New, RemoteFs, Start};
use sondalink_core::session::Protocol;
use sondalink_core::transfer::{Decision, Direction, Wanted};

const PLAIN: (Protocol, u16) = (Protocol::Ftp, 2120);
/// vsftpd that wants the TLS session of the commands for the data.
const VSFTPD: (Protocol, u16) = (Protocol::Ftps, 2121);
const IMPLICIT: (Protocol, u16) = (Protocol::FtpsImplicit, 2990);
const PROFTPD: (Protocol, u16) = (Protocol::Ftps, 2122);
const PURE: (Protocol, u16) = (Protocol::Ftps, 2123);
const ALL: [(Protocol, u16); 5] = [PLAIN, VSFTPD, IMPLICIT, PROFTPD, PURE];

/// Runs a script on the computer of the servers, as the user `me`.
fn there(script: &str) {
    let compose = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/docker-compose.yml"
    );
    let status = Command::new("docker")
        .args(["compose", "-f", compose, "exec", "-T", "-u", "me", "ftp"])
        .args(["sh", "-ec", script])
        .status()
        .unwrap();
    assert!(status.success());
}

async fn login(desk: &Desk, (protocol, port): (Protocol, u16)) -> Login {
    if protocol != Protocol::Ftp {
        desk.will_answer(&[], false);
    }
    desk.will_answer(&["pw"], false);
    desk.login(session(protocol, port)).await.unwrap()
}

/// An empty folder on the server for one test.
async fn place(name: &str, server: (Protocol, u16)) -> (Desk, Login, Arc<dyn RemoteFs>, String) {
    let place = format!("/home/me/{name}-{}", server.1);
    there(&format!("rm -rf {place} && mkdir {place}"));
    let desk = Desk::new();
    let login = login(&desk, server).await;
    let fs = login.link.files().await.unwrap();
    (desk, login, fs, place)
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn logins() {
    for (protocol, port) in ALL {
        let desk = Desk::new();
        let encrypted = protocol != Protocol::Ftp;
        if encrypted {
            desk.will_answer(&[], false);
        }
        desk.will_answer(&["wrong"], true);
        desk.will_answer(&["pw"], true);
        let login = desk.login(session(protocol, port)).await.unwrap();
        assert!(login.remembered);
        assert_eq!(login.link.server().host_key.is_some(), encrypted);
        println!("{port}: {}", login.link.server().software);
        let asked = desk.asked();
        if encrypted {
            assert!(
                matches!(
                    &asked[0],
                    Question::Certificate {
                        reason: "connect.certificate_unknown",
                        changed: false,
                        ..
                    }
                ),
                "{asked:?}"
            );
        }
        assert!(matches!(
            asked[asked.len() - 2..],
            [
                Question::Password { again: false, plain, .. },
                Question::Password { again: true, .. }
            ] if plain != encrypted
        ));
        login.link.close().await;
        // Everything is known now.
        let known = sondalink_core::session::Session {
            save_password: true,
            ..session(protocol, port)
        };
        desk.login(known).await.unwrap();
        assert_eq!(desk.asked(), []);
    }
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn encryption_is_never_given_up() {
    let kind = |protocol, port| async move {
        let desk = Desk::new();
        desk.will_answer(&["pw"], false);
        let error = desk.login(session(protocol, port)).await.err().unwrap();
        (error.kind, desk.asked().len())
    };
    // Asked for no password by a server without encryption.
    assert_eq!(kind(Protocol::Ftps, 2120).await, (ErrorKind::NoTls, 0));
    assert_eq!(
        kind(Protocol::FtpsImplicit, 2121).await,
        (ErrorKind::Tls, 0)
    );
    let (needs, _) = kind(Protocol::Ftp, 2122).await;
    assert_eq!(needs, ErrorKind::NeedsTls);
    assert_eq!(kind(Protocol::Ftp, 2121).await.0, ErrorKind::NeedsTls);
    // An SSH server.
    assert_eq!(kind(Protocol::Ftp, 2201).await, (ErrorKind::NotFtp, 0));
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn files_and_folders() {
    for server in ALL {
        println!("{}", server.1);
        let (_desk, _login, fs, place) = place("files", server).await;
        let fs = &*fs;
        assert_eq!(fs.home().await.unwrap(), "/home/me");
        for name in [
            "a",
            "zażółć gęślą",
            " two  spaces ",
            ".hidden",
            "-rf",
            "a -> b",
        ] {
            create(fs, &place, name, &New::Folder).await.unwrap();
            let file = format!("{name}.txt");
            create(fs, &place, &file, &New::File).await.unwrap();
            // Both are there already.
            for new in [New::Folder, New::File] {
                for name in [name, &file] {
                    let made = create(fs, &place, name, &new).await;
                    let error = made.expect_err(name);
                    assert_eq!(error.kind, FileErrorKind::Exists, "{name}");
                }
            }
        }
        let error = fs.create_folder(&format!("{place}/a")).await.unwrap_err();
        assert_eq!(error.kind, FileErrorKind::Exists);
        let error = create(fs, &place, "a\nDELE b", &New::File)
            .await
            .unwrap_err();
        assert_eq!(error.kind, FileErrorKind::Name);

        let listing = open(fs, "/", &place).await.unwrap();
        assert_eq!(listing.entries.len(), 12, "{:?}", listing.entries);
        for entry in &listing.entries {
            let kind = match entry.name.ends_with(".txt") {
                true => Kind::File,
                false => Kind::Folder,
            };
            assert_eq!(entry.meta.kind, kind);
            let path = fs.join(&place, &entry.name).unwrap();
            let meta = fs.stat(&path).await.unwrap();
            assert_eq!((meta.kind, meta.size), (kind, entry.meta.size));
            assert_eq!(fs.stat_target(&path).await.unwrap().kind, kind);
        }

        rename(fs, &place, "zażółć gęślą", "jaźń").await.unwrap();
        let error = rename(fs, &place, "jaźń", "a").await.unwrap_err();
        assert_eq!(error.kind, FileErrorKind::Exists);
        let changed = fs.set_mode(&format!("{place}/a.txt"), 0o640).await;
        let mode = match server {
            // Built without it.
            PURE => {
                assert_eq!(changed.unwrap_err().kind, FileErrorKind::Unsupported);
                0o644
            }
            _ => 0o640,
        };
        let entries = fs.list(&place).await.unwrap();
        let of = |name: &str| entries.iter().find(|entry| entry.name == name).unwrap();
        assert_eq!(of("a.txt").meta.mode, Some(mode));
        assert_eq!(of("jaźń").meta.kind, Kind::Folder);

        let error = fs.list(&format!("{place}/a.txt")).await.unwrap_err();
        assert_eq!(error.kind, FileErrorKind::NotAFolder);
        let error = fs.stat(&format!("{place}/none")).await.unwrap_err();
        assert_eq!(error.kind, FileErrorKind::NotFound);
        let error = fs.remove_folder(&place).await.unwrap_err();
        assert_eq!(error.kind, FileErrorKind::NotEmpty);
        assert!(fs.list("/root").await.is_err());
        // The connection is still fine.
        assert_eq!(fs.list(&place).await.unwrap().len(), 12);
    }
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn deleting_stops_at_links() {
    for server in ALL {
        println!("{}", server.1);
        let (_desk, _login, fs, place) = place("links", server).await;
        there(&format!(
            "cd {place}; mkdir -p keep/deep tree/sub; echo x > keep/deep/file;
             ln -s ../keep tree/to-folder; ln -s ../../keep/deep/file tree/sub/to-file;
             echo x > tree/.hidden; ln -s keep link"
        ));
        let listing = open(&*fs, &place, "").await;
        assert!(listing.is_ok());
        let listing = open(&*fs, "/", &place).await.unwrap();
        let link = listing.entries.iter().find(|e| e.name == "link");
        let link = link.unwrap_or_else(|| panic!("{listing:?}"));
        assert_eq!((link.meta.kind, link.to_folder), (Kind::Link, true));
        let path = format!("{place}/link");
        assert_eq!(fs.stat(&path).await.unwrap().kind, Kind::Link);
        assert_eq!(fs.stat_target(&path).await.unwrap().kind, Kind::Folder);

        let job = Job::default();
        let chosen = vec![format!("{place}/tree"), path];
        tree::delete(&*fs, chosen, &job).await;
        let report = job.report();
        assert_eq!(report.failures, []);
        let left = fs.list(&place).await.unwrap();
        assert_eq!(left.len(), 1, "{left:?}");
        let file = format!("{place}/keep/deep/file");
        assert_eq!(get(&*fs, &file, 0).await.unwrap(), b"x\n");
    }
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn contents() {
    let data = bytes(3_000_000);
    for server in ALL {
        println!("{}", server.1);
        let (_desk, _login, fs, place) = place("contents", server).await;
        let path = format!("{place}/file");
        let fs = &*fs;
        let half = data.len() / 2;
        let meta = put(fs, &path, Start::New, &data[..half]).await.unwrap();
        assert_eq!(meta.size, Some(half as u64));
        let error = put(fs, &path, Start::New, b"").await.unwrap_err();
        assert_eq!(error.kind, FileErrorKind::Exists);
        if server == PROFTPD {
            // As its settings are without `AllowStoreRestart`.
            for from in [half, 1000] {
                let start = Start::At(from as u64);
                let error = put(fs, &path, start, b"x").await.unwrap_err();
                assert_eq!(error.kind, FileErrorKind::Unsupported);
            }
            put(fs, &path, Start::Over, &data).await.unwrap();
        } else {
            // Goes on, also from before its end.
            for from in [half, 1000] {
                let start = Start::At(from as u64);
                put(fs, &path, start, &data[from..]).await.unwrap();
                assert!(get(fs, &path, 0).await.unwrap() == data);
            }
        }
        assert!(get(fs, &path, 0).await.unwrap() == data);
        assert!(get(fs, &path, half as u64).await.unwrap() == data[half..]);
        let end = data.len() as u64;
        assert_eq!(get(fs, &path, end).await.unwrap(), b"");
        let error = put(fs, &path, Start::At(end + 1), b"x").await.unwrap_err();
        assert_eq!(error.kind, FileErrorKind::NotTheSame);

        // Given up in the middle, both ways.
        for _ in 0..3 {
            // ProFTPD hangs up then, see below.
            if server != PROFTPD {
                let mut reader = fs.read(&path, 0, None).await.unwrap();
                assert!(reader.read().await.unwrap().is_some());
                drop(reader);
            }
            let mut writer = fs.write(&format!("{place}/b"), Start::Over).await.unwrap();
            writer.write(data[..100_000].to_vec()).await.unwrap();
            drop(writer);
            assert_eq!(fs.stat(&path).await.unwrap().size, Some(end));
        }
        // And so are commands: their answers must not go to others.
        for wait in 0..30 {
            let limit = std::time::Duration::from_micros(wait * 200);
            let _ = tokio::time::timeout(limit, fs.list("/home/me")).await;
            let _ = tokio::time::timeout(limit, fs.stat("/home/me/none")).await;
        }
        assert_eq!(fs.stat(&path).await.unwrap().size, Some(end));

        let meta = put(fs, &path, Start::Over, b"short").await.unwrap();
        if server == PROFTPD {
            // It keeps the rest of a longer file, and says so.
            assert_eq!(meta.size, Some(end));
            fs.remove_file(&path).await.unwrap();
            put(fs, &path, Start::New, b"short").await.unwrap();
        }
        let short = get(fs, &path, 0).await.unwrap();
        assert!(short == b"short", "{server:?}: {} bytes", short.len());
        let error = get(fs, &format!("{place}/none"), 0).await.unwrap_err();
        assert!(
            matches!(error.kind, FileErrorKind::NotFound | FileErrorKind::Refused),
            "{error:?}"
        );
        if server == PROFTPD {
            put(fs, &path, Start::Over, &data).await.unwrap();
            let mut reader = fs.read(&path, 0, None).await.unwrap();
            assert!(reader.read().await.unwrap().is_some());
            drop(reader);
            let error = fs.stat(&path).await.unwrap_err();
            assert_eq!(error.kind, FileErrorKind::Closed);
            assert_eq!(fs.closed().await.kind, ErrorKind::Closed);
        }
    }
}

fn wanted(direction: Direction, here: &Path, there: &str, name: &str) -> Wanted {
    let here = std::path::absolute(here).unwrap().display().to_string();
    let (from, to) = match direction {
        Direction::Upload => (here, there.to_owned()),
        Direction::Download => (there.to_owned(), here),
    };
    Wanted {
        direction,
        from,
        name: name.into(),
        to,
        size: None,
    }
}

#[test]
#[ignore = "needs tests/docker-compose.yml"]
fn folders_go_there_and_back() {
    std::thread::scope(|scope| {
        for server in ALL {
            scope.spawn(move || {
                let place = format!("/home/me/queue-{}", server.1);
                there(&format!("rm -rf {place} && mkdir {place}"));
                let desk = Desk::new();
                let here = desk.dir.path().join("here");
                let back = desk.dir.path().join("back");
                std::fs::create_dir_all(here.join("f/sub/empty")).unwrap();
                std::fs::create_dir(&back).unwrap();
                let write = |factor: usize| {
                    for number in 0..40 {
                        let folder = if number % 2 == 0 { "f" } else { "f/sub" };
                        let path = here.join(folder).join(format!("ż {number}"));
                        std::fs::write(path, bytes(number * factor)).unwrap();
                    }
                };
                write(5000);
                let up = || wanted(Direction::Upload, &here, &place, "f");
                let summary = transfer(&desk, server, up(), None);
                assert_eq!((summary.done, summary.failed), (40, 0), "{server:?}");
                // Shorter ones over them.
                write(1000);
                let summary = transfer(&desk, server, up(), Some(Decision::Overwrite));
                assert_eq!((summary.done, summary.failed), (40, 0), "{server:?}");
                let down = wanted(Direction::Download, &back, &place, "f");
                let summary = transfer(&desk, server, down, None);
                assert_eq!((summary.done, summary.failed), (40, 0), "{server:?}");
                for number in 0..40 {
                    let folder = if number % 2 == 0 { "f" } else { "f/sub" };
                    let path = back.join(folder).join(format!("ż {number}"));
                    assert!(std::fs::read(path).unwrap() == bytes(number * 1000));
                }
                assert!(back.join("f/sub/empty").is_dir());
            });
        }
    });
}

/// `SONDALINK_SPEED_MB` is the size of the large file.
#[test]
#[ignore = "measures, needs tests/docker-compose.yml"]
fn speed() {
    let megabytes: usize = std::env::var("SONDALINK_SPEED_MB").map_or(512, |v| v.parse().unwrap());
    let desk = Desk::new();
    let here = desk.dir.path().join("here");
    let back = desk.dir.path().join("back");
    std::fs::create_dir_all(here.join("small")).unwrap();
    std::fs::create_dir_all(here.join("big")).unwrap();
    std::fs::create_dir(&back).unwrap();
    for number in 0..2000 {
        let path = here.join(format!("small/{number}"));
        std::fs::write(path, bytes(number % 4096)).unwrap();
    }
    let big = here.join("big/file");
    std::fs::write(&big, bytes(1 << 20).repeat(megabytes)).unwrap();
    for server in [PLAIN, VSFTPD, PROFTPD] {
        let place = format!("/home/me/speed-{}", server.1);
        there(&format!("rm -rf {place} && mkdir {place}"));
        for what in ["big", "small"] {
            for (direction, here) in [(Direction::Upload, &here), (Direction::Download, &back)] {
                let start = Instant::now();
                let wanted = wanted(direction, here, &place, what);
                let summary = transfer(&desk, server, wanted, None);
                assert_eq!(summary.failed, 0);
                let seconds = start.elapsed().as_secs_f64();
                let files = summary.totals.files;
                #[allow(clippy::cast_precision_loss)]
                let rate = summary.totals.bytes as f64 / f64::from(1 << 20) / seconds;
                println!("{server:?} {direction:?} {what}: {files} files, {seconds:.1} s, {rate:.0} MB/s");
            }
            std::fs::remove_dir_all(back.join(what)).unwrap();
        }
        there(&format!("rm -rf {place}"));
    }
}

/// Opens a file in "a program", saves it there and sends it, and notices
/// what others do to it, with every server at the same time.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs tests/docker-compose.yml"]
async fn edited_files() {
    let mut all = tokio::task::JoinSet::new();
    for server in ALL {
        all.spawn(edited_file(server));
    }
    while let Some(done) = all.join_next().await {
        done.unwrap();
    }
}

async fn edited_file(server: (Protocol, u16)) {
    let (_desk, login, fs, place) = place("edited", server).await;
    there(&format!("printf 'one\\ntwo\\n' > {place}/a.conf"));
    let dir = tempfile::tempdir().unwrap();
    let (tell, mut lists) = tokio::sync::mpsc::unbounded_channel();
    let files = fs.clone();
    let editing = Editing::start(
        Some(dir.path().join("edits")),
        tokio::runtime::Handle::current(),
        Box::new(move |_| Some(files.clone())),
        Box::new(|_| Ok(())),
        Box::new(move |list| {
            let _ = tell.send(list);
        }),
    );
    let mut until = async |what: &(dyn Fn(&State) -> bool + Sync)| -> Edited {
        let wait = async {
            loop {
                let list = lists.recv().await.unwrap();
                if let Some(edit) = list.into_iter().find(|edit| what(&edit.state)) {
                    return edit;
                }
            }
        };
        let found = tokio::time::timeout(std::time::Duration::from_secs(30), wait).await;
        found.unwrap_or_else(|_| panic!("{}: never happened", server.1))
    };
    let session = session(server.0, server.1);
    editing.open(&session, fs, &place, "a.conf").unwrap();
    let id = until(&|state| *state == State::Open).await.id;
    let copy = editing.file(id).unwrap();
    assert_eq!(std::fs::read(&copy).unwrap(), b"one\ntwo\n");

    // Shorter than before: nothing of the old end may stay.
    std::fs::write(&copy, "1\n").unwrap();
    until(&|state| *state == State::Changed).await;
    editing.send(id, None, false);
    let sent = until(&|state| !matches!(state, State::Changed | State::Sending)).await;
    assert_eq!(sent.state, State::Open, "{}", server.1);
    there(&format!("test \"$(cat {place}/a.conf)\" = 1"));

    // The second change goes too: what was sent is not taken for one of
    // someone else. After that there is one.
    std::fs::write(&copy, "22\n").unwrap();
    until(&|state| *state == State::Changed).await;
    editing.send(id, None, false);
    let sent = until(&|state| !matches!(state, State::Changed | State::Sending)).await;
    assert_eq!(sent.state, State::Open, "{}", server.1);
    there(&format!("printf '99\\n' > {place}/a.conf"));
    std::fs::write(&copy, "33\n").unwrap();
    until(&|state| *state == State::Changed).await;
    editing.send(id, None, false);
    let sent = until(&|state| !matches!(state, State::Changed | State::Sending)).await;
    let clash = Clash::Changed;
    assert_eq!(sent.state, State::Clash { clash }, "{}", server.1);
    there(&format!("test \"$(cat {place}/a.conf)\" = 99"));
    editing.send(id, Some(Choice::Overwrite), false);
    until(&|state| *state == State::Open).await;
    there(&format!("test \"$(cat {place}/a.conf)\" = 33"));

    there(&format!("rm {place}/a.conf"));
    std::fs::write(&copy, "44\n").unwrap();
    until(&|state| *state == State::Changed).await;
    editing.send(id, None, false);
    let sent = until(&|state| !matches!(state, State::Changed | State::Sending)).await;
    let clash = Clash::Gone;
    assert_eq!(sent.state, State::Clash { clash }, "{}", server.1);
    login.link.close().await;
}

//! Logins, files and transfers with a server in this process.

mod common;

use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::time::Duration;

use common::server::Server;
use common::{bytes, get, put, session, transfer, Desk};
use sondalink_core::config::TransferConfig;
use sondalink_core::connect::Typed;
use sondalink_core::connect::{ErrorKind, Question};
use sondalink_core::files::tree::{self, Job};
use sondalink_core::files::{FileErrorKind, Kind, Start};
use sondalink_core::known_hosts::KnownHosts;
use sondalink_core::session::Protocol;
use sondalink_core::transfer::{Decision, Direction, Tab, Wanted};
use sondalink_core::worker::{Event, Worker};
use sondalink_ftp::Ftp;

#[tokio::test]
async fn a_certificate_is_trusted_until_it_changes() {
    let server = Server::start(true).await;
    let session = session(Protocol::Ftps, server.port);
    let desk = Desk::new();
    // The user says no: the server never sees who it was.
    let error = desk.login(session.clone()).await.err().unwrap();
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(!server.heard("USER"));
    let asked = desk.asked();
    let [Question::Certificate {
        key,
        changed: false,
        ..
    }] = &asked[..]
    else {
        panic!("{asked:?}");
    };

    desk.will_answer(&[], false);
    desk.will_answer(&["pw"], false);
    let login = desk.login(session.clone()).await.unwrap();
    assert_eq!(login.link.server().host_key.as_ref(), Some(key));
    assert!(server.heard("PROT P"));
    desk.asked();

    desk.will_answer(&["pw"], false);
    desk.login(session.clone()).await.unwrap();
    assert!(matches!(
        &desk.asked()[..],
        [Question::Password { plain: false, .. }]
    ));

    server.change_certificate();
    let error = desk.login(session.clone()).await.err().unwrap();
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(matches!(
        &desk.asked()[..],
        [Question::Certificate { changed: true, .. }]
    ));
    // The old one is still the trusted one.
    let hosts = KnownHosts::load(&desk.known_hosts()).unwrap();
    assert_eq!(hosts.key("127.0.0.1", server.port), Some(key));
}

#[tokio::test]
async fn nothing_goes_unencrypted_by_itself() {
    for (encrypted, unknown) in [(false, None), (true, Some("AUTH")), (true, Some("PROT"))] {
        let server = Server::start(encrypted).await;
        server.unknown.lock().unwrap().extend(unknown);
        let desk = Desk::new();
        desk.will_answer(&[], false);
        desk.will_answer(&["pw"], false);
        let session = session(Protocol::Ftps, server.port);
        let error = desk.login(session).await.err().unwrap();
        assert_eq!(error.kind, ErrorKind::NoTls);
        assert!(
            !server.heard("USER") && !server.heard("PASS"),
            "{unknown:?}"
        );
    }
}

#[tokio::test]
async fn a_wrong_password_is_asked_for_again() {
    let server = Server::start(false).await;
    let desk = Desk::new();
    desk.will_answer(&["wrong"], true);
    desk.will_answer(&["pw"], true);
    let session = session(Protocol::Ftp, server.port);
    let login = desk.login(session.clone()).await.unwrap();
    assert!(login.remembered);
    let asked = desk.asked();
    assert!(
        matches!(
            &asked[..],
            [
                Question::Password {
                    plain: true,
                    again: false,
                    ..
                },
                Question::Password {
                    plain: true,
                    again: true,
                    ..
                }
            ]
        ),
        "{asked:?}"
    );
    for _ in 0..3 {
        desk.will_answer(&["wrong"], true);
    }
    let error = desk.login(session).await.err().unwrap();
    assert_eq!(error.kind, ErrorKind::LoginRefused);
}

#[tokio::test]
async fn old_servers_behind_nat_work() {
    let server = Server::start(false).await;
    // `FEAT` is what tells of the others.
    server
        .unknown
        .lock()
        .unwrap()
        .extend(["EPSV", "SIZE", "MDTM"]);
    server.put("/a", b"content");
    let desk = Desk::new();
    desk.will_answer(&["pw"], false);
    let login = desk
        .login(session(Protocol::Ftp, server.port))
        .await
        .unwrap();
    let fs = login.link.files().await.unwrap();
    assert_eq!(fs.list("/").await.unwrap().len(), 1);
    assert_eq!(get(&*fs, "/a", 3).await.unwrap(), b"tent");
    let error = put(&*fs, "/a", Start::New, b"").await.unwrap_err();
    assert_eq!(error.kind, FileErrorKind::Exists);
    assert_eq!(
        put(&*fs, "/b", Start::New, b"xy").await.unwrap().size,
        Some(2)
    );
    // Asked for once is enough.
    let heard = server.heard.lock().unwrap();
    assert_eq!(heard.iter().filter(|line| *line == "EPSV").count(), 1);
}

#[tokio::test]
async fn a_server_without_a_free_port_is_asked_again() {
    let server = Server::start(false).await;
    server.put("/a", b"content");
    let desk = Desk::new();
    desk.will_answer(&["pw"], false);
    let login = desk
        .login(session(Protocol::Ftp, server.port))
        .await
        .unwrap();
    let fs = login.link.files().await.unwrap();
    fs.list("/").await.unwrap();
    server.busy.store(3, Ordering::SeqCst);
    assert_eq!(get(&*fs, "/a", 0).await.unwrap(), b"content");
    server.busy.store(3, Ordering::SeqCst);
    put(&*fs, "/b", Start::New, b"xy").await.unwrap();
    assert_eq!(server.files.lock().unwrap()["/b"], b"xy");
    // Not for ever.
    server.busy.store(u64::MAX, Ordering::SeqCst);
    let error = get(&*fs, "/a", 0).await.unwrap_err();
    assert_eq!(error.kind, FileErrorKind::NoData);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_a_longer_file_stays() {
    let server = Server::start(false).await;
    server.keeps_rest.store(true, Ordering::SeqCst);
    server.put("/f", b"longer than the new one");
    let desk = Desk::new();
    let here = desk.dir.path().join("here");
    std::fs::create_dir(&here).unwrap();
    std::fs::write(here.join("f"), b"new").unwrap();
    let wanted = Wanted {
        direction: Direction::Upload,
        from: std::path::absolute(&here).unwrap().display().to_string(),
        name: "f".into(),
        to: "/".into(),
        size: None,
    };
    let place = (Protocol::Ftp, server.port);
    let summary =
        tokio::task::block_in_place(|| transfer(&desk, place, wanted, Some(Decision::Overwrite)));
    assert_eq!((summary.done, summary.failed), (1, 0));
    assert_eq!(server.files.lock().unwrap()["/f"], b"new");
}

#[tokio::test]
async fn links_that_look_like_folders_are_not_emptied() {
    let server = Server::start(false).await;
    server.put("/keep/file", b"x");
    server.put("/tree/file", b"x");
    let link = ("/tree/link".into(), "/keep".into());
    server.links.lock().unwrap().extend([link]);
    let desk = Desk::new();
    desk.will_answer(&["pw"], false);
    let login = desk
        .login(session(Protocol::Ftp, server.port))
        .await
        .unwrap();
    let fs = login.link.files().await.unwrap();
    assert_eq!(fs.stat("/tree/link").await.unwrap().kind, Kind::Folder);
    let job = Job::default();
    tree::delete(&*fs, vec!["/tree".into()], &job).await;
    let failures = job.report().failures;
    assert!(
        failures
            .iter()
            .any(|f| f.path == "/tree/link" && f.error.kind == FileErrorKind::FolderLink),
        "{failures:?}"
    );
    let files = server.files.lock().unwrap();
    assert!(files.contains_key("/keep/file"));
    assert!(!files.contains_key("/tree/file"));
}

/// Answers that are not waited for must not go to the next question.
#[tokio::test(flavor = "multi_thread")]
async fn commands_can_be_given_up() {
    let server = Server::start(true).await;
    server.put("/a", &bytes(1_000_000));
    let desk = Desk::new();
    desk.will_answer(&[], false);
    desk.will_answer(&["pw"], false);
    let login = desk
        .login(session(Protocol::Ftps, server.port))
        .await
        .unwrap();
    let fs = login.link.files().await.unwrap();
    for wait in 0..50 {
        let limit = Duration::from_micros(wait * 40);
        let _ = tokio::time::timeout(limit, fs.list("/")).await;
        let _ = tokio::time::timeout(limit, fs.stat("/none")).await;
        let mut writer = fs.write("/b", Start::Over).await.unwrap();
        writer.write(vec![1; 1000]).await.unwrap();
        drop(writer);
        assert_eq!(fs.stat("/a").await.unwrap().size, Some(1_000_000));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_line_costs_nothing_that_arrived() {
    let content = bytes(3_000_000);
    for direction in [Direction::Upload, Direction::Download] {
        for protocol in [Protocol::Ftp, Protocol::Ftps] {
            let server = Server::start(protocol == Protocol::Ftps).await;
            server.until_cut.store(2_000_000, Ordering::SeqCst);
            let desk = Desk::new();
            let here = desk.dir.path().join("here");
            std::fs::create_dir(&here).unwrap();
            let here_text = std::path::absolute(&here).unwrap().display().to_string();
            let (from, to) = match direction {
                Direction::Upload => {
                    std::fs::write(here.join("f"), &content).unwrap();
                    (here_text, "/".to_owned())
                }
                Direction::Download => {
                    server.put("/f", &content);
                    ("/".to_owned(), here_text)
                }
            };
            let (sender, events) = mpsc::channel();
            let known_hosts = Some(desk.known_hosts());
            let worker = Worker::start(
                Arc::new(Ftp),
                desk.store.clone(),
                known_hosts,
                move |event| {
                    let _ = sender.send(event);
                },
            )
            .unwrap();
            let settings = TransferConfig {
                connections: 1,
                ..TransferConfig::default()
            };
            let transfers = worker.transfers(None, settings).unwrap();
            let wanted = Wanted {
                direction,
                from,
                name: "f".into(),
                to,
                size: None,
            };
            transfers.add(
                &session(protocol, server.port),
                Typed::new(&session(protocol, server.port), "pw".into()),
                vec![wanted],
            );
            let mut kept = 0;
            let summary = tokio::task::block_in_place(|| loop {
                match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                    Event::Transfers(summary) => {
                        if !summary.problems.is_empty() {
                            let rows = transfers.rows(Tab::Queued, 0, 1);
                            kept = rows.first().map_or(kept, |row| row.done.max(kept));
                        }
                        if summary.queued == 0 && transfers.summary().queued == 0 {
                            break summary;
                        }
                    }
                    // The certificate.
                    Event::Asked { id, .. } => worker.answer(id, Some(Default::default())),
                    _ => {}
                }
            });
            assert_eq!((summary.done, summary.failed), (1, 0));
            assert!(kept > 500_000, "{direction:?} {protocol:?}: {kept}");
            assert!(server.heard("REST") || server.heard("APPE"));
            let arrived = match direction {
                Direction::Upload => server.files.lock().unwrap()["/f"].clone(),
                Direction::Download => std::fs::read(here.join("f")).unwrap(),
            };
            assert!(arrived == content, "{direction:?} {protocol:?}");
            assert_eq!(std::fs::read_dir(&here).unwrap().count(), 1);
        }
    }
}

//! Files on an SFTP server in this process, which is not always honest.

mod common;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{key, Desk};
use russh::server::{Auth as Reply, ChannelOpenHandle, Msg, Session as Served};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, File, FileAttributes, Handle, Name, SftpHandle, SftpString, Status, StatusCode,
};
use sondalink_core::connect::{ErrorKind, Login};
use sondalink_core::files::name::escape;
use sondalink_core::files::tree::{self, Inside, Job};
use sondalink_core::files::{create, open, rename, FileErrorKind, Kind, New};
use sondalink_core::session::Session;
use tokio::net::TcpListener;

/// The disk of the server: the mode of each path. Links lead to `/`.
type Disk = Arc<Mutex<BTreeMap<Vec<u8>, u32>>>;

const FOLDER: u32 = 0o040_755;
const FILE: u32 = 0o100_644;
const LINK: u32 = 0o120_777;

/// Folders of the disk are given in pieces of this many names.
const PIECE: usize = 10;

struct Files {
    disk: Disk,
    /// What is left of the open folders.
    open: HashMap<Vec<u8>, Vec<File>>,
}

impl Files {
    fn mode(&self, path: &SftpString) -> Result<u32, StatusCode> {
        let disk = self.disk.lock().unwrap();
        disk.get(path.as_bytes())
            .copied()
            .ok_or(StatusCode::NoSuchFile)
    }

    fn below(&self, path: &SftpString) -> Vec<(Vec<u8>, u32)> {
        let mut folder = path.as_bytes().to_vec();
        if folder != b"/" {
            folder.push(b'/');
        }
        let disk = self.disk.lock().unwrap();
        disk.iter()
            .filter_map(|(path, &mode)| Some((path.strip_prefix(&*folder)?.to_vec(), mode)))
            .filter(|(name, _)| !name.is_empty() && !name.contains(&b'/'))
            .collect()
    }

    fn remove(&self, id: u32, path: &SftpString) -> Result<Status, StatusCode> {
        self.mode(path)?;
        self.disk.lock().unwrap().remove(path.as_bytes());
        Ok(done(id))
    }
}

fn done(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

fn attributes(mode: u32) -> FileAttributes {
    FileAttributes {
        size: Some(3),
        permissions: Some(mode),
        mtime: Some(1_700_000_000),
        ..FileAttributes::empty()
    }
}

impl russh_sftp::server::Handler for Files {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn realpath(&mut self, id: u32, _path: SftpString) -> Result<Name, StatusCode> {
        let files = vec![File::dummy("/home")];
        Ok(Name { id, files })
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        match self.mode(&path)? {
            FOLDER => {}
            // As OpenSSH says it.
            _ => return Err(StatusCode::NoSuchFile),
        }
        let mut names = vec![File::new(".", attributes(FOLDER))];
        for (name, mode) in self.below(&path) {
            names.push(File::new(name, attributes(mode)));
        }
        if path == "/evil" {
            for name in ["..", "../../etc", "/etc/passwd", ""] {
                names.push(File::new(name, attributes(FOLDER)));
            }
        }
        let handle = format!("{id}").into_bytes();
        self.open.insert(handle.clone(), names);
        let handle = SftpHandle::from(handle);
        Ok(Handle { id, handle })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
        let left = self.open.get_mut(handle.as_ref() as &[u8]);
        let left = left.ok_or(StatusCode::Failure)?;
        if left.is_empty() {
            return Err(StatusCode::Eof);
        }
        let files = left.drain(..left.len().min(PIECE)).collect();
        Ok(Name { id, files })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusCode> {
        self.open.remove(handle.as_ref() as &[u8]);
        Ok(done(id))
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        let attrs = attributes(self.mode(&path)?);
        Ok(Attrs { id, attrs })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        let attrs = attributes(match self.mode(&path)? {
            LINK => FOLDER,
            mode => mode,
        });
        Ok(Attrs { id, attrs })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, StatusCode> {
        let mode = self.mode(&path)? & 0o170_000 | attrs.permissions.unwrap();
        self.disk
            .lock()
            .unwrap()
            .insert(path.as_bytes().to_vec(), mode);
        Ok(done(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _attrs: FileAttributes,
    ) -> Result<Status, StatusCode> {
        self.disk
            .lock()
            .unwrap()
            .insert(path.as_bytes().to_vec(), FOLDER);
        Ok(done(id))
    }

    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        match self.mode(&path)? {
            FOLDER => Err(StatusCode::Failure),
            _ => Files::remove(self, id, &path),
        }
    }

    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        if self.below(&path).is_empty() {
            Files::remove(self, id, &path)
        } else {
            Err(StatusCode::Failure)
        }
    }

    /// Replaces what is there, as some servers do.
    async fn rename(
        &mut self,
        id: u32,
        from: SftpString,
        to: SftpString,
    ) -> Result<Status, StatusCode> {
        let mode = self.mode(&from)?;
        let mut disk = self.disk.lock().unwrap();
        disk.remove(from.as_bytes());
        disk.insert(to.as_bytes().to_vec(), mode);
        Ok(done(id))
    }
}

struct Server {
    disk: Disk,
    has_sftp: bool,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

impl russh::server::Handler for Server {
    type Error = russh::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<Reply, Self::Error> {
        Ok(Reply::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Served,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Served,
    ) -> Result<(), Self::Error> {
        assert_eq!(name, "sftp");
        let channel = self.channels.remove(&id).unwrap();
        if !self.has_sftp {
            return session.channel_failure(id);
        }
        session.channel_success(id)?;
        let files = Files {
            disk: self.disk.clone(),
            open: HashMap::new(),
        };
        russh_sftp::server::run(channel.into_stream(), files).await;
        Ok(())
    }
}

/// A server with this disk, and its line, which can be cut.
async fn login(disk: &Disk, has_sftp: bool) -> (Login, tokio::task::JoinHandle<()>) {
    let mut config = russh::server::Config::default();
    config.keys = vec![key(1)];
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = Server {
        disk: disk.clone(),
        has_sftp,
        channels: HashMap::new(),
    };
    let line = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let (mut near, far) = tokio::io::duplex(1 << 20);
        tokio::spawn(async move {
            if let Ok(session) = russh::server::run_stream(config, far, server).await {
                let _ = session.await;
            }
        });
        let _ = tokio::io::copy_bidirectional(&mut socket, &mut near).await;
    });
    let desk = Desk::new();
    desk.trust(port, 1);
    let login = desk.login(Session {
        host: "127.0.0.1".into(),
        port,
        user: "me".into(),
        ..Session::default()
    });
    (login.await.unwrap(), line)
}

fn disk(files: &[(&[u8], u32)]) -> Disk {
    let mut disk = BTreeMap::from([(b"/".to_vec(), FOLDER), (b"/home".to_vec(), FOLDER)]);
    disk.extend(files.iter().map(|&(path, mode)| (path.to_vec(), mode)));
    Arc::new(Mutex::new(disk))
}

fn paths(disk: &Disk) -> Vec<Vec<u8>> {
    let disk = disk.lock().unwrap();
    let new = disk.keys().filter(|p| !matches!(&***p, b"/" | b"/home"));
    new.cloned().collect()
}

#[tokio::test]
async fn folders_of_any_size_are_listed_whole() {
    let disk = disk(&[
        (b"/home/link", LINK),
        (b"/home/file", FILE),
        (b"/big", FOLDER),
    ]);
    for number in 0..1234 {
        let path = format!("/big/{number}").into_bytes();
        disk.lock().unwrap().insert(path, FILE);
    }
    let (login, _) = login(&disk, true).await;
    let fs = login.link.files().await.unwrap();
    let home = open(&*fs, "/", "").await.unwrap();
    assert_eq!(home.path, "/home");
    let [file, link] = &home.entries[..] else {
        panic!("{home:?}");
    };
    assert_eq!((file.meta.kind, file.meta.size), (Kind::File, Some(3)));
    assert_eq!(file.meta.mode, Some(0o644));
    assert_eq!((link.meta.kind, link.to_folder), (Kind::Link, true));

    let big = open(&*fs, "/home", "../big").await.unwrap();
    assert_eq!(big.path, "/big");
    let mut names: Vec<_> = big.entries.into_iter().map(|e| e.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 1234);

    for (typed, kind) in [
        ("/home/file", FileErrorKind::NotAFolder),
        ("/gone", FileErrorKind::NotFound),
    ] {
        let error = open(&*fs, "/", typed).await.unwrap_err();
        assert_eq!(error.kind, kind);
    }
}

#[tokio::test]
async fn names_that_are_no_text_work_like_others() {
    let disk = disk(&[(b"/home/za\xbf\xf3\xb3\xe6", FILE), (b"/home/\xff", FOLDER)]);
    let (login, _) = login(&disk, true).await;
    let fs = login.link.files().await.unwrap();
    let name = escape(b"za\xbf\xf3\xb3\xe6");
    let home = open(&*fs, "/", "").await.unwrap();
    assert!(home.entries.iter().any(|e| e.name == name));
    let longer = format!("{name}.txt");
    rename(&*fs, "/home", &name, &longer).await.unwrap();
    let folder = fs.join("/home", &escape(b"\xff")).unwrap();
    create(&*fs, &folder, "new", &New::Folder).await.unwrap();
    assert_eq!(
        paths(&disk),
        [
            &b"/home/za\xbf\xf3\xb3\xe6.txt"[..],
            b"/home/\xff",
            b"/home/\xff/new"
        ]
    );
    let job = Job::default();
    let longer = fs.join("/home", &longer).unwrap();
    tree::delete(&*fs, vec![folder, longer], &job).await;
    assert_eq!(job.report().failures, []);
    assert!(paths(&disk).is_empty());
}

#[tokio::test]
async fn a_server_cannot_lead_out_of_a_folder() {
    let disk = disk(&[
        (b"/etc", FOLDER),
        (b"/etc/passwd", FILE),
        (b"/evil", FOLDER),
        (b"/evil/a", FILE),
        (b"/evil/root", LINK),
    ]);
    let (login, _) = login(&disk, true).await;
    let fs = login.link.files().await.unwrap();
    let evil = open(&*fs, "/", "evil").await.unwrap();
    let names: Vec<_> = evil.entries.iter().map(|e| &*e.name).collect();
    assert_eq!(names, ["a", "root"]);

    let job = Job::default();
    tree::chmod(&*fs, vec!["/evil".into()], 0o600, Inside::Everything, &job).await;
    assert_eq!((job.progress().files, job.progress().folders), (1, 1));
    assert_eq!(disk.lock().unwrap()[&b"/etc/passwd"[..]], FILE);
    tree::chmod(
        &*fs,
        vec!["/evil".into()],
        0o755,
        Inside::Nothing,
        &Job::default(),
    )
    .await;

    let job = Job::default();
    tree::delete(&*fs, vec!["/evil".into()], &job).await;
    assert_eq!(job.report().failures, []);
    assert_eq!(paths(&disk), [&b"/etc"[..], b"/etc/passwd"]);
}

#[tokio::test]
async fn nothing_is_replaced() {
    let disk = disk(&[(b"/home/a", FILE), (b"/home/b", LINK)]);
    let (login, _) = login(&disk, true).await;
    let fs = login.link.files().await.unwrap();
    let error = rename(&*fs, "/home", "a", "b").await.unwrap_err();
    assert_eq!(error.kind, FileErrorKind::Exists);
    let error = create(&*fs, "/home", "a", &New::Folder).await.unwrap_err();
    assert_eq!(error.kind, FileErrorKind::Exists);
    assert_eq!(paths(&disk), [b"/home/a", b"/home/b"]);
}

#[tokio::test]
async fn a_lost_connection_is_noticed() {
    let (login, line) = login(&disk(&[]), true).await;
    let fs = login.link.files().await.unwrap();
    line.abort();
    tokio::time::timeout(Duration::from_secs(10), fs.closed())
        .await
        .expect("nobody told");
    let error = open(&*fs, "/", "").await.unwrap_err();
    assert_eq!(error.kind, FileErrorKind::Closed);
    // Work on many files ends at once.
    let job = Job::default();
    tree::delete(&*fs, vec!["/a".into(), "/b".into()], &job).await;
    assert!(job.report().stopped);
}

#[tokio::test]
async fn a_server_without_files_says_so() {
    let (login, _) = login(&disk(&[]), false).await;
    let error = login.link.files().await.err().unwrap();
    assert_eq!(error.kind, ErrorKind::NoFiles);
}

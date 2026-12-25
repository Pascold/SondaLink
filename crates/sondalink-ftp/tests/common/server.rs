//! An FTP server in this process, with the habits a test asks for.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rustls::pki_types::PrivatePkcs8KeyDer;
use rustls::ServerConfig;
use tokio::io::BufReader;
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _,
};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

pub struct Server {
    pub port: u16,
    pub files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// Links to folders. The lists call them folders.
    pub links: Mutex<BTreeMap<String, String>>,
    /// Commands it says it does not know.
    pub unknown: Mutex<BTreeSet<&'static str>>,
    /// Everything it was told.
    pub heard: Mutex<Vec<String>>,
    /// Bytes of files until the line is cut, once.
    pub until_cut: AtomicU64,
    /// How often it still has no port for data.
    pub busy: AtomicU64,
    /// Writing over a longer file leaves the rest of it.
    pub keeps_rest: AtomicBool,
    tls: Mutex<Option<TlsAcceptor>>,
}

/// A certificate this server made itself.
fn acceptor() -> TlsAcceptor {
    let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key.into())
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

impl Server {
    pub async fn start(encrypted: bool) -> Arc<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let server = Arc::new(Self {
            port: listener.local_addr().unwrap().port(),
            files: Mutex::default(),
            links: Mutex::default(),
            unknown: Mutex::default(),
            heard: Mutex::default(),
            until_cut: AtomicU64::new(u64::MAX),
            busy: AtomicU64::new(0),
            keeps_rest: AtomicBool::new(false),
            tls: Mutex::new(encrypted.then(acceptor)),
        });
        let serving = server.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let talk = Talk {
                    server: serving.clone(),
                    folder: "/".into(),
                    data: None,
                    rest: 0,
                    from: String::new(),
                    private: false,
                };
                // Ends with an error when the line is cut.
                tokio::spawn(talk.run(stream));
            }
        });
        server
    }

    pub fn change_certificate(&self) {
        *self.tls.lock().unwrap() = Some(acceptor());
    }

    pub fn put(&self, path: &str, content: &[u8]) {
        let mut files = self.files.lock().unwrap();
        files.insert(path.into(), content.into());
    }

    pub fn heard(&self, command: &str) -> bool {
        let heard = self.heard.lock().unwrap();
        heard.iter().any(|line| line.starts_with(command))
    }
}

struct Talk {
    server: Arc<Server>,
    folder: String,
    data: Option<TcpListener>,
    rest: usize,
    from: String,
    /// The data is encrypted.
    private: bool,
}

type Io<T> = std::io::Result<T>;

impl Talk {
    async fn run(mut self, stream: TcpStream) -> Io<()> {
        let mut stream: BufReader<Box<dyn Stream>> = BufReader::new(Box::new(stream));
        stream.write_all(b"220 Test\r\n").await?;
        loop {
            let mut line = String::new();
            if stream.read_line(&mut line).await? == 0 {
                return Ok(());
            }
            let line = line.trim_end_matches(['\r', '\n']).to_owned();
            self.server.heard.lock().unwrap().push(line.clone());
            let (command, argument) = line.split_once(' ').unwrap_or((&line, ""));
            let unknown = self.server.unknown.lock().unwrap().contains(command);
            if unknown {
                stream.write_all(b"500 Unknown command.\r\n").await?;
                continue;
            }
            if command == "AUTH" {
                let tls = self.server.tls.lock().unwrap().clone();
                let Some(tls) = tls else {
                    stream.write_all(b"530 No TLS.\r\n").await?;
                    continue;
                };
                stream.write_all(b"234 Go on.\r\n").await?;
                let secure = tls.accept(stream.into_inner()).await?;
                stream = BufReader::new(Box::new(secure));
                continue;
            }
            let reply = self.answer(command, argument, &mut stream).await?;
            stream.write_all(format!("{reply}\r\n").as_bytes()).await?;
            stream.flush().await?;
        }
    }

    /// The path with links followed.
    fn path(&self, argument: &str) -> String {
        let mut path = match argument.starts_with('/') {
            true => argument.to_owned(),
            false => format!("{}/{argument}", self.folder.trim_end_matches('/')),
        };
        for (link, target) in &*self.server.links.lock().unwrap() {
            if let Some(rest) = path.strip_prefix(link.as_str()) {
                if rest.is_empty() || rest.starts_with('/') {
                    path = format!("{target}{rest}");
                }
            }
        }
        path
    }

    /// The names in the folder, and whether they are folders.
    fn names(&self) -> BTreeMap<String, Option<usize>> {
        let start = format!("{}/", self.folder.trim_end_matches('/'));
        let mut names = BTreeMap::new();
        for (path, content) in &*self.server.files.lock().unwrap() {
            let Some(rest) = path.strip_prefix(&start) else {
                continue;
            };
            match rest.split_once('/') {
                Some((folder, _)) => names.insert(folder.into(), None),
                None => names.insert(rest.into(), Some(content.len())),
            };
        }
        for link in self.server.links.lock().unwrap().keys() {
            if let Some(name) = link.strip_prefix(&start) {
                names.insert(name.into(), None);
            }
        }
        // A file that keeps an empty folder.
        names.remove("");
        names
    }

    async fn open(&mut self) -> Io<Box<dyn Stream>> {
        let (stream, _) = self.data.take().unwrap().accept().await?;
        if !self.private {
            return Ok(Box::new(stream));
        }
        let tls = self.server.tls.lock().unwrap().clone().unwrap();
        Ok(Box::new(tls.accept(stream).await?))
    }

    /// Fails once the line is cut.
    fn count(&self, bytes: usize) -> Io<()> {
        let left = &self.server.until_cut;
        let bytes = bytes as u64;
        if left.load(Ordering::SeqCst) == u64::MAX {
            return Ok(());
        }
        if left.load(Ordering::SeqCst) < bytes {
            left.store(u64::MAX, Ordering::SeqCst);
            return Err(std::io::ErrorKind::ConnectionReset.into());
        }
        left.fetch_sub(bytes, Ordering::SeqCst);
        Ok(())
    }

    async fn answer(
        &mut self,
        command: &str,
        argument: &str,
        stream: &mut BufReader<Box<dyn Stream>>,
    ) -> Io<String> {
        let path = self.path(argument);
        let server = self.server.clone();
        let size = || server.files.lock().unwrap().get(&path).map(Vec::len);
        let missing = String::from("550 No such file");
        Ok(match command {
            "USER" => "331 Password?".into(),
            "PASS" if argument == "pw" => "230 Welcome.".into(),
            "PASS" => "530 Login incorrect.".into(),
            "PROT" => {
                self.private = true;
                "200 Fine.".into()
            }
            "PBSZ" | "TYPE" | "NOOP" | "OPTS" => "200 Fine.".into(),
            "FEAT" => "211-Features:\r\n MLST type*;size*;modify*;\r\n UTF8\r\n211 End".into(),
            "SYST" => "215 UNIX Type: L8".into(),
            "PWD" => format!("257 \"{}\"", self.folder),
            "CWD" => {
                self.folder = path;
                "250 Fine.".into()
            }
            "SIZE" => size().map_or(missing, |size| format!("213 {size}")),
            "MDTM" => size().map_or(missing, |_| "213 20231114221320".into()),
            "REST" => {
                self.rest = argument.parse().unwrap();
                "350 Fine.".into()
            }
            "EPSV" | "PASV" if server.busy.load(Ordering::SeqCst) > 0 => {
                server.busy.fetch_sub(1, Ordering::SeqCst);
                "425 Address in use".into()
            }
            "EPSV" | "PASV" => {
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
                let port = listener.local_addr()?.port();
                self.data = Some(listener);
                match command {
                    "EPSV" => format!("229 Extended (|||{port}|)"),
                    // An address only it can reach.
                    _ => format!("227 Passive (10,99,99,99,{},{})", port / 256, port % 256),
                }
            }
            "MLSD" => {
                stream.write_all(b"150 Here.\r\n").await?;
                stream.flush().await?;
                let mut data = self.open().await?;
                for (name, size) in self.names() {
                    let line = match size {
                        Some(size) => {
                            format!("type=file;size={size};modify=20231114221320; {name}\r\n")
                        }
                        None => format!("type=dir;modify=20231114221320; {name}\r\n"),
                    };
                    data.write_all(line.as_bytes()).await?;
                }
                data.shutdown().await?;
                "226 Done.".into()
            }
            "RETR" => {
                let content = server.files.lock().unwrap().get(&path).cloned();
                let Some(content) = content else {
                    return Ok(missing);
                };
                stream.write_all(b"150 Here.\r\n").await?;
                stream.flush().await?;
                let mut data = self.open().await?;
                let rest = std::mem::take(&mut self.rest);
                for piece in content[rest..].chunks(10_000) {
                    self.count(piece.len())?;
                    data.write_all(piece).await?;
                }
                data.shutdown().await?;
                "226 Done.".into()
            }
            "STOR" | "APPE" => {
                stream.write_all(b"150 Go on.\r\n").await?;
                stream.flush().await?;
                let mut data = self.open().await?;
                let rest = std::mem::take(&mut self.rest);
                let keeps = server.keeps_rest.load(Ordering::SeqCst) && command == "STOR";
                let old = server.files.lock().unwrap().get(&path).cloned();
                let old = old.filter(|_| keeps);
                if command == "STOR" {
                    let mut files = server.files.lock().unwrap();
                    files.entry(path.clone()).or_default().truncate(rest);
                }
                let mut piece = vec![0; 10_000];
                loop {
                    let got = data.read(&mut piece).await?;
                    if got == 0 {
                        break;
                    }
                    self.count(got)?;
                    let mut files = server.files.lock().unwrap();
                    files.entry(path.clone()).or_default().extend(&piece[..got]);
                }
                if let Some(old) = old {
                    let mut files = server.files.lock().unwrap();
                    let file = files.get_mut(&path).unwrap();
                    let written = file.len();
                    file.extend(old.into_iter().skip(written));
                }
                "226 Done.".into()
            }
            "DELE" => match server.files.lock().unwrap().remove(&path) {
                Some(_) => "250 Gone.".into(),
                None => missing,
            },
            "MKD" => {
                server.put(&format!("{path}/"), b"");
                format!("257 \"{path}\"")
            }
            "RMD" => {
                let start = format!("{path}/");
                let mut files = server.files.lock().unwrap();
                if files
                    .keys()
                    .any(|file| file.starts_with(&start) && *file != start)
                {
                    return Ok("550 Failed.".into());
                }
                files.remove(&start);
                "250 Gone.".into()
            }
            "RNFR" => {
                self.from = path;
                "350 To?".into()
            }
            "RNTO" => {
                let mut files = server.files.lock().unwrap();
                let content = files.remove(&self.from).unwrap();
                files.insert(path, content);
                "250 Fine.".into()
            }
            _ => "502 Not here.".into(),
        })
    }
}

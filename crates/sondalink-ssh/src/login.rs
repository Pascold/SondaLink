//! Logging in: passwords, keys, agents and questions of the server, one
//! after another when the server wants more than one.

use std::future::Future;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use russh::client::{AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::agent::client::AgentClient;
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg};
use russh::{MethodKind, MethodSet};
use sondalink_core::connect::{clean, ConnectError, Context, ErrorKind, Prompt, Question};
use sondalink_core::secrets::Secret;
use sondalink_core::session::Auth;

use crate::connection::{ssh_error, Client};

/// How long the server may take to check a password or key.
const LIMIT: Duration = Duration::from_secs(30);
/// How long it may take after an answer: it may wait for a phone.
const INTERACTIVE_LIMIT: Duration = Duration::from_secs(120);
/// How often a password, a passphrase or a code can be typed.
const TRIES: usize = 3;
/// More steps than any server asks for.
const MOST_STEPS: usize = 8;
const MOST_PROMPTS: usize = 16;
/// Larger than any key file.
const LARGEST_KEY: u64 = 1 << 20;

/// How far one kind of login got.
enum Outcome {
    Done,
    /// Right, but the server wants another one of these too.
    More(MethodSet),
}

struct Login<'a> {
    handle: &'a mut Handle<Client>,
    context: &'a Context,
    /// What the server offers.
    methods: MethodSet,
    remembered: bool,
}

/// Logs in to an open connection. True if a password was saved.
pub(crate) async fn login(
    handle: &mut Handle<Client>,
    context: &Context,
) -> Result<bool, ConnectError> {
    let mut login = Login {
        handle,
        context,
        methods: MethodSet::empty(),
        remembered: false,
    };
    // Also asks the server what it offers.
    let user = login.user();
    let first = limited(LIMIT, login.handle.authenticate_none(user)).await?;
    if let AuthResult::Failure {
        remaining_methods, ..
    } = first
    {
        login.methods = remaining_methods;
        login.open()?;
        login.run().await?;
    }
    Ok(login.remembered)
}

async fn limited<T>(
    limit: Duration,
    work: impl Future<Output = Result<T, russh::Error>>,
) -> Result<T, ConnectError> {
    match tokio::time::timeout(limit, work).await {
        Ok(result) => result.map_err(|e| ssh_error(&e)),
        Err(error) => Err(ConnectError::new(ErrorKind::TimedOut, error)),
    }
}

impl Login<'_> {
    fn user(&self) -> String {
        self.context.session.user.clone()
    }

    fn offers(&self, method: MethodKind) -> bool {
        self.methods.contains(&method)
    }

    fn offered(&self) -> String {
        let names: Vec<&str> = self.methods.iter().map(<&str>::from).collect();
        names.join(", ")
    }

    /// A closed connection looks like a refused login to the library.
    fn open(&self) -> Result<(), ConnectError> {
        if self.handle.is_closed() {
            return Err(ConnectError::new(
                ErrorKind::Closed,
                "the server closed the connection during the login",
            ));
        }
        Ok(())
    }

    fn unavailable(&self) -> ConnectError {
        let offered = self.offered();
        ConnectError::new(
            ErrorKind::MethodUnavailable {
                offered: offered.clone(),
            },
            offered,
        )
    }

    fn refused(&self) -> ConnectError {
        ConnectError::new(
            ErrorKind::LoginRefused,
            format!("offered: {}", self.offered()),
        )
    }

    async fn run(&mut self) -> Result<(), ConnectError> {
        let mut outcome = match self.context.session.auth {
            Auth::Password => {
                let first = self.context.first_secret().await?;
                if self.offers(MethodKind::Password) {
                    self.password(first).await?
                } else if self.offers(MethodKind::KeyboardInteractive) {
                    // Many servers ask for the password this way only.
                    self.interactive(first).await?
                } else {
                    return Err(self.unavailable());
                }
            }
            Auth::Key => self.key().await?,
            Auth::Agent => self.agent().await?,
            Auth::Interactive => {
                if !self.offers(MethodKind::KeyboardInteractive) {
                    return Err(self.unavailable());
                }
                self.interactive(None).await?
            }
        };
        for _ in 0..MOST_STEPS {
            let Outcome::More(methods) = outcome else {
                return Ok(());
            };
            self.methods = methods;
            outcome = if self.offers(MethodKind::KeyboardInteractive) {
                self.interactive(None).await?
            } else if self.offers(MethodKind::Password) {
                self.password(None).await?
            } else {
                return Err(self.unavailable());
            };
        }
        Err(self.refused())
    }

    /// What an answer of the server means; `None` when it was a no.
    fn outcome(&mut self, result: AuthResult) -> Result<Option<Outcome>, ConnectError> {
        match result {
            AuthResult::Success => Ok(Some(Outcome::Done)),
            AuthResult::Failure {
                remaining_methods,
                partial_success: true,
            } => Ok(Some(Outcome::More(remaining_methods))),
            AuthResult::Failure {
                remaining_methods, ..
            } => {
                self.open()?;
                self.methods = remaining_methods;
                Ok(None)
            }
        }
    }

    /// The password of the session may be saved; a second one the server
    /// asks for after a key may not, as the saved one opens the key.
    fn can_remember(&self) -> bool {
        self.context.can_remember && self.context.session.auth == Auth::Password
    }

    async fn ask_password(&self, again: bool) -> Result<(Secret, bool), ConnectError> {
        let answer = self
            .context
            .ask(Question::Password {
                user: self.user(),
                host: self.context.session.host.clone(),
                plain: false,
                again,
                can_remember: self.can_remember(),
                remember: self.can_remember() && self.context.session.save_password,
            })
            .await?;
        self.open()?;
        let remember = answer.remember && self.can_remember();
        Ok((only(answer.values), remember))
    }

    async fn remember(&mut self, secret: Secret) {
        self.remembered |= self.context.remember(secret).await;
    }

    async fn password(&mut self, mut first: Option<Secret>) -> Result<Outcome, ConnectError> {
        for attempt in 0..TRIES {
            let (password, remember) = match first.take() {
                Some(password) => (password, false),
                None => self.ask_password(attempt > 0).await?,
            };
            let user = self.user();
            let sent = self.handle.authenticate_password(user, password.expose());
            let result = limited(LIMIT, sent).await?;
            if let Some(outcome) = self.outcome(result)? {
                if remember {
                    self.remember(password).await;
                }
                return Ok(outcome);
            }
            if !self.offers(MethodKind::Password) {
                break;
            }
        }
        Err(self.refused())
    }

    /// Answers the questions of the server. One that asks for the password
    /// gets `password`, or the user is asked for it as usual.
    async fn interactive(&mut self, mut password: Option<Secret>) -> Result<Outcome, ConnectError> {
        let mut asked_password = false;
        for _ in 0..TRIES {
            let mut to_remember = None;
            let user = self.user();
            let start = self
                .handle
                .authenticate_keyboard_interactive_start(user, None);
            let mut reply = limited(LIMIT, start).await?;
            let mut rounds = 0;
            loop {
                let (name, instructions, prompts) = match reply {
                    KeyboardInteractiveAuthResponse::Success => {
                        if let Some(secret) = to_remember {
                            self.remember(secret).await;
                        }
                        return Ok(Outcome::Done);
                    }
                    KeyboardInteractiveAuthResponse::Failure {
                        remaining_methods,
                        partial_success: true,
                    } => {
                        if let Some(secret) = to_remember {
                            self.remember(secret).await;
                        }
                        return Ok(Outcome::More(remaining_methods));
                    }
                    KeyboardInteractiveAuthResponse::Failure {
                        remaining_methods, ..
                    } => {
                        self.open()?;
                        self.methods = remaining_methods;
                        break;
                    }
                    KeyboardInteractiveAuthResponse::InfoRequest {
                        name,
                        instructions,
                        prompts,
                    } => (name, instructions, prompts),
                };
                rounds += 1;
                if rounds > MOST_STEPS || prompts.len() > MOST_PROMPTS {
                    return Err(self.refused());
                }
                let is_password = self.context.session.auth == Auth::Password
                    && matches!(prompts.as_slice(), [one] if !one.echo && asks_password(&one.prompt));
                let answers = if prompts.is_empty() {
                    Vec::new()
                } else if is_password {
                    let secret = match password.take() {
                        Some(secret) => secret,
                        None => {
                            let (secret, remember) = self.ask_password(asked_password).await?;
                            to_remember = remember.then(|| secret.clone());
                            secret
                        }
                    };
                    asked_password = true;
                    vec![secret]
                } else {
                    let question = Question::Interactive {
                        host: self.context.session.host.clone(),
                        name: clean(&name),
                        instructions: clean(&instructions),
                        prompts: prompts
                            .iter()
                            .map(|p| Prompt {
                                text: clean(&p.prompt),
                                echo: p.echo,
                            })
                            .collect(),
                    };
                    let mut values = self.context.ask(question).await?.values;
                    self.open()?;
                    // The server wants one answer for each question.
                    values.resize(prompts.len(), Secret::default());
                    values
                };
                let answers = answers.iter().map(|a| a.expose().to_owned()).collect();
                let respond = self
                    .handle
                    .authenticate_keyboard_interactive_respond(answers);
                reply = limited(INTERACTIVE_LIMIT, respond).await?;
            }
            if !self.offers(MethodKind::KeyboardInteractive) {
                break;
            }
        }
        Err(self.refused())
    }

    /// RSA keys sign with the best hash the server knows.
    async fn rsa_hash(&self) -> Result<Option<HashAlg>, ConnectError> {
        Ok(limited(LIMIT, self.handle.best_supported_rsa_hash())
            .await?
            .flatten())
    }

    async fn key(&mut self) -> Result<Outcome, ConnectError> {
        if !self.offers(MethodKind::PublicKey) {
            return Err(self.unavailable());
        }
        let (key, passphrase) = self.load_key().await?;
        self.open()?;
        let hash = self.rsa_hash().await?;
        let user = self.user();
        let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
        let result = limited(LIMIT, self.handle.authenticate_publickey(user, key)).await?;
        // The passphrase opened the key, whatever the server says.
        if let Some(passphrase) = passphrase {
            self.remember(passphrase).await;
        }
        match self.outcome(result)? {
            Some(outcome) => Ok(outcome),
            None => Err(self.refused()),
        }
    }

    /// The key of the session, and its passphrase if it is to be saved.
    async fn load_key(&self) -> Result<(PrivateKey, Option<Secret>), ConnectError> {
        let file = self.context.session.key_file.clone();
        let path = key_path(&file);
        let text =
            Arc::new(blocking(move || read_key(&path)).await?.map_err(|e| {
                ConnectError::new(ErrorKind::KeyFileMissing { file: file.clone() }, e)
            })?);
        if is_public(text.expose()) {
            return Err(ConnectError::new(ErrorKind::KeyFilePublic { file }, ""));
        }
        if !is_encrypted(text.expose()) {
            return match decode(text, None).await? {
                Ok(key) => Ok((key, None)),
                Err(error) => Err(ConnectError::new(ErrorKind::KeyFileInvalid { file }, error)),
            };
        }
        let mut first = self.context.first_secret().await?;
        let mut failure = String::new();
        for attempt in 0..TRIES {
            let (passphrase, remember) = match first.take() {
                Some(passphrase) => (passphrase, false),
                None => {
                    let question = Question::Passphrase {
                        file: file.clone(),
                        again: attempt > 0,
                        can_remember: self.context.can_remember,
                        remember: self.context.session.save_password,
                    };
                    let answer = self.context.ask(question).await?;
                    (only(answer.values), answer.remember)
                }
            };
            match decode(text.clone(), Some(passphrase.clone())).await? {
                Ok(key) => return Ok((key, remember.then_some(passphrase))),
                Err(error) => failure = error,
            }
        }
        Err(ConnectError::new(
            ErrorKind::WrongPassphrase { file },
            failure,
        ))
    }

    /// Tries every key of the SSH agent.
    #[cfg(unix)]
    async fn agent(&mut self) -> Result<Outcome, ConnectError> {
        match AgentClient::connect_env().await {
            Ok(agent) => self.agents(vec![agent.dynamic()]).await,
            Err(error) => Err(ConnectError::new(ErrorKind::AgentMissing, error)),
        }
    }

    /// Tries every key of the OpenSSH agent of Windows and of Pageant.
    #[cfg(windows)]
    async fn agent(&mut self) -> Result<Outcome, ConnectError> {
        let mut agents = Vec::new();
        let mut failure = String::new();
        match AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await {
            Ok(agent) => agents.push(agent.dynamic()),
            Err(error) => failure = format!("ssh-agent: {error}"),
        }
        match AgentClient::connect_pageant().await {
            Ok(agent) => agents.push(agent.dynamic()),
            Err(error) => failure = format!("{failure}; Pageant: {error}"),
        }
        if agents.is_empty() {
            return Err(ConnectError::new(ErrorKind::AgentMissing, failure));
        }
        self.agents(agents).await
    }

    async fn agents(&mut self, agents: Vec<DynAgent>) -> Result<Outcome, ConnectError> {
        if !self.offers(MethodKind::PublicKey) {
            return Err(self.unavailable());
        }
        let hash = self.rsa_hash().await?;
        let mut tried = 0;
        for mut agent in agents {
            let listed = tokio::time::timeout(LIMIT, agent.request_identities()).await;
            let identities = match listed {
                Ok(Ok(identities)) => identities,
                Ok(Err(error)) => {
                    tracing::warn!("an SSH agent does not list its keys: {error}");
                    continue;
                }
                Err(_) => {
                    tracing::warn!("an SSH agent does not answer");
                    continue;
                }
            };
            for identity in identities {
                tried += 1;
                let key = identity.public_key().into_owned();
                let user = self.user();
                // The agent may ask the user first, so it gets more time.
                let signing = self
                    .handle
                    .authenticate_publickey_with(user, key, hash, &mut agent);
                match tokio::time::timeout(INTERACTIVE_LIMIT, signing).await {
                    Ok(Ok(result)) => {
                        if let Some(outcome) = self.outcome(result)? {
                            return Ok(outcome);
                        }
                    }
                    Ok(Err(error)) => {
                        tracing::warn!("an SSH agent did not sign: {error}");
                        self.open()?;
                    }
                    Err(error) => return Err(ConnectError::new(ErrorKind::TimedOut, error)),
                }
            }
        }
        if tried == 0 {
            return Err(ConnectError::new(ErrorKind::AgentEmpty, ""));
        }
        Err(self.refused())
    }
}

type DynAgent = AgentClient<Box<dyn russh::keys::agent::client::AgentStream + Send + Unpin>>;

fn only(values: Vec<Secret>) -> Secret {
    values.into_iter().next().unwrap_or_default()
}

/// The server asks for the password, and not for a code or a new one.
fn asks_password(prompt: &str) -> bool {
    let prompt = prompt.to_lowercase();
    let asks = ["password", "passwort", "hasło", "haslo", "mot de passe"];
    let other = [
        "one-time", "one time", "otp", "new", "nowe", "token", "code", "kod",
    ];
    asks.iter().any(|word| prompt.contains(word)) && !other.iter().any(|word| prompt.contains(word))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ConnectError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| ConnectError::new(ErrorKind::Other, e))
}

/// `~/…` in the home folder.
fn key_path(file: &str) -> PathBuf {
    if let Some(rest) = file.strip_prefix("~/").or_else(|| file.strip_prefix("~\\")) {
        if let Some(home) = std::env::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(file)
}

/// The text of a key file, wiped from memory like a password.
fn read_key(path: &Path) -> std::io::Result<Secret> {
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(LARGEST_KEY)
        .read_to_string(&mut text)
        .or_else(|error| match error.kind() {
            // Not text, so not a key: decoding says so.
            std::io::ErrorKind::InvalidData => Ok(0),
            _ => Err(error),
        })?;
    Ok(text.into())
}

fn is_public(text: &str) -> bool {
    let text = text.trim_start();
    ["ssh-", "ecdsa-sha2-", "sk-", "---- BEGIN SSH2 PUBLIC KEY"]
        .iter()
        .any(|start| text.starts_with(start))
}

/// The key needs a passphrase. Only looks at the outside of the file.
fn is_encrypted(text: &str) -> bool {
    if text.trim_start().starts_with("PuTTY-User-Key-File-") {
        return text
            .lines()
            .filter_map(|line| line.strip_prefix("Encryption:"))
            .any(|kind| kind.trim() != "none");
    }
    matches!(
        russh::keys::decode_secret_key(text, None),
        Err(russh::keys::Error::KeyIsEncrypted)
    )
}

/// Decodes a key. Deriving the key from a passphrase takes a while on
/// purpose.
async fn decode(
    text: Arc<Secret>,
    passphrase: Option<Secret>,
) -> Result<Result<PrivateKey, String>, ConnectError> {
    blocking(move || {
        russh::keys::decode_secret_key(text.expose(), passphrase.as_ref().map(Secret::expose))
            .map_err(|e| e.to_string())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_questions_for_the_password_get_it() {
        for prompt in [
            "Password: ",
            "me@host's password:",
            "Hasło: ",
            "(me@host) Password:",
        ] {
            assert!(asks_password(prompt), "{prompt}");
        }
        for prompt in [
            "Verification code: ",
            "One-time password (OATH) for `me': ",
            "New password: ",
        ] {
            assert!(!asks_password(prompt), "{prompt}");
        }
    }

    #[test]
    fn key_files_may_start_at_home() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(key_path("~/.ssh/id"), home.join(".ssh/id"));
        assert_eq!(key_path("/keys/a"), PathBuf::from("/keys/a"));
    }

    /// Made with puttygen 0.83, with the passphrase "secret".
    #[tokio::test]
    async fn putty_keys_are_read() {
        for text in [
            include_str!("../tests/keys/v2.ppk"),
            include_str!("../tests/keys/v3.ppk"),
        ] {
            assert!(is_encrypted(text));
            let text = Arc::new(Secret::from(text));
            let wrong = decode(text.clone(), Some("wrong".into())).await.unwrap();
            assert!(wrong.is_err());
            let key = decode(text, Some("secret".into())).await.unwrap().unwrap();
            assert_eq!(key.algorithm(), russh::keys::Algorithm::Ed25519);
        }
    }

    #[test]
    fn kinds_of_key_files() {
        assert!(is_public("ssh-ed25519 AAAA me"));
        assert!(is_public("ecdsa-sha2-nistp256 AAAA"));
        assert!(!is_public("-----BEGIN OPENSSH PRIVATE KEY-----"));
        assert!(is_encrypted(
            "PuTTY-User-Key-File-3: ssh-ed25519\nEncryption: aes256-cbc\n"
        ));
        assert!(!is_encrypted(
            "PuTTY-User-Key-File-3: ssh-ed25519\nEncryption: none\n"
        ));
        assert!(!is_encrypted("not a key"));
    }
}

//! Proving who the user is (docs/PROJECT.md 28.3). It starts only after the server's key was
//! accepted, so no secret reaches a server that is not the one expected.

use std::path::PathBuf;
use std::sync::Arc;

use russh::client::{AuthResult, Handle, Handler, KeyboardInteractiveAuthResponse};
use russh::keys::{Algorithm, HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey};
use russh::{MethodKind, MethodSet};
use secrecy::{ExposeSecret as _, SecretString};

use super::agent::{self, Agent};
use super::config::{ResolvedServer, SshEnvironment};
use super::error::{LoginProblem, SecretKind, SshError, Unsupported};
use super::keys::{self, KeyFile};

/// A server gives up at the sixth failure.
const MOST_KEY_TRIES: usize = 5;
/// Rounds of "keyboard-interactive" before a server that only repeats itself is given up on.
const MOST_QUESTION_ROUNDS: usize = 8;

/// How the user chose to log in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Login {
    /// The agent first, then the key files of the config or the usual ones.
    MyKeys,
    /// Only this key; the agent signs if it holds it.
    KeyFile(PathBuf),
    Password,
}

/// What the server accepted, to be told to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsedLogin {
    /// The agent signed; the file is set when the key is also one of the user's.
    Agent {
        file: Option<PathBuf>,
    },
    KeyFile(PathBuf),
    Password,
    /// The server asked for nothing.
    Nothing,
}

pub(crate) struct Authentication<'a, H: Handler> {
    pub handle: &'a mut Handle<H>,
    pub environment: &'a SshEnvironment,
    pub server: &'a ResolvedServer,
    /// The password, or the passphrase of a key file.
    pub secret: Option<&'a SecretString>,
}

impl<H: Handler> Authentication<'_, H> {
    pub(crate) async fn run(mut self, login: &Login) -> Result<UsedLogin, SshError> {
        // @NOTE: asks which methods the server takes; OpenSSH does not count it as a failure.
        let user = self.server.user.clone();
        let asked = self.handle.authenticate_none(user).await;
        let methods = match asked.map_err(SshError::from)? {
            AuthResult::Success => return Ok(UsedLogin::Nothing),
            AuthResult::Failure {
                remaining_methods, ..
            } => remaining_methods,
        };
        match login {
            Login::Password => self.password(&methods).await,
            Login::MyKeys => {
                require(&methods, MethodKind::PublicKey)?;
                self.my_keys().await
            }
            Login::KeyFile(path) => {
                require(&methods, MethodKind::PublicKey)?;
                self.one_key(path.clone()).await
            }
        }
    }

    async fn password(&mut self, methods: &MethodSet) -> Result<UsedLogin, SshError> {
        let takes_password = methods.contains(&MethodKind::Password);
        if !takes_password {
            require(methods, MethodKind::KeyboardInteractive)?;
        }
        let Some(secret) = self.secret else {
            return Err(SshError::SecretRequired(SecretKind::Password));
        };
        if !takes_password {
            return self.answer_questions(secret).await;
        }
        let user = self.server.user.clone();
        let password = secret.expose_secret().to_string();
        let result = self.handle.authenticate_password(user, password).await?;
        if accepted(&result)? {
            return Ok(UsedLogin::Password);
        }
        Err(SshError::LoginRefused(LoginProblem::PasswordRejected))
    }

    /// One hidden question gets the password; anything more is a second factor.
    async fn answer_questions(&mut self, secret: &SecretString) -> Result<UsedLogin, SshError> {
        let user = self.server.user.clone();
        let mut response = self
            .handle
            .authenticate_keyboard_interactive_start(user, None::<String>)
            .await?;
        let mut answered = false;
        for _ in 0..MOST_QUESTION_ROUNDS {
            let answers = match response {
                KeyboardInteractiveAuthResponse::Success => return Ok(UsedLogin::Password),
                KeyboardInteractiveAuthResponse::Failure {
                    partial_success, ..
                } => {
                    if partial_success {
                        break;
                    }
                    return Err(SshError::LoginRefused(LoginProblem::PasswordRejected));
                }
                KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                    match prompts.as_slice() {
                        [] => Vec::new(),
                        [prompt] if !prompt.echo && !answered => {
                            answered = true;
                            vec![secret.expose_secret().to_string()]
                        }
                        _ => break,
                    }
                }
            };
            response = self
                .handle
                .authenticate_keyboard_interactive_respond(answers)
                .await?;
        }
        Err(SshError::Unsupported(Unsupported::SecondFactor))
    }

    async fn my_keys(&mut self) -> Result<UsedLogin, SshError> {
        let files: Vec<KeyFile> = self
            .server
            .identity_files
            .iter()
            .filter_map(|path| keys::read(path).ok().flatten())
            .collect();
        let mut agent = agent::connect(self.environment, &self.server.agent).await;
        let mut tries = Tries::default();

        if let Some((agent, held)) = agent.as_mut() {
            for key in self.agent_order(held, &files) {
                if tries.spent() {
                    break;
                }
                let file = file_of(&files, &key);
                if self.try_agent(agent, &key, &mut tries).await? {
                    return Ok(UsedLogin::Agent { file });
                }
            }
        }
        // @NOTE: keys that need no passphrase first, so that nobody is asked for one in vain.
        for file in &files {
            let Some(key) = &file.ready else {
                continue;
            };
            if !tries.spent()
                && !tries.tried(key.public_key())
                && self.try_key(key.clone(), &mut tries).await?
            {
                return Ok(UsedLogin::KeyFile(file.path.clone()));
            }
        }
        if let Some(used) = self.encrypted_keys(&files, &mut tries).await? {
            return Ok(used);
        }
        let problem = match (tries.count, agent) {
            (0, Some(_)) => LoginProblem::NoKeysWithAgent,
            (0, None) => LoginProblem::NoKeys,
            _ => LoginProblem::KeysRejected,
        };
        Err(SshError::LoginRefused(problem))
    }

    /// The agent's keys that the config names come first; with `IdentitiesOnly`, alone.
    fn agent_order(&self, held: &[PublicKey], files: &[KeyFile]) -> Vec<PublicKey> {
        let (mut named, others): (Vec<_>, Vec<_>) = held
            .iter()
            .cloned()
            .partition(|key| file_of(files, key).is_some());
        if !self.server.identities_only {
            named.extend(others);
        }
        named
    }

    async fn encrypted_keys(
        &mut self,
        files: &[KeyFile],
        tries: &mut Tries,
    ) -> Result<Option<UsedLogin>, SshError> {
        let mut wrong_passphrase = None;
        for file in files.iter().filter(|file| file.is_encrypted()) {
            let already = file.public.as_ref().is_some_and(|key| tries.tried(key));
            if tries.spent() || already {
                continue;
            }
            let Some(secret) = self.secret else {
                let needed = SecretKind::Passphrase(file.path.clone());
                return Err(SshError::SecretRequired(needed));
            };
            let Some(key) = keys::decrypt(file, secret).await else {
                wrong_passphrase = Some(file.path.clone());
                continue;
            };
            if self.try_key(key, tries).await? {
                return Ok(Some(UsedLogin::KeyFile(file.path.clone())));
            }
        }
        if let Some(file) = wrong_passphrase {
            return Err(SshError::LoginRefused(LoginProblem::WrongPassphrase(file)));
        }
        Ok(None)
    }

    async fn one_key(&mut self, path: PathBuf) -> Result<UsedLogin, SshError> {
        let unusable = |detail: &str| SshError::KeyFile {
            path: path.clone(),
            detail: detail.to_string(),
        };
        let file = keys::read(&path)?.ok_or_else(|| unusable("there is no such file"))?;
        let mut tries = Tries::default();
        if let Some(public) = &file.public
            && let Some((mut agent, held)) =
                agent::connect(self.environment, &self.server.agent).await
            && held.iter().any(|key| key.key_data() == public.key_data())
        {
            match self.sign_with_agent(&mut agent, public).await? {
                Some(true) => {
                    return Ok(UsedLogin::Agent {
                        file: Some(path.clone()),
                    });
                }
                Some(false) => {
                    return Err(SshError::LoginRefused(LoginProblem::KeysRejected));
                }
                // @NOTE: the agent would not sign; the file may still.
                None => {}
            }
        }
        let key = match (&file.ready, file.is_encrypted(), self.secret) {
            (Some(key), ..) => key.clone(),
            (None, true, Some(secret)) => keys::decrypt(&file, secret).await.ok_or_else(|| {
                SshError::LoginRefused(LoginProblem::WrongPassphrase(path.clone()))
            })?,
            (None, true, None) => {
                let needed = SecretKind::Passphrase(path.clone());
                return Err(SshError::SecretRequired(needed));
            }
            (None, false, _) => return Err(unusable("it holds no private key")),
        };
        if self.try_key(key, &mut tries).await? {
            return Ok(UsedLogin::KeyFile(path));
        }
        Err(SshError::LoginRefused(LoginProblem::KeysRejected))
    }

    async fn try_agent(
        &mut self,
        agent: &mut Agent,
        key: &PublicKey,
        tries: &mut Tries,
    ) -> Result<bool, SshError> {
        tries.add(key);
        Ok(self.sign_with_agent(agent, key).await? == Some(true))
    }

    /// Whether the server accepted the key; `None` when the agent did not sign.
    async fn sign_with_agent(
        &mut self,
        agent: &mut Agent,
        key: &PublicKey,
    ) -> Result<Option<bool>, SshError> {
        let hash = self.hash_for(&key.algorithm()).await;
        let user = self.server.user.clone();
        let signed = self
            .handle
            .authenticate_publickey_with(user, key.clone(), hash, agent)
            .await;
        match signed {
            Ok(result) => accepted(&result).map(Some),
            Err(_) => Ok(None),
        }
    }

    async fn try_key(&mut self, key: Arc<PrivateKey>, tries: &mut Tries) -> Result<bool, SshError> {
        tries.add(key.public_key());
        let hash = self.hash_for(&key.algorithm()).await;
        let user = self.server.user.clone();
        let result = self
            .handle
            .authenticate_publickey(user, PrivateKeyWithHashAlg::new(key, hash))
            .await?;
        accepted(&result)
    }

    /// RSA signs under several names; SHA-1, the oldest, is not built in.
    async fn hash_for(&self, algorithm: &Algorithm) -> Option<HashAlg> {
        if !algorithm.clone().is_rsa() {
            return None;
        }
        match self.handle.best_supported_rsa_hash().await {
            Ok(Some(Some(hash))) => Some(hash),
            _ => Some(HashAlg::Sha512),
        }
    }
}

#[derive(Default)]
struct Tries {
    count: usize,
    keys: Vec<PublicKey>,
}

impl Tries {
    fn add(&mut self, key: &PublicKey) {
        self.count += 1;
        self.keys.push(key.clone());
    }

    fn spent(&self) -> bool {
        self.count >= MOST_KEY_TRIES
    }

    fn tried(&self, key: &PublicKey) -> bool {
        self.keys
            .iter()
            .any(|tried| tried.key_data() == key.key_data())
    }
}

fn file_of(files: &[KeyFile], key: &PublicKey) -> Option<PathBuf> {
    files
        .iter()
        .find(|file| {
            file.public
                .as_ref()
                .is_some_and(|public| public.key_data() == key.key_data())
        })
        .map(|file| file.path.clone())
}

fn require(methods: &MethodSet, method: MethodKind) -> Result<(), SshError> {
    if methods.contains(&method) {
        return Ok(());
    }
    Err(SshError::LoginRefused(LoginProblem::MethodNotAllowed))
}

/// Partial success means the server wants a second way on top of this one.
fn accepted(result: &AuthResult) -> Result<bool, SshError> {
    match result {
        AuthResult::Success => Ok(true),
        AuthResult::Failure {
            partial_success: true,
            ..
        } => Err(SshError::Unsupported(Unsupported::SecondFactor)),
        AuthResult::Failure { .. } => Ok(false),
    }
}

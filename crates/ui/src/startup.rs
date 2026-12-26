//! What went wrong before the window existed, told to the user in their language. The
//! binary finds these out; the words are the UI's.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupNotice {
    /// Passwords are only kept while the app runs (docs/PROJECT.md 5.1).
    KeychainUnavailable { reason: String },
    /// Saved connections go to a temporary file.
    NoConfigDirectory { reason: String },
}

impl StartupNotice {
    pub fn message(&self) -> String {
        match self {
            Self::KeychainUnavailable { reason } => {
                tr!("startup.keychain_unavailable", reason = reason)
            }
            Self::NoConfigDirectory { reason } => {
                tr!("startup.no_config_directory", reason = reason)
            }
        }
    }
}

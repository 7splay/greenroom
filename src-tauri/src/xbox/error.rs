use serde::Serialize;

/// Errors shown to the user. Messages never contain tokens or codes.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum Error {
    #[error("{0}")]
    Message(String),
    /// The saved session can't be renewed; the UI returns to the sign-in screen.
    #[error("{0}")]
    SignInRequired(String),
    #[error("Canceled.")]
    Canceled,
}

impl Error {
    pub fn msg(text: impl Into<String>) -> Self {
        Self::Message(text.into())
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Message(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

use serde::Serialize;

/// Errors shown to the user. Messages never contain tokens or codes.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum Error {
    #[error("{0}")]
    Message(String),
    /// Xbox couldn't be reached. Worth trying again without asking the user.
    #[error("{0}")]
    #[serde(rename = "message")]
    Network(String),
    /// The capture was deleted from Xbox. Trying again won't help.
    #[error("{0}")]
    #[serde(rename = "message")]
    Gone(String),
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
        use std::io::ErrorKind::{PermissionDenied, QuotaExceeded, ReadOnlyFilesystem, StorageFull};
        match error.kind() {
            StorageFull | QuotaExceeded => {
                Self::msg("The disk is full. Free up some space, then try again.")
            }
            PermissionDenied | ReadOnlyFilesystem => Self::msg(
                "Greenroom isn't allowed to save in this folder. Allow it in your system settings or choose another folder.",
            ),
            _ => Self::Message(error.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_sees_plain_messages() {
        for error in [Error::Network("Text.".into()), Error::Gone("Text.".into())] {
            assert_eq!(
                serde_json::to_value(error).unwrap(),
                serde_json::json!({"kind": "message", "message": "Text."})
            );
        }
    }

    #[test]
    fn a_folder_without_room_or_permission_gets_advice() {
        let text = |kind: std::io::ErrorKind| Error::from(std::io::Error::from(kind)).to_string();
        assert!(text(std::io::ErrorKind::StorageFull).starts_with("The disk is full."));
        assert!(text(std::io::ErrorKind::PermissionDenied).ends_with("or choose another folder."));
        assert_eq!(text(std::io::ErrorKind::NotFound), "entity not found");
    }
}

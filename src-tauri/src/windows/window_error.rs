use crate::persistence::DatabaseError;

#[derive(Debug, thiserror::Error)]
pub enum WindowError {
    #[error("window is not a trusted app window: {0}")]
    UntrustedWindow(String),
    #[error("window not found: {0}")]
    WindowNotFound(String),
    #[error("invalid window claim: {0}")]
    InvalidClaim(String),
    #[error("invalid window argument: {0}")]
    InvalidArgument(String),
    #[error("{0}")]
    Unauthorized(String),
    #[error("could not manage window: {0}")]
    Host(String),
    #[error(transparent)]
    Database(#[from] DatabaseError),
}

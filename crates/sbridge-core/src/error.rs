use thiserror::Error;

/// Errors produced by `sbridge-core`.
#[derive(Debug, Error)]
pub enum SBridgeError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("Protocol error: {0}")]
    Protocol(String),

    #[error("Discovery error: {0}")]
    Discovery(String),

    #[error("Authentication error: {0}")]
    Auth(String),

    #[error("Integrity check failed for {path}: expected {expected}, got {actual}")]
    IntegrityMismatch {
        path: String,
        expected: String,
        actual: String,
    },

    #[error("Transfer rejected by peer")]
    TransferRejected,
}

pub type Result<T> = std::result::Result<T, SBridgeError>;

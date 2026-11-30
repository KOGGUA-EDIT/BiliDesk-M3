use thiserror::Error;

#[derive(Debug, Error)]
pub enum BiliError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("API error ({code}): {message}")]
    Api { code: i64, message: String },
    #[error("Risk control / HTML response ({code})")]
    RiskControl { code: i64, snippet: String },
    #[error("Not logged in")]
    NotLoggedIn,
    #[error("WebSocket error: {0}")]
    WebSocket(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, BiliError>;

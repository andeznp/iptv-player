use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

/// Errors never contain passwords: every URL stored here goes through
/// `http::redact_url` first.
#[derive(Debug, Error)]
pub enum Error {
    /// The server answered, but with an HTTP error status.
    #[error("server returned HTTP {status} for {url}")]
    Status { status: u16, url: String },

    /// The server could not be reached (DNS, refused, timeout, TLS...).
    #[error("could not reach {url}: {reason}")]
    Network { url: String, reason: String },

    /// The server rejected the username or password, or the account is not active.
    #[error("login rejected: {0}")]
    Auth(String),

    /// Every configured server address failed. Each entry is (server, error).
    #[error("all servers failed:\n{}", format_failures(.0))]
    AllServersFailed(Vec<(String, Error)>),

    /// The response or file was not in the expected format.
    #[error("could not read data: {0}")]
    Parse(String),

    #[error("could not open {path}: {source}")]
    File { path: String, source: std::io::Error },

    #[error("invalid configuration: {0}")]
    Config(String),
}

impl Error {
    /// True when the server could not be reached at all (as opposed to
    /// answering with something unexpected).
    pub fn is_unreachable(&self) -> bool {
        match self {
            Error::Network { .. } => true,
            Error::AllServersFailed(list) => list.iter().all(|(_, e)| e.is_unreachable()),
            _ => false,
        }
    }
}

fn format_failures(list: &[(String, Error)]) -> String {
    list.iter()
        .map(|(s, e)| format!("  {s}: {e}"))
        .collect::<Vec<_>>()
        .join("\n")
}

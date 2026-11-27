use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid playlist URL: {0}")]
    InvalidUrl(String),
    #[error("M3U parse error: {0}")]
    M3u(String),
    #[error("HTTP error: {}", with_cause(.0))]
    Http(reqwest::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("xtream API error: {0}")]
    Xtream(String),
    #[error("EPG error: {0}")]
    Epg(String),
    /// A sync failure, written for the viewer.
    #[error("{0}")]
    Sync(String),
    /// The hub no longer knows this device, so it has to pair again.
    #[error("The Sync Hub removed this device. Pair it again.")]
    SyncRevoked,
}

pub type Result<T> = std::result::Result<T, Error>;

/// "error sending request" alone hides why, such as a reset connection or a timeout, which is
/// at the end of the chain. Those inner errors come from the socket and never hold the URL.
fn with_cause(error: &reqwest::Error) -> String {
    let mut cause: &dyn std::error::Error = error;
    while let Some(inner) = cause.source() {
        cause = inner;
    }
    let outer = error.to_string();
    let inner = cause.to_string();
    if std::ptr::eq(cause as *const _ as *const u8, error as *const _ as *const u8) || outer.contains(&inner) {
        outer
    } else {
        format!("{outer} ({inner})")
    }
}

/// Xtream URLs carry the login, and error messages reach the screen, so the URL stays out.
impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Error::Http(error.without_url())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_http_error_says_why_and_never_shows_the_login() {
        let client = reqwest::blocking::Client::new();
        let error: super::Error = client.get("http://127.0.0.1:9/x?password=secret").send().unwrap_err().into();
        let text = error.to_string();
        println!("{text}");
        assert!(text.contains("error sending request (") && !text.contains("secret"), "{text}");
    }
}

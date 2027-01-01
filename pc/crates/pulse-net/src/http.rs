//! The shared HTTP client (the original's `__pulseFetch`).
use std::time::Duration;

pub const DESKTOP_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";

/// HTTP client plus the per-service state the original keeps in module variables.
pub struct Net {
    pub client: reqwest::Client,
    pub youtube: tokio::sync::Mutex<crate::youtube::State>,
    pub soundcloud: tokio::sync::Mutex<Option<String>>,
}

impl Net {
    pub fn new() -> crate::Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .gzip(true)
            .build()?;
        Ok(Self {
            client,
            youtube: Default::default(),
            soundcloud: Default::default(),
        })
    }

    /// The JSON answer of `who` to `req`. Asked once more when the answer is cut off, isn't JSON (an
    /// error page), or says that the server is busy; an error page says so instead of "decoding".
    pub async fn json(&self, who: &str, req: reqwest::RequestBuilder) -> crate::Result<serde_json::Value> {
        let once = async |req: reqwest::RequestBuilder| -> crate::Result<serde_json::Value> {
            let r = req.send().await.map_err(|e| {
                // the innermost cause says why (no DNS answer, refused, timed out)
                let mut why: &dyn std::error::Error = &e;
                while let Some(c) = why.source() {
                    why = c;
                }
                format!("Couldn't reach {who}. Check your connection, or try mobile data ({why})")
            })?;
            let status = r.status();
            let body = r.bytes().await.map_err(|_| format!("The answer from {who} was cut off. Check your connection and try again"))?;
            match serde_json::from_slice(&body) {
                Ok(v) if status.as_u16() != 429 && !status.is_server_error() => Ok(v),
                _ => Err(match status.as_u16() {
                    429 => format!("{who} is getting too many requests from your network. Try again in a few minutes, or without a VPN"),
                    s => format!("{who} sent an error page instead of an answer ({s}). Try again in a moment"),
                }
                .into()),
            }
        };
        let again = req.try_clone();
        match (once(req).await, again) {
            (Err(_), Some(again)) => {
                tokio::time::sleep(Duration::from_millis(700)).await;
                once(again).await
            }
            (r, _) => r,
        }
    }

    pub async fn text(&self, url: &str, ua: &str) -> crate::Result<String> {
        Ok(self
            .client
            .get(url)
            .header("User-Agent", ua)
            .send()
            .await?
            .text()
            .await?)
    }
}

//! The page that an invitation links to.
//!
//! It is not served from here: a page that offers an installer, on a server
//! that must not be able to make a workstation run anything, would be a way
//! around the signatures. The server only looks whether the page is there
//! before it writes its address in a link, so that nobody receives a link
//! that leads nowhere.

use std::time::Duration;

use iroh::tls::CaTlsConfig;
use reqwest::redirect::Policy;
use reqwest::Client;

/// Someone waits for the invitation meanwhile.
const TOTAL: Duration = Duration::from_secs(5);
/// Far more than the page weighs. The rest is not read.
const MAX_BYTES: usize = 64 * 1024;
/// In the page, so that another one at the same address is not taken for it
/// (`ui/src/invite/index.html`).
const SIGN: &[u8] = b"name=\"banc-invitation\"";

pub struct InvitePage {
    address: String,
    tls: CaTlsConfig,
}

impl InvitePage {
    pub fn new(address: String) -> Self {
        Self {
            address,
            // The image of the server has no authorities of its own.
            tls: CaTlsConfig::embedded(),
        }
    }

    /// The address of the page, if it answers now. The request says nothing
    /// of the invitation nor of the server.
    pub async fn found(&self) -> Option<&str> {
        match tokio::time::timeout(TOTAL, self.look()).await {
            Ok(Ok(true)) => Some(&self.address),
            Ok(Ok(false)) => {
                self.report("another page, or none");
                None
            }
            Ok(Err(error)) => {
                self.report(&error.to_string());
                None
            }
            Err(_) => {
                self.report("no answer in time");
                None
            }
        }
    }

    fn report(&self, why: &str) {
        tracing::warn!(name: "invite_page_missing", page = self.address, "the page of the invitations does not answer: {why}");
    }

    async fn look(&self) -> anyhow::Result<bool> {
        let tls = self.tls.client_config(iroh::tls::default_provider())?;
        let client = Client::builder()
            .tls_backend_preconfigured(tls)
            .redirect(Policy::limited(3))
            .no_proxy()
            .user_agent("Banc")
            .build()?;
        let mut response = client.get(&self.address).send().await?;
        if !response.status().is_success() {
            return Ok(false);
        }
        let mut page = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            page.extend_from_slice(&chunk);
            if page.len() > MAX_BYTES {
                break;
            }
        }
        Ok(page.windows(SIGN.len()).any(|part| part == SIGN))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use axum::routing::get;
    use axum::Router;

    use super::*;

    /// A host with the real page, another one, and nothing elsewhere.
    async fn host() -> String {
        const PAGE: &str = include_str!("../../../ui/src/invite/index.html");
        let app = Router::new()
            .route("/Banc/", get(|| async { PAGE }))
            .route("/other/", get(|| async { "<p>Hello</p>" }))
            .route("/gone/", get(|| async { (StatusCode::NOT_FOUND, PAGE) }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn only_the_page_itself_is_found() {
        let host = host().await;
        for (path, there) in [
            ("/Banc/", true),
            ("/other/", false),
            ("/gone/", false),
            ("/nothing/", false),
        ] {
            let page = InvitePage::new(format!("{host}{path}"));
            assert_eq!(page.found().await.is_some(), there, "{path}");
        }
        // Nobody listens there.
        let page = InvitePage::new("http://127.0.0.1:1/".to_owned());
        assert_eq!(page.found().await, None);
    }
}

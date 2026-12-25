//! Async Nervboard HTTP and page sync client. Run requests on a Tokio runtime.

mod api;
mod board;
mod socket;

use std::{fmt, sync::Arc, time::Duration};

use anyhow::{Context, Result, anyhow, bail, ensure};
use nerveboard_core::ApiError;
use reqwest::{Method, RequestBuilder, Response, StatusCode, Url, redirect};
use serde::{Serialize, de::DeserializeOwned};

pub use socket::PageSocket;

const API_PATH: &str = "/api/v1";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Clones share a connection pool. API errors can be downcast to [`ApiError`].
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    server: Arc<str>,
    token: Option<Arc<str>>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Accepts an HTTP(S) server base URL with an optional proxy path and `/api/v1` suffix.
    /// Both API requests and WebSocket upgrades use the same server and path prefix.
    pub fn new(base_url: &str) -> Result<Self> {
        let url = Url::parse(base_url.trim()).context("Invalid Nervboard server URL")?;
        ensure!(
            matches!(url.scheme(), "http" | "https") && url.has_host(),
            "Expected an HTTP or HTTPS server URL"
        );
        ensure!(
            url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "Server URL must not include credentials, a query or a fragment"
        );
        let path = url.path().trim_end_matches('/');
        let prefix = path
            .strip_suffix(API_PATH)
            .unwrap_or(path)
            .trim_end_matches('/');
        let http = reqwest::Client::builder()
            .tls_backend_rustls()
            .http1_only()
            .redirect(redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()?;
        Ok(Self {
            http,
            server: format!("{}://{}{prefix}", url.scheme(), url.authority()).into(),
            token: None,
        })
    }

    /// Normalized server base URL including the proxy prefix, without the API suffix.
    /// Use this value as the server key of the signed-in user's outbox.
    pub fn server_url(&self) -> &str {
        &self.server
    }

    /// Only clones of the same login may share pending UI operations.
    pub fn same_session(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.server, &other.server)
            && match (&self.token, &other.token) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }

    /// Probe the public health endpoint without attaching the session token.
    pub async fn health(&self) -> Result<()> {
        let response = self
            .http
            .get(format!("{}/health", self.server))
            .send()
            .await?;
        ensure!(response.status().is_success(), "Health check failed");
        let body: serde_json::Value = response.json().await?;
        ensure!(body["status"] == "ok", "Unexpected health response");
        Ok(())
    }

    /// Returns a separate session, leaving the original client available for login.
    #[must_use]
    pub fn with_token(&self, token: &str) -> Self {
        Self {
            token: Some(token.into()),
            ..self.clone()
        }
    }

    fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        let mut request = self
            .http
            .request(method, format!("{}{API_PATH}{path}", self.server));
        if let Some(token) = &self.token {
            ensure!(
                !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic()),
                "Invalid session token"
            );
            request = request.bearer_auth(token);
        }
        Ok(request)
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response> {
        let response = request.send().await?;
        let status = response.status();
        if status.is_success() || status == StatusCode::SWITCHING_PROTOCOLS {
            return Ok(response);
        }
        // Never display an arbitrary response body (e.g. an HTML proxy error).
        if let Ok(mut error) = response.json::<ApiError>().await {
            redact(&mut error, self.token.as_deref());
            return Err(error.into());
        }
        bail!("HTTP {status}")
    }

    async fn json<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T> {
        let response = self.send(request).await?;
        let status = response.status();
        let body = response.bytes().await?;
        serde_json::from_slice(&body).map_err(|e| {
            anyhow!(
                "Invalid Nervboard response (HTTP {status}, line {}, column {})",
                e.line(),
                e.column()
            )
        })
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.json(self.request(Method::GET, path)?).await
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.json(self.request(Method::POST, path)?.json(body))
            .await
    }

    async fn patch<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.json(self.request(Method::PATCH, path)?.json(body))
            .await
    }

    async fn no_content(&self, method: Method, path: &str) -> Result<()> {
        let status = self.send(self.request(method, path)?).await?.status();
        ensure!(
            status == StatusCode::NO_CONTENT,
            "Expected HTTP 204, received {status}"
        );
        Ok(())
    }
}

fn redact(error: &mut ApiError, token: Option<&str>) {
    if let Some(token) = token {
        error.code = error.code.replace(token, "[redacted]");
        error.message = error.message.replace(token, "[redacted]");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_suffix_is_matched_only_in_the_path() -> Result<()> {
        for address in ["https://api/v1/", " https://API:443/v1/api/v1/ "] {
            let client = Client::new(address)?.with_token("session");
            assert_eq!(client.server_url(), "https://api/v1");
            let request = client.request(Method::GET, "/me")?.build()?;
            assert_eq!(request.url().as_str(), "https://api/v1/api/v1/me");
        }
        Ok(())
    }
}

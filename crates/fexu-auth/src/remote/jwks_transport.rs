//! Credential-free JWKS retrieval from a deployment-pinned HTTPS endpoint.

use super::config::checked_url;
use super::connection_plan::ConnectionPlan;
use super::jwks::Jwks;
use super::tls;
use super::token_transport::request_json;
use crate::config::Environment;
use crate::error::AuthError;
use axum::body::Bytes;
use http_body_util::Full;
use hyper::{header, Request};
use tokio::io::{AsyncRead, AsyncWrite};
use url::Url;

#[allow(dead_code)]
pub(super) struct JwksEndpoint(Url);

impl std::fmt::Debug for JwksEndpoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("JwksEndpoint([redacted])")
    }
}

#[allow(dead_code)]
impl JwksEndpoint {
    // Only deployment configuration may supply this URL, never a token header.
    pub(super) fn new(value: &str) -> Result<Self, AuthError> {
        checked_url(value, Environment::Production, true)?;
        let url = Url::parse(value).map_err(|_| AuthError::InvalidCredentials)?;
        Ok(Self(url))
    }

    pub(super) async fn fetch(&self) -> Result<Jwks, AuthError> {
        #[cfg(test)]
        if let Some(io) = super::mock_provider::connect(self.0.as_str()) {
            return fetch_http(io, &self.0).await;
        }
        let plan = ConnectionPlan::resolve(self.0.as_str()).await?;
        let stream = tls::connect(&plan).await?;
        fetch_http(stream, plan.endpoint()).await
    }
}

fn get(endpoint: &Url) -> Result<Request<Full<Bytes>>, AuthError> {
    let authority = &endpoint[url::Position::BeforeHost..url::Position::AfterPort];
    Request::get(endpoint.path())
        .header(header::HOST, authority)
        .header(header::ACCEPT, "application/jwk-set+json, application/json")
        .header(header::CONNECTION, "close")
        .body(Full::new(Bytes::new()))
        .map_err(|_| AuthError::InvalidCredentials)
}

async fn fetch_http<I>(io: I, endpoint: &Url) -> Result<Jwks, AuthError>
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let request = get(endpoint)?;
    let body = request_json(io, request, true).await?;
    Jwks::parse(&body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn endpoint_and_request_are_credential_free() {
        let endpoint = JwksEndpoint::new("https://identity.example.test:8443/keys").unwrap();
        let request = get(&endpoint.0).unwrap();
        assert_eq!(request.method(), hyper::Method::GET);
        assert_eq!(request.uri().path(), "/keys");
        assert_eq!(
            request.headers()[header::HOST],
            "identity.example.test:8443"
        );
        assert!(!request.headers().contains_key(header::AUTHORIZATION));
        assert!(!request.headers().contains_key(header::COOKIE));
        for url in [
            "http://identity.example.test/keys",
            "https://127.0.0.1/keys",
            "https://user@identity.example.test/keys",
            "https://identity.example.test/keys?secret=x",
            "https://identity.example.test/keys#fragment",
        ] {
            assert!(JwksEndpoint::new(url).is_err());
        }
    }

    async fn mock_response(response: Vec<u8>) -> Result<Jwks, AuthError> {
        let (client, mut server) = tokio::io::duplex(8192);
        let task = tokio::spawn(async move {
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                server.read_exact(&mut byte).await.unwrap();
                request.push(byte[0]);
                assert!(request.len() < 8192);
            }
            let headers = String::from_utf8(request).unwrap().to_ascii_lowercase();
            assert!(headers.starts_with("get /keys http/1.1\r\n"));
            assert!(headers.contains("host: identity.example.test:8443\r\n"));
            assert!(!headers.contains("authorization:"));
            assert!(!headers.contains("cookie:"));
            let _ = server.write_all(&response).await;
        });
        let endpoint = Url::parse("https://identity.example.test:8443/keys").unwrap();
        let result = fetch_http(client, &endpoint).await;
        task.await.unwrap();
        result
    }

    fn response(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        response
    }

    #[tokio::test]
    async fn accepts_only_bounded_successful_jwks() {
        let body = br#"{"keys":[{"kty":"RSA","kid":"fixture"}]}"#;
        for content_type in ["application/json", "application/jwk-set+json"] {
            assert!(mock_response(response("200 OK", content_type, body))
                .await
                .is_ok());
        }
        for (status, content_type) in [
            ("302 Found", "application/json"),
            ("400 Bad Request", "application/json"),
            ("200 OK", "text/html"),
        ] {
            assert!(mock_response(response(status, content_type, body))
                .await
                .is_err());
        }
        assert!(mock_response(response("200 OK", "application/json", b"{}"))
            .await
            .is_err());
        let oversized = vec![b' '; 64 * 1024 + 1];
        assert!(
            mock_response(response("200 OK", "application/json", &oversized))
                .await
                .is_err()
        );
    }
}

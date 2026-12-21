//! One private token exchange; the returned identity is still unverified.

use super::connection_plan::ConnectionPlan;
use super::tls;
use super::token_request::TokenRequest;
use super::token_response::UnverifiedIdToken;
use super::transaction::PendingAuthorization;
use crate::error::AuthError;
use axum::body::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{header, Request};
use hyper_util::rt::TokioIo;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use url::Url;

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

#[allow(dead_code)]
pub(super) struct ExchangeResult<P = PendingAuthorization> {
    pub(super) token: UnverifiedIdToken,
    pub(super) pending: P,
}

// Dropping the exchange (including cancellation) must not leave the HTTP
// connection driver running with credentials or unread response bytes.
struct Driver(tokio::task::JoinHandle<()>);

impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn post(endpoint: &Url, body: Bytes) -> Result<Request<Full<Bytes>>, AuthError> {
    let authority = &endpoint[url::Position::BeforeHost..url::Position::AfterPort];
    Request::post(endpoint.path())
        .header(header::HOST, authority)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ACCEPT, "application/json")
        .header(header::CONNECTION, "close")
        .body(Full::new(body))
        .map_err(|_| AuthError::InvalidCredentials)
}

pub(super) async fn exchange_http<I>(
    io: I,
    endpoint: &Url,
    body: Bytes,
) -> Result<UnverifiedIdToken, AuthError>
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let request = post(endpoint, body)?;
    let bytes = request_json(io, request, false).await?;
    UnverifiedIdToken::parse(200, &bytes)
}

// Shared bounded response handling for token POST and credential-free JWKS GET.
pub(super) async fn request_json<I>(
    io: I,
    request: Request<Full<Bytes>>,
    jwks: bool,
) -> Result<Bytes, AuthError>
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    tokio::time::timeout(HTTP_TIMEOUT, async {
        let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
            .max_buf_size(32 * 1024)
            .handshake(TokioIo::new(io))
            .await
            .map_err(|_| AuthError::InvalidCredentials)?;
        let _driver = Driver(tokio::spawn(async move {
            let _ = connection.await;
        }));
        let response = sender
            .send_request(request)
            .await
            .map_err(|_| AuthError::InvalidCredentials)?;
        if response.status() != hyper::StatusCode::OK {
            return Err(AuthError::InvalidCredentials);
        }
        let content_types = response.headers().get_all(header::CONTENT_TYPE);
        let mut types = content_types.iter();
        let content_type = types
            .next()
            .and_then(|value| value.to_str().ok())
            .ok_or(AuthError::InvalidCredentials)?;
        let accepted = content_type.split(';').next().is_some_and(|value| {
            let value = value.trim();
            value.eq_ignore_ascii_case("application/json")
                || (jwks && value.eq_ignore_ascii_case("application/jwk-set+json"))
        });
        if types.next().is_some() || !accepted {
            return Err(AuthError::InvalidCredentials);
        }
        let body = Limited::new(response.into_body(), MAX_RESPONSE_BYTES)
            .collect()
            .await
            .map_err(|_| AuthError::InvalidCredentials)?
            .to_bytes();
        Ok(body)
    })
    .await
    .map_err(|_| AuthError::InvalidCredentials)?
}

#[allow(dead_code)]
pub(super) async fn exchange<P>(request: TokenRequest<P>) -> Result<ExchangeResult<P>, AuthError> {
    #[cfg(test)]
    if let Some(io) = super::mock_provider::connect(request.endpoint()) {
        let endpoint = Url::parse(request.endpoint()).map_err(|_| AuthError::InvalidCredentials)?;
        return exchange_on(io, &endpoint, request).await;
    }
    let plan = ConnectionPlan::resolve(request.endpoint()).await?;
    let stream = tls::connect(&plan).await?;
    exchange_on(stream, plan.endpoint(), request).await
}

async fn exchange_on<I, P>(
    stream: I,
    endpoint: &Url,
    request: TokenRequest<P>,
) -> Result<ExchangeResult<P>, AuthError>
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let token = exchange_http(
        stream,
        endpoint,
        Bytes::copy_from_slice(request.body().as_bytes()),
    )
    .await?;
    Ok(ExchangeResult {
        token,
        pending: request.into_pending(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn mock_response(response: Vec<u8>) -> Result<UnverifiedIdToken, AuthError> {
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
            assert!(headers.starts_with("post /token http/1.1\r\n"));
            assert!(headers.contains("host: identity.example.test:8443\r\n"));
            assert!(headers.contains("content-type: application/x-www-form-urlencoded\r\n"));
            let mut body = [0; 6];
            server.read_exact(&mut body).await.unwrap();
            assert_eq!(&body, b"code=x");
            let _ = server.write_all(&response).await;
        });
        let endpoint = Url::parse("https://identity.example.test:8443/token").unwrap();
        let result = exchange_http(client, &endpoint, Bytes::from_static(b"code=x")).await;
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
    async fn accepts_only_bounded_successful_json() {
        let body = br#"{"id_token":"a.b.c","access_token":"access","token_type":"Bearer"}"#;
        let token = mock_response(response("200 OK", "application/json", body))
            .await
            .unwrap();
        assert_eq!(token.as_str(), "a.b.c");
        for (status, content_type) in [
            ("302 Found", "application/json"),
            ("400 Bad Request", "application/json"),
            ("200 OK", "text/html"),
        ] {
            assert!(mock_response(response(status, content_type, body))
                .await
                .is_err());
        }
        let oversized = vec![b' '; MAX_RESPONSE_BYTES + 1];
        assert!(
            mock_response(response("200 OK", "application/json", &oversized))
                .await
                .is_err()
        );
    }
}

//! Private discovery retrieval and metadata admission; no login.

use super::authorization::AuthorizationEndpoint;
use super::config::ProviderConfig;
use super::connection_plan::ConnectionPlan;
use super::id_token::Algorithm;
use super::jwks_transport::JwksEndpoint;
use super::tls;
use super::token_request::TokenEndpoint;
use super::token_transport::request_json;
use crate::error::AuthError;
use axum::body::Bytes;
use http_body_util::Full;
use hyper::{header, Request};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncWrite};
use url::Url;

const MAX_DOCUMENT_BYTES: usize = 64 * 1024;
const MAX_VALUES: usize = 32;

#[derive(Deserialize)]
struct Metadata {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    response_types_supported: Vec<String>,
    grant_types_supported: Vec<String>,
    code_challenge_methods_supported: Vec<String>,
    token_endpoint_auth_methods_supported: Vec<String>,
    id_token_signing_alg_values_supported: Vec<String>,
}

#[allow(dead_code)]
pub(super) struct Discovery {
    pub(super) authorization: AuthorizationEndpoint,
    pub(super) token: TokenEndpoint,
    pub(super) jwks: JwksEndpoint,
    pub(super) algorithms: Vec<Algorithm>,
}

impl std::fmt::Debug for Discovery {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Discovery([redacted])")
    }
}

fn contains(values: &[String], required: &str) -> bool {
    values.len() <= MAX_VALUES && values.iter().any(|value| value == required)
}

fn same_origin(issuer: &Url, endpoint: &str) -> Result<(), AuthError> {
    let endpoint = Url::parse(endpoint).map_err(|_| AuthError::InvalidCredentials)?;
    if issuer.origin() != endpoint.origin() {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(())
}

fn discovery_url(config: &ProviderConfig) -> Result<Url, AuthError> {
    let issuer = config.issuer();
    let base = issuer.strip_suffix('/').unwrap_or(issuer);
    let value = format!("{base}/.well-known/openid-configuration");
    super::config::checked_url(&value, crate::config::Environment::Production, true)?;
    Url::parse(&value).map_err(|_| AuthError::InvalidCredentials)
}

async fn fetch_http<I>(
    io: I,
    endpoint: &Url,
    config: &ProviderConfig,
) -> Result<Discovery, AuthError>
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let authority = &endpoint[url::Position::BeforeHost..url::Position::AfterPort];
    let request = Request::get(endpoint.path())
        .header(header::HOST, authority)
        .header(header::ACCEPT, "application/json")
        .header(header::CONNECTION, "close")
        .body(Full::new(Bytes::new()))
        .map_err(|_| AuthError::InvalidCredentials)?;
    let body = request_json(io, request, false).await?;
    Discovery::parse(config, &body)
}

#[allow(dead_code)]
impl Discovery {
    pub(super) async fn fetch(config: &ProviderConfig) -> Result<Self, AuthError> {
        let endpoint = discovery_url(config)?;
        #[cfg(test)]
        if let Some(io) = super::mock_provider::connect(endpoint.as_str()) {
            return fetch_http(io, &endpoint, config).await;
        }
        let plan = ConnectionPlan::resolve(endpoint.as_str()).await?;
        let stream = tls::connect(&plan).await?;
        fetch_http(stream, plan.endpoint(), config).await
    }

    // The caller must supply metadata fetched from the configured issuer.
    pub(super) fn parse(config: &ProviderConfig, body: &[u8]) -> Result<Self, AuthError> {
        if body.len() > MAX_DOCUMENT_BYTES
            || body.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{')
        {
            return Err(AuthError::InvalidCredentials);
        }
        let metadata: Metadata =
            serde_json::from_slice(body).map_err(|_| AuthError::InvalidCredentials)?;
        if metadata.issuer != config.issuer()
            || !contains(&metadata.response_types_supported, "code")
            || !contains(&metadata.grant_types_supported, "authorization_code")
            || !contains(&metadata.code_challenge_methods_supported, "S256")
            || !contains(&metadata.token_endpoint_auth_methods_supported, "none")
        {
            return Err(AuthError::InvalidCredentials);
        }
        let issuer = Url::parse(config.issuer()).map_err(|_| AuthError::InvalidCredentials)?;
        for endpoint in [
            &metadata.authorization_endpoint,
            &metadata.token_endpoint,
            &metadata.jwks_uri,
        ] {
            same_origin(&issuer, endpoint)?;
        }
        let mut algorithms = Vec::new();
        for (name, algorithm) in [("RS256", Algorithm::RS256), ("ES256", Algorithm::ES256)] {
            if contains(&metadata.id_token_signing_alg_values_supported, name) {
                algorithms.push(algorithm);
            }
        }
        if algorithms.is_empty() {
            return Err(AuthError::InvalidCredentials);
        }
        Ok(Self {
            authorization: AuthorizationEndpoint::pinned(&metadata.authorization_endpoint)?,
            token: TokenEndpoint::pinned(&metadata.token_endpoint)?,
            jwks: JwksEndpoint::new(&metadata.jwks_uri)?,
            algorithms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Environment;
    use serde_json::{json, Value};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn config() -> ProviderConfig {
        ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test/tenant",
            "client",
            "https://app.example.test/callback",
        )
        .unwrap()
    }

    fn metadata() -> Value {
        json!({
            "issuer": "https://identity.example.test/tenant",
            "authorization_endpoint": "https://identity.example.test/authorize",
            "token_endpoint": "https://identity.example.test/token",
            "jwks_uri": "https://identity.example.test/keys",
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "id_token_signing_alg_values_supported": ["RS256", "ES256", "HS256"]
        })
    }

    #[test]
    fn exact_issuer_and_supported_algorithms_are_required() {
        let config = config();
        let body = metadata().to_string();
        let discovery = Discovery::parse(&config, body.as_bytes()).unwrap();
        assert_eq!(discovery.algorithms.len(), 2);
        assert!(discovery.algorithms.contains(&Algorithm::RS256));
        assert!(discovery.algorithms.contains(&Algorithm::ES256));
        assert_eq!(format!("{discovery:?}"), "Discovery([redacted])");
    }

    #[test]
    fn rejects_incompatible_or_untrusted_metadata() {
        let config = config();
        for (field, value) in [
            ("issuer", json!("https://identity.example.test/tenant/")),
            ("token_endpoint", json!("https://other.example.test/token")),
            ("jwks_uri", json!("http://identity.example.test/keys")),
            ("jwks_uri", json!("https://identity.example.test:8443/keys")),
            ("jwks_uri", json!("https://identity.example.test/keys?x=1")),
            ("response_types_supported", json!(["token"])),
            ("grant_types_supported", json!(["implicit"])),
            ("code_challenge_methods_supported", json!(["plain"])),
            (
                "token_endpoint_auth_methods_supported",
                json!(["client_secret_basic"]),
            ),
            (
                "id_token_signing_alg_values_supported",
                json!(["none", "HS256"]),
            ),
        ] {
            let mut invalid = metadata();
            invalid[field] = value;
            let body = invalid.to_string();
            assert!(Discovery::parse(&config, body.as_bytes()).is_err());
        }
    }

    #[test]
    fn malformed_and_oversized_documents_fail_closed() {
        let config = config();
        for body in [
            b"[]".as_slice(),
            b"{}",
            b"{\"issuer\":\"a\",\"issuer\":\"b\"}",
        ] {
            assert!(Discovery::parse(&config, body).is_err());
        }
        let body = vec![b' '; MAX_DOCUMENT_BYTES + 1];
        assert!(Discovery::parse(&config, &body).is_err());
        let mut duplicate = metadata().to_string();
        duplicate.pop();
        duplicate.push_str(",\"issuer\":\"https://identity.example.test/tenant\"}");
        assert!(Discovery::parse(&config, duplicate.as_bytes()).is_err());
    }

    #[test]
    fn discovery_path_is_derived_only_from_configured_issuer() {
        for (issuer, expected) in [
            (
                "https://identity.example.test",
                "/.well-known/openid-configuration",
            ),
            (
                "https://identity.example.test/tenant",
                "/tenant/.well-known/openid-configuration",
            ),
            (
                "https://identity.example.test/tenant/",
                "/tenant/.well-known/openid-configuration",
            ),
        ] {
            let config = ProviderConfig::new(
                Environment::Production,
                issuer,
                "client",
                "https://app.example.test/callback",
            )
            .unwrap();
            let url = discovery_url(&config).unwrap();
            assert_eq!(url.path(), expected);
            assert_eq!(url.host_str(), Some("identity.example.test"));
            assert!(url.query().is_none());
        }
    }

    async fn mock_response(status: &str, media: &str, body: &str) -> Result<Discovery, AuthError> {
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {media}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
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
            let request_line = "get /tenant/.well-known/openid-configuration http/1.1\r\n";
            assert!(headers.starts_with(request_line));
            assert!(headers.contains("host: identity.example.test\r\n"));
            assert!(!headers.contains("authorization:"));
            assert!(!headers.contains("cookie:"));
            let _ = server.write_all(response.as_bytes()).await;
        });
        let config = config();
        let endpoint = discovery_url(&config).unwrap();
        let result = fetch_http(client, &endpoint, &config).await;
        task.await.unwrap();
        result
    }

    #[tokio::test]
    async fn discovery_http_rejects_untrusted_responses() {
        let body = metadata().to_string();
        let result = mock_response("200 OK", "application/json", &body).await;
        assert!(result.is_ok());
        for (status, media) in [
            ("302 Found", "application/json"),
            ("200 OK", "application/jwk-set+json"),
            ("200 OK", "text/html"),
        ] {
            let result = mock_response(status, media, &body).await;
            assert!(result.is_err());
        }
        let mut wrong = metadata();
        wrong["issuer"] = json!("https://other.example.test");
        let result = mock_response("200 OK", "application/json", &wrong.to_string()).await;
        assert!(result.is_err());
        let oversized = " ".repeat(MAX_DOCUMENT_BYTES + 1);
        let result = mock_response("200 OK", "application/json", &oversized).await;
        assert!(result.is_err());
    }
}

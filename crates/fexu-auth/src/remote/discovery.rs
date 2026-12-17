//! Private discovery metadata admission; no network access or login.

use super::authorization::AuthorizationEndpoint;
use super::config::ProviderConfig;
use super::id_token::Algorithm;
use super::jwks_transport::JwksEndpoint;
use super::token_request::TokenEndpoint;
use crate::error::AuthError;
use serde::Deserialize;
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

#[allow(dead_code)]
impl Discovery {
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
}

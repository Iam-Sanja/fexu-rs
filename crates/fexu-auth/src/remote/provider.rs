//! Internal public-client provider composition; no account or session acceptance.

use super::authorization::{self, AuthorizationEndpoint, AuthorizationRedirect};
use super::callback;
use super::claims::ValidatedClaims;
use super::config::ProviderConfig;
use super::discovery::Discovery;
use super::id_token::{Algorithm, ParsedJws};
use super::jwks_cache::JwksCache;
use super::token_request::{TokenEndpoint, TokenRequest};
use super::token_transport::{self, ExchangeResult};
use crate::error::AuthError;
use crate::service::{unix_now, AuthService};
use axum::http::{HeaderMap, Method};
use std::time::Duration;
use tokio::sync::Mutex;
use uuid::Uuid;

const CALLBACK_TIMEOUT: Duration = Duration::from_secs(60);
const CACHE_LOCK_TIMEOUT: Duration = Duration::from_secs(25);

#[allow(dead_code)]
pub(super) struct Provider {
    config: ProviderConfig,
    authorization: AuthorizationEndpoint,
    token: TokenEndpoint,
    algorithms: Vec<Algorithm>,
    cache: Mutex<JwksCache>,
}

// This result is deliberately not a local authentication result.
#[allow(dead_code)]
pub(super) struct CallbackClaims {
    pub(super) claims: ValidatedClaims,
    pub(super) anonymous_session_id: Uuid,
}

impl std::fmt::Debug for Provider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Provider([redacted])")
    }
}

impl std::fmt::Debug for CallbackClaims {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CallbackClaims([redacted])")
    }
}

#[allow(dead_code)]
impl Provider {
    pub(super) async fn discover(config: ProviderConfig) -> Result<Self, AuthError> {
        let discovery = Discovery::fetch(&config).await?;
        Ok(Self::from_discovery(config, discovery))
    }

    fn from_discovery(config: ProviderConfig, discovery: Discovery) -> Self {
        Self {
            config,
            authorization: discovery.authorization,
            token: discovery.token,
            algorithms: discovery.algorithms,
            cache: Mutex::new(JwksCache::new(discovery.jwks)),
        }
    }

    pub(super) async fn start(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        csrf: &str,
    ) -> Result<AuthorizationRedirect, AuthError> {
        authorization::start(
            auth,
            &self.config,
            &self.authorization,
            headers,
            method,
            csrf,
        )
        .await
    }

    pub(super) async fn callback(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        query: &str,
    ) -> Result<CallbackClaims, AuthError> {
        tokio::time::timeout(CALLBACK_TIMEOUT, async {
            let input = callback::prepare_query(auth, &self.config, headers, method, query).await?;
            let request = TokenRequest::prepare(&self.config, &self.token, input)?;
            let result = token_transport::exchange(request).await?;
            self.validate(result).await
        })
        .await
        .map_err(|_| AuthError::InvalidCredentials)?
    }

    async fn validate(&self, result: ExchangeResult) -> Result<CallbackClaims, AuthError> {
        let pending = result.pending;
        if pending.issuer != self.config.issuer()
            || pending.client_id != self.config.client_id()
            || pending.redirect_uri != self.config.redirect_uri()
        {
            return Err(AuthError::InvalidCredentials);
        }
        let token = ParsedJws::parse(&result.token, &self.algorithms)?;
        let verified = {
            let mut cache = tokio::time::timeout(CACHE_LOCK_TIMEOUT, self.cache.lock())
                .await
                .map_err(|_| AuthError::InvalidCredentials)?;
            cache.verify(&token).await?
        };
        let claims = ValidatedClaims::validate(&verified, &pending, unix_now()?)?;
        Ok(CallbackClaims {
            claims,
            anonymous_session_id: pending.session_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Environment;
    use crate::remote::token_response::UnverifiedIdToken;
    use crate::remote::transaction::AuthorizationMaterial;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use serde_json::json;

    fn config(client: &str) -> ProviderConfig {
        ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test",
            client,
            "https://app.example.test/callback",
        )
        .unwrap()
    }

    fn provider() -> Provider {
        let config = config("client");
        let body = json!({
            "issuer": config.issuer(),
            "authorization_endpoint": "https://identity.example.test/authorize",
            "token_endpoint": "https://identity.example.test/token",
            "jwks_uri": "https://identity.example.test/keys",
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "id_token_signing_alg_values_supported": ["ES256"]
        });
        let discovery = Discovery::parse(&config, body.to_string().as_bytes()).unwrap();
        Provider::from_discovery(config, discovery)
    }

    fn exchange_result(client: &str, alg: &str) -> ExchangeResult {
        let material =
            AuthorizationMaterial::generate(&config(client), Uuid::new_v4(), 100).unwrap();
        let header = URL_SAFE_NO_PAD.encode(json!({"alg": alg, "kid": "test"}).to_string());
        let response = json!({
            "id_token": format!("{header}.e30.AA"),
            "access_token": "fixture",
            "token_type": "Bearer"
        });
        ExchangeResult {
            token: UnverifiedIdToken::parse(200, response.to_string().as_bytes()).unwrap(),
            pending: material.into_pending(),
        }
    }

    #[tokio::test]
    async fn rejects_foreign_transactions_and_unadvertised_algorithms_before_cache() {
        let provider = provider();
        // Hold the lock: neither rejection may wait for cache access or network.
        let _guard = provider.cache.lock().await;
        for result in [
            exchange_result("other", "ES256"),
            exchange_result("client", "RS256"),
        ] {
            let rejected = tokio::time::timeout(Duration::from_secs(1), provider.validate(result))
                .await
                .unwrap();
            assert!(rejected.is_err());
        }
        assert_eq!(format!("{provider:?}"), "Provider([redacted])");
    }
}

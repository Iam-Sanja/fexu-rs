//! Internal public-client provider composition; no account or session acceptance.

use super::authorization::{self, AuthorizationEndpoint, AuthorizationRedirect, LinkCredentials};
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

    pub(super) async fn start_link(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        csrf: &str,
        credentials: LinkCredentials<'_>,
    ) -> Result<AuthorizationRedirect, AuthError> {
        authorization::start_link(
            auth,
            &self.config,
            &self.authorization,
            headers,
            method,
            csrf,
            credentials,
        )
        .await
    }

    pub(super) async fn prepare_link_callback(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        query: &str,
    ) -> Result<callback::LinkExchangeInput, AuthError> {
        callback::prepare_link_query(auth, &self.config, headers, method, query).await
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
    use crate::remote::jwks::Jwks;
    use crate::remote::token_response::UnverifiedIdToken;
    use crate::remote::transaction::AuthorizationMaterial;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use ring::rand::SystemRandom;
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
    use serde_json::{json, Value};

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

    fn signing_key(rng: &SystemRandom) -> EcdsaKeyPair {
        let alg = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let bytes = EcdsaKeyPair::generate_pkcs8(alg, rng).unwrap();
        EcdsaKeyPair::from_pkcs8(alg, bytes.as_ref(), rng).unwrap()
    }

    fn jwks(key: &EcdsaKeyPair) -> Jwks {
        let point = key.public_key().as_ref();
        let body = json!({
            "keys": [{
                "kid": "test",
                "kty": "EC",
                "alg": "ES256",
                "crv": "P-256",
                "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
                "y": URL_SAFE_NO_PAD.encode(&point[33..65])
            }]
        });
        Jwks::parse(body.to_string().as_bytes()).unwrap()
    }

    fn signed_result(
        key: &EcdsaKeyPair,
        rng: &SystemRandom,
        change: impl FnOnce(&mut Value),
        tamper: bool,
    ) -> ExchangeResult {
        let now = unix_now().unwrap();
        let material =
            AuthorizationMaterial::generate(&config("client"), Uuid::new_v4(), now).unwrap();
        let mut claims = json!({
            "iss": config("client").issuer(),
            "aud": "client",
            "iat": now,
            "exp": now + 300,
            "nonce": material.nonce(),
            "sub": "fixture-subject"
        });
        change(&mut claims);
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"ES256","kid":"test"}"#);
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let input = format!("{header}.{payload}");
        let signed = key.sign(rng, input.as_bytes()).unwrap();
        let mut signature = signed.as_ref().to_vec();
        if tamper {
            signature[0] ^= 1;
        }
        let response = json!({
            "id_token": format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature)),
            "access_token": "fixture",
            "token_type": "Bearer"
        });
        ExchangeResult {
            token: UnverifiedIdToken::parse(200, response.to_string().as_bytes()).unwrap(),
            pending: material.into_pending(),
        }
    }

    #[tokio::test]
    async fn signed_claims_reach_only_the_bound_callback_result() {
        let provider = provider();
        let rng = SystemRandom::new();
        let key = signing_key(&rng);
        provider.cache.lock().await.seed_test_document(jwks(&key));
        let result = signed_result(&key, &rng, |_| {}, false);
        let session = result.pending.session_id;
        let accepted = provider.validate(result).await.unwrap();
        assert_eq!(accepted.anonymous_session_id, session);
        assert_eq!(accepted.claims.subject, "fixture-subject");
        assert_eq!(accepted.claims.issuer, config("client").issuer());
        assert_eq!(format!("{accepted:?}"), "CallbackClaims([redacted])");
    }

    #[tokio::test]
    async fn signed_but_invalid_claims_and_forged_tokens_fail_closed() {
        let provider = provider();
        let rng = SystemRandom::new();
        let key = signing_key(&rng);
        provider.cache.lock().await.seed_test_document(jwks(&key));
        for (field, value) in [
            ("iss", json!("https://other.example.test")),
            ("aud", json!("other")),
            ("nonce", json!("wrong")),
            ("exp", json!(1)),
        ] {
            let result = signed_result(&key, &rng, |claims| claims[field] = value, false);
            assert!(provider.validate(result).await.is_err(), "{field}");
        }
        let missing = signed_result(
            &key,
            &rng,
            |claims| {
                claims.as_object_mut().unwrap().remove("nonce");
            },
            false,
        );
        assert!(provider.validate(missing).await.is_err());
        let forged = signed_result(&key, &rng, |_| {}, true);
        assert!(provider.validate(forged).await.is_err());
        let wrong = signing_key(&rng);
        let result = signed_result(&wrong, &rng, |_| {}, false);
        assert!(provider.validate(result).await.is_err());
    }
}

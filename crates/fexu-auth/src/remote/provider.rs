//! Internal public-client provider composition and explicit link confirmation.

use super::authorization::{self, AuthorizationEndpoint, AuthorizationRedirect, LinkCredentials};
use super::callback;
use super::claims::ValidatedClaims;
use super::config::ProviderConfig;
use super::discovery::Discovery;
use super::id_token::{Algorithm, ParsedJws};
use super::jwks_cache::JwksCache;
use super::link_candidate_store::{self, CandidateRecord, ConfirmationHandle};
use super::link_store;
use super::linking::PendingLink;
use super::token_request::{TokenEndpoint, TokenRequest};
use super::token_response::UnverifiedIdToken;
use super::token_transport::{self, ExchangeResult};
use super::transaction::PendingAuthorization;
use crate::anonymous::BrowserActor;
use crate::error::AuthError;
use crate::service::{unix_now, AuthService};
use axum::http::{HeaderMap, Method};
use std::future::Future;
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

#[allow(dead_code)]
impl CallbackClaims {
    // Recheck the live browser before resolving an identity. This is not a session grant.
    pub(super) async fn resolve_browser_user(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
    ) -> Result<Uuid, AuthError> {
        if method != Method::GET {
            return Err(AuthError::InvalidCredentials);
        }
        let actor = auth.authenticate_browser_form(headers, method, "").await?;
        let BrowserActor::Anonymous { session_id } = actor else {
            return Err(AuthError::InvalidCredentials);
        };
        if session_id != self.anonymous_session_id {
            return Err(AuthError::InvalidCredentials);
        }
        self.resolve_local_user(auth).await
    }

    pub(super) async fn issue_session(
        self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
    ) -> Result<crate::service::IssuedSession, AuthError> {
        let user_id = self.resolve_browser_user(auth, headers, method).await?;
        let token = crate::cookie::read_cookie(headers, &auth.config.anonymous_cookie_name)
            .ok_or(AuthError::InvalidCredentials)?;
        link_store::issue_callback_session(
            auth,
            &self.claims,
            user_id,
            self.anonymous_session_id,
            &token,
        )
        .await
    }

    // Resolve only the verified issuer and subject; never provision by email.
    pub(super) async fn resolve_local_user(&self, auth: &AuthService) -> Result<Uuid, AuthError> {
        if self.claims.expires_at <= unix_now()? || self.anonymous_session_id.is_nil() {
            return Err(AuthError::InvalidCredentials);
        }
        super::link_store::resolve(&auth.db, &self.claims).await
    }
}

// A verified linking candidate, not consent to write a link or issue a session.
#[allow(dead_code)]
pub(super) struct LinkCallbackClaims {
    claims: ValidatedClaims,
    user_id: Uuid,
    session_id: Uuid,
    transaction_expires_at: i64,
    client_id: String,
    redirect_uri: String,
}

// Only the explicit browser confirmation below can construct this write grant.
#[allow(dead_code)]
pub(super) struct ConfirmedLink {
    candidate: LinkCallbackClaims,
    deadline: i64,
}

#[allow(dead_code)]
impl ConfirmedLink {
    pub(super) fn into_parts(self) -> (ValidatedClaims, Uuid, Uuid, i64) {
        (
            self.candidate.claims,
            self.candidate.user_id,
            self.candidate.session_id,
            self.deadline,
        )
    }
}

impl std::fmt::Debug for ConfirmedLink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ConfirmedLink([redacted])")
    }
}

impl std::fmt::Debug for LinkCallbackClaims {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LinkCallbackClaims([redacted])")
    }
}

#[allow(dead_code)]
impl LinkCallbackClaims {
    // Drop all token material; only the identity and local binding cross requests.
    async fn stage(self, auth: &AuthService) -> Result<ConfirmationHandle, AuthError> {
        let now = unix_now()?;
        let expires_at = self
            .transaction_expires_at
            .min(self.claims.expires_at)
            .min(now.saturating_add(300));
        let record = CandidateRecord {
            user_id: self.user_id,
            session_id: self.session_id,
            issuer: self.claims.issuer,
            subject: self.claims.subject,
            client_id: self.client_id,
            redirect_uri: self.redirect_uri,
            expires_at,
        };
        link_candidate_store::insert(&auth.db, record, now, auth.config.idle_timeout_secs).await
    }

    fn from_record(record: CandidateRecord) -> Self {
        Self {
            claims: ValidatedClaims {
                issuer: record.issuer,
                subject: record.subject,
                expires_at: record.expires_at,
                jwt_id: None,
            },
            user_id: record.user_id,
            session_id: record.session_id,
            transaction_expires_at: record.expires_at,
            client_id: record.client_id,
            redirect_uri: record.redirect_uri,
        }
    }

    // The candidate is server-owned and consumed by value. A future route
    // must keep it server-side across the explicit confirmation request.
    pub(super) async fn confirm(
        self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        csrf: &str,
        proof: &str,
        confirmed: bool,
    ) -> Result<Uuid, AuthError> {
        if method != Method::POST || !confirmed {
            return Err(AuthError::InvalidCredentials);
        }
        let actor = auth
            .authenticate_browser_form(headers, method, csrf)
            .await?;
        let BrowserActor::User(actor) = actor else {
            return Err(AuthError::InvalidCredentials);
        };
        let deadline = self.transaction_expires_at.min(self.claims.expires_at);
        if actor.id != self.user_id
            || actor.session_id != self.session_id
            || unix_now()? >= deadline
        {
            return Err(AuthError::InvalidCredentials);
        }
        auth.require_reauth(&actor, proof)?;
        let proof_expiry = proof
            .split('.')
            .nth(1)
            .and_then(|value| value.parse::<i64>().ok())
            .ok_or(AuthError::InvalidCredentials)?;
        let grant = ConfirmedLink {
            candidate: self,
            deadline: deadline.min(proof_expiry),
        };
        link_store::insert_confirmed(&auth.db, grant, auth.config.idle_timeout_secs).await
    }

    async fn recheck_browser(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
    ) -> Result<(), AuthError> {
        let actor = auth.authenticate_browser_form(headers, method, "").await?;
        let BrowserActor::User(actor) = actor else {
            return Err(AuthError::InvalidCredentials);
        };
        if actor.id != self.user_id
            || actor.session_id != self.session_id
            || unix_now()? >= self.transaction_expires_at
        {
            return Err(AuthError::InvalidCredentials);
        }
        Ok(())
    }
}

#[allow(dead_code)]
pub(super) struct LinkConfirmation<'a> {
    pub(super) handle: &'a str,
    pub(super) csrf: &'a str,
    pub(super) proof: &'a str,
    pub(super) confirmed: bool,
}

// Presentation-only data. A future route must escape both identity strings as
// text, keep the handle out of URLs/logs, and serve the response with no-store.
#[allow(dead_code)]
pub(super) struct LinkPreview {
    pub(super) issuer: String,
    pub(super) subject: String,
    pub(super) expires_at: i64,
}

impl std::fmt::Debug for LinkPreview {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LinkPreview([redacted])")
    }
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

    // Only the verified, browser-bound callback can reach session issuance.
    pub(super) async fn login_callback(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        query: &str,
    ) -> Result<crate::IssuedSession, AuthError> {
        self.callback(auth, headers, method, query)
            .await?
            .issue_session(auth, headers, method)
            .await
    }

    async fn callback(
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

    pub(super) async fn callback_link(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        query: &str,
    ) -> Result<LinkCallbackClaims, AuthError> {
        self.callback_link_with_exchange(auth, headers, method, query, token_transport::exchange)
            .await
    }

    pub(super) async fn callback_link_for_confirmation(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        query: &str,
    ) -> Result<ConfirmationHandle, AuthError> {
        self.callback_link(auth, headers, method, query)
            .await?
            .stage(auth)
            .await
    }

    // A read-only preview still requires the live browser form boundary.
    // It is neither consent nor a grant, and confirmation must recheck everything.
    pub(super) async fn preview_staged_link(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        csrf: &str,
        handle: &str,
    ) -> Result<LinkPreview, AuthError> {
        if method != Method::POST {
            return Err(AuthError::InvalidCredentials);
        }
        let actor = auth
            .authenticate_browser_form(headers, method, csrf)
            .await?;
        let BrowserActor::User(actor) = actor else {
            return Err(AuthError::InvalidCredentials);
        };
        let record = link_candidate_store::preview(
            &auth.db,
            &self.config,
            &actor,
            handle,
            unix_now()?,
            auth.config.idle_timeout_secs,
        )
        .await?;
        Ok(LinkPreview {
            issuer: record.issuer,
            subject: record.subject,
            expires_at: record.expires_at,
        })
    }

    // Cancellation consumes the same bound record as confirmation but never
    // issues a write grant, consumes a reauthentication proof or changes links.
    pub(super) async fn cancel_staged_link(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        csrf: &str,
        handle: &str,
    ) -> Result<(), AuthError> {
        if method != Method::POST {
            return Err(AuthError::InvalidCredentials);
        }
        let actor = auth
            .authenticate_browser_form(headers, method, csrf)
            .await?;
        let BrowserActor::User(actor) = actor else {
            return Err(AuthError::InvalidCredentials);
        };
        link_candidate_store::consume(
            &auth.db,
            &self.config,
            &actor,
            handle,
            unix_now()?,
            auth.config.idle_timeout_secs,
        )
        .await?;
        Ok(())
    }

    pub(super) async fn confirm_staged_link(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        confirmation: LinkConfirmation<'_>,
    ) -> Result<Uuid, AuthError> {
        if method != Method::POST || !confirmation.confirmed {
            return Err(AuthError::InvalidCredentials);
        }
        let actor = auth
            .authenticate_browser_form(headers, method, confirmation.csrf)
            .await?;
        let BrowserActor::User(actor) = actor else {
            return Err(AuthError::InvalidCredentials);
        };
        let record = link_candidate_store::consume(
            &auth.db,
            &self.config,
            &actor,
            confirmation.handle,
            unix_now()?,
            auth.config.idle_timeout_secs,
        )
        .await?;
        // Consumption is irreversible even when proof validation or link write fails.
        LinkCallbackClaims::from_record(record)
            .confirm(
                auth,
                headers,
                method,
                confirmation.csrf,
                confirmation.proof,
                confirmation.confirmed,
            )
            .await
    }

    async fn callback_link_with_exchange<F, Fut>(
        &self,
        auth: &AuthService,
        headers: &HeaderMap,
        method: &Method,
        query: &str,
        exchange: F,
    ) -> Result<LinkCallbackClaims, AuthError>
    where
        F: FnOnce(TokenRequest<PendingLink>) -> Fut,
        Fut: Future<Output = Result<ExchangeResult<PendingLink>, AuthError>>,
    {
        tokio::time::timeout(CALLBACK_TIMEOUT, async {
            let input = self
                .prepare_link_callback(auth, headers, method, query)
                .await?;
            let request =
                TokenRequest::<PendingLink>::prepare_link(&self.config, &self.token, input)?;
            let result = exchange(request).await?;
            let candidate = self.validate_link(result).await?;
            candidate.recheck_browser(auth, headers, method).await?;
            Ok(candidate)
        })
        .await
        .map_err(|_| AuthError::InvalidCredentials)?
    }

    async fn validate(&self, result: ExchangeResult) -> Result<CallbackClaims, AuthError> {
        let claims = self.validate_claims(&result.token, &result.pending).await?;
        Ok(CallbackClaims {
            claims,
            anonymous_session_id: result.pending.session_id,
        })
    }

    async fn validate_link(
        &self,
        result: ExchangeResult<PendingLink>,
    ) -> Result<LinkCallbackClaims, AuthError> {
        let pending = result.pending.authorization();
        let claims = self.validate_claims(&result.token, pending).await?;
        Ok(LinkCallbackClaims {
            claims,
            user_id: result.pending.user_id(),
            session_id: pending.session_id,
            transaction_expires_at: pending.expires_at,
            client_id: pending.client_id.clone(),
            redirect_uri: pending.redirect_uri.clone(),
        })
    }

    async fn validate_claims(
        &self,
        token: &UnverifiedIdToken,
        pending: &PendingAuthorization,
    ) -> Result<ValidatedClaims, AuthError> {
        if pending.issuer != self.config.issuer()
            || pending.client_id != self.config.client_id()
            || pending.redirect_uri != self.config.redirect_uri()
        {
            return Err(AuthError::InvalidCredentials);
        }
        let token = ParsedJws::parse(token, &self.algorithms)?;
        let verified = {
            let mut cache = tokio::time::timeout(CACHE_LOCK_TIMEOUT, self.cache.lock())
                .await
                .map_err(|_| AuthError::InvalidCredentials)?;
            cache.verify(&token).await?
        };
        ValidatedClaims::validate(&verified, pending, unix_now()?)
    }
}

#[cfg(test)]
mod login_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Environment;
    use crate::remote::jwks::Jwks;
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
        ExchangeResult {
            token: signed_token(key, rng, material.nonce(), change, tamper),
            pending: material.into_pending(),
        }
    }

    fn signed_token(
        key: &EcdsaKeyPair,
        rng: &SystemRandom,
        nonce: &str,
        change: impl FnOnce(&mut Value),
        tamper: bool,
    ) -> UnverifiedIdToken {
        let now = unix_now().unwrap();
        let mut claims = json!({
            "iss": config("client").issuer(),
            "aud": "client",
            "iat": now,
            "exp": now + 300,
            "nonce": nonce,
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
        UnverifiedIdToken::parse(200, response.to_string().as_bytes()).unwrap()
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

    // Independent browser flows use independent sessions.
    async fn link_browser(
        auth: &AuthService,
        email: &str,
        password: &str,
    ) -> (crate::service::IssuedSession, HeaderMap) {
        let issued = auth.login(email, password, "link").await.unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            issued.cookie.split(';').next().unwrap().parse().unwrap(),
        );
        (issued, headers)
    }

    async fn link_start(
        provider: &Provider,
        auth: &AuthService,
        headers: &HeaderMap,
        csrf: &str,
        password: &str,
    ) -> (String, String, String) {
        let redirect = provider
            .start_link(
                auth,
                headers,
                &Method::POST,
                csrf,
                LinkCredentials {
                    password,
                    second_factor: None,
                    confirmed: true,
                },
            )
            .await
            .unwrap();
        let url = url::Url::parse(redirect.as_str()).unwrap();
        let pairs: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
        (
            format!("code=link%2Bcode&state={}", pairs["state"]),
            pairs["nonce"].to_string(),
            pairs["code_challenge"].to_string(),
        )
    }

    #[tokio::test]
    async fn linking_exchange_keeps_verified_identity_bound_to_live_actor() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        crate::apply_migrations(&db).await.unwrap();
        let auth = AuthService::new(db, crate::AuthConfig::development());
        let provider = provider();
        let password = Uuid::new_v4().simple().to_string();
        let email = "oidc-link-exchange@example.test";
        auth.create_user(email, &password, false, false)
            .await
            .unwrap();
        let (issued, headers) = link_browser(&auth, email, &password).await;
        let actor = auth.authenticate_token(&issued.token).await.unwrap();
        let rng = SystemRandom::new();
        let key = signing_key(&rng);
        provider.cache.lock().await.seed_test_document(jwks(&key));

        let (query, nonce, challenge) =
            link_start(&provider, &auth, &headers, &issued.csrf_token, &password).await;
        let token = signed_token(&key, &rng, &nonce, |_| {}, false);
        let redirect_uri = provider.config.redirect_uri();
        let accepted = provider
            .callback_link_with_exchange(
                &auth,
                &headers,
                &Method::GET,
                &query,
                |request| async move {
                    assert_eq!(format!("{request:?}"), "TokenRequest([redacted])");
                    assert_eq!(request.endpoint(), "https://identity.example.test/token");
                    let form: std::collections::BTreeMap<_, _> =
                        url::form_urlencoded::parse(request.body().as_bytes()).collect();
                    assert_eq!(form.len(), 5);
                    assert_eq!(form["grant_type"], "authorization_code");
                    assert_eq!(form["code"], "link+code");
                    assert_eq!(form["client_id"], "client");
                    assert_eq!(form["redirect_uri"], redirect_uri);
                    let verifier =
                        super::super::pkce::PkceVerifier::parse(form["code_verifier"].to_string())
                            .unwrap();
                    assert_eq!(verifier.challenge(), challenge);
                    Ok(ExchangeResult {
                        token,
                        pending: request.into_pending(),
                    })
                },
            )
            .await
            .unwrap();
        assert_eq!(accepted.user_id, actor.id);
        assert_eq!(accepted.session_id, actor.session_id);
        assert_eq!(accepted.claims.subject, "fixture-subject");
        assert_eq!(accepted.claims.issuer, provider.config.issuer());
        assert_eq!(format!("{accepted:?}"), "LinkCallbackClaims([redacted])");
        let link = super::super::link_store::resolve(&auth.db, &accepted.claims).await;
        assert!(link.is_err());
        let staged = accepted.stage(&auth).await.unwrap();
        let recovered = link_candidate_store::consume(
            &auth.db,
            &provider.config,
            &actor,
            staged.as_str(),
            unix_now().unwrap(),
            auth.config.idle_timeout_secs,
        )
        .await
        .unwrap();
        assert_eq!(recovered.subject, "fixture-subject");

        let replay = provider
            .callback_link_with_exchange(&auth, &headers, &Method::GET, &query, |_| async {
                panic!("consumed link state reached token exchange");
            })
            .await;
        assert!(replay.is_err());

        for (field, value) in [
            ("iss", json!("https://other.example.test")),
            ("aud", json!("other")),
            ("nonce", json!("wrong")),
            ("exp", json!(1)),
            ("sub", json!("")),
        ] {
            let (issued, headers) = link_browser(&auth, email, &password).await;
            let (query, nonce, _) =
                link_start(&provider, &auth, &headers, &issued.csrf_token, &password).await;
            let token = signed_token(&key, &rng, &nonce, |claims| claims[field] = value, false);
            let exchanged = &std::cell::Cell::new(false);
            let result = provider
                .callback_link_with_exchange(
                    &auth,
                    &headers,
                    &Method::GET,
                    &query,
                    |request| async move {
                        exchanged.set(true);
                        Ok(ExchangeResult {
                            token,
                            pending: request.into_pending(),
                        })
                    },
                )
                .await;
            assert!(exchanged.get(), "{field} did not reach token exchange");
            assert!(result.is_err(), "{field}");
        }

        let (issued, headers) = link_browser(&auth, email, &password).await;
        let (query, _, _) =
            link_start(&provider, &auth, &headers, &issued.csrf_token, &password).await;
        let failed = provider
            .callback_link_with_exchange(&auth, &headers, &Method::GET, &query, |_| async {
                Err(AuthError::InvalidCredentials)
            })
            .await;
        assert!(failed.is_err());
        let replay = provider
            .callback_link_with_exchange(&auth, &headers, &Method::GET, &query, |_| async {
                panic!("failed exchange must not restore consumed link state");
            })
            .await;
        assert!(replay.is_err());

        let (issued, headers) = link_browser(&auth, email, &password).await;
        let (query, nonce, _) =
            link_start(&provider, &auth, &headers, &issued.csrf_token, &password).await;
        let forged = signed_token(&key, &rng, &nonce, |_| {}, true);
        let result = provider
            .callback_link_with_exchange(
                &auth,
                &headers,
                &Method::GET,
                &query,
                |request| async move {
                    Ok(ExchangeResult {
                        token: forged,
                        pending: request.into_pending(),
                    })
                },
            )
            .await;
        assert!(result.is_err());

        let (issued, headers) = link_browser(&auth, email, &password).await;
        let (query, nonce, _) =
            link_start(&provider, &auth, &headers, &issued.csrf_token, &password).await;
        let token = signed_token(&key, &rng, &nonce, |_| {}, false);
        let auth_ref = &auth;
        let local_token = issued.token.as_str();
        let result = provider
            .callback_link_with_exchange(
                &auth,
                &headers,
                &Method::GET,
                &query,
                |request| async move {
                    auth_ref.logout(Some(local_token)).await.unwrap();
                    Ok(ExchangeResult {
                        token,
                        pending: request.into_pending(),
                    })
                },
            )
            .await;
        assert!(result.is_err());
    }

    fn candidate(actor: &crate::service::AuthUser, subject: &str) -> LinkCallbackClaims {
        let now = unix_now().unwrap();
        LinkCallbackClaims {
            claims: ValidatedClaims {
                issuer: config("client").issuer().to_owned(),
                subject: subject.to_owned(),
                expires_at: now + 300,
                jwt_id: None,
            },
            user_id: actor.id,
            session_id: actor.session_id,
            transaction_expires_at: now + 600,
            client_id: config("client").client_id().to_owned(),
            redirect_uri: config("client").redirect_uri().to_owned(),
        }
    }

    // Test-only constructor isolates the DB write boundary after proof consumption.
    fn grant(actor: &crate::service::AuthUser, subject: &str) -> ConfirmedLink {
        ConfirmedLink {
            candidate: candidate(actor, subject),
            deadline: unix_now().unwrap() + 300,
        }
    }

    async fn confirmation_contract(db: &fexu_db::driver::DatabaseConnection) {
        crate::apply_migrations(db).await.unwrap();
        let auth = AuthService::new(db.clone(), crate::AuthConfig::development());
        let password = Uuid::new_v4().simple().to_string();
        let first = "confirm-first@example.test";
        let second = "confirm-second@example.test";
        auth.create_user(first, &password, false, false)
            .await
            .unwrap();
        auth.create_user(second, &password, true, true)
            .await
            .unwrap();
        let (issued, headers) = link_browser(&auth, first, &password).await;
        let actor = auth.authenticate_token(&issued.token).await.unwrap();
        let (other, foreign) = link_browser(&auth, second, &password).await;
        let other_actor = auth.authenticate_token(&other.token).await.unwrap();
        let proof = auth.reauthenticate(&actor, &password, None).await.unwrap();

        // The provider subject deliberately equals the other local user's email.
        let identity = candidate(&actor, second).claims;
        for (request_headers, method, csrf, confirmed) in [
            (&headers, &Method::GET, issued.csrf_token.as_str(), true),
            (&headers, &Method::POST, "", true),
            (&headers, &Method::POST, issued.csrf_token.as_str(), false),
            (&foreign, &Method::POST, other.csrf_token.as_str(), true),
        ] {
            let result = candidate(&actor, second)
                .confirm(
                    &auth,
                    request_headers,
                    method,
                    csrf,
                    &proof.proof,
                    confirmed,
                )
                .await;
            assert!(result.is_err());
        }
        let result = candidate(&actor, second)
            .confirm(
                &auth,
                &headers,
                &Method::POST,
                &issued.csrf_token,
                "invalid",
                true,
            )
            .await;
        assert!(result.is_err());
        assert!(link_store::resolve(db, &identity).await.is_err());

        let id = candidate(&actor, second)
            .confirm(
                &auth,
                &headers,
                &Method::POST,
                &issued.csrf_token,
                &proof.proof,
                true,
            )
            .await
            .unwrap();
        assert!(!id.is_nil());
        assert_eq!(link_store::resolve(db, &identity).await.unwrap(), actor.id);
        let result = candidate(&actor, "replay")
            .confirm(
                &auth,
                &headers,
                &Method::POST,
                &issued.csrf_token,
                &proof.proof,
                true,
            )
            .await;
        assert!(result.is_err());
        let local = auth.authenticate_token(&issued.token).await.unwrap();
        assert_eq!(local.email, first);
        assert!(!local.is_staff);
        assert!(!local.is_superuser);

        let other_proof = auth
            .reauthenticate(&other_actor, &password, None)
            .await
            .unwrap();
        let result = candidate(&other_actor, second)
            .confirm(
                &auth,
                &foreign,
                &Method::POST,
                &other.csrf_token,
                &other_proof.proof,
                true,
            )
            .await;
        assert!(result.is_err());
        assert_eq!(link_store::resolve(db, &identity).await.unwrap(), actor.id);

        // These grants isolate the atomic write after browser/proof checks.
        let idle = auth.config.idle_timeout_secs;
        let (left, right) = tokio::join!(
            link_store::insert_confirmed(db, grant(&actor, "race"), idle),
            link_store::insert_confirmed(db, grant(&other_actor, "race"), idle),
        );
        assert_ne!(left.is_ok(), right.is_ok());
        let race = candidate(&actor, "race").claims;
        let winner = if left.is_ok() {
            actor.id
        } else {
            other_actor.id
        };
        assert_eq!(link_store::resolve(db, &race).await.unwrap(), winner);

        let mut another_issuer = grant(&other_actor, second);
        another_issuer.candidate.claims.issuer = "https://other.example.test".to_owned();
        let other_identity = ValidatedClaims {
            issuer: another_issuer.candidate.claims.issuer.clone(),
            subject: second.to_owned(),
            expires_at: unix_now().unwrap() + 300,
            jwt_id: None,
        };
        link_store::insert_confirmed(db, another_issuer, idle)
            .await
            .unwrap();
        assert_eq!(
            link_store::resolve(db, &other_identity).await.unwrap(),
            other_actor.id
        );

        let mut expired = grant(&actor, "expired");
        expired.deadline = unix_now().unwrap();
        assert!(link_store::insert_confirmed(db, expired, idle)
            .await
            .is_err());
        let mut wrong_owner = grant(&actor, "wrong-owner");
        wrong_owner.candidate.session_id = other_actor.session_id;
        let denied = link_store::insert_confirmed(db, wrong_owner, idle).await;
        assert!(denied.is_err());

        let stale = grant(&other_actor, "revoked");
        auth.logout(Some(&other.token)).await.unwrap();
        assert!(link_store::insert_confirmed(db, stale, idle).await.is_err());

        let closing = grant(&actor, "closing");
        let (_written, closed) = tokio::join!(
            link_store::insert_confirmed(db, closing, idle),
            auth.close_account(&actor, &password),
        );
        closed.unwrap();
        let after_close = candidate(&actor, "after-close").claims;
        let denied = link_store::insert_confirmed(db, grant(&actor, "after-close"), idle).await;
        assert!(denied.is_err());
        crate::store::set_active(db, actor.id, true, unix_now().unwrap())
            .await
            .unwrap();
        assert!(link_store::resolve(db, &identity).await.is_err());
        let closed_link = link_store::resolve(db, &candidate(&actor, "closing").claims).await;
        assert!(closed_link.is_err());
        assert!(link_store::resolve(db, &after_close).await.is_err());
    }

    #[tokio::test]
    async fn sqlite_oidc_link_confirmation() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        confirmation_contract(&db).await;
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL"]
    async fn postgres_oidc_link_confirmation() {
        let url = std::env::var("DATABASE_URL").unwrap();
        let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
        let db = fexu_db::connect(fixture.url()).await.unwrap();
        confirmation_contract(&db).await;
        db.close().await.unwrap();
        fixture.drop_database().await.unwrap();
    }

    async fn staged_contract(db: &fexu_db::driver::DatabaseConnection) {
        use fexu_db::driver::{ConnectionTrait, Statement};

        crate::apply_migrations(db).await.unwrap();
        let auth_config = crate::AuthConfig::development();
        let auth = AuthService::new(db.clone(), auth_config.clone());
        let password = Uuid::new_v4().simple().to_string();
        let email = "staged-link@example.test";
        auth.create_user(email, &password, false, false)
            .await
            .unwrap();
        let (issued, headers) = link_browser(&auth, email, &password).await;
        let actor = auth.authenticate_token(&issued.token).await.unwrap();
        let (other, foreign) = link_browser(&auth, email, &password).await;
        let other_actor = auth.authenticate_token(&other.token).await.unwrap();
        let identity = candidate(&actor, "staged").claims;
        let handle = candidate(&actor, "staged").stage(&auth).await.unwrap();
        assert_eq!(format!("{handle:?}"), "ConfirmationHandle([redacted])");
        assert_eq!(handle.as_str().len(), 43);
        let row = db
            .query_one(Statement::from_sql_and_values(
                db.get_database_backend(),
                "SELECT handle_hash FROM _fexu_oidc_link_candidates WHERE handle_hash=$1",
                [crate::service::digest(handle.as_str()).into()],
            ))
            .await
            .unwrap()
            .unwrap();
        let stored: String = row.try_get("", "handle_hash").unwrap();
        assert_ne!(stored, handle.as_str());
        assert!(link_store::resolve(db, &identity).await.is_err());

        // Recreate the service and provider with the same deployment configuration.
        // The confirmation depends on the durable row, not an in-memory candidate.
        let auth = AuthService::new(db.clone(), auth_config);
        let provider = provider();
        // Preview exposes only the verified identity and remaining deadline.
        // Repeated previews do not consume the candidate or write a link.
        for _ in 0..2 {
            let preview = provider
                .preview_staged_link(
                    &auth,
                    &headers,
                    &Method::POST,
                    &issued.csrf_token,
                    handle.as_str(),
                )
                .await
                .unwrap();
            assert_eq!(preview.issuer, identity.issuer);
            assert_eq!(preview.subject, identity.subject);
            assert!(preview.expires_at > unix_now().unwrap());
            assert!(preview.expires_at <= unix_now().unwrap() + 300);
            assert_eq!(format!("{preview:?}"), "LinkPreview([redacted])");
            assert!(link_store::resolve(db, &identity).await.is_err());
        }
        for (request_headers, method, csrf) in [
            (&headers, &Method::GET, issued.csrf_token.as_str()),
            (&headers, &Method::POST, ""),
            (&foreign, &Method::POST, other.csrf_token.as_str()),
        ] {
            assert!(provider
                .preview_staged_link(&auth, request_headers, method, csrf, handle.as_str())
                .await
                .is_err());
            assert!(provider
                .cancel_staged_link(&auth, request_headers, method, csrf, handle.as_str())
                .await
                .is_err());
        }
        let proof = auth.reauthenticate(&actor, &password, None).await.unwrap();
        for (request_headers, method, csrf, confirmed) in [
            (&headers, &Method::GET, issued.csrf_token.as_str(), true),
            (&headers, &Method::POST, "", true),
            (&headers, &Method::POST, issued.csrf_token.as_str(), false),
            (&foreign, &Method::POST, other.csrf_token.as_str(), true),
        ] {
            let denied = provider
                .confirm_staged_link(
                    &auth,
                    request_headers,
                    method,
                    LinkConfirmation {
                        handle: handle.as_str(),
                        csrf,
                        proof: &proof.proof,
                        confirmed,
                    },
                )
                .await;
            assert!(denied.is_err());
        }

        let wrong_provider = config("other-client");
        assert!(link_candidate_store::preview(
            db,
            &wrong_provider,
            &actor,
            handle.as_str(),
            unix_now().unwrap(),
            auth.config.idle_timeout_secs,
        )
        .await
        .is_err());
        let denied = link_candidate_store::consume(
            db,
            &wrong_provider,
            &actor,
            handle.as_str(),
            unix_now().unwrap(),
            auth.config.idle_timeout_secs,
        )
        .await;
        assert!(denied.is_err());

        let confirmation = || LinkConfirmation {
            handle: handle.as_str(),
            csrf: &issued.csrf_token,
            proof: &proof.proof,
            confirmed: true,
        };
        let (left, right) = tokio::join!(
            provider.confirm_staged_link(&auth, &headers, &Method::POST, confirmation()),
            provider.confirm_staged_link(&auth, &headers, &Method::POST, confirmation()),
        );
        assert_ne!(left.is_ok(), right.is_ok());
        assert_eq!(link_store::resolve(db, &identity).await.unwrap(), actor.id);
        let denied = provider
            .confirm_staged_link(&auth, &headers, &Method::POST, confirmation())
            .await;
        assert!(denied.is_err());

        assert!(provider
            .preview_staged_link(
                &auth,
                &headers,
                &Method::POST,
                &issued.csrf_token,
                handle.as_str(),
            )
            .await
            .is_err());

        let cancelled_identity = candidate(&actor, "cancelled").claims;
        let cancelled = candidate(&actor, "cancelled").stage(&auth).await.unwrap();
        provider
            .cancel_staged_link(
                &auth,
                &headers,
                &Method::POST,
                &issued.csrf_token,
                cancelled.as_str(),
            )
            .await
            .unwrap();
        assert!(provider
            .cancel_staged_link(
                &auth,
                &headers,
                &Method::POST,
                &issued.csrf_token,
                cancelled.as_str(),
            )
            .await
            .is_err());
        assert!(provider
            .preview_staged_link(
                &auth,
                &headers,
                &Method::POST,
                &issued.csrf_token,
                cancelled.as_str(),
            )
            .await
            .is_err());
        let proof = auth.reauthenticate(&actor, &password, None).await.unwrap();
        let denied = provider
            .confirm_staged_link(
                &auth,
                &headers,
                &Method::POST,
                LinkConfirmation {
                    handle: cancelled.as_str(),
                    csrf: &issued.csrf_token,
                    proof: &proof.proof,
                    confirmed: true,
                },
            )
            .await;
        assert!(denied.is_err());
        assert!(link_store::resolve(db, &cancelled_identity).await.is_err());

        // Cancel and confirm compete for the same single-use database row.
        let race_identity = candidate(&actor, "cancel-race").claims;
        let race = candidate(&actor, "cancel-race").stage(&auth).await.unwrap();
        let proof = auth.reauthenticate(&actor, &password, None).await.unwrap();
        let (cancelled, confirmed) = tokio::join!(
            provider.cancel_staged_link(
                &auth,
                &headers,
                &Method::POST,
                &issued.csrf_token,
                race.as_str(),
            ),
            provider.confirm_staged_link(
                &auth,
                &headers,
                &Method::POST,
                LinkConfirmation {
                    handle: race.as_str(),
                    csrf: &issued.csrf_token,
                    proof: &proof.proof,
                    confirmed: true,
                },
            ),
        );
        assert_ne!(cancelled.is_ok(), confirmed.is_ok());
        assert_eq!(
            link_store::resolve(db, &race_identity).await.is_ok(),
            confirmed.is_ok()
        );

        let stale = candidate(&other_actor, "expired")
            .stage(&auth)
            .await
            .unwrap();
        let now = unix_now().unwrap();
        assert!(link_candidate_store::preview(
            db,
            &provider.config,
            &other_actor,
            stale.as_str(),
            now + 300,
            auth.config.idle_timeout_secs,
        )
        .await
        .is_err());
        let expired = link_candidate_store::consume(
            db,
            &provider.config,
            &other_actor,
            stale.as_str(),
            now + 300,
            auth.config.idle_timeout_secs,
        )
        .await;
        assert!(expired.is_err());
        assert_eq!(
            link_candidate_store::purge_expired(db, now + 300, 100)
                .await
                .unwrap(),
            1
        );

        let stale = candidate(&other_actor, "logged-out")
            .stage(&auth)
            .await
            .unwrap();
        auth.logout(Some(&other.token)).await.unwrap();
        assert!(link_candidate_store::preview(
            db,
            &provider.config,
            &other_actor,
            stale.as_str(),
            unix_now().unwrap(),
            auth.config.idle_timeout_secs,
        )
        .await
        .is_err());
        let denied = link_candidate_store::consume(
            db,
            &provider.config,
            &other_actor,
            stale.as_str(),
            unix_now().unwrap(),
            auth.config.idle_timeout_secs,
        )
        .await;
        assert!(denied.is_err());
        let denied = candidate(&other_actor, "revoked").stage(&auth).await;
        assert!(denied.is_err());
    }

    #[tokio::test]
    async fn sqlite_oidc_link_candidates() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        staged_contract(&db).await;
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL"]
    async fn postgres_oidc_link_candidates() {
        let url = std::env::var("DATABASE_URL").unwrap();
        let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
        let db = fexu_db::connect(fixture.url()).await.unwrap();
        staged_contract(&db).await;
        db.close().await.unwrap();
        fixture.drop_database().await.unwrap();
    }
}

//! Internal authorization start. No public route or token exchange.

use super::config::{checked_url, ProviderConfig};
use super::transaction::AuthorizationMaterial;
use super::transaction_store;
use crate::anonymous::BrowserActor;
use crate::config::Environment;
use crate::error::AuthError;
use crate::service::{unix_now, AuthService};
use axum::http::{HeaderMap, Method};
use url::Url;

// Only deployment configuration may construct this endpoint. Never pass a
// request parameter or an unvalidated discovery URL to this constructor.
#[allow(dead_code)]
pub(super) struct AuthorizationEndpoint(Url);

#[allow(dead_code)]
impl AuthorizationEndpoint {
    pub(super) fn pinned(value: &str) -> Result<Self, AuthError> {
        checked_url(value, Environment::Production, true)?;
        let url = Url::parse(value).map_err(|_| AuthError::InvalidCredentials)?;
        Ok(Self(url))
    }
}

#[allow(dead_code)]
pub(super) struct AuthorizationRedirect(Url);

impl std::fmt::Debug for AuthorizationRedirect {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("AuthorizationRedirect([redacted])")
    }
}

#[allow(dead_code)]
impl AuthorizationRedirect {
    pub(super) fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[allow(dead_code)]
pub(super) async fn start(
    auth: &AuthService,
    config: &ProviderConfig,
    endpoint: &AuthorizationEndpoint,
    headers: &HeaderMap,
    method: &Method,
    csrf: &str,
) -> Result<AuthorizationRedirect, AuthError> {
    if method != Method::POST {
        return Err(AuthError::InvalidCredentials);
    }
    let actor = auth
        .authenticate_browser_form(headers, method, csrf)
        .await?;
    let BrowserActor::Anonymous { session_id } = actor else {
        return Err(AuthError::InvalidCredentials);
    };
    let now = unix_now()?;
    let material = AuthorizationMaterial::generate(config, session_id, now)?;
    let mut url = endpoint.0.clone();
    url.query_pairs_mut()
        .append_pair("client_id", config.client_id())
        .append_pair("redirect_uri", config.redirect_uri())
        .append_pair("response_type", "code")
        .append_pair("scope", "openid")
        .append_pair("state", material.state())
        .append_pair("nonce", material.nonce())
        .append_pair("code_challenge", &material.challenge())
        .append_pair("code_challenge_method", "S256");

    transaction_store::purge_expired(&auth.db, now, 100).await?;
    let pending = material.into_pending();
    let idle = auth.config.idle_timeout_secs;
    transaction_store::insert(&auth.db, &pending, idle).await?;
    Ok(AuthorizationRedirect(url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AuthConfig;
    use axum::http::header::COOKIE;

    #[test]
    fn pinned_endpoint_rejects_existing_query_and_insecure_urls() {
        for value in [
            "http://identity.example.test/authorize",
            "https://identity.example.test/authorize?state=override",
            "https://identity.example.test/authorize#fragment",
            "https://localhost/authorize",
        ] {
            assert!(AuthorizationEndpoint::pinned(value).is_err());
        }
    }

    async fn authorization_contract(db: fexu_db::driver::DatabaseConnection) {
        crate::apply_migrations(&db).await.unwrap();
        let auth = AuthService::new(db, AuthConfig::development());
        let provider = ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test",
            "client+one",
            "https://app.example.test/callback?x=1&y=2",
        )
        .unwrap();
        let address = "https://identity.example.test/authorize";
        let endpoint = AuthorizationEndpoint::pinned(address).unwrap();
        let issued = auth
            .ensure_anonymous_session(&HeaderMap::new())
            .await
            .unwrap();
        let cookie = issued.cookie.as_deref().unwrap();
        let mut headers = HeaderMap::new();
        let pair = cookie.split(';').next().unwrap();
        headers.insert(COOKIE, pair.parse().unwrap());

        let result = start(&auth, &provider, &endpoint, &headers, &Method::GET, "");
        assert!(result.await.is_err());
        let result = start(&auth, &provider, &endpoint, &headers, &Method::POST, "");
        assert!(result.await.is_err());

        let redirect = start(
            &auth,
            &provider,
            &endpoint,
            &headers,
            &Method::POST,
            &issued.csrf_token,
        )
        .await
        .unwrap();
        assert_eq!(format!("{redirect:?}"), "AuthorizationRedirect([redacted])");
        let url = Url::parse(redirect.as_str()).unwrap();
        let pairs: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
        assert_eq!(pairs.len(), 8);
        assert_eq!(pairs["client_id"], provider.client_id());
        assert_eq!(pairs["redirect_uri"], provider.redirect_uri());
        assert_eq!(pairs["response_type"], "code");
        assert_eq!(pairs["scope"], "openid");
        assert_eq!(pairs["code_challenge_method"], "S256");
        let state_value = pairs["state"].as_ref();
        let nonce = pairs["nonce"].as_ref();
        use crate::remote::callback::{prepare, prepare_query};

        let missing = HeaderMap::new();
        let code = Some("synthetic+code");
        let state = Some(state_value);
        let method = &Method::GET;
        let denied = prepare(&auth, &provider, &missing, method, code, state, None);
        assert!(denied.await.is_err());
        let denied = prepare(&auth, &provider, &headers, method, None, state, None);
        assert!(denied.await.is_err());
        let denied = prepare(&auth, &provider, &headers, method, code, None, None);
        assert!(denied.await.is_err());
        let denied = prepare(&auth, &provider, &headers, method, code, state, Some(""));
        assert!(denied.await.is_err());
        let denied = prepare(&auth, &provider, &headers, &Method::POST, code, state, None);
        assert!(denied.await.is_err());

        let other = auth.ensure_anonymous_session(&missing).await.unwrap();
        let mut foreign = HeaderMap::new();
        let cookie = other.cookie.as_deref().unwrap();
        let pair = cookie.split(';').next().unwrap();
        foreign.insert(COOKIE, pair.parse().unwrap());
        let denied = prepare(&auth, &provider, &foreign, method, code, state, None);
        assert!(denied.await.is_err());

        let query = format!("code=synthetic%2Bcode&state={state_value}");
        let duplicate = format!("{query}&%63ode=other");
        let denied = prepare_query(&auth, &provider, &headers, method, &duplicate);
        assert!(denied.await.is_err());
        let wrong_issuer = format!("{query}&iss=https%3A%2F%2Fother.example.test");
        let denied = prepare_query(&auth, &provider, &headers, method, &wrong_issuer);
        assert!(denied.await.is_err());
        let query = format!("{query}&iss=https%3A%2F%2Fidentity.example.test");
        let (left, right) = tokio::join!(
            prepare_query(&auth, &provider, &headers, method, &query),
            prepare_query(&auth, &provider, &headers, method, &query),
        );
        assert_ne!(left.is_ok(), right.is_ok());
        let input = left.or(right).unwrap();
        assert_eq!(input.code(), "synthetic+code");
        assert!(input.pending().matches_nonce(nonce));
        assert_eq!(
            input.pending().verifier.challenge(),
            pairs["code_challenge"]
        );
        let replay = prepare(&auth, &provider, &headers, method, code, state, None);
        assert!(replay.await.is_err());

        let token_endpoint = super::super::token_request::TokenEndpoint::pinned(
            "https://identity.example.test/token",
        )
        .unwrap();
        let request = super::super::token_request::TokenRequest::prepare(
            &provider,
            &token_endpoint,
            input,
        )
        .unwrap();
        assert_eq!(request.endpoint(), "https://identity.example.test/token");
        let form: std::collections::BTreeMap<_, _> =
            url::form_urlencoded::parse(request.body().as_bytes()).collect();
        assert_eq!(form.len(), 5);
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(form["code"], "synthetic+code");
        assert_eq!(form["client_id"], provider.client_id());
        assert_eq!(form["redirect_uri"], provider.redirect_uri());
        let verifier =
            super::super::pkce::PkceVerifier::parse(form["code_verifier"].to_string()).unwrap();
        assert_eq!(verifier.challenge(), pairs["code_challenge"]);
        assert_eq!(format!("{request:?}"), "TokenRequest([redacted])");
    }

    #[tokio::test]
    async fn start_requires_post_csrf_and_persists_encoded_parameters() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        authorization_contract(db).await;
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL"]
    async fn postgres_oidc_authorization_callback() {
        let url = std::env::var("DATABASE_URL").unwrap();
        let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
        let db = fexu_db::connect(fixture.url()).await.unwrap();
        authorization_contract(db.clone()).await;
        db.close().await.unwrap();
        fixture.drop_database().await.unwrap();
    }
}

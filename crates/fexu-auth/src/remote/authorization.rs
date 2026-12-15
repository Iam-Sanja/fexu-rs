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

    #[tokio::test]
    async fn start_requires_post_csrf_and_persists_encoded_parameters() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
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
        let state = pairs["state"].as_ref();
        let nonce = pairs["nonce"].as_ref();
        let now = unix_now().unwrap();
        let pending = transaction_store::consume(
            &auth.db,
            &provider,
            issued.session_id,
            state,
            now,
            auth.config.idle_timeout_secs,
        )
        .await
        .unwrap();
        assert!(pending.matches_nonce(nonce));
        assert_eq!(pending.verifier.challenge(), pairs["code_challenge"]);
    }
}

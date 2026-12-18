//! Internal authorization start. No public route or token exchange.

use super::config::{checked_url, ProviderConfig};
use super::linking::{self, LinkingMaterial};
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
    let redirect = redirect(
        config,
        endpoint,
        material.state(),
        material.nonce(),
        &material.challenge(),
    );

    transaction_store::purge_expired(&auth.db, now, 100).await?;
    let pending = material.into_pending();
    let idle = auth.config.idle_timeout_secs;
    transaction_store::insert(&auth.db, &pending, idle).await?;
    Ok(redirect)
}

fn redirect(
    config: &ProviderConfig,
    endpoint: &AuthorizationEndpoint,
    state: &str,
    nonce: &str,
    challenge: &str,
) -> AuthorizationRedirect {
    let mut url = endpoint.0.clone();
    url.query_pairs_mut()
        .append_pair("client_id", config.client_id())
        .append_pair("redirect_uri", config.redirect_uri())
        .append_pair("response_type", "code")
        .append_pair("scope", "openid")
        .append_pair("state", state)
        .append_pair("nonce", nonce)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256");

    AuthorizationRedirect(url)
}

#[allow(dead_code)]
pub(super) struct LinkCredentials<'a> {
    pub(super) password: &'a str,
    pub(super) second_factor: Option<&'a str>,
    pub(super) confirmed: bool,
}

// Linking always starts from a CSRF-checked authenticated browser session.
#[allow(dead_code)]
pub(super) async fn start_link(
    auth: &AuthService,
    config: &ProviderConfig,
    endpoint: &AuthorizationEndpoint,
    headers: &HeaderMap,
    method: &Method,
    csrf: &str,
    credentials: LinkCredentials<'_>,
) -> Result<AuthorizationRedirect, AuthError> {
    if method != Method::POST {
        return Err(AuthError::InvalidCredentials);
    }
    let actor = auth
        .authenticate_browser_form(headers, method, csrf)
        .await?;
    let BrowserActor::User(actor) = actor else {
        return Err(AuthError::InvalidCredentials);
    };
    let material = LinkingMaterial::prepare(
        auth,
        config,
        &actor,
        credentials.password,
        credentials.second_factor,
        credentials.confirmed,
    )
    .await?;
    let redirect = redirect(
        config,
        endpoint,
        material.state(),
        material.nonce(),
        &material.challenge(),
    );
    let now = unix_now()?;
    linking::purge_expired(&auth.db, now, 100).await?;
    let pending = material.into_pending();
    linking::insert(&auth.db, &pending, now, auth.config.idle_timeout_secs).await?;
    Ok(redirect)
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
        let request =
            super::super::token_request::TokenRequest::prepare(&provider, &token_endpoint, input)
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
        linking_contract(&auth).await;
    }

    async fn linking_contract(auth: &AuthService) {
        use super::super::callback::{prepare_link_query, prepare_query};

        let provider = ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test",
            "client+one",
            "https://app.example.test/link?x=1&y=2",
        )
        .unwrap();
        let endpoint =
            AuthorizationEndpoint::pinned("https://identity.example.test/authorize").unwrap();
        let email = "browser-link@example.test";
        let password = uuid::Uuid::new_v4().simple().to_string();
        auth.create_user(email, &password, false, false)
            .await
            .unwrap();
        let issued = auth.login(email, &password, "link").await.unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            issued.cookie.split(';').next().unwrap().parse().unwrap(),
        );
        let actor = auth.authenticate_token(&issued.token).await.unwrap();
        let credentials = || LinkCredentials {
            password: &password,
            second_factor: None,
            confirmed: true,
        };
        let anon = auth
            .ensure_anonymous_session(&HeaderMap::new())
            .await
            .unwrap();
        let mut anonymous = HeaderMap::new();
        anonymous.insert(
            COOKIE,
            anon.cookie
                .as_deref()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .parse()
                .unwrap(),
        );
        for (request_headers, method, csrf) in [
            (&headers, &Method::GET, issued.csrf_token.as_str()),
            (&headers, &Method::POST, ""),
            (&anonymous, &Method::POST, anon.csrf_token.as_str()),
        ] {
            let denied = start_link(
                auth,
                &provider,
                &endpoint,
                request_headers,
                method,
                csrf,
                credentials(),
            )
            .await;
            assert!(denied.is_err());
        }
        let denied = start_link(
            auth,
            &provider,
            &endpoint,
            &headers,
            &Method::POST,
            &issued.csrf_token,
            LinkCredentials {
                confirmed: false,
                ..credentials()
            },
        )
        .await;
        assert!(denied.is_err());
        let redirect = start_link(
            auth,
            &provider,
            &endpoint,
            &headers,
            &Method::POST,
            &issued.csrf_token,
            credentials(),
        )
        .await
        .unwrap();
        let url = Url::parse(redirect.as_str()).unwrap();
        let pairs: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
        assert_eq!(pairs["redirect_uri"], provider.redirect_uri());
        assert_eq!(pairs["code_challenge_method"], "S256");
        let state: &str = pairs["state"].as_ref();
        let query = format!("code=link%2Bcode&state={state}");
        let other = auth.login(email, &password, "other-link").await.unwrap();
        let mut foreign = HeaderMap::new();
        foreign.insert(
            COOKIE,
            other.cookie.split(';').next().unwrap().parse().unwrap(),
        );
        let other_email = "different-link@example.test";
        auth.create_user(other_email, &password, false, false)
            .await
            .unwrap();
        let other_user = auth
            .login(other_email, &password, "foreign-user")
            .await
            .unwrap();
        let mut unrelated = HeaderMap::new();
        unrelated.insert(
            COOKIE,
            other_user
                .cookie
                .split(';')
                .next()
                .unwrap()
                .parse()
                .unwrap(),
        );
        let missing = HeaderMap::new();
        for rejected in [&missing, &anonymous, &foreign, &unrelated] {
            let result = prepare_link_query(auth, &provider, rejected, &Method::GET, &query).await;
            assert!(result.is_err());
        }
        for invalid in [
            format!("{query}&%63ode=other"),
            format!("{query}&error=denied"),
            format!("{query}&iss=https%3A%2F%2Fother.example.test"),
        ] {
            let denied =
                prepare_link_query(auth, &provider, &headers, &Method::GET, &invalid).await;
            assert!(denied.is_err());
        }
        let result = prepare_link_query(auth, &provider, &headers, &Method::POST, &query).await;
        assert!(result.is_err());
        let result = prepare_query(auth, &provider, &headers, &Method::GET, &query).await;
        assert!(result.is_err());
        let result = prepare_query(auth, &provider, &anonymous, &Method::GET, &query).await;
        assert!(result.is_err());

        let anon_redirect = start(
            auth,
            &provider,
            &endpoint,
            &anonymous,
            &Method::POST,
            &anon.csrf_token,
        )
        .await
        .unwrap();
        let anon_url = Url::parse(anon_redirect.as_str()).unwrap();
        let anon_pairs: std::collections::BTreeMap<_, _> = anon_url.query_pairs().collect();
        let anon_query = format!("code=anonymous&state={}", anon_pairs["state"]);
        let result = prepare_link_query(auth, &provider, &headers, &Method::GET, &anon_query).await;
        assert!(result.is_err());
        let result = prepare_query(auth, &provider, &anonymous, &Method::GET, &anon_query).await;
        assert!(result.is_ok());

        let (left, right) = tokio::join!(
            prepare_link_query(auth, &provider, &headers, &Method::GET, &query),
            prepare_link_query(auth, &provider, &headers, &Method::GET, &query),
        );
        assert_ne!(left.is_ok(), right.is_ok());
        let input = left.or(right).unwrap();
        assert_eq!(format!("{input:?}"), "LinkExchangeInput([redacted])");
        let (code, pending) = input.into_parts();
        assert_eq!(code, "link+code");
        assert!(pending.matches_callback(&provider, &actor, state, unix_now().unwrap()));
        assert!(pending.matches_nonce(pairs["nonce"].as_ref()));
        let result = prepare_link_query(auth, &provider, &headers, &Method::GET, &query).await;
        assert!(result.is_err());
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

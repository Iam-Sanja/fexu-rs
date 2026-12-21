//! Explicitly mounted, single-issuer OIDC browser flow.

use super::callback_mfa;
use super::config::ProviderConfig;
use super::link_store::escape_html;
use super::provider::Provider;
use crate::routes::{append_cookie, auth_error};
use crate::{AuthConfig, AuthError, AuthService, ClientIp, CookieSameSite, Environment};
use axum::extract::{DefaultBodyLimit, RawQuery, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Router};
use serde::Deserialize;
use std::sync::Arc;
use url::Url;

mod link;

struct App {
    auth: AuthService,
    provider: Provider,
    authority: String,
}

fn configuration(
    settings: &AuthConfig,
    issuer: &str,
    client_id: &str,
) -> Result<(ProviderConfig, String), AuthError> {
    let invalid = || AuthError::Validation("invalid OIDC browser settings".into());
    let [origin] = settings.allowed_origins.as_slice() else {
        return Err(invalid());
    };
    let url = Url::parse(origin).map_err(|_| invalid())?;
    if settings.environment != Environment::Production
        || !settings.cookie_secure
        || settings.same_site != CookieSameSite::Lax
        || settings.cookie_name == settings.anonymous_cookie_name
        || settings.csrf_secret == settings.mfa_key
        || url.scheme() != "https"
        || url.origin().ascii_serialization() != *origin
    {
        return Err(invalid());
    }
    let callback = format!("{origin}/oidc/callback");
    let config = ProviderConfig::new(settings.environment, issuer, client_id, &callback)?;
    Ok((config, origin["https://".len()..].to_owned()))
}

/// Discover one deployment-configured public client and build its browser routes.
///
/// Merge at the root alongside the default auth routes, using the same service.
/// Requires production settings, Secure SameSite=Lax cookies and a single canonical
/// HTTPS allowed origin. Register that origin plus /oidc/callback at the issuer.
/// Serve /oidc over HTTPS, preserve the public authority and omit queries from logs.
/// Sign-in returns to / and linking returns to /auth/oidc/identities.
pub async fn oidc_routes(
    auth: AuthService,
    issuer: &str,
    client_id: &str,
) -> Result<Router, AuthError> {
    let (config, authority) = configuration(auth.config(), issuer, client_id)?;
    let app = Arc::new(App {
        auth,
        provider: Provider::discover(config).await?,
        authority,
    });
    Ok(Router::new()
        .route("/oidc", get(index))
        .route("/oidc/start", post(start))
        .route("/oidc/callback", get(callback))
        .route("/oidc/mfa", post(complete))
        .route("/oidc/link", post(link::start))
        .route("/oidc/review", post(link::review))
        .route("/oidc/confirm", post(link::confirm))
        .route("/oidc/cancel", post(link::cancel))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(from_fn_with_state(app.clone(), protect))
        .with_state(app))
}

fn matches_authority(request: &Request, expected: &str) -> bool {
    let mut hosts = request.headers().get_all(header::HOST).iter();
    let host = hosts.next();
    let authority = request.uri().authority();
    (host.is_some() || authority.is_some())
        && hosts.next().is_none()
        && host.is_none_or(|value| value.as_bytes() == expected.as_bytes())
        && authority.is_none_or(|value| value.as_str() == expected)
}

async fn protect(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let mut response = if matches_authority(&request, &app.authority)
        && matches!(*request.method(), Method::GET | Method::POST)
    {
        next.run(request).await
    } else {
        auth_error(AuthError::Forbidden)
    };
    // Never echo extractor errors, credentials, raw query parameters or issuer errors.
    if response.status().is_client_error() && response.status() != StatusCode::TOO_MANY_REQUESTS {
        response = auth_error(AuthError::Forbidden);
    }
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("origin"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; base-uri 'none'; frame-ancestors 'none'"),
    );
    response
}

struct Rejected(AuthError);

impl From<AuthError> for Rejected {
    fn from(error: AuthError) -> Self {
        Self(error)
    }
}

impl IntoResponse for Rejected {
    fn into_response(self) -> Response {
        match self.0 {
            AuthError::RateLimited => auth_error(AuthError::RateLimited),
            _ => auth_error(AuthError::Forbidden),
        }
    }
}

type Reply = Result<Response, Rejected>;

fn page(title: &str, body: String) -> Response {
    Html(format!(
        "<!doctype html><html lang=en><meta charset=utf-8>\
         <title>{title}</title><h1>{title}</h1>{body}</html>"
    ))
    .into_response()
}

fn has_user_cookie(auth: &AuthService, headers: &HeaderMap) -> bool {
    crate::cookie::read_cookie(headers, &auth.config().cookie_name).is_some()
}

async fn index(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply {
    app.auth.presented_origin_allowed(&headers)?;
    if has_user_cookie(&app.auth, &headers) {
        let csrf = app.auth.csrf_from_request(&headers).await?;
        return Ok(link::prompt(&csrf));
    }
    let session = app.auth.ensure_anonymous_session(&headers).await?;
    let mut response = page(
        "OpenID Connect",
        format!(
            "<form method=post action=/oidc/start>\
             <input type=hidden name=csrf value=\"{}\">\
             <button>Sign in</button></form>",
            escape_html(&session.csrf_token)
        ),
    );
    if let Some(cookie) = session.cookie {
        append_cookie(&mut response, &cookie);
    }
    Ok(response)
}

#[derive(Deserialize)]
struct StartForm {
    csrf: String,
}

#[derive(Deserialize)]
struct FactorForm {
    csrf: String,
    challenge: String,
    code: String,
}

async fn start(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Form(form): Form<StartForm>,
) -> Reply {
    let url = app
        .provider
        .start(&app.auth, &headers, &Method::POST, &form.csrf)
        .await?;
    Ok(Redirect::to(url.as_str()).into_response())
}

fn signed_in(issued: crate::IssuedSession) -> Response {
    let mut response = Redirect::to("/").into_response();
    append_cookie(&mut response, &issued.cookie);
    for cookie in issued.clear_cookies {
        append_cookie(&mut response, &cookie);
    }
    response
}

async fn callback(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Reply {
    let query = query.as_deref().unwrap_or_default();
    if has_user_cookie(&app.auth, &headers) {
        return link::callback(&app, &headers, query).await;
    }
    let login = app
        .provider
        .login_callback(&app.auth, &headers, &Method::GET, query)
        .await;
    match login {
        Ok(issued) => Ok(signed_in(issued)),
        Err(AuthError::MfaPending(pending)) => {
            let session = app.auth.ensure_anonymous_session(&headers).await?;
            if session.cookie.is_some() {
                return Err(AuthError::Forbidden.into());
            }
            Ok(page(
                "Verify sign-in",
                format!(
                    "<form method=post action=/oidc/mfa>\
                     <input type=hidden name=csrf value=\"{}\">\
                     <input type=hidden name=challenge value=\"{}\">\
                     <label>Authenticator or recovery code \
                     <input name=code autocomplete=one-time-code required></label>\
                     <button>Verify</button></form>",
                    escape_html(&session.csrf_token),
                    escape_html(&pending.challenge)
                ),
            ))
        }
        Err(error) => Err(error.into()),
    }
}

async fn complete(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    peer: ClientIp,
    Form(form): Form<FactorForm>,
) -> Reply {
    let client = app.auth.client_key(&headers, &peer.0);
    let issued = callback_mfa::complete(
        &app.auth,
        &headers,
        &Method::POST,
        &form.csrf,
        &form.challenge,
        &form.code,
        &client,
    )
    .await?;
    Ok(signed_in(issued))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insecure_or_ambiguous_settings_fail_before_discovery() {
        let mut settings = AuthConfig::development();
        let valid = |config: &AuthConfig| {
            configuration(config, "https://issuer.example.test", "client").is_ok()
        };
        settings.allowed_origins = vec!["https://app.example.test".into()];
        settings.cookie_secure = true;
        assert!(!valid(&settings));
        settings.environment = Environment::Production;
        assert!(valid(&settings));
        settings.cookie_secure = false;
        assert!(!valid(&settings));
        settings.cookie_secure = true;
        settings.same_site = CookieSameSite::Strict;
        assert!(!valid(&settings));
        settings.same_site = CookieSameSite::Lax;
        settings.allowed_origins.push("https://other.test".into());
        assert!(!valid(&settings));
        for bad in [
            "http://app.test",
            "https://app.test/path",
            "https://localhost",
        ] {
            settings.allowed_origins = vec![bad.into()];
            assert!(!valid(&settings));
        }
    }
}

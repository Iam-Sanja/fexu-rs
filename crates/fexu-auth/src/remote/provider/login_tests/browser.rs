//! Mounted test routes only. Chromium navigates between two distinct HTTPS sites.

use super::*;
use crate::routes::append_cookie;
use axum::extract::{RawQuery, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Router};
use serde::Deserialize;
use std::process::Command;
use url::Url;

#[derive(Clone)]
struct Fixture {
    auth: AuthService,
    provider: Arc<Provider>,
    issuer: Issuer,
}

#[derive(Deserialize)]
struct StartForm {
    #[serde(default)]
    csrf: String,
}

#[derive(Deserialize)]
struct FactorForm {
    csrf: String,
    challenge: String,
    code: String,
}

async fn index(State(app): State<Fixture>, headers: HeaderMap) -> Response {
    let session = app.auth.ensure_anonymous_session(&headers).await.unwrap();
    let mut response = Html(format!(
        "<form method=post action=/start>\
         <input type=hidden name=csrf value=\"{}\">\
         <button>Sign in</button></form>",
        session.csrf_token
    ))
    .into_response();
    if let Some(cookie) = session.cookie {
        append_cookie(&mut response, &cookie);
    }
    response
}

async fn start(
    State(app): State<Fixture>,
    headers: HeaderMap,
    method: Method,
    Form(form): Form<StartForm>,
) -> Response {
    let redirect = app
        .provider
        .start(&app.auth, &headers, &method, &form.csrf)
        .await;
    match redirect {
        Ok(url) => Redirect::to(url.as_str()).into_response(),
        Err(_) => StatusCode::FORBIDDEN.into_response(),
    }
}

async fn authorize(
    State(app): State<Fixture>,
    headers: HeaderMap,
    method: Method,
    RawQuery(query): RawQuery,
) -> Response {
    if headers.contains_key(header::COOKIE) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if method == Method::GET {
        return Html("<form method=post><button>Approve</button></form>").into_response();
    }
    let mut url = Url::parse(ISSUER).unwrap();
    url.set_path("/authorize");
    url.set_query(query.as_deref());
    let Some(query) = app.issuer.authorize_url(&url, Case::Valid) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    Redirect::to(&format!("{CALLBACK}?{query}")).into_response()
}

fn signed_in(issued: IssuedSession) -> Response {
    let mut response = Redirect::to("/me").into_response();
    append_cookie(&mut response, &issued.cookie);
    for cookie in issued.clear_cookies {
        append_cookie(&mut response, &cookie);
    }
    response
}

async fn callback(
    State(app): State<Fixture>,
    headers: HeaderMap,
    method: Method,
    RawQuery(query): RawQuery,
) -> Response {
    let query = query.as_deref().unwrap_or_default();
    let future = app
        .provider
        .login_callback(&app.auth, &headers, &method, query);
    match app.issuer.run(future).await {
        Ok(issued) => signed_in(issued),
        Err(AuthError::MfaPending(pending)) => {
            let session = app.auth.ensure_anonymous_session(&headers).await.unwrap();
            assert!(session.cookie.is_none());
            // Only server-generated, URL-safe values are rendered in this fixture.
            Html(format!(
                "<form method=post action=/mfa>\
                 <input type=hidden name=csrf value=\"{}\">\
                 <input type=hidden name=challenge value=\"{}\">\
                 <input name=code autocomplete=off>\
                 <button>Verify</button></form>",
                session.csrf_token, pending.challenge
            ))
            .into_response()
        }
        Err(_) => StatusCode::FORBIDDEN.into_response(),
    }
}

async fn complete(
    State(app): State<Fixture>,
    headers: HeaderMap,
    method: Method,
    Form(form): Form<FactorForm>,
) -> Response {
    let result = callback_mfa::complete(
        &app.auth,
        &headers,
        &method,
        &form.csrf,
        &form.challenge,
        &form.code,
        "chromium",
    )
    .await;
    match result {
        Ok(issued) => signed_in(issued),
        Err(_) => StatusCode::FORBIDDEN.into_response(),
    }
}

async fn me(State(app): State<Fixture>, headers: HeaderMap) -> Response {
    match app.auth.authenticate(&headers, &Method::GET).await {
        Ok(user) if user.email == EMAIL => Html("Signed in").into_response(),
        _ => StatusCode::UNAUTHORIZED.into_response(),
    }
}

async fn private_headers(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("origin"));
    response
}

fn routes(app: Fixture) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/start", post(start))
        .route("/authorize", get(authorize).post(authorize))
        .route("/oidc/callback", get(callback))
        .route("/mfa", post(complete))
        .route("/me", get(me))
        .layer(axum::middleware::map_response(private_headers))
        .with_state(app)
}

#[tokio::test]
#[ignore = "requires Node, OpenSSL and Playwright Chromium in tests/browser"]
async fn oidc_browser_login() {
    let db = fexu_db::connect("sqlite::memory:").await.unwrap();
    crate::apply_migrations(&db).await.unwrap();
    let mut settings = AuthConfig::development()
        .with_cookie_namespace("oidctest")
        .unwrap();
    settings.cookie_secure = true;
    let origin = Url::parse(CALLBACK).unwrap().origin().ascii_serialization();
    settings.allowed_origins = vec![origin.clone()];
    let auth = AuthService::new(db, settings);
    let password = crate::password::ephemeral_password();
    auth.create_user(EMAIL, &password, false, false)
        .await
        .unwrap();
    let mut owner = Owner::login(&auth, &password).await;
    owner
        .headers
        .insert(header::ORIGIN, origin.parse().unwrap());
    let issuer = Issuer::new();
    let provider = issuer
        .run(Provider::discover(config(ISSUER)))
        .await
        .unwrap();
    issuer
        .run(owner.link(&auth, &provider, &issuer, &password))
        .await;
    auth.begin_totp(&owner.actor, &password).await.unwrap();
    let user = owner.actor.id;
    let (current, _) = codes(&auth, user).await;
    let recovery = auth.confirm_totp(&owner.actor, &current).await.unwrap();
    let code = recovery.codes.into_iter().next().unwrap();
    let before = session_count(&auth, user).await;
    let exchanges = issuer.exchanges();

    let app = routes(Fixture {
        auth: auth.clone(),
        provider: Arc::new(provider),
        issuer: issuer.clone(),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let status = tokio::task::spawn_blocking(move || {
        Command::new("node")
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/browser"))
            .arg("oidc-login.cjs")
            .arg(port.to_string())
            .env("FEXU_TEST_RECOVERY", code)
            .status()
            .unwrap()
    })
    .await
    .unwrap();
    server.abort();
    assert!(status.success());
    assert_eq!(issuer.exchanges(), exchanges + 1);
    assert_eq!(session_count(&auth, user).await, before + 1);
    assert!(!crate::RemoteProtocol::Oidc.is_implemented());
}

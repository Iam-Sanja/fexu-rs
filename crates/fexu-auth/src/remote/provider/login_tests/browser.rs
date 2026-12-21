//! Use the same OIDC router and example pages as a real application.

use super::*;
use axum::extract::{RawQuery, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use std::process::Command;
use tower::ServiceExt;
use url::Url;

#[path = "../../../../examples/oidc_login/site.rs"]
mod site;

async fn authorize(
    State(issuer): State<Issuer>,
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
    let Some(query) = issuer.authorize_url(&url, Case::Valid) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    Redirect::to(&format!("{CALLBACK}?{query}")).into_response()
}

async fn with_issuer(State(issuer): State<Issuer>, request: Request, next: Next) -> Response {
    issuer.run(next.run(request)).await
}

pub(super) fn settings() -> AuthConfig {
    let mut settings = AuthConfig::development()
        .with_cookie_namespace("oidctest")
        .unwrap();
    settings.environment = Environment::Production;
    settings.cookie_secure = true;
    settings.allowed_origins = vec![Url::parse(CALLBACK).unwrap().origin().ascii_serialization()];
    settings
}

pub(super) fn local(auth: &AuthService) -> Router {
    crate::mount(Router::new()).with_state(crate::AppState {
        db: auth.database().clone(),
        auth: Some(auth.clone()),
        mail: None,
    })
}

#[tokio::test]
async fn oidc_routes_require_explicit_mount_and_pinned_authority() {
    let db = fexu_db::connect("sqlite::memory:").await.unwrap();
    let auth = AuthService::new(db, settings());
    let request = |host: &str| {
        axum::http::Request::builder()
            .uri("/oidc")
            .header(header::HOST, host)
            .body(axum::body::Body::empty())
            .unwrap()
    };
    let response = local(&auth)
        .oneshot(request("app.fexu.test"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let issuer = Issuer::new();
    let routes = issuer
        .run(crate::oidc_routes(auth, ISSUER, "fexu-test"))
        .await
        .unwrap();
    let response = routes.oneshot(request("other.example.test")).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    assert_eq!(issuer.exchanges(), 0);
}

async fn chromium(port: u16, variable: &'static str, secret: String) {
    let status = tokio::task::spawn_blocking(move || {
        Command::new("node")
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/browser"))
            .arg("oidc-login.cjs")
            .arg(port.to_string())
            .env(variable, secret)
            .status()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(status.success());
}

#[tokio::test]
#[ignore = "requires Node, OpenSSL and Playwright Chromium in tests/browser"]
async fn oidc_browser_login() {
    let db = fexu_db::connect("sqlite::memory:").await.unwrap();
    crate::apply_migrations(&db).await.unwrap();
    let auth = AuthService::new(db, settings());
    let password = crate::password::ephemeral_password();
    auth.create_user(EMAIL, &password, false, false)
        .await
        .unwrap();
    let owner = Owner::login(&auth, &password).await;
    let issuer = Issuer::new();
    let oidc = issuer
        .run(crate::oidc_routes(auth.clone(), ISSUER, "fexu-test"))
        .await
        .unwrap()
        .layer(from_fn_with_state(issuer.clone(), with_issuer));
    let app = Router::new()
        .route("/authorize", get(authorize).post(authorize))
        .with_state(issuer.clone())
        .merge(local(&auth))
        .merge(oidc)
        .merge(site::pages());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let user = owner.actor.id;
    let before = session_count(&auth, user).await;
    chromium(port, "FEXU_TEST_PASSWORD", password.clone()).await;
    assert_eq!(owner.links(&auth).await, 1);
    assert_eq!(issuer.exchanges(), 3);
    assert_eq!(session_count(&auth, user).await, before);

    auth.begin_totp(&owner.actor, &password).await.unwrap();
    let (current, _) = codes(&auth, user).await;
    let recovery = auth.confirm_totp(&owner.actor, &current).await.unwrap();
    let code = recovery.codes.into_iter().next().unwrap();
    let before = session_count(&auth, user).await;
    chromium(port, "FEXU_TEST_RECOVERY", code).await;
    server.abort();
    assert_eq!(issuer.exchanges(), 4);
    assert_eq!(session_count(&auth, user).await, before + 1);
    assert!(crate::RemoteProtocol::Oidc.is_implemented());
}

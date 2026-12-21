//! Exercise the mounted HTTP boundary with a signed, task-local issuer.

use super::*;
use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;
use url::Url;

const ORIGIN: &str = "https://app.fexu.test";

async fn send(app: &Router, cookies: &HeaderMap, mut request: Request<Body>) -> Response {
    let fields = request.headers_mut();
    fields.insert(header::HOST, "app.fexu.test".parse().unwrap());
    fields.insert(header::ORIGIN, ORIGIN.parse().unwrap());
    if let Some(cookie) = cookies.get(header::COOKIE) {
        fields.insert(header::COOKIE, cookie.clone());
    }
    app.clone().oneshot(request).await.unwrap()
}

async fn get(app: &Router, cookies: &HeaderMap, path: &str) -> Response {
    let request = Request::get(path).body(Body::empty()).unwrap();
    send(app, cookies, request).await
}

async fn form(app: &Router, browser: &Browser, path: &str, body: String) -> Response {
    let request = Request::post(path)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body))
        .unwrap();
    send(app, &browser.headers, request).await
}

async fn payload(response: Response) -> Value {
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn session(response: &Response) -> HeaderMap {
    let mut cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap())
        .filter(|value| value.starts_with("oidctest_session="));
    let cookie = cookies.next().unwrap();
    assert!(cookies.next().is_none());
    assert!(cookie.contains("HttpOnly") && cookie.contains("Secure"));
    headers(cookie)
}

fn denied(response: Response) {
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    assert!(!response.headers().contains_key(header::LOCATION));
}

async fn logout(app: &Router, cookies: &HeaderMap, csrf: &str) {
    let request = Request::post("/auth/logout")
        .header(crate::csrf_header_name(), csrf)
        .body(Body::empty())
        .unwrap();
    let response = send(app, cookies, request).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

async fn start(app: &Router, issuer: &Issuer, browser: &Browser) -> String {
    let body = format!("csrf={}", browser.csrf);
    let response = form(app, browser, "/oidc/start", body).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let url = Url::parse(response.headers()[header::LOCATION].to_str().unwrap()).unwrap();
    let query = issuer.authorize_url(&url, Case::Valid).unwrap();
    format!("/oidc/callback?{query}")
}

async fn logout_during_exchange(app: &Router, auth: &AuthService, issuer: &Issuer, user: Uuid) {
    let browser = Browser::new(auth).await;
    let callback = start(app, issuer, &browser).await;
    let before = session_count(auth, user).await;
    let exchanges = issuer.exchanges();
    let (ready, resume) = issuer.pause_next_token();
    let pending = get(app, &browser.headers, &callback);
    let sign_out = async {
        ready.await.unwrap();
        // State has already been consumed. A duplicate cannot spend another code.
        denied(get(app, &browser.headers, &callback).await);
        logout(app, &browser.headers, &browser.csrf).await;
        resume.send(()).unwrap();
    };
    let (late, ()) = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(pending, sign_out)
    })
    .await
    .expect("logout must complete while the token response is held");
    denied(late);
    denied(get(app, &browser.headers, &callback).await);
    assert_eq!(issuer.exchanges(), exchanges + 1);
    assert_eq!(session_count(auth, user).await, before);
}

async fn check_user(app: &Router, cookies: &HeaderMap, user: Uuid) {
    let me = payload(get(app, cookies, "/auth/me").await).await;
    assert_eq!(me["id"], json!(user));
    assert_eq!(me["is_active"], json!(true));
    assert_eq!(me["is_staff"], json!(false));
    assert_eq!(me["is_superuser"], json!(false));
}

async fn rollback(
    app: &Router,
    auth: &AuthService,
    issuer: &Issuer,
    owner: &Owner,
    password: &str,
) {
    let browser = Browser::new(auth).await;
    let callback = start(app, issuer, &browser).await;
    let response = get(app, &browser.headers, &callback).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/");
    let cookies = session(&response);
    let actor = auth.authenticate(&cookies, &Method::GET).await.unwrap();
    assert_ne!(actor.session_id, browser.id);
    assert_ne!(actor.session_id, owner.actor.session_id);
    assert!(auth
        .authenticate_browser_form(&browser.headers, &Method::GET, "")
        .await
        .is_err());
    // The signed provider advertises staff, superuser and an existing admin role.
    check_user(app, &cookies, owner.actor.id).await;
    assert!(auth.list_user_role_names().await.unwrap().is_empty());

    // Restart with the same keys and database, without discovery or OIDC routes.
    let exchanges = issuer.exchanges();
    let restarted = AuthService::new(auth.database().clone(), auth.config().clone());
    let local = browser::local(&restarted);
    for path in ["/oidc", callback.as_str()] {
        let response = get(&local, &cookies, path).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
    check_user(&local, &cookies, owner.actor.id).await;
    let csrf = payload(get(&local, &cookies, "/auth/csrf").await).await;
    logout(&local, &cookies, csrf["csrf_token"].as_str().unwrap()).await;
    let stale = get(&local, &cookies, "/auth/me").await;
    assert_eq!(stale.status(), StatusCode::UNAUTHORIZED);

    let body = json!({"email": EMAIL, "password": password});
    let request = Request::post("/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = send(&local, &HeaderMap::new(), request).await;
    assert_eq!(response.status(), StatusCode::OK);
    let fresh = session(&response);
    check_user(&local, &fresh, owner.actor.id).await;
    let body = payload(response).await;
    logout(&local, &fresh, body["csrf_token"].as_str().unwrap()).await;
    assert_eq!(owner.links(&restarted).await, 1);
    assert_eq!(issuer.exchanges(), exchanges);
}

async fn challenge(app: &Router, issuer: &Issuer, browser: &Browser, code: &str) -> String {
    let callback = start(app, issuer, browser).await;
    let response = get(app, &browser.headers, &callback).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
    let html = std::str::from_utf8(&bytes).unwrap();
    let (_, value) = html.split_once("name=challenge value=\"").unwrap();
    let (challenge, _) = value.split_once('"').unwrap();
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("csrf", &browser.csrf)
        .append_pair("challenge", challenge)
        .append_pair("code", code)
        .finish()
}

async fn recovery(
    app: &Router,
    auth: &AuthService,
    issuer: &Issuer,
    owner: &Owner,
    password: &str,
) {
    let user = owner.actor.id;
    auth.begin_totp(&owner.actor, password).await.unwrap();
    let (current, _) = codes(auth, user).await;
    let recovery = auth.confirm_totp(&owner.actor, &current).await.unwrap();
    let code = &recovery.codes[0];
    let before = session_count(auth, user).await;

    let old = Browser::new(auth).await;
    let pending = challenge(app, issuer, &old, code).await;
    logout(app, &old.headers, &old.csrf).await;
    denied(form(app, &old, "/oidc/mfa", pending).await);
    assert_eq!(session_count(auth, user).await, before);

    // Rejection after logout must not spend the code. A new challenge can spend it once.
    let new = Browser::new(auth).await;
    let pending = challenge(app, issuer, &new, code).await;
    let response = form(app, &new, "/oidc/mfa", pending).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    check_user(app, &session(&response), user).await;
    let other = Browser::new(auth).await;
    let replay = challenge(app, issuer, &other, code).await;
    denied(form(app, &other, "/oidc/mfa", replay).await);
    assert_eq!(session_count(auth, user).await, before + 1);
}

async fn http_contract(db: &DatabaseConnection) {
    crate::apply_migrations(db).await.unwrap();
    let auth = AuthService::new(db.clone(), browser::settings());
    let password = crate::password::ephemeral_password();
    auth.create_user(EMAIL, &password, false, false)
        .await
        .unwrap();
    auth.ensure_role("admin").await.unwrap();
    let mut owner = Owner::login(&auth, &password).await;
    owner
        .headers
        .insert(header::ORIGIN, ORIGIN.parse().unwrap());
    let issuer = Issuer::new();
    issuer
        .run(async {
            let provider = Provider::discover(config(ISSUER)).await.unwrap();
            owner.link(&auth, &provider, &issuer, &password).await;
            let oidc = crate::oidc_routes(auth.clone(), ISSUER, "fexu-test")
                .await
                .unwrap();
            let app = browser::local(&auth).merge(oidc);
            logout_during_exchange(&app, &auth, &issuer, owner.actor.id).await;
            rollback(&app, &auth, &issuer, &owner, &password).await;
            recovery(&app, &auth, &issuer, &owner, &password).await;
        })
        .await;
}

#[tokio::test]
async fn sqlite_oidc_signed_login_http() {
    let db = fexu_db::connect("sqlite::memory:").await.unwrap();
    http_contract(&db).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn postgres_oidc_signed_login_http() {
    let url = std::env::var("DATABASE_URL").unwrap();
    let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
    let db = fexu_db::connect(fixture.url()).await.unwrap();
    http_contract(&db).await;
    db.close().await.unwrap();
    fixture.drop_database().await.unwrap();
}

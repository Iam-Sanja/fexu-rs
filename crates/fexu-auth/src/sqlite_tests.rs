use crate::password::ephemeral_password;
use crate::{AuthConfig, AuthError, AuthService, Environment};
use fexu_db::driver::{ConnectionTrait, DatabaseBackend, Statement};

fn memory() -> &'static str {
    "sqlite::memory:"
}

async fn service(config: AuthConfig) -> AuthService {
    let db = fexu_db::connect(memory()).await.expect("sqlite");
    crate::apply_migrations(&db).await.expect("auth schema");
    AuthService::new(db, config)
}

#[tokio::test]
async fn sessions_permissions_and_repeatable_migrations() {
    let auth = service(AuthConfig::development()).await;
    let password = ephemeral_password();
    let user = auth
        .create_user(" Admin@Example.com ", &password, true, false)
        .await
        .expect("user");
    assert_eq!(user.email, "admin@example.com");
    assert!(user.is_staff);
    assert!(!user.is_superuser);
    let duplicate = auth
        .create_user("admin@example.com", &password, false, false)
        .await;
    assert!(matches!(duplicate, Err(AuthError::Validation(_))));

    assert!(matches!(
        auth.login("missing@example.com", &password, "peer").await,
        Err(AuthError::InvalidCredentials)
    ));
    assert!(matches!(
        auth.login("admin@example.com", &ephemeral_password(), "peer")
            .await,
        Err(AuthError::InvalidCredentials)
    ));

    let issued = auth
        .login("admin@example.com", &password, "peer")
        .await
        .expect("login");
    assert!(issued.cookie.starts_with("fexu_session="));
    assert!(!issued.cookie.contains("Secure"));
    assert!(issued.cookie.contains("HttpOnly"));
    assert!(issued.cookie.contains("SameSite=Lax"));
    assert!(!issued.cookie.contains("Domain="));
    let public = serde_json::to_string(&issued.user).unwrap();
    assert!(!public.contains("password"));
    assert!(!public.contains(&issued.token));
    assert_ne!(issued.token, issued.csrf_token);

    let row = auth
        .database()
        .query_one(Statement::from_string(
            DatabaseBackend::Sqlite,
            "SELECT token_hash, csrf_token_hash FROM _fexu_sessions",
        ))
        .await
        .unwrap()
        .unwrap();
    let token_hash: String = row.try_get("", "token_hash").unwrap();
    let csrf_hash: String = row.try_get("", "csrf_token_hash").unwrap();
    assert_eq!(token_hash.len(), 64);
    assert_ne!(token_hash, issued.token);
    assert_ne!(csrf_hash, issued.csrf_token);

    let current = auth
        .authenticate_token(&issued.token)
        .await
        .expect("session");
    assert_eq!(current.id, user.id);
    assert!(matches!(
        auth.authenticate_token("not-a-session").await,
        Err(AuthError::Unauthenticated)
    ));
    assert!(matches!(
        auth.authorize(&current, None, "read").await,
        Err(AuthError::Forbidden)
    ));
    auth.authorize(&current, Some("authenticated"), "read")
        .await
        .unwrap();
    assert!(matches!(
        auth.authorize(&current, Some("notes"), "read").await,
        Err(AuthError::Forbidden)
    ));
    auth.grant_permission("editor", "notes.read").await.unwrap();
    auth.assign_role("admin@example.com", "editor")
        .await
        .unwrap();
    auth.authorize(&current, Some("notes"), "read")
        .await
        .unwrap();
    assert!(matches!(
        auth.authorize(&current, Some("notes"), "create").await,
        Err(AuthError::Forbidden)
    ));
    auth.grant_permission("editor", "notes.create")
        .await
        .unwrap();
    auth.grant_permission("editor", "notes.update")
        .await
        .unwrap();
    auth.grant_permission("editor", "notes.delete")
        .await
        .unwrap();
    auth.authorize(&current, Some("notes"), "create")
        .await
        .unwrap();
    auth.authorize(&current, Some("notes"), "update")
        .await
        .unwrap();
    auth.authorize(&current, Some("notes"), "delete")
        .await
        .unwrap();
    auth.revoke_permission("editor", "notes.delete")
        .await
        .unwrap();
    assert!(matches!(
        auth.authorize(&current, Some("notes"), "delete").await,
        Err(AuthError::Forbidden)
    ));

    let root_password = ephemeral_password();
    auth.create_user("root@example.com", &root_password, true, true)
        .await
        .unwrap();
    let root = auth
        .login("root@example.com", &root_password, "root")
        .await
        .unwrap();
    let root_user = auth.authenticate_token(&root.token).await.unwrap();
    auth.authorize(&root_user, Some("notes"), "delete")
        .await
        .unwrap();

    let rotated = auth.rotate_session(&issued.token).await.unwrap();
    assert_ne!(rotated.token, issued.token);
    assert!(matches!(
        auth.authenticate_token(&issued.token).await,
        Err(AuthError::Unauthenticated)
    ));
    auth.authenticate_token(&rotated.token).await.unwrap();
    let expiries = expiries_for(auth.database(), &user.id.to_string()).await;
    assert!(expiries.len() >= 2);
    assert!(expiries.iter().all(|value| *value == expiries[0]));

    let rotated_user = auth.authenticate_token(&rotated.token).await.unwrap();
    let updated = ephemeral_password();
    auth.change_password(&rotated_user, &password, &updated)
        .await
        .unwrap();
    assert!(matches!(
        auth.authenticate_token(&rotated.token).await,
        Err(AuthError::Unauthenticated)
    ));
    assert!(matches!(
        auth.login("admin@example.com", &password, "peer").await,
        Err(AuthError::InvalidCredentials)
    ));
    let again = auth
        .login("admin@example.com", &updated, "peer")
        .await
        .unwrap();
    auth.set_user_active("admin@example.com", false)
        .await
        .unwrap();
    assert!(matches!(
        auth.authenticate_token(&again.token).await,
        Err(AuthError::Unauthenticated)
    ));
    assert!(matches!(
        auth.login("admin@example.com", &updated, "peer").await,
        Err(AuthError::InvalidCredentials)
    ));

    let applied = crate::apply_migrations(auth.database()).await.unwrap();
    assert!(applied.is_empty());
    let history = auth
        .database()
        .query_all(Statement::from_string(
            DatabaseBackend::Sqlite,
            "SELECT id FROM _fexu_auth_migrations ORDER BY id",
        ))
        .await
        .unwrap();
    let ids = history
        .iter()
        .map(|row| row.try_get::<String>("", "id").unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        vec![
            "0001_auth_schema".to_owned(),
            "0002_admin_journal".to_owned(),
            "0003_audit_operation".to_owned(),
            "0004_password_reset".to_owned(),
            "0005_anonymous_sessions".to_owned(),
            "0006_account_security".to_owned(),
            "0007_oidc_transactions".to_owned(),
            "0008_oidc_links".to_owned(),
            "0009_oidc_link_transactions".to_owned(),
            "0010_oidc_link_candidates".to_owned()
        ]
    );
    assert_eq!(auth.list_users().await.unwrap().len(), 2);
}

#[tokio::test]
async fn expired_idle_and_secure_cookie() {
    let mut expired = AuthConfig::development();
    expired.session_ttl_secs = 0;
    let auth = service(expired).await;
    let password = ephemeral_password();
    auth.create_user("short@example.com", &password, false, false)
        .await
        .unwrap();
    let issued = auth
        .login("short@example.com", &password, "peer")
        .await
        .unwrap();
    assert!(matches!(
        auth.authenticate_token(&issued.token).await,
        Err(AuthError::Unauthenticated)
    ));
    assert!(matches!(
        auth.rotate_session(&issued.token).await,
        Err(AuthError::Unauthenticated)
    ));

    let mut idle = AuthConfig::development();
    idle.idle_timeout_secs = -1;
    let auth = service(idle).await;
    let password = ephemeral_password();
    auth.create_user("idle@example.com", &password, false, false)
        .await
        .unwrap();
    let issued = auth
        .login("idle@example.com", &password, "peer")
        .await
        .unwrap();
    assert!(matches!(
        auth.authenticate_token(&issued.token).await,
        Err(AuthError::Unauthenticated)
    ));

    let mut secure = AuthConfig::development();
    secure.environment = Environment::Production;
    secure.cookie_secure = true;
    let auth = service(secure).await;
    let password = ephemeral_password();
    auth.create_user("secure@example.com", &password, false, false)
        .await
        .unwrap();
    let issued = auth
        .login("secure@example.com", &password, "peer")
        .await
        .unwrap();
    assert!(issued.cookie.contains("Secure"));
    assert!(issued.cookie.contains("HttpOnly"));
    let cleared = auth.logout(Some(&issued.token)).await.unwrap();
    assert!(cleared.contains("Max-Age=0"));
    assert!(cleared.contains("Secure"));
    assert!(matches!(
        auth.authenticate_token(&issued.token).await,
        Err(AuthError::Unauthenticated)
    ));
    assert!(auth.logout(None).await.unwrap().contains("Max-Age=0"));
}

#[tokio::test]
async fn login_rate_limit_and_proxy_header() {
    let mut config = AuthConfig::development();
    config.login_max_attempts = 2;
    let auth = service(config).await;
    let password = ephemeral_password();
    let wrong = ephemeral_password();
    auth.create_user("limit@example.com", &password, false, false)
        .await
        .unwrap();
    assert!(matches!(
        auth.login("limit@example.com", &wrong, "10.0.0.1").await,
        Err(AuthError::InvalidCredentials)
    ));
    assert!(matches!(
        auth.login("limit@example.com", &wrong, "10.0.0.1").await,
        Err(AuthError::InvalidCredentials)
    ));
    assert!(matches!(
        auth.login("limit@example.com", &password, "10.0.0.1").await,
        Err(AuthError::RateLimited)
    ));
    auth.login("limit@example.com", &password, "10.0.0.2")
        .await
        .unwrap();

    let mut headers = axum::http::HeaderMap::new();
    headers.insert("x-forwarded-for", "203.0.113.5, 10.0.0.1".parse().unwrap());
    assert_eq!(auth.client_key(&headers, "127.0.0.1"), "127.0.0.1");
    let mut trusting = AuthConfig::development();
    trusting.trust_proxy = true;
    let unlisted = AuthService::new(auth.database().clone(), trusting.clone());
    assert_eq!(unlisted.client_key(&headers, "127.0.0.1"), "127.0.0.1");
    trusting.trusted_proxies = vec!["127.0.0.1".to_owned()];
    let trusting = AuthService::new(auth.database().clone(), trusting);
    assert_eq!(trusting.client_key(&headers, "127.0.0.1"), "203.0.113.5");
    assert_eq!(trusting.client_key(&headers, "10.1.1.1"), "10.1.1.1");
    headers.insert("x-forwarded-host", "https://evil.example".parse().unwrap());
    headers.insert("origin", "https://evil.example".parse().unwrap());
    assert!(trusting.presented_origin_allowed(&headers).is_err());
}

#[tokio::test]
async fn proxy_peer_trust_never_expands_browser_origins() {
    use axum::http::{HeaderMap, Method};

    let mut config = AuthConfig::development();
    config.allowed_origins = vec!["https://shop.example.test:8443".into()];
    config.cookie_secure = true;
    config.trusted_proxies = vec!["192.0.2.1".into()];
    let auth = service(config.clone()).await;
    let password = ephemeral_password();
    let email = "origin-policy@example.test";
    auth.create_user(email, &password, false, false)
        .await
        .expect("origin policy user");
    let issued = auth.login(email, &password, "192.0.2.1").await.unwrap();
    let cookie = format!("{}={}", config.cookie_name, issued.token);

    for trust in [false, true] {
        config.trust_proxy = trust;
        let auth = AuthService::new(auth.database().clone(), config.clone());
        let mut headers = HeaderMap::new();
        headers.insert("cookie", cookie.parse().unwrap());
        headers.insert("x-csrf-token", issued.csrf_token.parse().unwrap());
        headers.insert("x-forwarded-for", "192.0.2.9".parse().unwrap());
        let expected = if trust { "192.0.2.9" } else { "192.0.2.1" };
        assert_eq!(auth.client_key(&headers, "192.0.2.1"), expected);
        assert_eq!(auth.client_key(&headers, "192.0.2.2"), "192.0.2.2");

        let proxy_headers = [
            ("host", "other.example.test"),
            ("x-forwarded-host", "other.example.test"),
            ("forwarded", "host=other.example.test;proto=https"),
            ("x-forwarded-proto", "https"),
            ("x-forwarded-port", "443"),
        ];
        for (name, value) in proxy_headers {
            let mut single = headers.clone();
            single.insert(name, value.parse().unwrap());
            let foreign = "https://other.example.test";
            single.insert("origin", foreign.parse().unwrap());
            let result = auth.authenticate(&single, &Method::POST).await;
            assert!(matches!(result, Err(AuthError::OriginRejected)), "{name}");
        }

        for (name, value) in proxy_headers {
            headers.insert(name, value.parse().unwrap());
        }
        // The configured public origin requires its explicit port.
        headers.insert("origin", "https://shop.example.test".parse().unwrap());
        let result = auth.authenticate(&headers, &Method::POST).await;
        assert!(matches!(result, Err(AuthError::OriginRejected)));
        headers.remove("origin");
        let result = auth.authenticate(&headers, &Method::POST).await;
        assert!(matches!(result, Err(AuthError::OriginRejected)));
        let referer = "https://shop.example.test:8443/admin";
        headers.insert("referer", referer.parse().unwrap());
        auth.authenticate(&headers, &Method::POST).await.unwrap();

        // A valid Referer cannot override an explicit foreign Origin.
        headers.insert("origin", "https://other.example.test".parse().unwrap());
        let result = auth.authenticate(&headers, &Method::POST).await;
        assert!(matches!(result, Err(AuthError::OriginRejected)));

        headers.remove("referer");
        headers.insert("origin", config.allowed_origins[0].parse().unwrap());
        auth.authenticate(&headers, &Method::POST).await.unwrap();
        headers.remove("x-csrf-token");
        let result = auth.authenticate(&headers, &Method::POST).await;
        assert!(matches!(result, Err(AuthError::CsrfRejected)));
    }
}

#[tokio::test]
async fn forwarded_headers_do_not_become_trusted_origins() {
    let mut config = AuthConfig::development();
    config.allowed_origins = vec!["https://app.example.test".to_owned()];
    config.cookie_secure = true;
    config.trust_proxy = true;
    config.trusted_proxies = vec!["*".to_owned()];
    let auth = service(config).await;
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        "forwarded",
        "for=203.0.113.8;host=app.example.test;proto=https"
            .parse()
            .unwrap(),
    );
    headers.insert("x-forwarded-host", "app.example.test".parse().unwrap());
    headers.insert("x-forwarded-proto", "https".parse().unwrap());
    headers.insert("x-forwarded-for", "203.0.113.8".parse().unwrap());
    headers.insert("host", "app.example.test".parse().unwrap());
    assert_eq!(auth.client_key(&headers, "10.0.0.8"), "10.0.0.8");
    assert!(matches!(
        auth.origin_allowed(&headers, &axum::http::Method::POST),
        Err(AuthError::OriginRejected)
    ));

    headers.insert("origin", "http://app.example.test".parse().unwrap());
    assert!(matches!(
        auth.origin_allowed(&headers, &axum::http::Method::POST),
        Err(AuthError::OriginRejected)
    ));
    headers.insert("origin", "https://evil.example".parse().unwrap());
    assert!(matches!(
        auth.origin_allowed(&headers, &axum::http::Method::POST),
        Err(AuthError::OriginRejected)
    ));
    headers.insert("origin", "https://app.example.test".parse().unwrap());
    assert!(auth
        .origin_allowed(&headers, &axum::http::Method::POST)
        .is_ok());

    let password = ephemeral_password();
    auth.create_user("forwarded@example.com", &password, false, false)
        .await
        .expect("user");
    let issued = auth
        .login("forwarded@example.com", &password, "10.0.0.8")
        .await
        .expect("login");
    headers.insert(
        axum::http::header::COOKIE,
        format!("fexu_session={}", issued.token).parse().unwrap(),
    );
    assert!(matches!(
        auth.authenticate(&headers, &axum::http::Method::POST).await,
        Err(AuthError::CsrfRejected)
    ));
    headers.insert("x-csrf-token", "not-the-issued-token".parse().unwrap());
    assert!(matches!(
        auth.authenticate(&headers, &axum::http::Method::POST).await,
        Err(AuthError::CsrfRejected)
    ));
}

async fn expiries_for(db: &fexu_db::driver::DatabaseConnection, user_id: &str) -> Vec<i64> {
    let rows = db
        .query_all(Statement::from_sql_and_values(
            DatabaseBackend::Sqlite,
            "SELECT expires_at FROM _fexu_sessions WHERE user_id = ?",
            [user_id.into()],
        ))
        .await
        .unwrap();
    rows.iter()
        .map(|row| row.try_get::<i64>("", "expires_at").unwrap())
        .collect()
}

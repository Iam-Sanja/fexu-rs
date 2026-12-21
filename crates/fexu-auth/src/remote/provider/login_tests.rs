//! Run the real provider pipeline against the in-memory HTTP issuer.

use super::*;
use crate::remote::callback_mfa;
use crate::remote::mock_provider::{Case, Issuer, CALLBACK, EMAIL, ISSUER, OTHER};
use crate::security_tests::{codes, session_count};
use crate::{AuthConfig, AuthUser, Environment, IssuedSession};
use fexu_db::driver::DatabaseConnection;
use std::io::Write;
use std::sync::{Arc, Mutex as StdMutex};

mod browser;
mod http;

#[derive(Clone, Default)]
struct Logs(Arc<StdMutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn config(issuer: &str) -> ProviderConfig {
    ProviderConfig::new(Environment::Production, issuer, "fexu-test", CALLBACK).unwrap()
}

fn headers(cookie: &str) -> HeaderMap {
    let pair = cookie.split(';').next().unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(axum::http::header::COOKIE, pair.parse().unwrap());
    headers
}

struct Browser {
    id: Uuid,
    headers: HeaderMap,
    csrf: String,
}

impl Browser {
    async fn new(auth: &AuthService) -> Self {
        let issued = auth
            .ensure_anonymous_session(&HeaderMap::new())
            .await
            .unwrap();
        Self {
            id: issued.session_id,
            headers: headers(&issued.cookie.unwrap()),
            csrf: issued.csrf_token,
        }
    }

    async fn start(
        &self,
        provider: &Provider,
        auth: &AuthService,
        issuer: &Issuer,
        case: Case,
    ) -> String {
        let redirect = provider
            .start(auth, &self.headers, &Method::POST, &self.csrf)
            .await
            .unwrap();
        issuer.authorize(redirect, case)
    }

    async fn finish(
        &self,
        provider: &Provider,
        auth: &AuthService,
        query: &str,
    ) -> Result<IssuedSession, AuthError> {
        provider
            .login_callback(auth, &self.headers, &Method::GET, query)
            .await
    }
}

struct Owner {
    actor: AuthUser,
    headers: HeaderMap,
    csrf: String,
}

impl Owner {
    async fn login(auth: &AuthService, password: &str) -> Self {
        let issued = auth.login(EMAIL, password, "owner").await.unwrap();
        Self {
            actor: auth.authenticate_token(&issued.token).await.unwrap(),
            headers: headers(&issued.cookie),
            csrf: issued.csrf_token,
        }
    }

    async fn link(
        &self,
        auth: &AuthService,
        provider: &Provider,
        issuer: &Issuer,
        password: &str,
    ) -> Uuid {
        let credentials = LinkCredentials {
            password,
            second_factor: None,
            confirmed: true,
        };
        let redirect = provider
            .start_link(auth, &self.headers, &Method::POST, &self.csrf, credentials)
            .await
            .unwrap();
        let query = issuer.authorize(redirect, Case::Valid);
        let handle = provider
            .callback_link_for_confirmation(auth, &self.headers, &Method::GET, &query)
            .await
            .unwrap();
        let proof = auth
            .reauthenticate(&self.actor, password, None)
            .await
            .unwrap();
        let confirmation = LinkConfirmation {
            handle: handle.as_str(),
            csrf: &self.csrf,
            proof: &proof.proof,
            confirmed: true,
        };
        provider
            .confirm_staged_link(auth, &self.headers, &Method::POST, confirmation)
            .await
            .unwrap()
    }

    async fn links(&self, auth: &AuthService) -> usize {
        link_store::list_owned(auth, &self.headers, &Method::GET, None)
            .await
            .unwrap()
            .len()
    }
}

async fn rejected(auth: &AuthService, provider: &Provider, issuer: &Issuer, case: Case) {
    let browser = Browser::new(auth).await;
    let query = browser.start(provider, auth, issuer, case).await;
    let before = issuer.exchanges();
    let result = browser.finish(provider, auth, &query).await;
    assert!(
        matches!(result, Err(AuthError::InvalidCredentials)),
        "{case:?}"
    );
    assert_eq!(issuer.exchanges(), before + 1);
    // A matching state is spent even if the exchange or validation fails.
    assert!(browser.finish(provider, auth, &query).await.is_err());
    assert_eq!(issuer.exchanges(), before + 1);
}

async fn negative_cases(auth: &AuthService, provider: &Provider, issuer: &Issuer, owner: &Owner) {
    let before = session_count(auth, owner.actor.id).await;
    for case in [
        Case::Forged,
        Case::WrongIssuer,
        Case::WrongAudience,
        Case::MissingNonce,
        Case::WrongNonce,
        Case::Expired,
        Case::FutureIssued,
        Case::NotYetValid,
        Case::Unsigned,
        Case::EmbeddedKey,
        Case::PkceMismatch,
        Case::Unlinked,
    ] {
        rejected(auth, provider, issuer, case).await;
    }
    // A different, trusted issuer signs the same subject and verified email.
    let other = Provider::discover(config(OTHER)).await.unwrap();
    rejected(auth, &other, issuer, Case::Valid).await;
    assert_eq!(auth.list_users().await.unwrap().len(), 1);
    assert_eq!(owner.links(auth).await, 1);
    assert_eq!(session_count(auth, owner.actor.id).await, before);
}

async fn concurrent_login(auth: &AuthService, provider: &Provider, issuer: &Issuer, owner: &Owner) {
    let browser = Browser::new(auth).await;
    let missing_csrf = provider.start(auth, &browser.headers, &Method::POST, "");
    assert!(missing_csrf.await.is_err());
    let query = browser.start(provider, auth, issuer, Case::Valid).await;
    let exchanges = issuer.exchanges();
    let before = session_count(auth, owner.actor.id).await;
    let foreign = Browser::new(auth).await;
    assert!(foreign.finish(provider, auth, &query).await.is_err());
    let tampered = format!("state={}&code=unused", crate::service::random_token());
    assert!(browser.finish(provider, auth, &tampered).await.is_err());
    assert!(provider
        .login_callback(auth, &owner.headers, &Method::GET, &query)
        .await
        .is_err());
    assert_eq!(issuer.exchanges(), exchanges);

    let (a, b) = tokio::join!(
        browser.finish(provider, auth, &query),
        browser.finish(provider, auth, &query),
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let issued = a.or(b).unwrap();
    assert_eq!(issuer.exchanges(), exchanges + 1);
    assert_eq!(session_count(auth, owner.actor.id).await, before + 1);
    let actor = auth.authenticate_token(&issued.token).await.unwrap();
    assert_eq!(actor.id, owner.actor.id);
    assert_ne!(actor.session_id, browser.id);
    assert_ne!(actor.session_id, owner.actor.session_id);
    assert_eq!(actor.email, EMAIL);
    assert!(!actor.is_staff && !actor.is_superuser);
    assert!(auth.list_user_role_names().await.unwrap().is_empty());
    assert!(auth
        .authenticate_browser_form(&browser.headers, &Method::GET, "")
        .await
        .is_err());
    auth.logout(Some(&issued.token)).await.unwrap();
    assert!(auth.authenticate_token(&issued.token).await.is_err());
    assert!(browser.finish(provider, auth, &query).await.is_err());
    assert_eq!(issuer.exchanges(), exchanges + 1);
    assert_eq!(session_count(auth, owner.actor.id).await, before);
}

async fn rotation(auth: &AuthService, provider: &Provider, issuer: &Issuer, user: Uuid) {
    let before = issuer.fetches();
    issuer.rotate();
    provider.cache.lock().await.elapse_refresh_interval();
    let browser = Browser::new(auth).await;
    let query = browser.start(provider, auth, issuer, Case::Valid).await;
    let issued = browser.finish(provider, auth, &query).await.unwrap();
    assert_eq!(issued.user.id, user);
    assert_eq!(issuer.fetches(), before + 1);
    auth.logout(Some(&issued.token)).await.unwrap();
    rejected(auth, provider, issuer, Case::RetiredKey).await;
    assert_eq!(issuer.fetches(), before + 1);

    provider.cache.lock().await.elapse_refresh_interval();
    rejected(auth, provider, issuer, Case::UnknownKey).await;
    assert_eq!(issuer.fetches(), before + 2);
    rejected(auth, provider, issuer, Case::UnknownKey).await;
    assert_eq!(issuer.fetches(), before + 2);
}

async fn outages(auth: &AuthService, issuer: &Issuer, user: Uuid) {
    let before = session_count(auth, user).await;
    issuer.outage(Some("/.well-known/openid-configuration"));
    assert!(Provider::discover(config(ISSUER)).await.is_err());
    for path in ["/token", "/keys"] {
        issuer.outage(Some(path));
        let provider = Provider::discover(config(ISSUER)).await.unwrap();
        let browser = Browser::new(auth).await;
        let query = browser.start(&provider, auth, issuer, Case::Valid).await;
        assert!(browser.finish(&provider, auth, &query).await.is_err());
        issuer.outage(None);
        assert!(browser.finish(&provider, auth, &query).await.is_err());
    }
    assert_eq!(session_count(auth, user).await, before);
}

async fn second_factor(
    auth: &AuthService,
    provider: &Provider,
    issuer: &Issuer,
    actor: &AuthUser,
    password: &str,
) {
    auth.begin_totp(actor, password).await.unwrap();
    let (current, _) = codes(auth, actor.id).await;
    let recovery = auth.confirm_totp(actor, &current).await.unwrap();
    let before = session_count(auth, actor.id).await;
    let browser = Browser::new(auth).await;
    let query = browser.start(provider, auth, issuer, Case::Valid).await;
    let Err(AuthError::MfaPending(pending)) = browser.finish(provider, auth, &query).await else {
        panic!("a signed callback must still require local MFA");
    };
    assert_eq!(session_count(auth, actor.id).await, before);
    assert!(browser.finish(provider, auth, &query).await.is_err());
    let issued = callback_mfa::complete(
        auth,
        &browser.headers,
        &Method::POST,
        &browser.csrf,
        &pending.challenge,
        &recovery.codes[0],
        "mock",
    )
    .await
    .unwrap();
    assert_eq!(issued.user.id, actor.id);
    assert_eq!(session_count(auth, actor.id).await, before + 1);
    auth.disable_totp(actor, password, &recovery.codes[1])
        .await
        .unwrap();
}

async fn lifecycle(
    auth: &AuthService,
    provider: &Provider,
    issuer: &Issuer,
    link_id: Uuid,
    password: &str,
) {
    auth.set_user_active(EMAIL, false).await.unwrap();
    rejected(auth, provider, issuer, Case::Valid).await;
    assert!(!auth.list_users().await.unwrap()[0].is_active);
    auth.set_user_active(EMAIL, true).await.unwrap();
    let owner = Owner::login(auth, password).await;
    let proof = auth
        .reauthenticate(&owner.actor, password, None)
        .await
        .unwrap();
    let confirmation = link_store::UnlinkConfirmation {
        link_id,
        csrf: &owner.csrf,
        proof: &proof.proof,
        confirmed: true,
    };
    link_store::unlink(auth, &owner.headers, &Method::POST, confirmation)
        .await
        .unwrap();
    rejected(auth, provider, issuer, Case::Valid).await;
    assert_eq!(owner.links(auth).await, 0);
    owner.link(auth, provider, issuer, password).await;
    auth.close_account(&owner.actor, password).await.unwrap();
    rejected(auth, provider, issuer, Case::Valid).await;
    assert!(!auth.list_users().await.unwrap()[0].is_active);
    auth.set_user_active(EMAIL, true).await.unwrap();
    rejected(auth, provider, issuer, Case::Valid).await;
    assert_eq!(session_count(auth, owner.actor.id).await, 0);
    let restored = Owner::login(auth, password).await;
    assert_eq!(restored.links(auth).await, 0);
}

async fn contract(db: &DatabaseConnection, test_timeout: bool) {
    crate::apply_migrations(db).await.unwrap();
    let auth = AuthService::new(db.clone(), AuthConfig::development());
    let password = crate::password::ephemeral_password();
    auth.create_user(EMAIL, &password, false, false)
        .await
        .unwrap();
    auth.ensure_role("admin").await.unwrap();
    let owner = Owner::login(&auth, &password).await;
    let user = owner.actor.id;
    let issuer = Issuer::new();
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .without_time()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Both tests use Tokio's current-thread runtime, including the HTTP drivers.
    let _guard = tracing::subscriber::set_default(subscriber);
    tracing::info!("capture started");
    issuer
        .run(async {
            let provider = Provider::discover(config(ISSUER)).await.unwrap();
            // The verified email already exists locally. No automatic linking.
            rejected(&auth, &provider, &issuer, Case::Valid).await;
            assert_eq!(owner.links(&auth).await, 0);
            assert_eq!(session_count(&auth, user).await, 1);
            let link = owner.link(&auth, &provider, &issuer, &password).await;
            negative_cases(&auth, &provider, &issuer, &owner).await;
            concurrent_login(&auth, &provider, &issuer, &owner).await;
            rotation(&auth, &provider, &issuer, user).await;
            outages(&auth, &issuer, user).await;
            if test_timeout {
                let browser = Browser::new(&auth).await;
                let query = browser.start(&provider, &auth, &issuer, Case::Valid).await;
                issuer.outage(Some("timeout"));
                let future = browser.finish(&provider, &auth, &query);
                let result = tokio::time::timeout(Duration::from_secs(20), future).await;
                assert!(matches!(result, Ok(Err(AuthError::InvalidCredentials))));
                issuer.outage(None);
                assert!(browser.finish(&provider, &auth, &query).await.is_err());
            }
            assert_eq!(owner.links(&auth).await, 1);
            assert_eq!(session_count(&auth, user).await, 1);
            second_factor(&auth, &provider, &issuer, &owner.actor, &password).await;
            lifecycle(&auth, &provider, &issuer, link, &password).await;
        })
        .await;
    let bytes = logs.0.lock().unwrap();
    let captured = String::from_utf8_lossy(&bytes);
    assert!(captured.contains("capture started"));
    assert!(!captured.contains(&password));
    issuer.assert_redacted(&captured);
    assert!(crate::RemoteProtocol::Oidc.is_implemented());
}

#[tokio::test]
async fn sqlite_oidc_signed_login() {
    let db = fexu_db::connect("sqlite::memory:").await.unwrap();
    contract(&db, true).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn postgres_oidc_signed_login() {
    let url = std::env::var("DATABASE_URL").unwrap();
    let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
    let db = fexu_db::connect(fixture.url()).await.unwrap();
    contract(&db, false).await;
    db.close().await.unwrap();
    fixture.drop_database().await.unwrap();
}

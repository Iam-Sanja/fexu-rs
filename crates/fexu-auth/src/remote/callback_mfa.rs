//! Private second-factor handoff for a verified, linked OIDC callback.

use super::link_store::{insert_callback_session, lock_active, update_browser, uuid_value};
use crate::account_store::{self, ChallengeRow};
use crate::anonymous::BrowserActor;
use crate::error::{AuthError, PendingLogin};
use crate::mfa::{challenge_is_open, factor_key};
use crate::service::{constant_eq, digest, random_token, unix_now, AuthService, IssuedSession};
use axum::http::{HeaderMap, Method};
use fexu_db::driver::{ConnectionTrait, DatabaseBackend, Statement, TransactionTrait};
use uuid::Uuid;

// The browser gets a random row selector and an independent secret. Keep the
// immutable link ID server-side. Password MFA only looks up bare SHA-256 digests.
fn binding(browser: Uuid, link: Uuid, challenge: &str) -> String {
    let hash = digest(&format!("{browser}:{link}:{challenge}"));
    format!("oidc:{link}:{hash}")
}

pub(super) async fn stage(
    tx: &impl ConnectionTrait,
    user: Uuid,
    link: Uuid,
    browser: Uuid,
    now: i64,
    expires_at: i64,
) -> Result<PendingLogin, AuthError> {
    let id = Uuid::new_v4();
    let challenge = format!("{id}.{}", random_token());
    let record = binding(browser, link, &challenge);
    account_store::insert_challenge(tx, id, user, &record, now, expires_at).await?;
    Ok(PendingLogin {
        challenge,
        expires_at,
    })
}

pub(super) async fn lookup(
    db: &impl ConnectionTrait,
    browser: Uuid,
    challenge: &str,
) -> Result<(ChallengeRow, Uuid), AuthError> {
    let (selector, secret) = challenge
        .split_once('.')
        .ok_or(AuthError::InvalidCredentials)?;
    if selector.len() != 36 || secret.len() != 43 {
        return Err(AuthError::InvalidCredentials);
    }
    let id = Uuid::parse_str(selector).map_err(|_| AuthError::InvalidCredentials)?;
    let (row, record) = account_store::challenge_by_id(db, id)
        .await?
        .ok_or(AuthError::InvalidCredentials)?;
    let link = record
        .strip_prefix("oidc:")
        .and_then(|value| value.split_once(':'))
        .and_then(|(id, _)| Uuid::parse_str(id).ok())
        .ok_or(AuthError::InvalidCredentials)?;
    if link.is_nil() || !constant_eq(&record, &binding(browser, link, challenge)) {
        return Err(AuthError::InvalidCredentials);
    }
    Ok((row, link))
}

// Link mutations take the user lock first. Lock the confirmed factor before
// touching the challenge, in the same order as disabling TOTP.
async fn lock_factor(tx: &impl ConnectionTrait, user: Uuid, link: Uuid) -> Result<bool, AuthError> {
    let backend = tx.get_database_backend();
    let result = tx
        .execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_mfa_totp SET confirmed_at=confirmed_at \
             WHERE user_id=$1 AND confirmed_at IS NOT NULL AND EXISTS \
             (SELECT 1 FROM _fexu_oidc_links WHERE user_id=$1 AND id=$2)",
            [uuid_value(backend, user), uuid_value(backend, link)],
        ))
        .await
        .map_err(AuthError::database)?;
    Ok(result.rows_affected() == 1)
}

#[allow(dead_code)]
pub(super) async fn complete(
    auth: &AuthService,
    headers: &HeaderMap,
    method: &Method,
    csrf: &str,
    challenge: &str,
    code: &str,
    client: &str,
) -> Result<IssuedSession, AuthError> {
    let backend = auth.db.get_database_backend();
    if method != Method::POST
        || !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres)
        || auth.config.idle_timeout_secs < 0
    {
        return Err(AuthError::InvalidCredentials);
    }
    let actor = auth
        .authenticate_browser_form(headers, method, csrf)
        .await?;
    let BrowserActor::Anonymous { session_id } = actor else {
        return Err(AuthError::InvalidCredentials);
    };
    let token = crate::cookie::read_cookie(headers, &auth.config.anonymous_cookie_name)
        .ok_or(AuthError::InvalidCredentials)?;
    let key = format!("mfa:{client}");
    if auth.limited(&key)? {
        return Err(AuthError::RateLimited);
    }
    let result = finish(auth, session_id, &token, challenge, code).await;
    match &result {
        Ok(_) => auth.clear_failures(&key)?,
        Err(AuthError::InvalidCredentials) => auth.record_failure(&key)?,
        Err(_) => {}
    }
    result
}

async fn finish(
    auth: &AuthService,
    browser: Uuid,
    token: &str,
    challenge: &str,
    code: &str,
) -> Result<IssuedSession, AuthError> {
    // Identify the user before starting a SQLite write transaction. The
    // conditional bump below rechecks expiry, attempts and single use under lock.
    let (row, link) = lookup(&auth.db, browser, challenge).await?;
    let user = row.user_id;
    let factor = factor_key(user);
    if auth.limited(&factor)? {
        return Err(AuthError::RateLimited);
    }
    let tx = auth.db.begin().await.map_err(AuthError::database)?;
    if !lock_active(&tx, user).await? || !lock_factor(&tx, user, link).await? {
        account_store::consume_challenge(&tx, row.id, unix_now()?).await?;
        tx.commit().await.map_err(AuthError::database)?;
        return Err(AuthError::InvalidCredentials);
    }
    update_browser(&tx, auth, browser, token, unix_now()?, None).await?;
    let now = unix_now()?;
    if !challenge_is_open(&row, now) {
        return Err(AuthError::InvalidCredentials);
    }
    if auth.limited(&factor)? {
        return Err(AuthError::RateLimited);
    }
    account_store::bump_challenge(&tx, row.id, now).await?;
    match auth.accept_second_factor_on(&tx, user, code).await {
        Ok(()) => {}
        Err(AuthError::InvalidCredentials) => {
            tx.commit().await.map_err(AuthError::database)?;
            auth.record_failure(&factor)?;
            return Err(AuthError::InvalidCredentials);
        }
        Err(error) => return Err(error),
    }

    // Roll back the factor too if the deadline passed or issuance fails.
    let now = unix_now()?;
    if now >= row.expires_at {
        return Err(AuthError::InvalidCredentials);
    }
    account_store::consume_challenge(&tx, row.id, now).await?;
    update_browser(&tx, auth, browser, token, now, Some(now)).await?;
    let session = insert_callback_session(&tx, auth, user, now).await?;
    tx.commit().await.map_err(AuthError::database)?;
    auth.clear_failures(&factor)?;
    Ok(session)
}

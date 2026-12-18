//! Durable server-owned linking candidates. No token, password or proof storage.

use super::config::ProviderConfig;
use crate::error::AuthError;
use crate::service::{digest, random_token, AuthUser};
use fexu_db::driver::{ConnectionTrait, DatabaseBackend, Statement, Value};
use uuid::Uuid;

#[allow(dead_code)]
pub(super) struct CandidateRecord {
    pub(super) user_id: Uuid,
    pub(super) session_id: Uuid,
    pub(super) issuer: String,
    pub(super) subject: String,
    pub(super) client_id: String,
    pub(super) redirect_uri: String,
    pub(super) expires_at: i64,
}

#[allow(dead_code)]
pub(super) struct ConfirmationHandle(String);

impl std::fmt::Debug for ConfirmationHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ConfirmationHandle([redacted])")
    }
}

#[allow(dead_code)]
impl ConfirmationHandle {
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

fn uuid_value(backend: DatabaseBackend, id: Uuid) -> Result<Value, AuthError> {
    match backend {
        DatabaseBackend::Postgres => Ok(Value::Uuid(Some(id))),
        DatabaseBackend::Sqlite => Ok(id.to_string().into()),
        _ => Err(AuthError::InvalidCredentials),
    }
}

#[allow(dead_code)]
pub(super) async fn insert(
    db: &impl ConnectionTrait,
    record: CandidateRecord,
    now: i64,
    idle_secs: i64,
) -> Result<ConfirmationHandle, AuthError> {
    if now < 0
        || idle_secs < 0
        || record.user_id.is_nil()
        || record.session_id.is_nil()
        || record.expires_at <= now
        || record.expires_at > now.saturating_add(300)
    {
        return Err(AuthError::InvalidCredentials);
    }
    purge_expired(db, now, 100).await?;
    let handle = random_token();
    let backend = db.get_database_backend();
    let sql = "INSERT INTO _fexu_oidc_link_candidates \
        (handle_hash,user_id,session_id,issuer,subject,client_id,redirect_uri,created_at,expires_at) \
        SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9 WHERE EXISTS \
        (SELECT 1 FROM _fexu_sessions s JOIN _fexu_users u ON u.id=s.user_id \
         WHERE s.id=$3 AND u.id=$2 AND u.is_active=TRUE AND s.revoked_at IS NULL \
         AND s.created_at<=$8 AND s.expires_at>$8 AND s.last_seen_at >= $10)";
    let values = [
        digest(&handle).into(),
        uuid_value(backend, record.user_id)?,
        uuid_value(backend, record.session_id)?,
        record.issuer.into(),
        record.subject.into(),
        record.client_id.into(),
        record.redirect_uri.into(),
        now.into(),
        record.expires_at.into(),
        now.saturating_sub(idle_secs).into(),
    ];
    let result = db
        .execute(Statement::from_sql_and_values(backend, sql, values))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if result.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(ConfirmationHandle(handle))
}

#[allow(dead_code)]
pub(super) async fn preview(
    db: &impl ConnectionTrait,
    config: &ProviderConfig,
    actor: &AuthUser,
    handle: &str,
    now: i64,
    idle_secs: i64,
) -> Result<CandidateRecord, AuthError> {
    access(db, config, actor, handle, now, idle_secs, Access::Preview).await
}

#[allow(dead_code)]
pub(super) async fn consume(
    db: &impl ConnectionTrait,
    config: &ProviderConfig,
    actor: &AuthUser,
    handle: &str,
    now: i64,
    idle_secs: i64,
) -> Result<CandidateRecord, AuthError> {
    access(db, config, actor, handle, now, idle_secs, Access::Consume).await
}

#[derive(Clone, Copy)]
enum Access {
    Preview,
    Consume,
}

async fn access(
    db: &impl ConnectionTrait,
    config: &ProviderConfig,
    actor: &AuthUser,
    handle: &str,
    now: i64,
    idle_secs: i64,
    operation: Access,
) -> Result<CandidateRecord, AuthError> {
    if now < 0
        || idle_secs < 0
        || handle.len() != 43
        || !handle
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(AuthError::InvalidCredentials);
    }
    let backend = db.get_database_backend();
    // Preview and consumption must use exactly the same authorization predicate.
    const BINDING: &str = "WHERE handle_hash=$1 \
        AND user_id=$2 AND session_id=$3 AND issuer=$4 AND client_id=$5 AND redirect_uri=$6 \
        AND created_at<=$7 AND expires_at>$7 AND EXISTS \
        (SELECT 1 FROM _fexu_sessions s JOIN _fexu_users u ON u.id=s.user_id \
         WHERE s.id=$3 AND u.id=$2 AND u.is_active=TRUE AND s.revoked_at IS NULL \
         AND s.created_at<=$7 AND s.expires_at>$7 AND s.last_seen_at >= $8)";
    const FIELDS: &str = "issuer,subject,client_id,redirect_uri,expires_at";
    let sql = match operation {
        Access::Preview => format!("SELECT {FIELDS} FROM _fexu_oidc_link_candidates {BINDING}"),
        Access::Consume => {
            format!("DELETE FROM _fexu_oidc_link_candidates {BINDING} RETURNING {FIELDS}")
        }
    };
    let values = [
        digest(handle).into(),
        uuid_value(backend, actor.id)?,
        uuid_value(backend, actor.session_id)?,
        config.issuer().to_owned().into(),
        config.client_id().to_owned().into(),
        config.redirect_uri().to_owned().into(),
        now.into(),
        now.saturating_sub(idle_secs).into(),
    ];
    let row = db
        .query_one(Statement::from_sql_and_values(backend, sql, values))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?
        .ok_or(AuthError::InvalidCredentials)?;
    let issuer: String = row
        .try_get("", "issuer")
        .map_err(|_| AuthError::InvalidCredentials)?;
    let client_id: String = row
        .try_get("", "client_id")
        .map_err(|_| AuthError::InvalidCredentials)?;
    let redirect_uri: String = row
        .try_get("", "redirect_uri")
        .map_err(|_| AuthError::InvalidCredentials)?;
    if issuer != config.issuer()
        || client_id != config.client_id()
        || redirect_uri != config.redirect_uri()
    {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(CandidateRecord {
        user_id: actor.id,
        session_id: actor.session_id,
        issuer,
        subject: row
            .try_get("", "subject")
            .map_err(|_| AuthError::InvalidCredentials)?,
        client_id,
        redirect_uri,
        expires_at: row
            .try_get("", "expires_at")
            .map_err(|_| AuthError::InvalidCredentials)?,
    })
}

#[allow(dead_code)]
pub(super) async fn purge_expired(
    db: &impl ConnectionTrait,
    now: i64,
    limit: i64,
) -> Result<u64, AuthError> {
    let backend = db.get_database_backend();
    if now < 0
        || !(1..=100).contains(&limit)
        || !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres)
    {
        return Err(AuthError::InvalidCredentials);
    }
    let sql = "DELETE FROM _fexu_oidc_link_candidates WHERE expires_at<=$1 \
        AND handle_hash IN (SELECT handle_hash FROM _fexu_oidc_link_candidates \
        WHERE expires_at<=$1 ORDER BY expires_at,handle_hash LIMIT $2)";
    let result = db
        .execute(Statement::from_sql_and_values(
            backend,
            sql,
            [now.into(), limit.into()],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    Ok(result.rows_affected())
}

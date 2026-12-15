//! Private durable OIDC state operations. No HTTP or session issuance.

use super::config::ProviderConfig;
use super::pkce::PkceVerifier;
use super::transaction::PendingAuthorization;
use crate::error::AuthError;
use crate::service::digest;
use fexu_db::driver::{ConnectionTrait, DatabaseBackend, Statement, Value};
use uuid::Uuid;

// The caller must authenticate the anonymous cookie (and CSRF at start).
// The database additionally checks the session lifetime at each operation.
#[allow(dead_code)]
fn session_value(backend: DatabaseBackend, id: Uuid) -> Result<Value, AuthError> {
    match backend {
        DatabaseBackend::Postgres => Ok(Value::Uuid(Some(id))),
        DatabaseBackend::Sqlite => Ok(id.to_string().into()),
        _ => Err(AuthError::InvalidCredentials),
    }
}

// SQL is constant, all input is bound. Never log database errors here:
// constraint errors can include the verifier or other confidential values.
#[allow(dead_code)]
pub(super) async fn insert(
    db: &impl ConnectionTrait,
    pending: &PendingAuthorization,
    idle_secs: i64,
) -> Result<(), AuthError> {
    let backend = db.get_database_backend();
    let session = session_value(backend, pending.session_id)?;
    let cutoff = pending.created_at.saturating_sub(idle_secs);
    let sql = "INSERT INTO _fexu_oidc_transactions \
        (state_hash, nonce_hash, verifier, session_id, issuer, client_id, \
         redirect_uri, created_at, expires_at) \
        SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9 \
        WHERE EXISTS (SELECT 1 FROM _fexu_anonymous_sessions \
        WHERE id=$4 AND revoked_at IS NULL AND expires_at>$8 \
        AND last_seen_at >= $10)";
    let values = [
        pending.state_hash.clone().into(),
        pending.nonce_hash.clone().into(),
        pending.verifier.as_str().to_owned().into(),
        session,
        pending.issuer.clone().into(),
        pending.client_id.clone().into(),
        pending.redirect_uri.clone().into(),
        pending.created_at.into(),
        pending.expires_at.into(),
        cutoff.into(),
    ];
    let result = db
        .execute(Statement::from_sql_and_values(backend, sql, values))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if result.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(())
}

#[allow(dead_code)]
pub(super) async fn consume(
    db: &impl ConnectionTrait,
    config: &ProviderConfig,
    session_id: Uuid,
    state: &str,
    now: i64,
    idle_secs: i64,
) -> Result<PendingAuthorization, AuthError> {
    if state.len() != 43 || now < 0 || session_id.is_nil() {
        return Err(AuthError::InvalidCredentials);
    }
    let backend = db.get_database_backend();
    let session = session_value(backend, session_id)?;
    let cutoff = now.saturating_sub(idle_secs);
    let state_hash = digest(state);
    // One statement removes the matching row and returns its secrets.
    // Concurrent callbacks cannot both obtain the verifier.
    let sql = "DELETE FROM _fexu_oidc_transactions \
        WHERE state_hash=$1 AND session_id=$2 AND issuer=$3 \
        AND client_id=$4 AND redirect_uri=$5 AND created_at<=$6 \
        AND expires_at>$6 AND EXISTS \
        (SELECT 1 FROM _fexu_anonymous_sessions WHERE id=$2 \
        AND revoked_at IS NULL AND expires_at>$6 AND last_seen_at >= $7) \
        RETURNING nonce_hash, verifier, created_at, expires_at";
    let values = [
        state_hash.clone().into(),
        session,
        config.issuer().to_owned().into(),
        config.client_id().to_owned().into(),
        config.redirect_uri().to_owned().into(),
        now.into(),
        cutoff.into(),
    ];
    let row = db
        .query_one(Statement::from_sql_and_values(backend, sql, values))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?
        .ok_or(AuthError::InvalidCredentials)?;
    let verifier: String = row
        .try_get("", "verifier")
        .map_err(|_| AuthError::InvalidCredentials)?;
    Ok(PendingAuthorization {
        state_hash,
        nonce_hash: row
            .try_get("", "nonce_hash")
            .map_err(|_| AuthError::InvalidCredentials)?,
        verifier: PkceVerifier::parse(verifier)?,
        session_id,
        issuer: config.issuer().to_owned(),
        client_id: config.client_id().to_owned(),
        redirect_uri: config.redirect_uri().to_owned(),
        created_at: row
            .try_get("", "created_at")
            .map_err(|_| AuthError::InvalidCredentials)?,
        expires_at: row
            .try_get("", "expires_at")
            .map_err(|_| AuthError::InvalidCredentials)?,
    })
}

// A maintenance invocation deletes at most 100 expired records. The outer
// expiry predicate also protects against a concurrent replacement of a row.
#[allow(dead_code)]
pub(super) async fn purge_expired(
    db: &impl ConnectionTrait,
    now: i64,
    limit: i64,
) -> Result<u64, AuthError> {
    if now < 0 || !(1..=100).contains(&limit) {
        return Err(AuthError::InvalidCredentials);
    }
    let backend = db.get_database_backend();
    if !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres) {
        return Err(AuthError::InvalidCredentials);
    }
    let sql = "DELETE FROM _fexu_oidc_transactions \
        WHERE expires_at<=$1 AND state_hash IN \
        (SELECT state_hash FROM _fexu_oidc_transactions WHERE expires_at<=$1 \
         ORDER BY expires_at, state_hash LIMIT $2)";
    let values = [now.into(), limit.into()];
    let result = db
        .execute(Statement::from_sql_and_values(backend, sql, values))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Environment;
    use crate::remote::transaction::AuthorizationMaterial;
    use crate::store::{insert_anonymous, AnonymousRow};
    use fexu_db::driver::DatabaseConnection;

    async fn anonymous(db: &DatabaseConnection) -> Uuid {
        let id = Uuid::new_v4();
        let row = AnonymousRow {
            id,
            token_hash: digest(&id.to_string()),
            csrf_token_hash: digest(&Uuid::new_v4().to_string()),
            state: None,
            created_at: 100,
            expires_at: 2000,
            last_seen_at: 100,
            revoked_at: None,
        };
        insert_anonymous(db, &row).await.unwrap();
        id
    }

    async fn contract(db: &DatabaseConnection) {
        crate::apply_migrations(db).await.unwrap();
        let config = ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test",
            "client",
            "https://app.example.test/callback",
        )
        .unwrap();
        let session = anonymous(db).await;
        let other = anonymous(db).await;
        let material = AuthorizationMaterial::generate(&config, session, 100).unwrap();
        let state = material.state().to_owned();
        let nonce = material.nonce().to_owned();
        let challenge = material.challenge();
        let pending = material.into_pending();
        insert(db, &pending, 900).await.unwrap();
        assert!(insert(db, &pending, 900).await.is_err());
        assert!(consume(db, &config, other, &state, 101, 900).await.is_err());
        assert!(consume(db, &config, session, &state, 700, 900)
            .await
            .is_err());
        assert!(consume(db, &config, session, &state, 101, 0).await.is_err());
        let (left, right) = tokio::join!(
            consume(db, &config, session, &state, 101, 900),
            consume(db, &config, session, &state, 101, 900),
        );
        assert_ne!(left.is_ok(), right.is_ok());
        let consumed = left.or(right).unwrap();
        assert!(consumed.matches_nonce(&nonce));
        assert_eq!(consumed.verifier.challenge(), challenge);
        assert!(consume(db, &config, session, &state, 102, 900)
            .await
            .is_err());

        let material = AuthorizationMaterial::generate(&config, session, 100).unwrap();
        let state = material.state().to_owned();
        insert(db, &material.into_pending(), 900).await.unwrap();
        crate::store::revoke_anonymous(db, session, 101)
            .await
            .unwrap();
        assert!(consume(db, &config, session, &state, 102, 900)
            .await
            .is_err());
        let pending = AuthorizationMaterial::generate(&config, session, 102).unwrap();
        assert!(insert(db, &pending.into_pending(), 900).await.is_err());
        cleanup_contract(db, &config, other).await;
    }

    async fn cleanup_contract(db: &DatabaseConnection, config: &ProviderConfig, session: Uuid) {
        // The previous contract left one expired transaction on a revoked
        // session. Remove it before isolating the batch-boundary checks.
        assert_eq!(purge_expired(db, 700, 100).await.unwrap(), 1);
        for now in [100, 101, 102] {
            let material = AuthorizationMaterial::generate(config, session, now).unwrap();
            insert(db, &material.into_pending(), 900).await.unwrap();
        }
        let live = AuthorizationMaterial::generate(config, session, 103).unwrap();
        let state = live.state().to_owned();
        let nonce = live.nonce().to_owned();
        insert(db, &live.into_pending(), 900).await.unwrap();

        assert!(purge_expired(db, -1, 1).await.is_err());
        assert!(purge_expired(db, 702, 0).await.is_err());
        assert!(purge_expired(db, 702, 101).await.is_err());
        assert_eq!(purge_expired(db, 699, 100).await.unwrap(), 0);
        assert_eq!(purge_expired(db, 702, 2).await.unwrap(), 2);
        assert_eq!(purge_expired(db, 702, 2).await.unwrap(), 1);
        assert_eq!(purge_expired(db, 702, 2).await.unwrap(), 0);
        let consumed = consume(db, config, session, &state, 702, 900)
            .await
            .unwrap();
        assert!(consumed.matches_nonce(&nonce));
        assert_eq!(purge_expired(db, 703, 100).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn sqlite_oidc_transaction_store() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        contract(&db).await;
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL"]
    async fn postgres_oidc_transaction_store() {
        let url = std::env::var("DATABASE_URL").unwrap();
        let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
        let db = fexu_db::connect(fixture.url()).await.unwrap();
        contract(&db).await;
        db.close().await.unwrap();
        fixture.drop_database().await.unwrap();
    }
}

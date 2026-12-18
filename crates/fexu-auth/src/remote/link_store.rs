//! External identity resolution and confirmed link persistence. No session issuance.

use super::claims::ValidatedClaims;
use super::provider::ConfirmedLink;
use crate::error::AuthError;
use crate::service::unix_now;
use fexu_db::driver::{ConnectionTrait, DatabaseBackend, Statement, TransactionTrait, Value};
use uuid::Uuid;

// This is only an identity lookup. The final session transaction must
// independently recheck the link and active user before issuing a session.
#[allow(dead_code)]
pub(super) async fn resolve(
    db: &impl ConnectionTrait,
    claims: &ValidatedClaims,
) -> Result<Uuid, AuthError> {
    let backend = db.get_database_backend();
    if !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres) {
        return Err(AuthError::InvalidCredentials);
    }
    let sql = "SELECT CAST(u.id AS TEXT) AS local_id, l.issuer, l.subject \
        FROM _fexu_oidc_links l JOIN _fexu_users u ON u.id=l.user_id \
        WHERE l.issuer=$1 AND l.subject=$2 AND u.is_active=TRUE";
    let values = [claims.issuer.clone().into(), claims.subject.clone().into()];
    let row = db
        .query_one(Statement::from_sql_and_values(backend, sql, values))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?
        .ok_or(AuthError::InvalidCredentials)?;
    // Also compare the stored strings byte-for-byte, independent of collation.
    let issuer: String = row
        .try_get("", "issuer")
        .map_err(|_| AuthError::InvalidCredentials)?;
    let subject: String = row
        .try_get("", "subject")
        .map_err(|_| AuthError::InvalidCredentials)?;
    if issuer != claims.issuer || subject != claims.subject {
        return Err(AuthError::InvalidCredentials);
    }
    let id: String = row
        .try_get("", "local_id")
        .map_err(|_| AuthError::InvalidCredentials)?;
    let id = Uuid::parse_str(&id).map_err(|_| AuthError::InvalidCredentials)?;
    if id.is_nil() {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(id)
}

fn uuid_value(backend: DatabaseBackend, id: Uuid) -> Value {
    match backend {
        DatabaseBackend::Postgres => Value::Uuid(Some(id)),
        _ => id.to_string().into(),
    }
}

// A proof has already been consumed; every failure leaves the grant unusable.
// No-op writes take the user and session locks in the same order as account
// close. SQLite acquires its write lock before any read. The final statement
// rechecks time and ownership after waiting for both locks.
#[allow(dead_code)]
pub(super) async fn insert_confirmed(
    db: &fexu_db::driver::DatabaseConnection,
    grant: ConfirmedLink,
    idle_secs: i64,
) -> Result<Uuid, AuthError> {
    let (claims, user_id, session_id, deadline) = grant.into_parts();
    if user_id.is_nil() || session_id.is_nil() || idle_secs < 0 || unix_now()? >= deadline {
        return Err(AuthError::InvalidCredentials);
    }
    let transaction = db
        .begin()
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    let backend = transaction.get_database_backend();
    if !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres) {
        return Err(AuthError::InvalidCredentials);
    }
    let user = uuid_value(backend, user_id);
    let session = uuid_value(backend, session_id);
    let locked = transaction
        .execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_users SET is_active=is_active WHERE id=$1 AND is_active=TRUE",
            [user.clone()],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if locked.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }

    let locked = transaction
        .execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_sessions SET revoked_at=revoked_at \
             WHERE id=$1 AND user_id=$2 AND revoked_at IS NULL",
            [session.clone(), user.clone()],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if locked.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }

    let now = unix_now()?;
    if now >= deadline {
        return Err(AuthError::InvalidCredentials);
    }
    let id = Uuid::new_v4();
    let sql = "INSERT INTO _fexu_oidc_links (id,user_id,issuer,subject,created_at) \
        SELECT $1,$2,$3,$4,$5 WHERE EXISTS \
        (SELECT 1 FROM _fexu_sessions s JOIN _fexu_users u ON u.id=s.user_id \
         WHERE s.id=$6 AND u.id=$2 AND u.is_active=TRUE AND s.revoked_at IS NULL \
         AND s.created_at<=$5 AND s.expires_at>$5 AND s.last_seen_at >= $7) \
        ON CONFLICT (issuer,subject) DO NOTHING";
    let values = [
        uuid_value(backend, id),
        user.clone(),
        claims.issuer.into(),
        claims.subject.into(),
        now.into(),
        session.clone(),
        now.saturating_sub(idle_secs).into(),
    ];
    let result = transaction
        .execute(Statement::from_sql_and_values(backend, sql, values))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if result.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }
    // A competing issuer/subject insert may have delayed the unique check.
    // Recheck the locked session and deadline before committing the new link.
    let now = unix_now()?;
    if now >= deadline {
        return Err(AuthError::InvalidCredentials);
    }
    let live = transaction
        .query_one(Statement::from_sql_and_values(
            backend,
            "SELECT 1 AS live FROM _fexu_sessions WHERE id=$1 AND user_id=$2 \
             AND revoked_at IS NULL AND created_at<=$3 AND expires_at>$3 AND last_seen_at >= $4",
            [
                session,
                user,
                now.into(),
                now.saturating_sub(idle_secs).into(),
            ],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if live.is_none() {
        return Err(AuthError::InvalidCredentials);
    }
    transaction
        .commit()
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuthConfig, AuthService};
    use fexu_db::driver::DatabaseConnection;

    fn claims(issuer: &str, subject: &str) -> ValidatedClaims {
        ValidatedClaims {
            issuer: issuer.to_owned(),
            subject: subject.to_owned(),
            expires_at: 1000,
            jwt_id: None,
        }
    }

    // Test fixture only. Production link writes need explicit reauthentication.
    async fn seed(db: &DatabaseConnection, user: Uuid, issuer: &str, subject: &str) -> bool {
        let backend = db.get_database_backend();
        let sql = "INSERT INTO _fexu_oidc_links \
            (id,user_id,issuer,subject,created_at) VALUES ($1,$2,$3,$4,$5)";
        let values = [
            uuid_value(backend, Uuid::new_v4()),
            uuid_value(backend, user),
            issuer.to_owned().into(),
            subject.to_owned().into(),
            100_i64.into(),
        ];
        db.execute(Statement::from_sql_and_values(backend, sql, values))
            .await
            .is_ok()
    }

    async fn contract(db: &DatabaseConnection) {
        crate::apply_migrations(db).await.unwrap();
        let auth = AuthService::new(db.clone(), AuthConfig::development());
        let password = Uuid::new_v4().simple().to_string();
        let first = auth
            .create_user("first@example.test", &password, false, false)
            .await
            .unwrap();
        let second = auth
            .create_user("second@example.test", &password, true, true)
            .await
            .unwrap();
        let issuer = "https://identity.example.test";
        let other = "https://other.example.test";
        let subject = "first@example.test";
        let identity = claims(issuer, subject);
        assert!(resolve(db, &identity).await.is_err());
        assert!(seed(db, first.id, issuer, subject).await);
        assert!(!seed(db, second.id, issuer, subject).await);
        assert!(seed(db, second.id, other, subject).await);
        assert_eq!(resolve(db, &identity).await.unwrap(), first.id);
        let foreign = claims(other, subject);
        assert_eq!(resolve(db, &foreign).await.unwrap(), second.id);
        for invalid in [
            claims("https://IDENTITY.example.test", subject),
            claims(issuer, "FIRST@example.test"),
            claims(issuer, "second@example.test"),
            claims("https://unknown.example.test", subject),
        ] {
            assert!(resolve(db, &invalid).await.is_err());
        }
        crate::store::set_active(db, first.id, false, 101)
            .await
            .unwrap();
        assert!(resolve(db, &identity).await.is_err());
        assert_eq!(resolve(db, &foreign).await.unwrap(), second.id);
        let local = crate::store::find_user_by_id(db, first.id)
            .await
            .unwrap()
            .unwrap();
        assert!(!local.is_active);
        assert!(!local.is_staff);
        assert!(!local.is_superuser);
        assert_eq!(local.email, subject);

        // A disabled user can be reactivated locally, but closing the account
        // must remove links permanently, not merely hide them while disabled.
        crate::store::set_active(db, first.id, true, 102)
            .await
            .unwrap();
        let another = claims(issuer, "another-subject");
        assert!(seed(db, first.id, issuer, "another-subject").await);
        let issued = auth
            .login("first@example.test", &password, "oidc-close")
            .await
            .unwrap();
        let actor = auth.authenticate_token(&issued.token).await.unwrap();
        let wrong = Uuid::new_v4().simple().to_string();
        assert!(auth.close_account(&actor, &wrong).await.is_err());
        assert_eq!(resolve(db, &identity).await.unwrap(), first.id);
        assert_eq!(resolve(db, &another).await.unwrap(), first.id);
        auth.close_account(&actor, &password).await.unwrap();
        assert!(auth.authenticate_token(&issued.token).await.is_err());
        let closed = crate::store::find_user_by_id(db, first.id)
            .await
            .unwrap()
            .unwrap();
        assert!(!closed.is_active);
        assert_eq!(resolve(db, &foreign).await.unwrap(), second.id);
        crate::store::set_active(db, first.id, true, 103)
            .await
            .unwrap();
        assert!(resolve(db, &identity).await.is_err());
        assert!(resolve(db, &another).await.is_err());
        assert_eq!(resolve(db, &foreign).await.unwrap(), second.id);
    }

    #[tokio::test]
    async fn sqlite_oidc_link_store() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        contract(&db).await;
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL"]
    async fn postgres_oidc_link_store() {
        let url = std::env::var("DATABASE_URL").unwrap();
        let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
        let db = fexu_db::connect(fixture.url()).await.unwrap();
        contract(&db).await;
        db.close().await.unwrap();
        fixture.drop_database().await.unwrap();
    }
}

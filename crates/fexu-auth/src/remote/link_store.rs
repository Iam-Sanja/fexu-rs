//! Read-only external identity resolution; no link creation or session issuance.

use super::claims::ValidatedClaims;
use crate::error::AuthError;
use fexu_db::driver::{ConnectionTrait, DatabaseBackend, Statement};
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuthConfig, AuthService};
    use fexu_db::driver::{DatabaseConnection, Value};

    fn claims(issuer: &str, subject: &str) -> ValidatedClaims {
        ValidatedClaims {
            issuer: issuer.to_owned(),
            subject: subject.to_owned(),
            expires_at: 1000,
            jwt_id: None,
        }
    }

    fn uuid_value(backend: DatabaseBackend, id: Uuid) -> Value {
        match backend {
            DatabaseBackend::Postgres => Value::Uuid(Some(id)),
            _ => id.to_string().into(),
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

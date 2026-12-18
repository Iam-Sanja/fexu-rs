//! Separate authenticated linking material and durable state. No link writes.

use super::config::ProviderConfig;
use super::pkce::PkceVerifier;
use super::transaction::{AuthorizationMaterial, PendingAuthorization};
use crate::error::AuthError;
use crate::service::{digest, unix_now, AuthService, AuthUser};
use fexu_db::driver::{ConnectionTrait, DatabaseBackend, Statement, Value};
use uuid::Uuid;

#[allow(dead_code)]
pub(super) struct LinkingMaterial {
    user_id: Uuid,
    authorization: AuthorizationMaterial,
}

#[allow(dead_code)]
pub(super) struct PendingLink {
    user_id: Uuid,
    authorization: PendingAuthorization,
}

impl std::fmt::Debug for LinkingMaterial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LinkingMaterial([redacted])")
    }
}

impl std::fmt::Debug for PendingLink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PendingLink([redacted])")
    }
}

#[allow(dead_code)]
impl LinkingMaterial {
    // The future route must authenticate the browser cookie and check CSRF
    // before supplying its actor. A caller-supplied user ID is not sufficient.
    pub(super) async fn prepare(
        auth: &AuthService,
        config: &ProviderConfig,
        actor: &AuthUser,
        password: &str,
        second_factor: Option<&str>,
        confirmed: bool,
    ) -> Result<Self, AuthError> {
        if !confirmed || actor.id.is_nil() || actor.session_id.is_nil() {
            return Err(AuthError::InvalidCredentials);
        }
        let grant = auth.reauthenticate(actor, password, second_factor).await?;
        auth.require_reauth(actor, &grant.proof)?;
        auth.require_live_actor(actor).await?;
        let authorization = AuthorizationMaterial::generate(config, actor.session_id, unix_now()?)?;
        Ok(Self {
            user_id: actor.id,
            authorization,
        })
    }

    pub(super) fn state(&self) -> &str {
        self.authorization.state()
    }

    pub(super) fn nonce(&self) -> &str {
        self.authorization.nonce()
    }

    pub(super) fn challenge(&self) -> String {
        self.authorization.challenge()
    }

    pub(super) fn into_pending(self) -> PendingLink {
        PendingLink {
            user_id: self.user_id,
            authorization: self.authorization.into_pending(),
        }
    }
}

#[allow(dead_code)]
impl PendingLink {
    pub(super) fn user_id(&self) -> Uuid {
        self.user_id
    }

    // Borrow only: linking material must not become an anonymous transaction.
    pub(super) fn authorization(&self) -> &PendingAuthorization {
        &self.authorization
    }

    // Pure binding check, not atomic state consumption or session validation.
    pub(super) fn matches_callback(
        &self,
        config: &ProviderConfig,
        actor: &AuthUser,
        state: &str,
        now: i64,
    ) -> bool {
        self.user_id == actor.id
            && self
                .authorization
                .matches_callback(config, actor.session_id, state, now)
    }

    pub(super) fn matches_nonce(&self, nonce: &str) -> bool {
        self.authorization.matches_nonce(nonce)
    }
}

// The browser caller must still authenticate its cookie and check CSRF.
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
    pending: &PendingLink,
    now: i64,
    idle_secs: i64,
) -> Result<(), AuthError> {
    let p = &pending.authorization;
    if now < p.created_at || now >= p.expires_at || idle_secs < 0 {
        return Err(AuthError::InvalidCredentials);
    }
    let backend = db.get_database_backend();
    let sql = "INSERT INTO _fexu_oidc_link_transactions \
        (state_hash,nonce_hash,verifier,user_id,session_id,issuer,client_id,redirect_uri,created_at,expires_at) \
        SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10 WHERE EXISTS \
        (SELECT 1 FROM _fexu_sessions s JOIN _fexu_users u ON u.id=s.user_id \
         WHERE s.id=$5 AND u.id=$4 AND u.is_active=TRUE AND s.revoked_at IS NULL \
         AND s.created_at<=$11 AND s.expires_at>$11 AND s.last_seen_at >= $12)";
    let values = [
        p.state_hash.clone().into(),
        p.nonce_hash.clone().into(),
        p.verifier.as_str().to_owned().into(),
        uuid_value(backend, pending.user_id)?,
        uuid_value(backend, p.session_id)?,
        p.issuer.clone().into(),
        p.client_id.clone().into(),
        p.redirect_uri.clone().into(),
        p.created_at.into(),
        p.expires_at.into(),
        now.into(),
        now.saturating_sub(idle_secs).into(),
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
    actor: &AuthUser,
    state: &str,
    now: i64,
    idle_secs: i64,
) -> Result<PendingLink, AuthError> {
    if state.len() != 43 || now < 0 || idle_secs < 0 {
        return Err(AuthError::InvalidCredentials);
    }
    let backend = db.get_database_backend();
    let state_hash = digest(state);
    let sql = "DELETE FROM _fexu_oidc_link_transactions \
        WHERE state_hash=$1 AND user_id=$2 AND session_id=$3 AND issuer=$4 \
        AND client_id=$5 AND redirect_uri=$6 AND created_at<=$7 AND expires_at>$7 \
        AND EXISTS (SELECT 1 FROM _fexu_sessions s JOIN _fexu_users u ON u.id=s.user_id \
        WHERE s.id=$3 AND u.id=$2 AND u.is_active=TRUE AND s.revoked_at IS NULL \
        AND s.created_at<=$7 AND s.expires_at>$7 AND s.last_seen_at >= $8) \
        RETURNING nonce_hash, verifier, created_at, expires_at";
    let values = [
        state_hash.clone().into(),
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
    let verifier: String = row
        .try_get("", "verifier")
        .map_err(|_| AuthError::InvalidCredentials)?;
    Ok(PendingLink {
        user_id: actor.id,
        authorization: PendingAuthorization {
            state_hash,
            nonce_hash: row
                .try_get("", "nonce_hash")
                .map_err(|_| AuthError::InvalidCredentials)?,
            verifier: PkceVerifier::parse(verifier)?,
            session_id: actor.session_id,
            issuer: config.issuer().to_owned(),
            client_id: config.client_id().to_owned(),
            redirect_uri: config.redirect_uri().to_owned(),
            created_at: row
                .try_get("", "created_at")
                .map_err(|_| AuthError::InvalidCredentials)?,
            expires_at: row
                .try_get("", "expires_at")
                .map_err(|_| AuthError::InvalidCredentials)?,
        },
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
    let sql = "DELETE FROM _fexu_oidc_link_transactions WHERE expires_at<=$1 \
        AND state_hash IN (SELECT state_hash FROM _fexu_oidc_link_transactions \
        WHERE expires_at<=$1 ORDER BY expires_at,state_hash LIMIT $2)";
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
    use crate::AuthConfig;

    #[tokio::test]
    async fn linking_requires_confirmation_credentials_and_exact_actor() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        contract(&db).await;
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL"]
    async fn postgres_oidc_link_transactions() {
        let url = std::env::var("DATABASE_URL").unwrap();
        let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
        let db = fexu_db::connect(fixture.url()).await.unwrap();
        contract(&db).await;
        db.close().await.unwrap();
        fixture.drop_database().await.unwrap();
    }

    async fn contract(db: &fexu_db::driver::DatabaseConnection) {
        crate::apply_migrations(db).await.unwrap();
        let auth = AuthService::new(db.clone(), AuthConfig::development());
        let password = Uuid::new_v4().simple().to_string();
        let email = "linking@example.test";
        auth.create_user(email, &password, false, false)
            .await
            .unwrap();
        let issued = auth.login(email, &password, "linking").await.unwrap();
        let actor = auth.authenticate_token(&issued.token).await.unwrap();
        let other = auth.login(email, &password, "other").await.unwrap();
        let other_actor = auth.authenticate_token(&other.token).await.unwrap();
        let config = ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test",
            "client",
            "https://app.example.test/link",
        )
        .unwrap();
        let rejected =
            LinkingMaterial::prepare(&auth, &config, &actor, &password, None, false).await;
        assert!(rejected.is_err());
        let wrong = Uuid::new_v4().simple().to_string();
        let rejected = LinkingMaterial::prepare(&auth, &config, &actor, &wrong, None, true).await;
        assert!(rejected.is_err());
        let material = LinkingMaterial::prepare(&auth, &config, &actor, &password, None, true)
            .await
            .unwrap();
        let state = material.state().to_owned();
        let nonce = material.nonce().to_owned();
        assert_eq!(material.challenge().len(), 43);
        assert_eq!(format!("{material:?}"), "LinkingMaterial([redacted])");
        let pending = material.into_pending();
        let now = pending.authorization.created_at;
        assert!(pending.matches_callback(&config, &actor, &state, now));
        assert!(!pending.matches_callback(&config, &other_actor, &state, now));
        assert!(!pending.matches_callback(&config, &actor, "wrong", now));
        assert!(!pending.matches_callback(&config, &actor, &state, now + 600));
        assert!(pending.matches_nonce(&nonce));
        assert!(!pending.matches_nonce("wrong"));
        assert_eq!(format!("{pending:?}"), "PendingLink([redacted])");

        insert(db, &pending, now, 900).await.unwrap();
        assert!(insert(db, &pending, now, 900).await.is_err());
        assert!(consume(db, &config, &other_actor, &state, now, 900)
            .await
            .is_err());
        let foreign = ProviderConfig::new(
            Environment::Production,
            "https://other.example.test",
            "client",
            "https://app.example.test/link",
        )
        .unwrap();
        assert!(consume(db, &foreign, &actor, &state, now, 900)
            .await
            .is_err());
        assert!(consume(db, &config, &actor, &state, now + 600, 900)
            .await
            .is_err());
        let (left, right) = tokio::join!(
            consume(db, &config, &actor, &state, now, 900),
            consume(db, &config, &actor, &state, now, 900),
        );
        assert_ne!(left.is_ok(), right.is_ok());
        let consumed = left.or(right).unwrap();
        assert!(consumed.matches_nonce(&nonce));
        assert_eq!(
            consumed.authorization.verifier.challenge(),
            pending.authorization.verifier.challenge()
        );
        assert!(consume(db, &config, &actor, &state, now, 900)
            .await
            .is_err());

        // Test-only material construction isolates the database predicates.
        let material = AuthorizationMaterial::generate(&config, actor.session_id, now).unwrap();
        let state = material.state().to_owned();
        let mut pending = PendingLink {
            user_id: Uuid::new_v4(),
            authorization: material.into_pending(),
        };
        assert!(insert(db, &pending, now, 900).await.is_err());
        pending.user_id = actor.id;
        insert(db, &pending, now, 900).await.unwrap();
        crate::store::set_active(db, actor.id, false, now)
            .await
            .unwrap();
        assert!(consume(db, &config, &actor, &state, now, 900)
            .await
            .is_err());
        assert_eq!(purge_expired(db, now + 599, 100).await.unwrap(), 0);
        assert_eq!(purge_expired(db, now + 600, 100).await.unwrap(), 1);
        assert_eq!(purge_expired(db, now + 600, 100).await.unwrap(), 0);
    }
}

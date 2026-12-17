//! Separate authenticated linking material. No persistence or link writes.

use super::config::ProviderConfig;
use super::transaction::{AuthorizationMaterial, PendingAuthorization};
use crate::error::AuthError;
use crate::service::{unix_now, AuthService, AuthUser};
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Environment;
    use crate::AuthConfig;

    #[tokio::test]
    async fn linking_requires_confirmation_credentials_and_exact_actor() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        crate::apply_migrations(&db).await.unwrap();
        let auth = AuthService::new(db, AuthConfig::development());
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
    }
}

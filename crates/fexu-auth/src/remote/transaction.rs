//! Authorization transaction material; persistence and atomic consumption follow separately.

use super::config::ProviderConfig;
use super::pkce::PkceVerifier;
use crate::error::AuthError;
use crate::service::{base64url, constant_eq, digest};
use uuid::Uuid;

const TTL_SECONDS: i64 = 600;

// Internal only until the durable transaction store is available.
#[allow(dead_code)]
pub(super) struct AuthorizationMaterial {
    state: String,
    nonce: String,
    pending: PendingAuthorization,
}

#[allow(dead_code)]
pub(super) struct PendingAuthorization {
    pub(super) state_hash: String,
    pub(super) nonce_hash: String,
    pub(super) verifier: PkceVerifier,
    pub(super) session_id: Uuid,
    pub(super) issuer: String,
    pub(super) client_id: String,
    pub(super) redirect_uri: String,
    pub(super) created_at: i64,
    pub(super) expires_at: i64,
}

fn random_value() -> Result<String, AuthError> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|_| AuthError::Validation("oidc randomness unavailable".into()))?;
    Ok(base64url(&bytes))
}

#[allow(dead_code)]
impl AuthorizationMaterial {
    pub(super) fn generate(
        config: &ProviderConfig,
        session_id: Uuid,
        now: i64,
    ) -> Result<Self, AuthError> {
        if now < 0 || session_id.is_nil() {
            return Err(AuthError::InvalidCredentials);
        }
        let expires_at = now.checked_add(TTL_SECONDS);
        let expires_at = expires_at.ok_or(AuthError::InvalidCredentials)?;
        let state = random_value()?;
        let nonce = random_value()?;
        let pending = PendingAuthorization {
            state_hash: digest(&state),
            nonce_hash: digest(&nonce),
            verifier: PkceVerifier::generate()?,
            session_id,
            issuer: config.issuer().to_owned(),
            client_id: config.client_id().to_owned(),
            redirect_uri: config.redirect_uri().to_owned(),
            created_at: now,
            expires_at,
        };
        Ok(Self {
            state,
            nonce,
            pending,
        })
    }

    pub(super) fn state(&self) -> &str {
        &self.state
    }

    pub(super) fn nonce(&self) -> &str {
        &self.nonce
    }

    pub(super) fn challenge(&self) -> String {
        self.pending.verifier.challenge()
    }

    pub(super) fn into_pending(self) -> PendingAuthorization {
        self.pending
    }
}

#[allow(dead_code)]
impl PendingAuthorization {
    // This predicate is NOT consumption. The database must later enforce
    // these conditions and consume state in one atomic operation.
    pub(super) fn matches_callback(
        &self,
        config: &ProviderConfig,
        session_id: Uuid,
        state: &str,
        now: i64,
    ) -> bool {
        self.session_id == session_id
            && self.issuer == config.issuer()
            && self.client_id == config.client_id()
            && self.redirect_uri == config.redirect_uri()
            && now >= self.created_at
            && now < self.expires_at
            && state.len() == 43
            && constant_eq(&self.state_hash, &digest(state))
    }

    pub(super) fn matches_nonce(&self, nonce: &str) -> bool {
        nonce.len() == 43 && constant_eq(&self.nonce_hash, &digest(nonce))
    }
}

impl std::fmt::Debug for AuthorizationMaterial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("AuthorizationMaterial([redacted])")
    }
}

impl std::fmt::Debug for PendingAuthorization {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PendingAuthorization([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Environment;

    fn config(client: &str) -> ProviderConfig {
        ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test",
            client,
            "https://app.example.test/callback",
        )
        .unwrap()
    }

    #[test]
    fn material_separates_browser_values_from_pending_hashes() {
        let config = config("client");
        let session = Uuid::new_v4();
        let material = AuthorizationMaterial::generate(&config, session, 100).unwrap();
        let state = material.state().to_owned();
        let nonce = material.nonce().to_owned();
        assert_eq!(state.len(), 43);
        assert_eq!(nonce.len(), 43);
        assert_ne!(state, nonce);
        assert_eq!(material.challenge().len(), 43);
        assert_eq!(format!("{material:?}"), "AuthorizationMaterial([redacted])");
        let pending = material.into_pending();
        assert_eq!(pending.state_hash, digest(&state));
        assert_eq!(pending.nonce_hash, digest(&nonce));
        assert_ne!(pending.state_hash, state);
        assert_ne!(pending.nonce_hash, nonce);
        assert!(pending.matches_nonce(&nonce));
        assert!(!pending.matches_nonce(&state));
        assert_eq!(format!("{pending:?}"), "PendingAuthorization([redacted])");
    }

    #[test]
    fn callback_is_bound_to_session_provider_and_expiry() {
        let provider = config("client");
        let session = Uuid::new_v4();
        let material = AuthorizationMaterial::generate(&provider, session, 100).unwrap();
        let state = material.state().to_owned();
        let pending = material.into_pending();
        assert!(pending.matches_callback(&provider, session, &state, 100));
        assert!(pending.matches_callback(&provider, session, &state, 699));
        assert!(!pending.matches_callback(&provider, session, &state, 700));
        assert!(!pending.matches_callback(&provider, session, &state, 99));
        assert!(!pending.matches_callback(&provider, session, "", 100));
        assert!(!pending.matches_callback(&provider, Uuid::new_v4(), &state, 100));
        assert!(!pending.matches_callback(&config("other"), session, &state, 100));
    }

    #[test]
    fn invalid_time_and_nil_session_are_rejected() {
        let provider = config("client");
        let session = Uuid::new_v4();
        assert!(AuthorizationMaterial::generate(&provider, session, -1).is_err());
        assert!(AuthorizationMaterial::generate(&provider, session, i64::MAX).is_err());
        assert!(AuthorizationMaterial::generate(&provider, Uuid::nil(), 100).is_err());
    }
}

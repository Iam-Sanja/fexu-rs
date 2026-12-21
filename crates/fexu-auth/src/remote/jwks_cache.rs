//! One pinned endpoint's bounded JWKS cache; callers serialize access.

use super::id_token::ParsedJws;
use super::jwks::Jwks;
use super::jwks_transport::JwksEndpoint;
use super::signature::SignatureVerifiedPayload;
use crate::error::AuthError;
use std::future::Future;
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(300);
const REFRESH_INTERVAL: Duration = Duration::from_secs(30);

#[allow(dead_code)]
pub(super) struct JwksCache {
    endpoint: JwksEndpoint,
    state: CacheState,
}

#[derive(Default)]
struct CacheState {
    document: Option<(Instant, Jwks)>,
    last_attempt: Option<Instant>,
}

#[allow(dead_code)]
impl JwksCache {
    pub(super) fn new(endpoint: JwksEndpoint) -> Self {
        Self {
            endpoint,
            state: CacheState::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn elapse_refresh_interval(&mut self) {
        self.state.last_attempt = Instant::now().checked_sub(REFRESH_INTERVAL);
    }

    #[cfg(test)]
    pub(super) fn seed_test_document(&mut self, keys: Jwks) {
        let now = Instant::now();
        self.state.document = Some((now, keys));
        self.state.last_attempt = Some(now);
    }

    pub(super) async fn verify(
        &mut self,
        token: &ParsedJws,
    ) -> Result<SignatureVerifiedPayload, AuthError> {
        let endpoint = &self.endpoint;
        let document = self
            .state
            .keys_for(token.kid(), Instant::now, || endpoint.fetch())
            .await?;
        SignatureVerifiedPayload::verify(token, document)
    }
}

impl CacheState {
    async fn keys_for<F, Fut>(
        &mut self,
        kid: &str,
        now: impl Fn() -> Instant,
        fetch: F,
    ) -> Result<&Jwks, AuthError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Jwks, AuthError>>,
    {
        let time = now();
        if self
            .document
            .as_ref()
            .is_some_and(|(loaded, _)| time.saturating_duration_since(*loaded) >= TTL)
        {
            self.document = None;
        }
        let known = self
            .document
            .as_ref()
            .is_some_and(|(_, keys)| keys.contains_kid(kid));
        if !known {
            if self
                .last_attempt
                .is_some_and(|last| time.saturating_duration_since(last) < REFRESH_INTERVAL)
            {
                return Err(AuthError::InvalidCredentials);
            }
            // Record attempts before awaiting, including cancellation/failure.
            // Never retain stale keys after an attempted replacement fails.
            self.last_attempt = Some(time);
            self.document = None;
            let keys = fetch().await?;
            self.document = Some((now(), keys));
        }
        self.document
            .as_ref()
            .map(|(_, keys)| keys)
            .filter(|keys| keys.contains_kid(kid))
            .ok_or(AuthError::InvalidCredentials)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn keys(kid: &str) -> Result<Jwks, AuthError> {
        let body = serde_json::json!({
            "keys": [{"kty": "RSA", "kid": kid}]
        });
        Jwks::parse(body.to_string().as_bytes())
    }

    #[tokio::test]
    async fn cache_hits_rotation_and_retirement_are_bounded() {
        let mut state = CacheState::default();
        let clock = Cell::new(Instant::now());
        let now = || clock.get();
        let fetches = Cell::new(0);
        let fetch = |kid| {
            fetches.set(fetches.get() + 1);
            std::future::ready(keys(kid))
        };
        assert!(state.keys_for("old", now, || fetch("old")).await.is_ok());
        assert!(state.keys_for("old", now, || fetch("new")).await.is_ok());
        assert!(state.keys_for("new", now, || fetch("new")).await.is_err());
        assert_eq!(fetches.get(), 1);
        clock.set(clock.get() + REFRESH_INTERVAL);
        assert!(state.keys_for("new", now, || fetch("new")).await.is_ok());
        assert!(state.keys_for("old", now, || fetch("old")).await.is_err());
        assert_eq!(fetches.get(), 2);
    }

    #[tokio::test]
    async fn expiry_and_failed_refresh_never_reuse_old_keys() {
        let mut state = CacheState::default();
        let clock = Cell::new(Instant::now());
        let now = || clock.get();
        assert!(state
            .keys_for("old", now, || std::future::ready(keys("old")))
            .await
            .is_ok());
        clock.set(clock.get() + TTL);
        assert!(state
            .keys_for("old", now, || async { Err(AuthError::InvalidCredentials) })
            .await
            .is_err());
        assert!(state.document.is_none());
        assert!(state
            .keys_for("old", now, || std::future::ready(keys("old")))
            .await
            .is_err());
        clock.set(clock.get() + REFRESH_INTERVAL);
        assert!(state
            .keys_for("old", now, || std::future::ready(keys("old")))
            .await
            .is_ok());
    }
}

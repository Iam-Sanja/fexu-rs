//! Internal callback preflight; no token request or identity verification.

use super::config::ProviderConfig;
use super::transaction::PendingAuthorization;
use super::transaction_store;
use crate::anonymous::BrowserActor;
use crate::error::AuthError;
use crate::service::{unix_now, AuthService};
use axum::http::{HeaderMap, Method};

// Only a successful atomic consumption can construct this exchange input.
// It is not a verified identity and must never be used to mint a session.
#[allow(dead_code)]
pub(super) struct ExchangeInput {
    code: String,
    pending: PendingAuthorization,
}

impl std::fmt::Debug for ExchangeInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ExchangeInput([redacted])")
    }
}

#[allow(dead_code)]
impl ExchangeInput {
    pub(super) fn code(&self) -> &str {
        &self.code
    }

    pub(super) fn pending(&self) -> &PendingAuthorization {
        &self.pending
    }
}

// Input is an already decoded query. A future HTTP parser must reject
// duplicate parameters before calling this boundary.
#[allow(dead_code)]
pub(super) async fn prepare(
    auth: &AuthService,
    config: &ProviderConfig,
    headers: &HeaderMap,
    method: &Method,
    code: Option<&str>,
    state: Option<&str>,
    provider_error: Option<&str>,
) -> Result<ExchangeInput, AuthError> {
    if method != Method::GET || provider_error.is_some() {
        return Err(AuthError::InvalidCredentials);
    }
    let code = code.ok_or(AuthError::InvalidCredentials)?;
    let state = state.ok_or(AuthError::InvalidCredentials)?;
    if code.is_empty()
        || code.len() > 4096
        || !code.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
        || state.len() != 43
        || !state
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(AuthError::InvalidCredentials);
    }

    // GET is intentional: the cross-site provider redirect has no local
    // form CSRF token. The single-use state binds it to the original cookie.
    let actor = auth
        .authenticate_browser_form(headers, method, "")
        .await?;
    let BrowserActor::Anonymous { session_id } = actor else {
        return Err(AuthError::InvalidCredentials);
    };
    let now = unix_now()?;
    let idle = auth.config.idle_timeout_secs;
    let pending = transaction_store::consume(&auth.db, config, session_id, state, now, idle)
        .await?;
    Ok(ExchangeInput {
        code: code.to_owned(),
        pending,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Environment;

    #[test]
    fn exchange_debug_does_not_expose_secrets() {
        let config = ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test",
            "client",
            "https://app.example.test/callback",
        )
        .unwrap();
        let material = super::super::transaction::AuthorizationMaterial::generate(
            &config,
            uuid::Uuid::new_v4(),
            100,
        )
        .unwrap();
        let input = ExchangeInput {
            code: "synthetic-code".to_owned(),
            pending: material.into_pending(),
        };
        assert_eq!(format!("{input:?}"), "ExchangeInput([redacted])");
    }
}

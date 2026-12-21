//! OIDC browser routes require explicit application registration.
//! See `docs/auth-oidc-contract.md` for the acceptance requirements.

mod authorization;
mod browser;
mod callback;
mod callback_mfa;
mod claims;
mod config;
mod connection_plan;
mod discovery;
mod id_token;
mod jwks;
mod jwks_cache;
mod jwks_transport;
mod link_candidate_store;
pub(crate) mod link_store;
mod linking;
#[cfg(test)]
mod mock_provider;
mod network_policy;
mod pkce;
mod provider;
mod signature;
mod tls;
mod token_request;
mod token_response;
mod token_transport;
mod transaction;
mod transaction_store;

pub use browser::oidc_routes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteProtocol {
    Oidc,
    OAuthAuthorizationCode,
    Passkey,
}

impl RemoteProtocol {
    /// Protocol support in this build. Applications opt in separately via `oidc_routes`.
    pub const fn is_implemented(self) -> bool {
        matches!(self, Self::Oidc)
    }
}

#[cfg(test)]
mod tests {
    use super::RemoteProtocol;

    #[test]
    fn only_oidc_has_a_browser_implementation() {
        assert!(RemoteProtocol::Oidc.is_implemented());
        assert!(!RemoteProtocol::OAuthAuthorizationCode.is_implemented());
        assert!(!RemoteProtocol::Passkey.is_implemented());
    }
}

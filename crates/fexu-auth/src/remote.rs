//! Private OIDC authorization and callback handling. Public sign-in stays disabled.
//! See `docs/auth-oidc-contract.md` for the acceptance requirements.

mod authorization;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteProtocol {
    Oidc,
    OAuthAuthorizationCode,
    Passkey,
}

impl RemoteProtocol {
    pub const fn is_implemented(self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::RemoteProtocol;

    #[test]
    fn remote_protocols_are_not_implemented() {
        for protocol in [
            RemoteProtocol::Oidc,
            RemoteProtocol::OAuthAuthorizationCode,
            RemoteProtocol::Passkey,
        ] {
            assert!(!protocol.is_implemented());
        }
    }
}

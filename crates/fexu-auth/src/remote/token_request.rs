//! Private public-client token request preparation; no HTTP or login.

use super::callback::{ExchangeInput, LinkExchangeInput};
use super::config::{checked_url, ProviderConfig};
use super::linking::PendingLink;
use super::transaction::PendingAuthorization;
use crate::config::Environment;
use crate::error::AuthError;
use url::Url;

// Only deployment-owned configuration may supply this URL.
#[allow(dead_code)]
pub(super) struct TokenEndpoint(Url);

#[allow(dead_code)]
impl TokenEndpoint {
    pub(super) fn pinned(value: &str) -> Result<Self, AuthError> {
        checked_url(value, Environment::Production, true)?;
        Ok(Self(
            Url::parse(value).map_err(|_| AuthError::InvalidCredentials)?,
        ))
    }
}

#[allow(dead_code)]
pub(super) struct TokenRequest<P = PendingAuthorization> {
    endpoint: Url,
    body: String,
    pending: P,
}

impl<P> std::fmt::Debug for TokenRequest<P> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TokenRequest([redacted])")
    }
}

#[allow(dead_code)]
impl TokenRequest {
    // Consumes the single-use callback input. This is not a verified identity.
    // Confidential clients require a separate authentication contract.
    pub(super) fn prepare(
        config: &ProviderConfig,
        endpoint: &TokenEndpoint,
        input: ExchangeInput,
    ) -> Result<Self, AuthError> {
        let (code, pending) = input.into_parts();
        let body = encode(config, &code, &pending)?;
        Ok(Self {
            endpoint: endpoint.0.clone(),
            body,
            pending,
        })
    }
}

#[allow(dead_code)]
impl TokenRequest<PendingLink> {
    pub(super) fn prepare_link(
        config: &ProviderConfig,
        endpoint: &TokenEndpoint,
        input: LinkExchangeInput,
    ) -> Result<Self, AuthError> {
        let (code, pending) = input.into_parts();
        let body = encode(config, &code, pending.authorization())?;
        Ok(Self {
            endpoint: endpoint.0.clone(),
            body,
            pending,
        })
    }
}

fn encode(
    config: &ProviderConfig,
    code: &str,
    pending: &PendingAuthorization,
) -> Result<String, AuthError> {
    if pending.issuer != config.issuer()
        || pending.client_id != config.client_id()
        || pending.redirect_uri != config.redirect_uri()
    {
        return Err(AuthError::InvalidCredentials);
    }
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    serializer
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", code)
        .append_pair("client_id", &pending.client_id)
        .append_pair("redirect_uri", &pending.redirect_uri)
        .append_pair("code_verifier", pending.verifier.as_str());
    Ok(serializer.finish())
}

#[allow(dead_code)]
impl<P> TokenRequest<P> {
    pub(super) fn endpoint(&self) -> &str {
        self.endpoint.as_str()
    }

    pub(super) fn pending(&self) -> &P {
        &self.pending
    }

    pub(super) fn into_pending(self) -> P {
        self.pending
    }

    pub(super) fn body(&self) -> &str {
        &self.body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_endpoint_requires_pinned_https_without_query() {
        assert!(TokenEndpoint::pinned("https://identity.example.test/token").is_ok());
        for value in [
            "http://identity.example.test/token",
            "https://identity.example.test/token?code=override",
            "https://identity.example.test/token#fragment",
            "https://user@identity.example.test/token",
            "https://127.0.0.1/token",
        ] {
            assert!(TokenEndpoint::pinned(value).is_err());
        }
    }
}

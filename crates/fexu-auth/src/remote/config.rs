//! Deployment-pinned OIDC provider configuration; no network access or login.

use crate::config::Environment;
use crate::error::AuthError;
use url::{Host, Url};

// Internal until the authorization transaction and transport are implemented.
#[allow(dead_code)]
pub(super) struct ProviderConfig {
    issuer: String,
    client_id: String,
    redirect_uri: String,
}

#[allow(dead_code)]
impl ProviderConfig {
    pub(super) fn new(
        environment: Environment,
        issuer: &str,
        client_id: &str,
        redirect_uri: &str,
    ) -> Result<Self, AuthError> {
        checked_url(issuer, environment, true)?;
        checked_url(redirect_uri, environment, false)?;
        if client_id.is_empty()
            || client_id.len() > 1024
            || client_id
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(invalid_config());
        }
        Ok(Self {
            issuer: issuer.to_owned(),
            client_id: client_id.to_owned(),
            redirect_uri: redirect_uri.to_owned(),
        })
    }

    pub(super) fn issuer(&self) -> &str {
        &self.issuer
    }

    pub(super) fn client_id(&self) -> &str {
        &self.client_id
    }

    pub(super) fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    pub(super) fn matches_redirect(&self, supplied: &str) -> bool {
        self.redirect_uri == supplied
    }
}

impl std::fmt::Debug for ProviderConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ProviderConfig([redacted])")
    }
}

fn invalid_config() -> AuthError {
    AuthError::Validation("oidc provider configuration invalid".into())
}

pub(super) fn checked_url(
    value: &str,
    _environment: Environment,
    issuer: bool,
) -> Result<(), AuthError> {
    // Reject parser normalizations that could change the configured identity.
    if value.len() > 4096
        || !value.starts_with("https://")
        || value.contains(['\\', '*', '#'])
        || value.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(invalid_config());
    }
    let parsed = Url::parse(value).map_err(|_| invalid_config())?;
    let authority = value
        .strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?']).next())
        .ok_or_else(invalid_config)?;
    if authority.is_empty()
        || authority.contains('@')
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
        || (issuer && parsed.query().is_some())
        || parsed.port() == Some(0)
    {
        return Err(invalid_config());
    }
    // Real configuration never accepts loopback. A later mock transport
    // must use a separate test-only constructor, not a development bypass.
    match parsed.host() {
        Some(Host::Domain(host))
            if !host.trim_end_matches('.').eq_ignore_ascii_case("localhost")
                && !host.trim_end_matches('.').ends_with(".localhost") => {}
        Some(Host::Ipv4(ip)) if !ip.is_loopback() && !ip.is_unspecified() => {}
        Some(Host::Ipv6(ip))
            if !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip
                    .to_ipv4_mapped()
                    .is_some_and(|v4| v4.is_loopback() || v4.is_unspecified()) => {}
        _ => return Err(invalid_config()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISSUER: &str = "https://identity.example.test/tenant";
    const CALLBACK: &str = "https://app.example.test/auth/oidc/callback";

    #[test]
    fn exact_configured_strings_are_preserved() {
        let config =
            ProviderConfig::new(Environment::Production, ISSUER, "client", CALLBACK).unwrap();
        assert_eq!(config.issuer(), ISSUER);
        assert_eq!(config.client_id(), "client");
        assert_eq!(config.redirect_uri(), CALLBACK);
        assert!(config.matches_redirect(CALLBACK));
        assert!(!config.matches_redirect(&format!("{CALLBACK}/")));
        assert!(!config.matches_redirect(&format!("{CALLBACK}?next=/")));
        assert_eq!(format!("{config:?}"), "ProviderConfig([redacted])");
    }

    #[test]
    fn invalid_urls_fail_closed_in_both_environments() {
        for environment in [Environment::Development, Environment::Production] {
            for value in [
                "http://identity.example.test",
                "https://localhost.",
                "https://127.0.0.1",
                "https://127.1",
                "https://[::1]",
                "https://[::ffff:127.0.0.1]",
                "https://0.0.0.0",
                "https://user@identity.example.test",
                "https://@identity.example.test",
                "https://identity.example.test/#fragment",
                "https://identity.example.test/*",
                "https://identity.example.test:0",
                "https:///identity.example.test",
                " https://identity.example.test",
                "https://identity.example.test/\\callback",
            ] {
                assert!(ProviderConfig::new(environment, value, "client", CALLBACK).is_err());
                assert!(ProviderConfig::new(environment, ISSUER, "client", value).is_err());
            }
        }
    }

    #[test]
    fn issuer_query_and_invalid_client_ids_are_rejected() {
        assert!(ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test?tenant=1",
            "client",
            CALLBACK,
        )
        .is_err());
        for client in ["", " ", "client\nsecret"] {
            let error =
                ProviderConfig::new(Environment::Production, ISSUER, client, CALLBACK).unwrap_err();
            assert_eq!(error.to_string(), "oidc provider configuration invalid");
        }
    }
}

//! Validated connection plans for future provider HTTPS transport.
//! No DNS resolution, socket connection or HTTP request is performed here.

use super::config::checked_url;
use super::network_policy::check_addresses;
use crate::config::Environment;
use crate::error::AuthError;
use std::net::{IpAddr, SocketAddr};
use url::{Host, Url};

const MAX_ADDRESSES: usize = 32;

#[allow(dead_code)]
pub(super) struct ConnectionPlan {
    endpoint: Url,
    addresses: Vec<SocketAddr>,
}

impl std::fmt::Debug for ConnectionPlan {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ConnectionPlan([redacted])")
    }
}

#[allow(dead_code)]
impl ConnectionPlan {
    // The endpoint and DNS answer must originate from the trusted resolver
    // path, never from browser parameters. The connector must not re-resolve.
    pub(super) fn prepare(endpoint: &str, resolved: &[IpAddr]) -> Result<Self, AuthError> {
        checked_url(endpoint, Environment::Production, true)?;
        let endpoint = Url::parse(endpoint).map_err(|_| AuthError::InvalidCredentials)?;
        if resolved.len() > MAX_ADDRESSES {
            return Err(AuthError::InvalidCredentials);
        }
        check_addresses(resolved)?;
        let literal = match endpoint.host() {
            Some(Host::Domain(_)) => None,
            Some(Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
            Some(Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
            None => return Err(AuthError::InvalidCredentials),
        };
        if let Some(ip) = literal {
            if resolved.iter().any(|candidate| *candidate != ip) {
                return Err(AuthError::InvalidCredentials);
            }
        }
        let port = endpoint
            .port_or_known_default()
            .ok_or(AuthError::InvalidCredentials)?;
        let mut addresses = Vec::new();
        for ip in resolved {
            let address = SocketAddr::new(*ip, port);
            if !addresses.contains(&address) {
                addresses.push(address);
            }
        }
        Ok(Self {
            endpoint,
            addresses,
        })
    }

    pub(super) fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    pub(super) fn addresses(&self) -> &[SocketAddr] {
        &self.addresses
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_endpoint_and_binds_validated_addresses_to_port() {
        let v4 = "8.8.8.8".parse().unwrap();
        let v6 = "2606:4700::1111".parse().unwrap();
        let endpoint = "https://identity.example.test:8443/token";
        let plan = ConnectionPlan::prepare(endpoint, &[v4, v6, v4]).unwrap();
        assert_eq!(plan.endpoint().as_str(), endpoint);
        assert_eq!(plan.endpoint().host_str(), Some("identity.example.test"));
        assert_eq!(
            plan.addresses(),
            &[SocketAddr::new(v4, 8443), SocketAddr::new(v6, 8443)]
        );
        assert_eq!(format!("{plan:?}"), "ConnectionPlan([redacted])");
    }

    #[test]
    fn rejects_unsafe_or_unbounded_answers() {
        let endpoint = "https://identity.example.test/token";
        let public = "8.8.8.8".parse().unwrap();
        let private = "127.0.0.1".parse().unwrap();
        assert!(ConnectionPlan::prepare(endpoint, &[]).is_err());
        assert!(ConnectionPlan::prepare(endpoint, &[public, private]).is_err());
        assert!(ConnectionPlan::prepare(endpoint, &[public; MAX_ADDRESSES + 1]).is_err());
        assert!(ConnectionPlan::prepare("http://identity.example.test", &[public]).is_err());
        assert!(ConnectionPlan::prepare("https://127.0.0.1", &[public]).is_err());
    }

    #[test]
    fn ip_literal_cannot_be_substituted() {
        let public = "8.8.8.8".parse().unwrap();
        let other = "1.1.1.1".parse().unwrap();
        let plan = ConnectionPlan::prepare("https://8.8.8.8/token", &[public]).unwrap();
        assert_eq!(plan.addresses(), &[SocketAddr::new(public, 443)]);
        assert!(ConnectionPlan::prepare("https://8.8.8.8/token", &[other]).is_err());
        assert!(ConnectionPlan::prepare("https://8.8.8.8/token", &[public, other]).is_err());
    }
}

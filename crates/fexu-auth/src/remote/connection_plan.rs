//! Validated connection plans for future provider HTTPS transport.
//! DNS resolution and direct TCP connection only; no TLS or HTTP request.

use super::config::checked_url;
use super::network_policy::check_addresses;
use crate::config::Environment;
use crate::error::AuthError;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;
use url::{Host, Url};

const MAX_ADDRESSES: usize = 32;
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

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

    // Production lookup is performed once. A future connector must use the
    // returned addresses directly and verify TLS against the original host.
    pub(super) async fn resolve(endpoint: &str) -> Result<Self, AuthError> {
        Self::resolve_with(endpoint, RESOLVE_TIMEOUT, |host, port| async move {
            let answers = tokio::net::lookup_host((host.as_str(), port))
                .await
                .map_err(|_| AuthError::InvalidCredentials)?;
            Ok(answers
                .take(MAX_ADDRESSES + 1)
                .map(|address| address.ip())
                .collect())
        })
        .await
    }

    async fn resolve_with<F, Fut>(
        endpoint: &str,
        timeout: Duration,
        lookup: F,
    ) -> Result<Self, AuthError>
    where
        F: FnOnce(String, u16) -> Fut,
        Fut: Future<Output = Result<Vec<IpAddr>, AuthError>>,
    {
        checked_url(endpoint, Environment::Production, true)?;
        let url = Url::parse(endpoint).map_err(|_| AuthError::InvalidCredentials)?;
        let port = url
            .port_or_known_default()
            .ok_or(AuthError::InvalidCredentials)?;
        let addresses = match url.host() {
            Some(Host::Ipv4(ip)) => vec![IpAddr::V4(ip)],
            Some(Host::Ipv6(ip)) => vec![IpAddr::V6(ip)],
            Some(Host::Domain(host)) => {
                tokio::time::timeout(timeout, lookup(host.to_owned(), port))
                    .await
                    .map_err(|_| AuthError::InvalidCredentials)?
                    .map_err(|_| AuthError::InvalidCredentials)?
            }
            None => return Err(AuthError::InvalidCredentials),
        };
        Self::prepare(endpoint, &addresses)
    }

    // No hostname is passed to the connector. TLS must still verify the
    // original endpoint identity before any application bytes are sent.
    pub(super) async fn connect(&self) -> Result<tokio::net::TcpStream, AuthError> {
        self.connect_with(CONNECT_TIMEOUT, |address| async move {
            let stream = tokio::net::TcpStream::connect(address)
                .await
                .map_err(|_| AuthError::InvalidCredentials)?;
            let peer = stream
                .peer_addr()
                .map_err(|_| AuthError::InvalidCredentials)?;
            Ok((stream, peer))
        })
        .await
    }

    async fn connect_with<T, F, Fut>(
        &self,
        timeout: Duration,
        mut connect: F,
    ) -> Result<T, AuthError>
    where
        F: FnMut(SocketAddr) -> Fut,
        Fut: Future<Output = Result<(T, SocketAddr), AuthError>>,
    {
        tokio::time::timeout(timeout, async {
            for &address in &self.addresses {
                if let Ok((stream, peer)) = connect(address).await {
                    if peer != address {
                        return Err(AuthError::InvalidCredentials);
                    }
                    return Ok(stream);
                }
            }
            Err(AuthError::InvalidCredentials)
        })
        .await
        .map_err(|_| AuthError::InvalidCredentials)?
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

    #[tokio::test]
    async fn resolver_preserves_host_and_port_and_rejects_mixed_answers() {
        let endpoint = "https://identity.example.test:8443/token";
        let public: IpAddr = "8.8.8.8".parse().unwrap();
        let private: IpAddr = "127.0.0.1".parse().unwrap();
        let plan =
            ConnectionPlan::resolve_with(endpoint, RESOLVE_TIMEOUT, |host, port| async move {
                assert_eq!(host, "identity.example.test");
                assert_eq!(port, 8443);
                Ok(vec![public])
            })
            .await
            .unwrap();
        assert_eq!(plan.addresses(), &[SocketAddr::new(public, 8443)]);
        for answers in [
            vec![],
            vec![public, private],
            vec![public; MAX_ADDRESSES + 1],
        ] {
            let result = ConnectionPlan::resolve_with(endpoint, RESOLVE_TIMEOUT, |_, _| async {
                Ok(answers)
            })
            .await;
            assert!(result.is_err());
        }
    }

    #[tokio::test]
    async fn resolver_timeout_and_failure_fail_closed() {
        let endpoint = "https://identity.example.test/token";
        let result =
            ConnectionPlan::resolve_with(endpoint, Duration::ZERO, |_, _| std::future::pending())
                .await;
        assert!(result.is_err());
        let result = ConnectionPlan::resolve_with(endpoint, RESOLVE_TIMEOUT, |_, _| async {
            Err(AuthError::InvalidCredentials)
        })
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn literal_resolution_never_calls_dns() {
        let plan =
            ConnectionPlan::resolve_with("https://8.8.8.8/token", RESOLVE_TIMEOUT, |_, _| async {
                panic!("literal must not resolve DNS")
            })
            .await
            .unwrap();
        assert_eq!(plan.addresses(), &["8.8.8.8:443".parse().unwrap()]);
        assert!(ConnectionPlan::resolve("https://192.168.1.1/token")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn connector_uses_only_validated_addresses() {
        let first = "8.8.8.8".parse().unwrap();
        let second = "1.1.1.1".parse().unwrap();
        let plan = ConnectionPlan::prepare(
            "https://identity.example.test:8443/token",
            &[first, second],
        )
        .unwrap();
        let mut attempts = Vec::new();
        let result = plan
            .connect_with(CONNECT_TIMEOUT, |address| {
                attempts.push(address);
                let result = if address.ip() == first {
                    Err(AuthError::InvalidCredentials)
                } else {
                    Ok((address, address))
                };
                std::future::ready(result)
            })
            .await
            .unwrap();
        assert_eq!(attempts, plan.addresses());
        assert_eq!(result, SocketAddr::new(second, 8443));
    }

    #[tokio::test]
    async fn connector_rejects_wrong_peer_and_timeout() {
        let ip = "8.8.8.8".parse().unwrap();
        let plan = ConnectionPlan::prepare("https://8.8.8.8/token", &[ip]).unwrap();
        let wrong_peer = "1.1.1.1:443".parse().unwrap();
        let result = plan
            .connect_with(CONNECT_TIMEOUT, |_| async { Ok(((), wrong_peer)) })
            .await;
        assert!(result.is_err());
        let result = plan
            .connect_with::<(), _, _>(Duration::ZERO, |_| std::future::pending())
            .await;
        assert!(result.is_err());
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

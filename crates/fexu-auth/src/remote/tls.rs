//! Private provider TLS transport; no HTTP or login.

use super::connection_plan::ConnectionPlan;
use crate::error::AuthError;
use rustls::pki_types::ServerName;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_rustls::{client::TlsStream, TlsConnector};
use url::{Host, Url};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

fn server_name(endpoint: &Url) -> Result<ServerName<'static>, AuthError> {
    match endpoint.host() {
        Some(Host::Domain(host)) => {
            ServerName::try_from(host.to_owned()).map_err(|_| AuthError::InvalidCredentials)
        }
        Some(Host::Ipv4(ip)) => Ok(ServerName::IpAddress(std::net::IpAddr::V4(ip).into())),
        Some(Host::Ipv6(ip)) => Ok(ServerName::IpAddress(std::net::IpAddr::V6(ip).into())),
        None => Err(AuthError::InvalidCredentials),
    }
}

fn connector() -> Result<TlsConnector, AuthError> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    // Match the existing storage/cache ring backend without changing the
    // locked crypto dependencies. Ring does not provide post-quantum KX.
    // Revisit this explicit choice when the workspace adopts a PQ provider.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| AuthError::InvalidCredentials)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

async fn bounded_handshake<T>(
    timeout: Duration,
    handshake: impl Future<Output = std::io::Result<T>>,
) -> Result<T, AuthError> {
    tokio::time::timeout(timeout, handshake)
        .await
        .map_err(|_| AuthError::InvalidCredentials)?
        .map_err(|_| AuthError::InvalidCredentials)
}

// Only the checked TCP plan supplies the socket. The certificate identity
// comes from its original endpoint, never the resolved peer address.
#[allow(dead_code)]
pub(super) async fn connect(plan: &ConnectionPlan) -> Result<TlsStream<TcpStream>, AuthError> {
    let name = server_name(plan.endpoint())?;
    let connector = connector()?;
    let stream = plan.connect().await?;
    bounded_handshake(HANDSHAKE_TIMEOUT, connector.connect(name, stream)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_dns_and_ip_identities_are_preserved() {
        let url = Url::parse("https://identity.example.test:8443/token").unwrap();
        let name = server_name(&url).unwrap();
        assert_eq!(name.to_str(), "identity.example.test");
        for (endpoint, expected) in [
            ("https://8.8.8.8/token", "8.8.8.8"),
            ("https://[2606:4700::1111]/token", "2606:4700::1111"),
        ] {
            let url = Url::parse(endpoint).unwrap();
            let name = server_name(&url).unwrap();
            assert!(matches!(name, ServerName::IpAddress(_)));
            assert_eq!(name.to_str(), expected);
        }
        assert!(connector().is_ok());
    }

    #[tokio::test]
    async fn handshake_timeout_and_failure_are_rejected() {
        let pending = std::future::pending::<std::io::Result<()>>();
        assert!(bounded_handshake(Duration::ZERO, pending).await.is_err());
        let failure = std::future::ready(Err::<(), _>(std::io::Error::other("test")));
        assert!(bounded_handshake(HANDSHAKE_TIMEOUT, failure).await.is_err());
    }
}

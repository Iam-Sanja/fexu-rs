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
    connector_with_roots(roots)
}

fn connector_with_roots(roots: rustls::RootCertStore) -> Result<TlsConnector, AuthError> {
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
    use crate::remote::token_transport::exchange_http;
    use axum::body::Bytes;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::TlsAcceptor;

    // Public, synthetic test fixtures; never use this key or CA in deployment.
    fn fixture(hex: &str) -> Vec<u8> {
        let hex = hex.trim();
        (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
            .collect()
    }

    fn test_acceptor() -> TlsAcceptor {
        let cert = CertificateDer::from(fixture(include_str!("tls_fixtures/leaf.hex")));
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(fixture(include_str!(
            "tls_fixtures/key.hex"
        ))));
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
        TlsAcceptor::from(Arc::new(config))
    }

    async fn handshake(client: TlsConnector, endpoint: &str) -> bool {
        let endpoint = Url::parse(endpoint).unwrap();
        let name = server_name(&endpoint).unwrap();
        let server = test_acceptor();
        let (client_io, server_io) = tokio::io::duplex(16 * 1024);
        let (client_result, server_result) = tokio::join!(
            bounded_handshake(HANDSHAKE_TIMEOUT, client.connect(name, client_io)),
            bounded_handshake(HANDSHAKE_TIMEOUT, server.accept(server_io)),
        );
        if client_result.is_ok() {
            assert!(server_result.is_ok());
        }
        client_result.is_ok()
    }

    fn test_roots() -> rustls::RootCertStore {
        let mut roots = rustls::RootCertStore::empty();
        let root = CertificateDer::from(fixture(include_str!("tls_fixtures/root.hex")));
        roots.add(root).unwrap();
        roots
    }

    #[tokio::test]
    async fn certificate_chain_and_hostname_are_checked() {
        let trusted = connector_with_roots(test_roots()).unwrap();
        let valid = "https://identity.example.test/token";
        assert!(handshake(trusted.clone(), valid).await);
        assert!(!handshake(trusted.clone(), "https://wrong.example.test/token").await);
        assert!(!handshake(trusted, "https://8.8.8.8/token").await);
        assert!(!handshake(connector().unwrap(), valid).await);
    }

    async fn tls_http_exchange(client: TlsConnector, endpoint: &str) -> (bool, bool) {
        let endpoint = Url::parse(endpoint).unwrap();
        let name = server_name(&endpoint).unwrap();
        let server = test_acceptor();
        let (client_io, server_io) = tokio::io::duplex(16 * 1024);
        let client = async {
            let Ok(stream) =
                bounded_handshake(HANDSHAKE_TIMEOUT, client.connect(name, client_io)).await
            else {
                return false;
            };
            let result = exchange_http(stream, &endpoint, Bytes::from_static(b"code=x")).await;
            result.is_ok_and(|token| token.as_str() == "a.b.c")
        };
        let server = async {
            let Ok(mut stream) =
                bounded_handshake(HANDSHAKE_TIMEOUT, server.accept(server_io)).await
            else {
                return false;
            };
            let mut headers = Vec::new();
            let mut byte = [0];
            while !headers.ends_with(b"\r\n\r\n") {
                if stream.read_exact(&mut byte).await.is_err() {
                    return false;
                }
                headers.push(byte[0]);
                assert!(headers.len() < 8192);
            }
            let headers = String::from_utf8(headers).unwrap().to_ascii_lowercase();
            assert!(headers.starts_with("post /token http/1.1\r\n"));
            assert!(headers.contains("host: identity.example.test:8443\r\n"));
            assert!(headers.contains("content-type: application/x-www-form-urlencoded\r\n"));
            let mut body = [0; 6];
            stream.read_exact(&mut body).await.unwrap();
            assert_eq!(&body, b"code=x");
            let body = br#"{"id_token":"a.b.c","access_token":"access","token_type":"Bearer"}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.write_all(body).await.unwrap();
            stream.flush().await.unwrap();
            true
        };
        tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(client, server)
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn tls_http_transport_requires_trusted_endpoint_before_post() {
        let valid = "https://identity.example.test:8443/token";
        let trusted = connector_with_roots(test_roots()).unwrap();
        assert_eq!(
            tls_http_exchange(trusted.clone(), valid).await,
            (true, true)
        );
        let wrong = "https://wrong.example.test:8443/token";
        assert_eq!(tls_http_exchange(trusted, wrong).await, (false, false));
        let public_roots = connector().unwrap();
        assert_eq!(tls_http_exchange(public_roots, valid).await, (false, false));
    }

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

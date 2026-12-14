//! PKCE S256 primitives for the future OIDC authorization-code flow.
//! No token validation, redirect, storage, or login is performed here.

use crate::error::AuthError;
use crate::service::base64url;
use sha2::{Digest, Sha256};

// Private foundation until the authorization transaction consumes this type.
// Keep the unused-code allowance scoped to the unfinished protocol module.
#[allow(dead_code)]
pub(super) struct PkceVerifier(String);

#[allow(dead_code)]
impl PkceVerifier {
    pub(super) fn generate() -> Result<Self, AuthError> {
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes)
            .map_err(|_| AuthError::Validation("oidc randomness unavailable".into()))?;
        Self::parse(base64url(&bytes))
    }

    pub(super) fn parse(value: String) -> Result<Self, AuthError> {
        if !(43..=128).contains(&value.len())
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'))
        {
            return Err(AuthError::Validation("oidc verifier invalid".into()));
        }
        Ok(Self(value))
    }

    pub(super) fn challenge(&self) -> String {
        base64url(&Sha256::digest(self.0.as_bytes()))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for PkceVerifier {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PkceVerifier([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use super::PkceVerifier;

    #[test]
    fn rfc7636_s256_vector() {
        let verifier = PkceVerifier::parse(
            "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(),
        )
        .unwrap();
        assert_eq!(
            verifier.challenge(),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(format!("{verifier:?}"), "PkceVerifier([redacted])");
    }

    #[test]
    fn verifier_bounds_and_alphabet_are_strict() {
        for size in [43, 128] {
            assert!(PkceVerifier::parse("a".repeat(size)).is_ok());
        }
        for size in [0, 42, 129] {
            assert!(PkceVerifier::parse("a".repeat(size)).is_err());
        }
        for suffix in ["=", "+", "/", " ", "\n", "é"] {
            assert!(PkceVerifier::parse(format!("{}{suffix}", "a".repeat(43))).is_err());
        }
        assert!(PkceVerifier::parse(format!("{}-._~", "a".repeat(43))).is_ok());
    }

    #[test]
    fn generated_verifiers_are_independent_and_unpadded() {
        let first = PkceVerifier::generate().unwrap();
        let second = PkceVerifier::generate().unwrap();
        assert_eq!(first.as_str().len(), 43);
        assert_eq!(first.challenge().len(), 43);
        assert!(!first.as_str().contains('='));
        assert_ne!(first.as_str(), second.as_str());
        assert_ne!(first.challenge(), second.challenge());
    }
}

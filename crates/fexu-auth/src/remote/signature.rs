//! Signature verification is not identity or session validation.

use super::id_token::ParsedJws;
use super::jwks::{Jwks, VerificationKey};
use crate::error::AuthError;
use ring::signature;

#[allow(dead_code)]
pub(super) struct SignatureVerifiedPayload(Vec<u8>);

impl std::fmt::Debug for SignatureVerifiedPayload {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SignatureVerifiedPayload([redacted])")
    }
}

#[allow(dead_code)]
impl SignatureVerifiedPayload {
    // The caller must supply JWKS from the trusted provider, never the token.
    pub(super) fn verify(token: &ParsedJws, jwks: &Jwks) -> Result<Self, AuthError> {
        match jwks.select(token)? {
            VerificationKey::Rsa { modulus, exponent } => {
                let key = signature::RsaPublicKeyComponents {
                    n: modulus.as_slice(),
                    e: exponent.as_slice(),
                };
                key.verify(
                    &signature::RSA_PKCS1_2048_8192_SHA256,
                    token.signing_input(),
                    token.signature(),
                )
            }
            VerificationKey::P256 { x, y } => {
                let mut point = Vec::with_capacity(65);
                point.push(4);
                point.extend_from_slice(&x);
                point.extend_from_slice(&y);
                signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                    .verify(token.signing_input(), token.signature())
            }
        }
        .map_err(|_| AuthError::InvalidCredentials)?;
        Ok(Self(token.payload().to_vec()))
    }

    #[cfg(test)]
    pub(super) fn test_payload(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::id_token::Algorithm;
    use crate::remote::token_response::UnverifiedIdToken;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use ring::rand::SystemRandom;
    use ring::signature::{EcdsaKeyPair, KeyPair};

    fn parse(token: &str) -> ParsedJws {
        let response = serde_json::json!({
            "id_token": token,
            "access_token": "fixture",
            "token_type": "Bearer"
        });
        let response = serde_json::to_vec(&response).unwrap();
        let token = UnverifiedIdToken::parse(200, &response).unwrap();
        ParsedJws::parse(&token, &[Algorithm::RS256, Algorithm::ES256]).unwrap()
    }

    fn ec_keys(key: &EcdsaKeyPair) -> Jwks {
        let point = key.public_key().as_ref();
        let document = serde_json::json!({
            "keys": [{
                "kty": "EC",
                "kid": "test",
                "alg": "ES256",
                "crv": "P-256",
                "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
                "y": URL_SAFE_NO_PAD.encode(&point[33..65])
            }]
        });
        Jwks::parse(&serde_json::to_vec(&document).unwrap()).unwrap()
    }

    fn ec_pair(rng: &SystemRandom) -> EcdsaKeyPair {
        let alg = &signature::ECDSA_P256_SHA256_FIXED_SIGNING;
        let key = EcdsaKeyPair::generate_pkcs8(alg, rng).unwrap();
        EcdsaKeyPair::from_pkcs8(alg, key.as_ref(), rng).unwrap()
    }

    #[test]
    fn es256_verifies_original_bytes_and_rejects_tampering() {
        let rng = SystemRandom::new();
        let key = ec_pair(&rng);
        let jwks = ec_keys(&key);
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"ES256","kid":"test"}"#);
        let payload = br#"{"sub":"fixture"}"#;
        let input = format!("{header}.{}", URL_SAFE_NO_PAD.encode(payload));
        let signed = key.sign(&rng, input.as_bytes()).unwrap();
        let encoded = URL_SAFE_NO_PAD.encode(signed.as_ref());
        let token = parse(&format!("{input}.{encoded}"));
        let verified = SignatureVerifiedPayload::verify(&token, &jwks).unwrap();
        assert_eq!(verified.as_bytes(), payload);
        assert_eq!(
            format!("{verified:?}"),
            "SignatureVerifiedPayload([redacted])"
        );

        let wrong = ec_keys(&ec_pair(&rng));
        assert!(SignatureVerifiedPayload::verify(&token, &wrong).is_err());
        let changed = URL_SAFE_NO_PAD.encode(br#"{"sub":"changed"}"#);
        let tampered = parse(&format!("{header}.{changed}.{encoded}"));
        assert!(SignatureVerifiedPayload::verify(&tampered, &jwks).is_err());
        let mut bytes = signed.as_ref().to_vec();
        bytes[0] ^= 1;
        let forged = parse(&format!("{input}.{}", URL_SAFE_NO_PAD.encode(bytes)));
        assert!(SignatureVerifiedPayload::verify(&forged, &jwks).is_err());
    }

    #[test]
    fn rs256_verifies_fixture_and_rejects_changed_payload() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("signature_fixtures/rs256.json")).unwrap();
        let jwks = Jwks::parse(fixture["jwks"].to_string().as_bytes()).unwrap();
        let compact = fixture["token"].as_str().unwrap();
        let token = parse(compact);
        let verified = SignatureVerifiedPayload::verify(&token, &jwks).unwrap();
        assert_eq!(verified.as_bytes(), br#"{"sub":"fixture"}"#);
        let (header, rest) = compact.split_once('.').unwrap();
        let (_, signed) = rest.split_once('.').unwrap();
        let changed = URL_SAFE_NO_PAD.encode(br#"{"sub":"changed"}"#);
        let forged = parse(&format!("{header}.{changed}.{signed}"));
        assert!(SignatureVerifiedPayload::verify(&forged, &jwks).is_err());
    }
}

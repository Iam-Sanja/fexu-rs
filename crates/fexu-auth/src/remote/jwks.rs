//! Private JWKS admission and selection, not signature verification.

use super::id_token::{decode, Algorithm, ParsedJws};
use crate::error::AuthError;
use serde::Deserialize;
use std::collections::HashSet;

const MAX_DOCUMENT_BYTES: usize = 64 * 1024;
const MAX_KEYS: usize = 32;
const MAX_KID_BYTES: usize = 256;

#[derive(Deserialize)]
struct Document {
    keys: Vec<WireKey>,
}

#[derive(Deserialize)]
struct WireKey {
    kty: String,
    kid: Option<String>,
    alg: Option<String>,
    #[serde(rename = "use")]
    usage: Option<String>,
    key_ops: Option<Vec<String>>,
    n: Option<String>,
    e: Option<String>,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
}

#[allow(dead_code)]
pub(super) enum VerificationKey {
    Rsa { modulus: Vec<u8>, exponent: Vec<u8> },
    P256 { x: Vec<u8>, y: Vec<u8> },
}

#[allow(dead_code)]
pub(super) struct Jwks {
    keys: Vec<WireKey>,
}

impl std::fmt::Debug for Jwks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Jwks([redacted])")
    }
}

#[allow(dead_code)]
impl Jwks {
    // The caller must obtain this document from a pinned, trusted endpoint.
    pub(super) fn parse(body: &[u8]) -> Result<Self, AuthError> {
        if body.len() > MAX_DOCUMENT_BYTES
            || body.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{')
        {
            return Err(AuthError::InvalidCredentials);
        }
        let document: Document =
            serde_json::from_slice(body).map_err(|_| AuthError::InvalidCredentials)?;
        if document.keys.is_empty() || document.keys.len() > MAX_KEYS {
            return Err(AuthError::InvalidCredentials);
        }
        let mut ids = HashSet::new();
        for key in &document.keys {
            if let Some(kid) = key.kid.as_deref() {
                if kid.is_empty()
                    || kid.len() > MAX_KID_BYTES
                    || kid.chars().any(char::is_control)
                    || !ids.insert(kid)
                {
                    return Err(AuthError::InvalidCredentials);
                }
            }
        }
        Ok(Self {
            keys: document.keys,
        })
    }

    pub(super) fn contains_kid(&self, kid: &str) -> bool {
        self.keys.iter().any(|key| key.kid.as_deref() == Some(kid))
    }

    pub(super) fn select(&self, token: &ParsedJws) -> Result<VerificationKey, AuthError> {
        self.select_key(token.kid(), token.algorithm())
    }

    fn select_key(&self, kid: &str, algorithm: Algorithm) -> Result<VerificationKey, AuthError> {
        let key = self
            .keys
            .iter()
            .find(|key| key.kid.as_deref() == Some(kid))
            .ok_or(AuthError::InvalidCredentials)?;
        if key.usage.as_deref().is_some_and(|usage| usage != "sig")
            || key
                .key_ops
                .as_ref()
                .is_some_and(|ops| ops.len() != 1 || ops[0] != "verify")
        {
            return Err(AuthError::InvalidCredentials);
        }
        let expected = match algorithm {
            Algorithm::RS256 => "RS256",
            Algorithm::ES256 => "ES256",
        };
        if key.alg.as_deref().is_some_and(|alg| alg != expected) {
            return Err(AuthError::InvalidCredentials);
        }
        match algorithm {
            Algorithm::RS256 if key.kty == "RSA" => {
                let modulus = required(&key.n)?;
                let exponent = required(&key.e)?;
                if !(256..=1024).contains(&modulus.len())
                    || modulus[0] == 0
                    || modulus.last().is_none_or(|byte| byte & 1 == 0)
                    || (modulus.len() == 256 && modulus[0] < 128)
                    || !(1..=4).contains(&exponent.len())
                    || exponent[0] == 0
                    || exponent.last().is_none_or(|byte| byte & 1 == 0)
                    || exponent == [1]
                {
                    return Err(AuthError::InvalidCredentials);
                }
                Ok(VerificationKey::Rsa { modulus, exponent })
            }
            Algorithm::ES256 if key.kty == "EC" && key.crv.as_deref() == Some("P-256") => {
                let x = required(&key.x)?;
                let y = required(&key.y)?;
                if x.len() != 32 || y.len() != 32 {
                    return Err(AuthError::InvalidCredentials);
                }
                Ok(VerificationKey::P256 { x, y })
            }
            _ => Err(AuthError::InvalidCredentials),
        }
    }
}

fn required(value: &Option<String>) -> Result<Vec<u8>, AuthError> {
    decode(value.as_deref().ok_or(AuthError::InvalidCredentials)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

    fn document(keys: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({ "keys": keys })).unwrap()
    }

    fn ec(kid: &str) -> serde_json::Value {
        serde_json::json!({
            "kty": "EC",
            "kid": kid,
            "alg": "ES256",
            "use": "sig",
            "key_ops": ["verify"],
            "crv": "P-256",
            "x": URL_SAFE_NO_PAD.encode([1; 32]),
            "y": URL_SAFE_NO_PAD.encode([2; 32])
        })
    }

    #[test]
    fn selects_only_matching_public_key_shape() {
        let body = document(serde_json::json!([ec("first"), ec("second")]));
        let keys = Jwks::parse(&body).unwrap();
        let selected = keys.select_key("second", Algorithm::ES256).unwrap();
        match selected {
            VerificationKey::P256 { x, y } => {
                assert_eq!(x, [1; 32]);
                assert_eq!(y, [2; 32]);
            }
            _ => panic!("unexpected key type"),
        }
        assert!(keys.select_key("missing", Algorithm::ES256).is_err());
        assert!(keys.select_key("second", Algorithm::RS256).is_err());

        let rsa = serde_json::json!({
            "kty": "RSA", "kid": "rsa", "alg": "RS256",
            "n": URL_SAFE_NO_PAD.encode([255; 256]), "e": "AQAB"
        });
        let keys = Jwks::parse(&document(serde_json::json!([rsa]))).unwrap();
        let selected = keys.select_key("rsa", Algorithm::RS256).unwrap();
        match selected {
            VerificationKey::Rsa { modulus, exponent } => {
                assert_eq!(modulus.len(), 256);
                assert_eq!(exponent, [1, 0, 1]);
            }
            _ => panic!("unexpected key type"),
        }
    }

    #[test]
    fn rejects_ambiguous_documents_and_incompatible_keys() {
        let duplicate = document(serde_json::json!([ec("same"), ec("same")]));
        assert!(Jwks::parse(&duplicate).is_err());
        assert!(Jwks::parse(br#"{"keys":[]}"#).is_err());
        assert!(Jwks::parse(br#"{"keys":[{"kty":"EC","kid":"a","kid":"b"}]}"#).is_err());
        assert!(Jwks::parse(&vec![b' '; MAX_DOCUMENT_BYTES + 1]).is_err());
        for (field, value) in [
            ("use", serde_json::json!("enc")),
            ("key_ops", serde_json::json!(["sign"])),
            ("alg", serde_json::json!("RS256")),
            ("crv", serde_json::json!("P-384")),
            ("x", serde_json::json!("AA")),
        ] {
            let mut key = ec("key");
            key[field] = value;
            let keys = Jwks::parse(&document(serde_json::json!([key]))).unwrap();
            assert!(keys.select_key("key", Algorithm::ES256).is_err());
        }
    }
}

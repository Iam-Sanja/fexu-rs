//! Private claims validation after cryptographic signature verification.

use super::signature::SignatureVerifiedPayload;
use super::transaction::PendingAuthorization;
use crate::error::AuthError;
use serde::Deserialize;
use std::collections::HashSet;

const CLOCK_SKEW: i64 = 60;
const MAX_AUDIENCES: usize = 32;

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    azp: Option<String>,
    exp: i64,
    iat: i64,
    nbf: Option<i64>,
    nonce: String,
    sub: String,
    jti: Option<String>,
}

#[allow(dead_code)]
pub(super) struct ValidatedClaims {
    pub(super) issuer: String,
    pub(super) subject: String,
    pub(super) expires_at: i64,
    pub(super) jwt_id: Option<String>,
}

impl std::fmt::Debug for ValidatedClaims {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ValidatedClaims([redacted])")
    }
}

fn audience_matches(audience: Audience, azp: Option<&str>, client: &str) -> bool {
    if azp.is_some_and(|value| value != client) {
        return false;
    }
    match audience {
        Audience::One(value) => value == client,
        Audience::Many(values) => {
            if values.is_empty() || values.len() > MAX_AUDIENCES {
                return false;
            }
            let mut seen = HashSet::new();
            values
                .iter()
                .all(|value| !value.is_empty() && seen.insert(value))
                && values.iter().any(|value| value == client)
                && (values.len() == 1 || azp == Some(client))
        }
    }
}

fn valid_identifier(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

#[allow(dead_code)]
impl ValidatedClaims {
    pub(super) fn validate(
        payload: &SignatureVerifiedPayload,
        pending: &PendingAuthorization,
        now: i64,
    ) -> Result<Self, AuthError> {
        let bytes = payload.as_bytes();
        if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
            return Err(AuthError::InvalidCredentials);
        }
        let claims: Claims =
            serde_json::from_slice(bytes).map_err(|_| AuthError::InvalidCredentials)?;
        if claims.iss != pending.issuer {
            return Err(AuthError::InvalidCredentials);
        }
        if !audience_matches(claims.aud, claims.azp.as_deref(), &pending.client_id) {
            return Err(AuthError::InvalidCredentials);
        }
        if now < pending.created_at
            || now >= pending.expires_at
            || claims.exp <= now.saturating_sub(CLOCK_SKEW)
            || claims.iat < 0
            || claims.iat > now.saturating_add(CLOCK_SKEW)
            || claims.exp <= claims.iat
            || claims.nbf.is_some_and(|nbf| {
                nbf < 0 || nbf > now.saturating_add(CLOCK_SKEW) || nbf >= claims.exp
            })
        {
            return Err(AuthError::InvalidCredentials);
        }
        if !pending.matches_nonce(&claims.nonce) {
            return Err(AuthError::InvalidCredentials);
        }
        if !valid_identifier(&claims.sub, 255)
            || claims
                .jti
                .as_deref()
                .is_some_and(|value| !valid_identifier(value, 256))
        {
            return Err(AuthError::InvalidCredentials);
        }
        Ok(Self {
            issuer: claims.iss,
            subject: claims.sub,
            expires_at: claims.exp,
            jwt_id: claims.jti,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Environment;
    use crate::remote::config::ProviderConfig;
    use crate::remote::transaction::AuthorizationMaterial;
    use serde_json::{json, Value};
    use uuid::Uuid;

    fn fixture() -> (PendingAuthorization, Value) {
        let config = ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test",
            "client",
            "https://app.example.test/callback",
        )
        .unwrap();
        let material = AuthorizationMaterial::generate(&config, Uuid::new_v4(), 900).unwrap();
        let claims = json!({
            "iss": config.issuer(),
            "aud": "client",
            "exp": 1100,
            "iat": 950,
            "nonce": material.nonce(),
            "sub": "subject-1",
            "jti": "token-1"
        });
        (material.into_pending(), claims)
    }

    fn validate(
        pending: &PendingAuthorization,
        claims: &Value,
    ) -> Result<ValidatedClaims, AuthError> {
        let bytes = serde_json::to_vec(claims).unwrap();
        let payload = SignatureVerifiedPayload::test_payload(&bytes);
        ValidatedClaims::validate(&payload, pending, 1000)
    }

    #[test]
    fn valid_claims_bind_to_the_pending_transaction() {
        let (pending, mut claims) = fixture();
        let valid = validate(&pending, &claims).unwrap();
        assert_eq!(valid.issuer, pending.issuer);
        assert_eq!(valid.subject, "subject-1");
        assert_eq!(valid.expires_at, 1100);
        assert_eq!(valid.jwt_id.as_deref(), Some("token-1"));
        assert_eq!(format!("{valid:?}"), "ValidatedClaims([redacted])");
        claims["aud"] = json!(["other", "client"]);
        assert!(validate(&pending, &claims).is_err());
        claims["azp"] = json!("client");
        assert!(validate(&pending, &claims).is_ok());
    }

    #[test]
    fn rejects_wrong_identity_and_time_claims() {
        let (pending, claims) = fixture();
        for (field, value) in [
            ("iss", json!("https://other.example.test")),
            ("aud", json!("other")),
            ("aud", json!(["client", "client"])),
            ("azp", json!("other")),
            ("exp", json!(940)),
            ("iat", json!(1061)),
            ("nbf", json!(1061)),
            ("nonce", json!("wrong")),
            ("sub", json!("")),
            ("jti", json!("")),
        ] {
            let mut invalid = claims.clone();
            invalid[field] = value;
            assert!(validate(&pending, &invalid).is_err(), "{field}");
        }
        for field in ["iss", "aud", "exp", "iat", "nonce", "sub"] {
            let mut invalid = claims.clone();
            invalid.as_object_mut().unwrap().remove(field);
            assert!(validate(&pending, &invalid).is_err(), "{field}");
        }
    }

    #[test]
    fn skew_is_fixed_and_transaction_expiry_is_enforced() {
        let (pending, mut claims) = fixture();
        claims["iat"] = json!(900);
        claims["exp"] = json!(941);
        assert!(validate(&pending, &claims).is_ok());
        claims["exp"] = json!(940);
        assert!(validate(&pending, &claims).is_err());
        claims["exp"] = json!(1200);
        claims["iat"] = json!(1060);
        claims["nbf"] = json!(1060);
        assert!(validate(&pending, &claims).is_ok());
        let bytes = serde_json::to_vec(&claims).unwrap();
        let payload = SignatureVerifiedPayload::test_payload(&bytes);
        assert!(ValidatedClaims::validate(&payload, &pending, 1500).is_err());
    }

    #[test]
    fn rejects_duplicate_claims_and_non_object_payload() {
        let (pending, claims) = fixture();
        let mut duplicate = claims.to_string();
        duplicate.pop();
        duplicate.push_str(",\"iss\":\"https://identity.example.test\"}");
        for bytes in [duplicate.as_bytes(), b"[]"] {
            let payload = SignatureVerifiedPayload::test_payload(bytes);
            assert!(ValidatedClaims::validate(&payload, &pending, 1000).is_err());
        }
    }
}

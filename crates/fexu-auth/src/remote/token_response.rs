//! Private token response boundary. Parsing does not authenticate an identity.

use crate::error::AuthError;
use serde::Deserialize;

const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_TOKEN_BYTES: usize = 16 * 1024;

// Derived deserialization rejects duplicate recognized fields, including
// fields whose names use JSON escapes. Unknown extensions are ignored.
#[derive(Deserialize)]
struct WireResponse {
    id_token: String,
    access_token: String,
    token_type: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default, deserialize_with = "error_present")]
    error: bool,
}

#[allow(dead_code)]
pub(super) struct UnverifiedIdToken(String);

impl std::fmt::Debug for UnverifiedIdToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("UnverifiedIdToken([redacted])")
    }
}

fn error_present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    serde::de::IgnoredAny::deserialize(deserializer)?;
    Ok(true)
}

fn valid_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_TOKEN_BYTES
        && value.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

#[allow(dead_code)]
impl UnverifiedIdToken {
    // The future transport must enforce the same byte limit while reading.
    pub(super) fn parse(status: u16, body: &[u8]) -> Result<Self, AuthError> {
        if status != 200
            || body.len() > MAX_RESPONSE_BYTES
            || body.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{')
        {
            return Err(AuthError::InvalidCredentials);
        }
        let response: WireResponse =
            serde_json::from_slice(body).map_err(|_| AuthError::InvalidCredentials)?;
        if response.error
            || !response.token_type.eq_ignore_ascii_case("Bearer")
            || !valid_token(&response.id_token)
            || !valid_token(&response.access_token)
            || response
                .refresh_token
                .as_deref()
                .is_some_and(|token| !valid_token(token))
        {
            return Err(AuthError::InvalidCredentials);
        }
        Ok(Self(response.id_token))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &[u8] = br#"{"id_token":"a.b.c","access_token":"access","token_type":"Bearer"}"#;

    #[test]
    fn response_retains_only_unverified_id_token() {
        let token = UnverifiedIdToken::parse(200, VALID).unwrap();
        assert_eq!(token.as_str(), "a.b.c");
        assert_eq!(format!("{token:?}"), "UnverifiedIdToken([redacted])");
    }

    #[test]
    fn malformed_or_ambiguous_responses_fail_closed() {
        for body in [
            r#"{}"#,
            r#"[]"#,
            r#"["a","b","Bearer",null,null]"#,
            r#"{"id_token":"a","access_token":"a","token_type":"Bearer","error":null}"#,
            r#"{"id_token":"","access_token":"a","token_type":"Bearer"}"#,
            r#"{"id_token":"a","access_token":"a","token_type":"Basic"}"#,
            r#"{"id_token":"a","access_token":"a","token_type":"Bearer","error":"denied"}"#,
            r#"{"id_token":"a","id_token":"b","access_token":"a","token_type":"Bearer"}"#,
            r#"{"id_token":"a","access_token":"a","token_type":"Bearer","refresh_token":""}"#,
            r#"{"id_token":"a b","access_token":"a","token_type":"Bearer"}"#,
        ] {
            assert!(UnverifiedIdToken::parse(200, body.as_bytes()).is_err());
        }
        assert!(UnverifiedIdToken::parse(302, VALID).is_err());
        assert!(UnverifiedIdToken::parse(400, VALID).is_err());
        assert!(UnverifiedIdToken::parse(200, &vec![b' '; MAX_RESPONSE_BYTES + 1]).is_err());
    }
}

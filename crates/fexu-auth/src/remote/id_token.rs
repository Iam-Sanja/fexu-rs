//! Strict compact JWS admission. No identity is authenticated here.

use super::token_response::UnverifiedIdToken;
use crate::error::AuthError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Deserialize;

const MAX_HEADER_BYTES: usize = 2048;
const MAX_KID_BYTES: usize = 256;
const MAX_TOKEN_BYTES: usize = 16 * 1024;

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
pub(super) enum Algorithm {
    RS256,
    ES256,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    alg: Algorithm,
    kid: String,
    #[serde(default)]
    typ: Option<String>,
}

#[allow(dead_code)]
pub(super) struct ParsedJws {
    algorithm: Algorithm,
    kid: String,
    signing_input: String,
    payload: Vec<u8>,
    signature: Vec<u8>,
}

impl std::fmt::Debug for ParsedJws {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ParsedJws([redacted])")
    }
}

pub(super) fn decode(segment: &str) -> Result<Vec<u8>, AuthError> {
    if segment.is_empty() {
        return Err(AuthError::InvalidCredentials);
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(segment)
        .map_err(|_| AuthError::InvalidCredentials)?;
    if URL_SAFE_NO_PAD.encode(&bytes) != segment {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(bytes)
}

#[allow(dead_code)]
impl ParsedJws {
    pub(super) fn parse(
        token: &UnverifiedIdToken,
        allowed: &[Algorithm],
    ) -> Result<Self, AuthError> {
        Self::parse_compact(token.as_str(), allowed)
    }

    fn parse_compact(token: &str, allowed: &[Algorithm]) -> Result<Self, AuthError> {
        if token.len() > MAX_TOKEN_BYTES {
            return Err(AuthError::InvalidCredentials);
        }
        let (signing_input, signature) = token
            .rsplit_once('.')
            .ok_or(AuthError::InvalidCredentials)?;
        let (header, payload) = signing_input
            .split_once('.')
            .ok_or(AuthError::InvalidCredentials)?;
        let header = decode(header)?;
        if header.len() > MAX_HEADER_BYTES
            || header.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{')
        {
            return Err(AuthError::InvalidCredentials);
        }
        let header: Header =
            serde_json::from_slice(&header).map_err(|_| AuthError::InvalidCredentials)?;
        if !allowed.contains(&header.alg)
            || header.kid.is_empty()
            || header.kid.len() > MAX_KID_BYTES
            || header.kid.chars().any(char::is_control)
            || header.typ.as_deref().is_some_and(|typ| typ != "JWT")
        {
            return Err(AuthError::InvalidCredentials);
        }
        Ok(Self {
            algorithm: header.alg,
            kid: header.kid,
            signing_input: signing_input.to_owned(),
            payload: decode(payload)?,
            signature: decode(signature)?,
        })
    }

    pub(super) fn algorithm(&self) -> Algorithm {
        self.algorithm
    }

    pub(super) fn kid(&self) -> &str {
        &self.kid
    }

    pub(super) fn signing_input(&self) -> &[u8] {
        self.signing_input.as_bytes()
    }

    pub(super) fn payload(&self) -> &[u8] {
        &self.payload
    }

    pub(super) fn signature(&self) -> &[u8] {
        &self.signature
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compact(header: &str) -> String {
        format!("{}.e30.AA", URL_SAFE_NO_PAD.encode(header))
    }

    #[test]
    fn preserves_original_signing_bytes_without_authenticating_claims() {
        let token = compact(r#"{"alg":"RS256","kid":"key-1","typ":"JWT"}"#);
        let parsed = ParsedJws::parse_compact(&token, &[Algorithm::RS256]).unwrap();
        assert!(parsed.algorithm() == Algorithm::RS256);
        assert_eq!(parsed.kid(), "key-1");
        assert_eq!(
            parsed.signing_input(),
            token.rsplit_once('.').unwrap().0.as_bytes()
        );
        assert_eq!(parsed.payload(), b"{}");
        assert_eq!(parsed.signature(), &[0]);
        assert_eq!(format!("{parsed:?}"), "ParsedJws([redacted])");
    }

    #[test]
    fn rejects_disallowed_and_ambiguous_headers() {
        for header in [
            r#"{"alg":"none","kid":"k"}"#,
            r#"{"alg":"HS256","kid":"k"}"#,
            r#"{"alg":"ES256","kid":"k"}"#,
            r#"{"alg":"RS256","kid":""}"#,
            r#"{"alg":"RS256","kid":"k","kid":"other"}"#,
            r#"{"alg":"RS256","kid":"k","jwk":null}"#,
            r#"{"alg":"RS256","kid":"k","jku":"https://example.test"}"#,
            r#"{"alg":"RS256","kid":"k","crit":[]}"#,
            r#"["RS256","k","JWT"]"#,
        ] {
            assert!(ParsedJws::parse_compact(&compact(header), &[Algorithm::RS256]).is_err());
        }
    }

    #[test]
    fn rejects_invalid_compact_encoding() {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","kid":"k"}"#);
        for suffix in [".e30.", ".e30.AA=", ".e30.AB", ".e30.AA.extra", "..AA"] {
            let token = format!("{header}{suffix}");
            assert!(ParsedJws::parse_compact(&token, &[Algorithm::RS256]).is_err());
        }
    }
}

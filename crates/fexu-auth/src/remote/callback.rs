//! Internal callback preflight; no token request or identity verification.

use super::config::ProviderConfig;
use super::linking::{self, PendingLink};
use super::transaction::PendingAuthorization;
use super::transaction_store;
use crate::anonymous::BrowserActor;
use crate::error::AuthError;
use crate::service::{unix_now, AuthService};
use axum::http::{HeaderMap, Method};

// Only a successful atomic consumption can construct this exchange input.
// It is not a verified identity and must never be used to mint a session.
#[allow(dead_code)]
pub(super) struct ExchangeInput {
    code: String,
    pending: PendingAuthorization,
}

impl std::fmt::Debug for ExchangeInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ExchangeInput([redacted])")
    }
}

#[allow(dead_code)]
impl ExchangeInput {
    pub(super) fn code(&self) -> &str {
        &self.code
    }

    pub(super) fn into_parts(self) -> (String, PendingAuthorization) {
        (self.code, self.pending)
    }

    pub(super) fn pending(&self) -> &PendingAuthorization {
        &self.pending
    }
}

// A linking callback cannot be passed to the anonymous token exchange.
#[allow(dead_code)]
pub(super) struct LinkExchangeInput {
    code: String,
    pending: PendingLink,
}

impl std::fmt::Debug for LinkExchangeInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LinkExchangeInput([redacted])")
    }
}

#[allow(dead_code)]
impl LinkExchangeInput {
    pub(super) fn into_parts(self) -> (String, PendingLink) {
        (self.code, self.pending)
    }
}

// Bound allocation before decoding. Reject ambiguous percent escapes and
// invalid UTF-8 rather than accepting a lossy replacement character.
fn decode_component(value: &str) -> Result<String, AuthError> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut input = value.bytes();
    while let Some(byte) = input.next() {
        match byte {
            b'+' => bytes.push(b' '),
            b'%' => {
                let high = input.next().and_then(hex_digit);
                let low = input.next().and_then(hex_digit);
                let (Some(high), Some(low)) = (high, low) else {
                    return Err(AuthError::InvalidCredentials);
                };
                bytes.push(high * 16 + low);
            }
            _ => bytes.push(byte),
        }
    }
    let decoded = String::from_utf8(bytes).map_err(|_| AuthError::InvalidCredentials)?;
    if decoded.chars().any(char::is_control) {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(decoded)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

// OAuth response names are case-sensitive. Decode exactly once before
// checking duplicates, including unknown extension parameters.
#[allow(dead_code)]
fn parse_query(query: &str) -> Result<std::collections::BTreeMap<String, String>, AuthError> {
    if query.is_empty() || query.len() > 16384 || !query.is_ascii() {
        return Err(AuthError::InvalidCredentials);
    }
    let mut pairs = std::collections::BTreeMap::new();
    for pair in query.split('&') {
        if pairs.len() >= 32 {
            return Err(AuthError::InvalidCredentials);
        }
        let (key, value) = pair.split_once('=').ok_or(AuthError::InvalidCredentials)?;
        let key = decode_component(key)?;
        let value = decode_component(value)?;
        if key.is_empty() || pairs.insert(key, value).is_some() {
            return Err(AuthError::InvalidCredentials);
        }
    }
    Ok(pairs)
}

// Raw query boundary for a future HTTP route. No session or network access
// takes place until the entire query has passed the structural checks.
#[allow(dead_code)]
pub(super) async fn prepare_query(
    auth: &AuthService,
    config: &ProviderConfig,
    headers: &HeaderMap,
    method: &Method,
    query: &str,
) -> Result<ExchangeInput, AuthError> {
    let pairs = provider_query(config, query)?;
    prepare(
        auth,
        config,
        headers,
        method,
        pairs.get("code").map(String::as_str),
        pairs.get("state").map(String::as_str),
        pairs.get("error").map(String::as_str),
    )
    .await
}

// Already decoded values. The raw-query boundary above is the production
// entry point; direct calls are retained for internal contract tests.
#[allow(dead_code)]
pub(super) async fn prepare(
    auth: &AuthService,
    config: &ProviderConfig,
    headers: &HeaderMap,
    method: &Method,
    code: Option<&str>,
    state: Option<&str>,
    provider_error: Option<&str>,
) -> Result<ExchangeInput, AuthError> {
    let (code, state) = validate_response(method, code, state, provider_error)?;

    // GET is intentional: the cross-site provider redirect has no local
    // form CSRF token. The single-use state binds it to the original cookie.
    let actor = auth.authenticate_browser_form(headers, method, "").await?;
    let BrowserActor::Anonymous { session_id } = actor else {
        return Err(AuthError::InvalidCredentials);
    };
    let now = unix_now()?;
    let idle = auth.config.idle_timeout_secs;
    let pending =
        transaction_store::consume(&auth.db, config, session_id, state, now, idle).await?;
    Ok(ExchangeInput {
        code: code.to_owned(),
        pending,
    })
}

fn provider_query(
    config: &ProviderConfig,
    query: &str,
) -> Result<std::collections::BTreeMap<String, String>, AuthError> {
    let pairs = parse_query(query)?;
    if let Some(issuer) = pairs.get("iss") {
        if issuer != config.issuer() {
            return Err(AuthError::InvalidCredentials);
        }
    }
    Ok(pairs)
}

fn validate_response<'a>(
    method: &Method,
    code: Option<&'a str>,
    state: Option<&'a str>,
    provider_error: Option<&str>,
) -> Result<(&'a str, &'a str), AuthError> {
    if method != Method::GET || provider_error.is_some() {
        return Err(AuthError::InvalidCredentials);
    }
    let code = code.ok_or(AuthError::InvalidCredentials)?;
    let state = state.ok_or(AuthError::InvalidCredentials)?;
    if code.is_empty()
        || code.len() > 4096
        || !code.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
        || state.len() != 43
        || !state
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(AuthError::InvalidCredentials);
    }
    Ok((code, state))
}

// The GET provider redirect has no form CSRF token. The live user cookie,
// exact provider and single-use state must all match the authenticated start.
#[allow(dead_code)]
pub(super) async fn prepare_link_query(
    auth: &AuthService,
    config: &ProviderConfig,
    headers: &HeaderMap,
    method: &Method,
    query: &str,
) -> Result<LinkExchangeInput, AuthError> {
    let pairs = provider_query(config, query)?;
    let (code, state) = validate_response(
        method,
        pairs.get("code").map(String::as_str),
        pairs.get("state").map(String::as_str),
        pairs.get("error").map(String::as_str),
    )?;
    let actor = auth.authenticate_browser_form(headers, method, "").await?;
    let BrowserActor::User(actor) = actor else {
        return Err(AuthError::InvalidCredentials);
    };
    let now = unix_now()?;
    let pending = linking::consume(
        &auth.db,
        config,
        &actor,
        state,
        now,
        auth.config.idle_timeout_secs,
    )
    .await?;
    Ok(LinkExchangeInput {
        code: code.to_owned(),
        pending,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Environment;

    #[test]
    fn query_decodes_once_and_rejects_ambiguous_input() {
        let pairs = parse_query("code=a%2Bb%2520&state=abc&extra=x+y").unwrap();
        assert_eq!(pairs["code"], "a+b%20");
        assert_eq!(pairs["extra"], "x y");
        for query in [
            "",
            "code=a&code=b",
            "code=a&%63ode=b",
            "state=a&st%61te=b",
            "error=&%65rror=denied",
            "extra=a&extra=b",
            "code=%",
            "code=%GG",
            "code=%FF",
            "code=%00",
            "code=%0D%0A",
            "code=a&",
            "code",
            "=value",
        ] {
            assert!(parse_query(query).is_err());
        }
        assert!(parse_query(&"a".repeat(16385)).is_err());
        let many = (0..33).map(|i| format!("p{i}=x")).collect::<Vec<_>>();
        assert!(parse_query(&many.join("&")).is_err());
    }

    #[test]
    fn exchange_debug_does_not_expose_secrets() {
        let config = ProviderConfig::new(
            Environment::Production,
            "https://identity.example.test",
            "client",
            "https://app.example.test/callback",
        )
        .unwrap();
        let material = super::super::transaction::AuthorizationMaterial::generate(
            &config,
            uuid::Uuid::new_v4(),
            100,
        )
        .unwrap();
        let input = ExchangeInput {
            code: "synthetic-code".to_owned(),
            pending: material.into_pending(),
        };
        assert_eq!(format!("{input:?}"), "ExchangeInput([redacted])");
    }
}

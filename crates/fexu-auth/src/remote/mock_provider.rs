//! Task-local test issuer. Only the I/O stream changes: the client still
//! constructs HTTP requests and parses discovery, JWKS and token responses.

use super::authorization::AuthorizationRedirect;
use crate::service::{base64url, random_token, unix_now};
use axum::body::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::future::Future;
use std::sync::{Arc, Mutex};
use tokio::io::DuplexStream;
use tokio::sync::oneshot;
use url::Url;

pub(super) const ISSUER: &str = "https://identity.example.test";
pub(super) const OTHER: &str = "https://other.example.test";
pub(super) const CALLBACK: &str = "https://app.fexu.test/oidc/callback";
pub(super) const EMAIL: &str = "linked@example.test";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Case {
    Valid,
    Forged,
    WrongIssuer,
    WrongAudience,
    MissingNonce,
    WrongNonce,
    Expired,
    FutureIssued,
    NotYetValid,
    Unsigned,
    EmbeddedKey,
    PkceMismatch,
    UnknownKey,
    RetiredKey,
    Unlinked,
}

struct Grant {
    issuer: String,
    nonce: String,
    challenge: String,
    case: Case,
}

struct State {
    keys: [EcdsaKeyPair; 2],
    current: usize,
    grants: BTreeMap<String, Grant>,
    exchanges: usize,
    fetches: usize,
    outage: Option<&'static str>,
    sensitive: Vec<String>,
    pause: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
}

#[derive(Clone)]
pub(super) struct Issuer(Arc<Mutex<State>>);

tokio::task_local! {
    static ACTIVE: Issuer;
}

fn key() -> EcdsaKeyPair {
    let alg = &ECDSA_P256_SHA256_FIXED_SIGNING;
    let rng = SystemRandom::new();
    let bytes = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
    EcdsaKeyPair::from_pkcs8(alg, bytes.as_ref(), &rng).unwrap()
}

impl Issuer {
    pub(super) fn new() -> Self {
        Self(Arc::new(Mutex::new(State {
            keys: [key(), key()],
            current: 0,
            grants: BTreeMap::new(),
            exchanges: 0,
            fetches: 0,
            outage: None,
            sensitive: vec![EMAIL.to_owned()],
            pause: None,
        })))
    }

    pub(super) async fn run<T>(&self, future: impl Future<Output = T>) -> T {
        ACTIVE.scope(self.clone(), future).await
    }

    pub(super) fn rotate(&self) {
        self.0.lock().unwrap().current = 1;
    }

    // Hold one signed response after the issuer has spent the authorization code.
    pub(super) fn pause_next_token(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (ready, waiting) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let mut state = self.0.lock().unwrap();
        assert!(state.pause.is_none());
        state.pause = Some((ready, paused));
        (waiting, resume)
    }

    pub(super) fn exchanges(&self) -> usize {
        self.0.lock().unwrap().exchanges
    }

    pub(super) fn fetches(&self) -> usize {
        self.0.lock().unwrap().fetches
    }

    pub(super) fn outage(&self, path: Option<&'static str>) {
        self.0.lock().unwrap().outage = path;
    }

    pub(super) fn assert_redacted(&self, logs: &str) {
        let state = self.0.lock().unwrap();
        assert!(state.sensitive.iter().all(|value| !logs.contains(value)));
    }

    pub(super) fn authorize(&self, redirect: AuthorizationRedirect, case: Case) -> String {
        let url = Url::parse(redirect.as_str()).unwrap();
        self.authorize_url(&url, case).unwrap()
    }

    pub(super) fn authorize_url(&self, url: &Url, case: Case) -> Option<String> {
        let issuer = url.origin().ascii_serialization();
        let fields: BTreeMap<_, _> = url.query_pairs().collect();
        if !matches!(issuer.as_str(), ISSUER | OTHER)
            || url.path() != "/authorize"
            || fields.len() != 8
            || url.query_pairs().count() != fields.len()
            || fields.get("response_type")? != "code"
            || fields.get("scope")? != "openid"
            || fields.get("code_challenge_method")? != "S256"
            || fields.get("redirect_uri")? != CALLBACK
            || fields.get("client_id")? != "fexu-test"
            || fields.get("nonce")?.is_empty()
            || fields.get("state")?.is_empty()
            || fields.get("code_challenge")?.is_empty()
        {
            return None;
        }
        let code = random_token();
        let nonce = fields["nonce"].to_string();
        let challenge = if case == Case::PkceMismatch {
            random_token()
        } else {
            fields["code_challenge"].to_string()
        };
        let mut state = self.0.lock().unwrap();
        state.sensitive.push(code.clone());
        state.sensitive.push(nonce.clone());
        state.sensitive.push(fields["state"].to_string());
        state.grants.insert(
            code.clone(),
            Grant {
                issuer,
                nonce,
                challenge,
                case,
            },
        );
        let mut callback = Url::parse(CALLBACK).unwrap();
        callback
            .query_pairs_mut()
            .append_pair("state", &fields["state"])
            .append_pair("code", &code);
        callback.query().map(str::to_owned)
    }
}

impl State {
    fn jwk(&self) -> Value {
        let point = self.keys[self.current].public_key().as_ref();
        json!({
            "kid": self.current.to_string(), "alg": "ES256", "kty": "EC", "crv": "P-256",
            "x": base64url(&point[1..33]), "y": base64url(&point[33..65])
        })
    }

    fn exchange(&mut self, issuer: &str, body: &[u8]) -> Option<Value> {
        self.exchanges += 1;
        let form: BTreeMap<_, _> = url::form_urlencoded::parse(body).collect();
        let code: &str = form.get("code")?;
        let grant = self.grants.remove(code)?;
        let verifier = form.get("code_verifier")?;
        self.sensitive.push(verifier.to_string());
        if grant.issuer != issuer
            || form.len() != 5
            || form.get("grant_type")? != "authorization_code"
            || form.get("client_id")? != "fexu-test"
            || form.get("redirect_uri")? != CALLBACK
            || base64url(&Sha256::digest(verifier.as_bytes())) != grant.challenge
        {
            return None;
        }
        let jwt = self.sign(grant);
        let access = random_token();
        self.sensitive.push(jwt.clone());
        self.sensitive.push(access.clone());
        Some(json!({"id_token": jwt, "access_token": access, "token_type": "Bearer"}))
    }

    fn sign(&self, grant: Grant) -> String {
        let now = unix_now().unwrap();
        let mut header = json!({"alg": "ES256", "kid": self.current.to_string()});
        let mut claims = json!({
            "iss": grant.issuer, "sub": "subject-1", "aud": "fexu-test",
            "nonce": grant.nonce, "iat": now, "exp": now + 300,
            "email": EMAIL, "email_verified": true, "is_superuser": true,
            "is_staff": true, "roles": ["admin"]
        });
        let mut signer = self.current;
        match grant.case {
            Case::Valid | Case::PkceMismatch => {}
            Case::Forged => signer = 1 - self.current,
            Case::WrongIssuer => claims["iss"] = json!(OTHER),
            Case::WrongAudience => claims["aud"] = json!("unrelated-client"),
            Case::MissingNonce => {
                claims.as_object_mut().unwrap().remove("nonce");
            }
            Case::WrongNonce => claims["nonce"] = json!(random_token()),
            Case::Expired => {
                claims["iat"] = json!(now - 600);
                claims["exp"] = json!(now - 300);
            }
            Case::FutureIssued => claims["iat"] = json!(now + 180),
            Case::NotYetValid => claims["nbf"] = json!(now + 180),
            Case::Unsigned => header["alg"] = json!("none"),
            Case::EmbeddedKey => header["jwk"] = self.jwk(),
            Case::UnknownKey => header["kid"] = json!("unknown"),
            Case::RetiredKey => {
                signer = 0;
                header["kid"] = json!("0");
            }
            Case::Unlinked => claims["sub"] = json!("another-subject"),
        }
        let header = base64url(header.to_string().as_bytes());
        let payload = base64url(claims.to_string().as_bytes());
        let input = format!("{header}.{payload}");
        if grant.case == Case::Unsigned {
            return format!("{input}.");
        }
        let signature = self.keys[signer]
            .sign(&SystemRandom::new(), input.as_bytes())
            .unwrap();
        format!("{input}.{}", base64url(signature.as_ref()))
    }

    fn response(&mut self, issuer: &str, path: &str, body: &[u8]) -> Option<Value> {
        match path {
            "/.well-known/openid-configuration" => Some(json!({
                "issuer": issuer,
                "authorization_endpoint": format!("{issuer}/authorize"),
                "token_endpoint": format!("{issuer}/token"),
                "jwks_uri": format!("{issuer}/keys"),
                "response_types_supported": ["code"],
                "grant_types_supported": ["authorization_code"],
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none"],
                "id_token_signing_alg_values_supported": ["ES256"]
            })),
            "/keys" => {
                self.fetches += 1;
                Some(json!({"keys": [self.jwk()]}))
            }
            "/token" => self.exchange(issuer, body),
            _ => panic!("unexpected provider request"),
        }
    }
}

// No listener, DNS resolution or outbound connection inside the test scope.
pub(super) fn connect(endpoint: &str) -> Option<DuplexStream> {
    let issuer = ACTIVE.try_with(Clone::clone).ok()?;
    let endpoint = Url::parse(endpoint).unwrap();
    let origin = endpoint.origin().ascii_serialization();
    assert!(matches!(origin.as_str(), ISSUER | OTHER));
    let (client, server) = tokio::io::duplex(8192);
    tokio::spawn(async move {
        let service = service_fn(|request| respond(&issuer, &endpoint, request));
        let _ = hyper::server::conn::http1::Builder::new()
            .serve_connection(TokioIo::new(server), service)
            .await;
    });
    Some(client)
}

async fn respond(
    issuer: &Issuer,
    url: &Url,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let path = url.path();
    assert_eq!(request.uri().path(), path);
    assert_eq!(request.headers()["host"], url.host_str().unwrap());
    let method = if path == "/token" { "POST" } else { "GET" };
    assert_eq!(request.method(), method);
    let body = request.into_body().collect().await.unwrap().to_bytes();
    let outage = issuer.0.lock().unwrap().outage;
    if outage == Some("timeout") && path == "/token" {
        return std::future::pending().await;
    }
    let (status, data) = if outage == Some(path) {
        (503, json!({"error": "temporarily_unavailable"}))
    } else {
        let mut state = issuer.0.lock().unwrap();
        match state.response(&url.origin().ascii_serialization(), path, &body) {
            Some(data) => (200, data),
            None => (400, json!({"error": "invalid_grant"})),
        }
    };
    if path == "/token" && status == 200 {
        let pause = issuer.0.lock().unwrap().pause.take();
        if let Some((ready, paused)) = pause {
            let _ = ready.send(());
            let _ = paused.await;
        }
    }
    Ok(Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(data.to_string())))
        .unwrap())
}

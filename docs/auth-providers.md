# Authentication providers

[Overview](index.md) · Threat model: [auth-threat-model.md](auth-threat-model.md)

**Implemented** for the local password provider, TOTP, recovery codes, session revoke, reauthentication and account close. OIDC, OAuth and passkeys are not implemented. The binding design for a future authorization-code login is [auth-oidc-contract.md](auth-oidc-contract.md). That design is not code and does not make `RemoteProtocol::is_implemented` true.

## Provider

`IdentityProvider` verifies an email and a secret against the database and returns a `VerifiedIdentity`. It does not create a session. `PasswordProvider` is the only provider. It keeps the dummy-hash path for unknown emails. A provider is trusted in-process code. It is not loaded from a request or from a database row.

`RemoteProtocol` lists `Oidc`, `OAuthAuthorizationCode` and `Passkey`. `is_implemented` is always `false`. There is no method that reports a remote login as success.

## Local account lifecycle

`LocalAccountLifecycle` is the first account boundary. `AuthService` implements it for `AccountOrigin::LocalPassword` only. `provision_local` creates the user and does not open a session. `suspend_local` deactivates the user, revokes sessions and deletes pending login challenges in one transaction. `restore_local` activates the user again and does not invent a session. `revoke_local_sessions` revokes open sessions and deletes pending login challenges in one transaction, and leaves the account active. None of these methods write a cookie or check CSRF. Existing `login` still creates the session.

`AccountOrigin::accepts_remote_assertion` is false. This interface does not enroll TOTP, complete a challenge, or accept an OIDC, OAuth or passkey assertion. Those protocols stay unimplemented until their own threat model and tests exist.

## Second factor

`begin_totp` stores a 20-byte secret with AES-256-GCM. New TOTP secrets use the independent 32-byte `FEXU_MFA_KEY` (AES-256-GCM), not a key derived from the CSRF secret. Legacy records use the historical HMAC-SHA256 derivation only for backwards-compatible reads and migration. The user id is additional authenticated data. `confirm_totp` checks a 6-digit RFC 6238 SHA-1 code in a window of one step and returns eight recovery codes once. Codes look like `XXXXX-XXXXX` and avoid ambiguous characters. Only an HMAC is stored. Each code works once.

Unconfirmed enrollment does not change login. After confirmation, `login` and `login_replacing` return `AuthError::MfaPending` and do not set a session cookie or revoke the anonymous session. `POST /auth/login` answers 401 with `auth.mfa_required`, `challenge` and `expires_at`. The challenge lives for five minutes and allows five attempts. `POST /auth/mfa/complete` is the only route that turns a challenge into a session. The challenge is not a session token. `Debug` redacts it.

Disabling TOTP requires the password and a current code or recovery code, then revokes every session. Closing an account is refused while TOTP is still enabled.

## Sessions and account life

`list_sessions` returns id and timestamps, not token hashes. `revoke_session_for` revokes the actor's own session. Another user's session is `Forbidden` unless the actor is a superuser. Staff is not enough. `revoke_other_sessions` keeps the current session.

`reauthenticate` returns a proof bound to the user id and the session id, valid for at most 300 seconds. `require_reauth` accepts that proof once in the current process. Another session cannot reuse it. A restart can accept it again until it expires.

`close_account` checks the password, sets the user inactive, revokes sessions and deletes TOTP, recovery codes and login challenges. The user row remains, so the email stays reserved. It does not delete stored files. The application calls storage `purge_owner`.

Authenticated POSTs still require the session cookie and CSRF header. Login and `POST /auth/mfa/complete` use the existing origin check and do not accept a session cookie as proof of the second factor.

## Routes

| Route | Body | Result |
|---|---|---|
| `POST /auth/mfa/enroll` | `password` | Base32 secret and `otpauth` URI |
| `POST /auth/mfa/confirm` | `code` | Recovery codes, shown once |
| `POST /auth/mfa/disable` | `password`, `code` | TOTP removed, sessions revoked |
| `POST /auth/mfa/complete` | `challenge`, `code` | Session cookie |
| `POST /auth/sessions/revoke` | `session_id` | 204 or 403 |
| `POST /auth/reauthenticate` | `password`, optional `code` | Short-lived proof |
| `POST /auth/account/close` | `password` | User inactive |

For newly stored `v2.` TOTP secrets, recovery records and reauthentication proofs, `FEXU_MFA_KEY` is independent of the CSRF secret. Rotating `FEXU_MFA_KEY` without a supported re-encryption plan makes current TOTP secrets unreadable. Legacy TOTP, unused legacy recovery records and `v1.` proofs can still depend on the historical CSRF-derived key; rotating `FEXU_CSRF_SECRET` invalidates those legacy records. See [auth threat model](auth-threat-model.md) before key rotation.

OIDC development starts with private PKCE S256 verifier primitives (#172): 32 bytes of OS entropy, unpadded base64url, strict RFC 7636 length/alphabet and SHA-256 challenge, redacted Debug, RFC known-answer and invalid-input tests. No authorization transaction, provider HTTP, token validation, account link, session or route is implemented by this slice. RemoteProtocol::is_implemented remains false; #172–#174 stay open. PR #385 passed all 14 CI jobs.

PR #385 passed all 14 CI jobs, including all three PKCE regression tests. The next private OIDC slice adds deployment-pinned issuer, client ID and exact redirect URI validation using the already locked URL parser. Both environments require HTTPS and reject loopback, unspecified addresses, userinfo, fragments, wildcards, whitespace and invalid client IDs; issuer queries are rejected. No development HTTP bypass is introduced. Test-only loopback transport, DNS/SSRF policy, endpoint validation, discovery, state storage and login remain separate work. Configuration Debug and errors redact input. No external login is enabled; PR #386 passed all 14 CI jobs.

PR #386 passed all 14 CI jobs, including the three provider configuration tests. The next private OIDC slice generates independent 256-bit state and nonce values plus a PKCE verifier. Browser values are separated from the pending record, which contains hashes, verifier, exact issuer/client/callback binding, anonymous session ID and a ten-minute expiry. Pure matching rejects wrong session, provider, state, nonce and time boundaries; Debug is redacted. This is not a durable store or atomic consume implementation. No route, network request, login or session issuance is enabled. Database migration, atomic consumption and live anonymous-session checks follow separately. PR #387 passed all 14 CI jobs.

PR #387 passed all 14 CI jobs, including the three authorization material tests. The next development slice adds sealed auth migration 0007_oidc_transactions, preserving migrations 0001–0006 unchanged. The table stores the state hash as primary key, nonce hash, verifier, exact provider binding, anonymous session foreign key with cascading deletion, creation/expiry and expiry index. No raw state or nonce column. This is schema preparation only: insertion, atomic consumption, live session checks, bounded cleanup and network/login integration remain pending. No remote login enabled. PR #388 passed all 14 CI jobs.

PR #388 passed all 14 CI jobs, including the sealed migration planner test and published upgrade contracts. This slice adds private parameter-bound OIDC transaction insertion and atomic DELETE RETURNING consumption on SQLite/PostgreSQL. Both statements require a non-revoked, unexpired anonymous session within the idle window; the caller must still authenticate the cookie and apply CSRF at start. Consumption binds exact provider, state hash, session and expiry; one successful deletion returns the verifier and nonce hash. Database errors are redacted. Tests cover duplicate insert, wrong session, expired/idle/revoked sessions and concurrent callbacks. No route, token request or login enabled; PR #389 passed all 14 CI jobs.

PR #389 passed all 14 CI jobs, including the SQLite and PostgreSQL OIDC transaction store tests. Private expiry maintenance now deletes at most 100 expired transactions per invocation, ordered by expiry and state hash, with an inclusive expiry boundary and bound parameters. Tests exercise invalid limits, exact expiry, repeated bounded batches and preservation of a still-valid callback. This is a callable internal primitive, not a scheduled cleanup or public endpoint. The future authorization start must integrate cookie authentication, CSRF, cleanup and redirect construction; external login remains disabled. PR #390 passed all 14 CI jobs.

PR #390 passed all 14 CI jobs, including bounded expiry cleanup on SQLite and PostgreSQL. The next private authorization start accepts POST only, uses the existing browser cookie/CSRF guard, requires an anonymous actor, constructs eight encoded authorization parameters from deployment-pinned HTTPS configuration, runs bounded expiry cleanup and persists the transaction before returning a redacted redirect value. The pinned authorization endpoint rejects pre-existing query parameters and fragments. No public route, discovery, network request, token exchange or login is enabled; endpoint provenance must remain deployment-owned. PR #391 passed all 14 CI jobs.

PR #391 passed all 14 CI jobs, including both authorization start regressions. Private callback preflight accepts GET with a bounded visible-ASCII code and generated-format state, rejects provider errors or missing parameters, authenticates the existing anonymous cookie without creating a new session, and consumes state atomically before producing redacted exchange input. A user session is not downgraded. The shared start/callback contract now runs on SQLite and PostgreSQL, including foreign cookies, invalid callbacks and concurrent replay. HTTP query parsing must reject duplicates before invoking this boundary; discovery, token transport, identity validation and login remain disabled. PR #392 passed all 14 CI jobs.

PR #392 passed all 14 CI jobs, including the shared SQLite/PostgreSQL start/callback contract. The private raw-query boundary now caps input at 16 KiB and 32 parameters, strictly decodes form percent escapes and UTF-8 once, rejects decoded duplicate names and control characters, and checks optional issuer against the exact configured issuer before consuming state. Unknown unique extension parameters are ignored. Both database contracts exercise duplicate and wrong-issuer rejection before concurrent valid callbacks. The CI workflow now runs a fast Rustfmt preflight before expensive jobs; existing checks are retained. Public routes, discovery, network transport and login remain disabled. PR #393 passed all 15 jobs (12 CI jobs and three additional workflows), including the Clippy correction and pinned MinIO pull retry.

The next private OIDC slice constructs a redacted public-client authorization-code token request from consumed callback input and a deployment-pinned HTTPS token endpoint. The form binds the stored exact redirect URI, client ID, code and S256 verifier; configuration mismatch fails closed. No confidential-client authentication, HTTP transport, discovery, token validation or session issuance is enabled. PR #394 passed all 15 jobs.

The next private OIDC slice adds bounded token-response parsing: require HTTP 200 and a JSON object with a nonempty ID token, access token and Bearer token type; reject duplicate recognized fields, provider errors, malformed or oversized responses. Access and refresh tokens are not retained. The ID token remains unverified and redacted; no HTTP transport, discovery, signature validation or login is enabled. PR #395 passed all 15 jobs.

The next private OIDC slice adds a conservative IP-address admission policy for future provider transport. It rejects private, loopback, link-local, multicast, documentation, shared, reserved and IPv4-embedded IPv6 addresses, and requires every address in a nonempty DNS answer to pass. No DNS resolution, socket connection, redirect handling or HTTP transport is implemented; the future transport must pin the checked addresses to the actual connection. No login is enabled. PR #396 passed all 15 jobs.

The next private OIDC slice binds a deployment-owned HTTPS endpoint to a bounded, validated socket-address list. It preserves the original DNS host for TLS identity verification, enforces the configured port, rejects mixed unsafe answers and mismatched IP literals, and deduplicates addresses. No DNS lookup, socket connection, HTTP client or login is implemented. Future transport must use only these checked socket addresses without resolving again, while verifying TLS against the original endpoint. PR #397 passed all 15 jobs.

The next private OIDC slice resolves deployment-owned HTTPS endpoints through a single bounded resolver call, with a five-second timeout and a maximum of 32 returned addresses. IP literals bypass DNS but still pass the address policy. Resolver failure, timeout, empty or mixed unsafe answers fail closed with redacted errors. Deterministic injected-resolver tests require no external provider. The resulting plan preserves the endpoint and configured port. No TCP, TLS or HTTP connection or login is implemented; the future connector must use the checked addresses without re-resolution. PR #398 passed all 15 jobs.

The next private OIDC slice adds direct TCP connection establishment using only the validated socket addresses, with one five-second deadline for all attempts and redacted failures. The connected peer must match the selected socket address. The original endpoint remains attached for future TLS identity verification. Deterministic connector tests exercise fallback, timeout and peer mismatch without external networking. No TLS handshake, HTTP request, token transmission or login is enabled. PR #399 passed all 15 jobs.

The next private OIDC slice adds a TLS handshake over the validated TCP connection using the existing locked rustls, tokio-rustls and webpki-roots packages. It verifies the original DNS name or IP identity against public trust roots, uses an explicit ring provider and TLS 1.2/1.3, and bounds the handshake to five seconds. No certificate bypass, custom production trust root, HTTP request or login is enabled. Identity construction and timeout regressions require no external network; full local certificate-chain acceptance remains a follow-up. PR #400 passed all 15 jobs, including the scoped ring provider deprecation exception.

The next private OIDC slice adds in-memory TLS client/server certificate-chain regressions with a dedicated test-only CA and leaf key. The same client configuration builder as production must accept the trusted matching DNS identity and reject a wrong name and an untrusted chain. Production still uses only public WebPKI roots and retains the scoped ring deprecation exception; no test root is exposed through production configuration. HTTP transport and external login remain disabled. PR #401 passed all 15 jobs.

The next private OIDC slice adds a single HTTP/1.1 token POST over the checked DNS/TCP/TLS path using Hyper. The endpoint supplies the exact request path and Host authority, the form body is sent once, redirects are not followed, and only HTTP 200 JSON responses are admitted. A ten-second HTTP deadline, bounded header buffer and 64 KiB streamed response limit protect the exchange; connection tasks are aborted on completion or cancellation. The result retains the pending authorization and an unverified ID token only. In-memory HTTP regressions exercise request framing, redirect refusal and response limits; full composed mock-provider acceptance remains pending. No public login is enabled. PR #402 passed all 15 jobs after retrying Docker Hub infrastructure failures.

The next private OIDC slice adds composed in-memory TLS and HTTP token transport regressions using the existing synthetic certificate fixtures. A trusted matching endpoint must receive the exact form POST and return an unverified ID token; wrong DNS identity and an untrusted CA must fail before HTTP application data is sent. The same bounded TLS handshake and HTTP exchange helpers are used in production and tests. No production trust bypass, new dependencies or external network access is introduced. Full DNS/TCP-to-token mock-provider acceptance and identity validation remain pending. PR #403 passed all 15 jobs.

The next private OIDC slice adds strict compact JWS framing and protected-header admission before trusted key selection. It requires exactly three canonical unpadded base64url segments, a bounded JSON object header, a nonempty bounded kid and an asymmetric algorithm from the supplied allowlist. Duplicate or unsupported header fields, including embedded keys and remote key URLs, are rejected. The original signing input is preserved byte-for-byte; claims remain opaque until signature verification. No JWKS retrieval, signature verification, claims acceptance or login is enabled. PR #404 passed all four workflows.

The next private OIDC slice adds bounded JWKS document admission and exact kid/algorithm selection. It supports RSA RS256 and P-256 ES256 public verification keys, rejects ambiguous duplicate key IDs and malformed selected key material, and respects signing use and verify-only key operations. Unsupported key types are not selected. The document must come from the trusted provider path; retrieval, cache/refresh, cryptographic signature verification and login remain pending. PR #406 passed all 15 jobs.

The next private OIDC slice verifies RS256 and ES256 signatures using the existing locked ring implementation and the exact original JWS signing input. Key selection is performed against the supplied trusted JWKS, RSA uses PKCS#1 v1.5 SHA-256 and ES256 uses fixed-width JOSE signatures and uncompressed P-256 public points. Only successful verification yields a separate signature-verified payload type; identity claims are not yet validated. Tests exercise real signatures, tampering and wrong keys. JWKS retrieval, rotation, claims validation and login remain pending. CI pending.

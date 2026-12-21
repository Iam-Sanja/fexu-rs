# OIDC provider and account-linking contract

[Overview](index.md) · Current providers: [auth-providers.md](auth-providers.md) · Threat model: [auth-threat-model.md](auth-threat-model.md)

This document is the binding design for a future OpenID Connect authorization-code login. Private protocol components are under development; this is not a complete login implementation. `RemoteProtocol::Oidc`, `RemoteProtocol::OAuthAuthorizationCode` and `RemoteProtocol::Passkey` stay `is_implemented() == false`. No route accepts an ID token, an authorization code, or a provider subject. No type in `fexu-auth` performs remote login.

The contract describes the local password, MFA, session and cookie behavior already on `main`. That includes `provision_local`, `suspend_local`, `restore_local`, `revoke_local_sessions`, transactional deactivation, single-use reauthentication proofs, and application cookie namespaces. A later implementation must meet the rules below. This document does not change `IdentityProvider`, cookies, CSRF, admin routes, migrations, the OpenAPI document, or SQLx. Future HTTP failures stay on the existing `problem_json` contract. This design adds no security scheme and no route.

## Already implemented

These controls exist for local password accounts and stay the only login path:

| Boundary | Current code |
|---|---|
| Provider verification | `IdentityProvider::verify` checks an email and a secret. `PasswordProvider` is the only implementation. Unknown emails pay the dummy Argon2 hash. Inactive users return `InvalidCredentials`. |
| Identity result | `VerifiedIdentity` carries `user_id`, `email` and `method`. It has no `is_staff`, `is_superuser`, or role field. |
| Session issuance | `login` and `login_replacing` create a new session only after `PasswordProvider` verification. Confirmed TOTP returns `MfaPending`, sets no session cookie, and does not revoke the anonymous session. When a session is issued, the anonymous session is revoked in that transaction and is never promoted. The cookie name comes from `AuthConfig`, including `with_cookie_namespace`. |
| Local account | `create_user`, `LocalAccountLifecycle`, `set_user_active` and `close_account` own the user row. `set_user_active(false)` and `suspend_local` deactivate the user, revoke sessions and delete pending login challenges in one transaction. `revoke_local_sessions` revokes sessions and deletes those challenges while the account stays active. Close keeps the row so the email stays reserved and does not delete files. |
| Local authorization | `authorize` reads `is_active`, the stored superuser flag, and role permission codes. `is_staff` does not grant model permissions. Staff and superuser are columns on the local user, written by the admin or CLI, not by a provider result. |

`PasswordProvider` does not insert a session and does not create a user. A local contract test locks that boundary.

## Not implemented

OIDC, OAuth authorization-code, and passkeys are specified here only as future work. A later change must not report success, must not add a provider that returns `VerifiedIdentity` from an unverified token, and must not flip `RemoteProtocol::is_implemented` until the mock tests in this document pass.

`IdentityProvider::verify(email, secret)` is the password shape. OIDC must not be added as another implementation of that method. An authorization code is not a password, and an email claim is not the account key. The future protocol gets its own types, listed below, in a later pull request.

## Five boundaries

A future login crosses five separate steps. Collapsing any two of them is an account takeover or a privilege escalation.

1. **External identity.** The pair `(issuer, subject)`. `issuer` is the configured issuer URL. `subject` is the `sub` claim. The pair is stable for that provider. It is not an email address, not a display name, and not a local user id.
2. **Local account.** The existing `_fexu_users` row: id, normalized email, password hash, `is_active`, `is_staff`, `is_superuser`. Only local administration changes staff, superuser, and roles.
3. **Account link.** A row that maps one external identity to one local user id. The link is created only by the explicit linking rules below. It is not inferred.
4. **Session issuance.** The existing session insert: new session id, new token, privileges copied from the local user row at authentication time. The provider does not receive a session cookie and does not choose the session id. The cookie name is the configured name for that application.
5. **Local roles and object permissions.** `assign_role`, `grant_permission`, and object policies. Provider claims named `groups`, `roles`, `admin`, or `staff` are ignored.

An external provider must not set `is_staff` or `is_superuser`, must not call `assign_role` or `grant_permission`, and must not write those columns. A compromised or malicious identity provider then yields an ordinary local user, or no user, never an administrator.

## Proposed types

These shapes are normative for the implementation issue. They are intentionally absent from the crate so a stub cannot be called.

```text
ExternalIdentity { issuer, subject }
LocalAccountId  = existing user id
AccountLink     { local_user_id, issuer, subject }
LinkDecision    = Linked(LocalAccountId)
                | Unlinked
                | Refused
SessionIssuer   = existing issue_login_session, after Linked and is_active
```

`ExternalIdentity` does not contain privileges. `AccountLink` does not contain an email. `LinkDecision::Linked` names a local user and nothing else. Session issuance stays the existing function and still loads staff, superuser, and roles from the database.

Lookup key for a link: exactly `(issuer, subject)`. Email is not an index that selects a user during login.

## Authorization-code flow with PKCE

The resource server is Fexu. The browser is the user agent. The identity provider is configured per deployment, not taken from the request. Production accepts only `https` issuers. A loopback issuer is allowed only in the test configuration and must be rejected when `Environment::Production` is set.

No log line, tracing field, or error string may contain an authorization code, refresh token, access token, ID token, client secret, PKCE verifier, session token, nonce, or email address. Failures log a stable error class and the configured provider name.

### Start

1. The browser sends a state-changing request to start login. That request uses the existing CSRF check and the configured cookie names, including a namespace from `with_cookie_namespace`. This contract does not change cookie or CSRF code and does not hard-code `fexu_session`.
2. Fexu draws `state` and `nonce` from the system random source, at least 128 bits each, and stores only their hashes, bound to the current anonymous session id, with a 10-minute expiry. Raw values are placed only in the redirect that leaves the server.
3. Fexu draws a PKCE `code_verifier` of 43 to 128 unreserved characters and stores it server-side on that same record. The authorize request carries `code_challenge = BASE64URL(SHA256(verifier))` and `code_challenge_method=S256`. The plain method is rejected.
4. `redirect_uri` is the one configured value. A query parameter cannot replace it. Comparison is an exact string match. Wildcards, open redirects, and user-supplied URIs are rejected.
5. The authorize URL contains the configured `client_id`, `redirect_uri`, `response_type=code`, `scope` including `openid`, `state`, `nonce`, and the S256 challenge. Fexu does not put the verifier or the client secret in that URL.

If storage of the transaction fails, Fexu redirects nowhere and creates no session.

### Callback

1. The identity provider redirects the browser to the configured redirect URI with `code` and `state`, or with an error. An error, a missing code, or a missing state stops the flow. No session is issued.
2. Fexu loads the stored transaction by the state hash. Unknown, expired, or already consumed state is a failure. The anonymous session id on the callback must be the one stored at the start. A copied callback in another browser fails.
3. State is consumed before the token request, in a conditional atomic deletion that succeeds for one caller. A second concurrent callback sees the consumed row and fails.
4. Fexu sends the code, the configured redirect URI, and the stored verifier to the token endpoint. The client secret, when the provider is confidential, stays in server configuration and is not logged. A PKCE mismatch, including a verifier that does not match the stored challenge, is a failure.
5. The token response is not trusted as a session. Fexu validates the ID token and then discards the access token and the refresh token. They are not written into the session cookie or the session row.

### ID token

Validation order is fixed. A later check must not run if an earlier check fails. Email is not read until the signature and the identity claims have passed, and even then it is not the lookup key.

1. Reject `alg=none`. Reject any algorithm outside the configured allowlist. The default allowlist is asymmetric algorithms published in the provider metadata and present in the trusted JWKS. Symmetric algorithms are rejected for this public token. An embedded `jwk` in the token header is rejected.
2. Select the key by `kid` from the trusted JWKS document fetched from the configured `jwks_uri` over HTTPS. The URI itself comes from the pinned discovery document or from configuration, not from the token.
3. Verify the signature with that key. Unknown `kid` triggers one JWKS refresh. If the key is still unknown, reject the token. A cached document has a bounded lifetime. A fetch failure, a timeout, or a non-HTTPS URI fails the login. A failed fetch is not cached as an empty key set.
4. `iss` must equal the configured issuer. A different issuer, including one that shares a subject or an email, is a different provider and is rejected.
5. `aud` must contain the configured client id. When several audiences are present, `azp` must equal that client id. A token for another client is rejected.
6. `exp` is required and must be in the future, allowing at most 60 seconds of clock skew. `iat` is required and must not be more than 60 seconds in the future. `nbf`, when present, is enforced with the same skew. Larger skew is a failure, not a configuration the request can choose.
7. `nonce` must match the stored nonce hash. A missing nonce is a failure.
8. `sub` must be present and non-empty. Only then does Fexu form `ExternalIdentity`.
9. When `jti` is present, a repeat of that `jti` until `exp` is a failure. The authorization code remains single-use even when `jti` is absent.

### After a valid token

1. Resolve the link by `(issuer, subject)` using the rules in the next section.
2. On `Unlinked` or `Refused`, issue no session and do not write staff, superuser, or roles.
3. On `Linked`, load the local user. If the user is missing or `is_active` is false, issue no session. Do not reactivate the user.
4. If the local user has confirmed TOTP, stop with the existing `MfaPending` challenge. Do not set a session cookie and do not revoke the anonymous session. The OIDC result does not skip the second factor. The OIDC completion path refuses an inactive user and consumes the challenge. The password-only `complete_pending_login` cannot redeem this challenge.
5. Otherwise call the existing session insert only when `is_active` is true in that same transaction. Reading the flag earlier and inserting later is not enough, because `suspend_local` can commit in between. The new session id must differ from the anonymous session id. The anonymous session is revoked only in that insert, which is the same fixation rule as password login. The issued cookie uses the configured session name.
6. Privileges on the issued session come from the local row and from role tables. They are not taken from the token.

### Logout, replay, and provider failure

Local logout stays `logout` of the presented session token. It revokes that Fexu session. It does not require the identity provider to be reachable. A repeated callback finds the state or the code already consumed and does not create a replacement session.

Provider-initiated logout, including back-channel logout, is not part of the first implementation. Until that exists, a logout at the identity provider must not be documented as a Fexu session revoke.

Discovery failure, JWKS failure, token-endpoint failure, timeout, and malformed JSON all fail closed. They do not fall through to email matching, do not create a link, and do not create a user.

Parallel password-style sessions remain allowed: two successful logins for the same linked user create two Fexu sessions. Two callbacks that present the same code or the same state do not. One consume wins; the other fails.

## Account linking

Email equality never selects an existing local user and never writes a link. The same address at a provider and in `_fexu_users` is a coincidence until the local user proves control of the local account.

| Situation | Required result |
|---|---|
| First login, no link | `Unlinked`. Default policy creates neither a user nor a link. A deployment may later opt in to creating an inactive, non-staff, non-superuser user with no roles, but that switch is off and is not part of this contract's implementation. Silent creation of an active user is forbidden. |
| Local account already uses that email | `Refused`. The user may link only after a local password login, and TOTP when it is enabled, on a live session, followed by an explicit confirmation. That confirmation consumes the existing reauthentication proof. The proof is bound to that user and that session, lasts at most 300 seconds, and is accepted once in the current process. The confirmation stores `(issuer, subject)` for that session's user id. |
| Identity already linked | `Linked` to that local user. Claims do not change email, staff, superuser, or roles. |
| Second provider | A new `(issuer, subject)` is a new link. It does not replace another issuer. The same `sub` at two issuers is two identities. Linking the second provider requires the same local reauthentication and confirmation. |
| Provider changes the email claim | The link stays on `(issuer, subject)`. The local email does not change. A local email change stays a separate, already-authenticated account operation. |
| Local account disabled or closed | `Refused`. No session. Close already leaves the user row in place so the address stays reserved. A later provider login must not create a second user for that address and must not set `is_active`. |
| Remove one link | The caller has a live session for that local user and passes the existing reauthentication check. The operation deletes that one link. It does not delete the user, sessions, roles, or other links. Unlink is refused when the user would have no remaining local password and no other link. Password accounts on `main` have a password hash, so a single OIDC unlink must leave that password in place. |
| Close the account | The existing close transaction stays authoritative. The future link table is deleted in that same transaction. Sessions are revoked. The row stays. Files are still not deleted here. |

Provider claims are not authorization input. There is no mapping from a claim value to `is_staff`, `is_superuser`, a role name, or a permission code.

## Test matrix

Every row below must be executable against a local mock identity provider. The mock signs tokens with a test key, serves JWKS on loopback or in process, and uses no external account and no production client secret. Browser coverage is additional and does not replace these checks.

| Threat | Required failure or result | Local mock |
|---|---|---|
| Forged ID token | Signature check fails. No session, no link. | Yes |
| Wrong issuer | Reject before link lookup. | Yes |
| Wrong audience or client id | Reject before link lookup. | Yes |
| `alg=none` or an algorithm outside the allowlist | Reject. | Yes |
| Embedded `jwk` | Reject. | Yes |
| Tampered or unknown `state` | Reject. Stored transaction stays unconsumed only when the state does not match; a match consumes it once. | Yes |
| Missing or different `nonce` | Reject. | Yes |
| PKCE verifier mismatch or plain method | Reject. No token is accepted. | Yes |
| Expired `exp`, future `iat` beyond 60 seconds, or `nbf` in the future | Reject. | Yes |
| JWKS rotation | Current `kid` succeeds. Retired `kid` fails. Unknown `kid` refreshes once and then fails. | Yes |
| Provider confusion | Same `sub` and same email at issuer B do not select a link for issuer A. | Yes |
| Email account takeover | Verified email equal to a local user does not link and does not issue a session. | Yes |
| Privilege claim | A claim naming staff, superuser, or a role leaves the local flags and role table unchanged. | Yes |
| Concurrent callback | One caller consumes the code and state. The other fails. At most one new session. | Yes |
| Session fixation | Issued user session id differs from the anonymous session id. A pre-existing user session cookie is not adopted. | Yes |
| CSRF on the start request | Existing CSRF rejection. No transaction is stored. | Yes, through the current CSRF check once a route exists |
| Logout then replay | Local logout revokes the issued session. Replaying the callback does not issue another. | Yes |
| Disabled or closed local user | Valid token and a real link still issue no session and do not reactivate the user. | Yes |
| Provider outage | Discovery, JWKS, or token-endpoint failure issues no session and writes no link. | Yes |
| Log redaction | Captured logs contain none of the token, code, verifier, secret, nonce, or email. | Yes |

The mock must be able to mint a correctly signed token, a token with one field altered, an expired token, and a second key for rotation. Tests supply those tokens directly to the validator once it exists. They do not call a public identity provider.

## Follow-up work

Implementation is split so none of it can be described as done by this document:

1. #172 — authorization code, PKCE, state, nonce, token validation, JWKS, and session issuance for an already linked active user.
2. #173 — link storage and the linking rules, including the email-takeover refusal.
3. #174 — the local mock and, separately, browser tests of the redirect and the existing CSRF check.
4. #175 — optional cross-process rate limiting and `jti` replay storage. Single-use state and single-use authorization codes are required in the database before this item. Process-local login limits remain the current residual until that item lands.

Passkeys stay unimplemented and are not part of these four items. Back-channel logout is not part of item 1.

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

The next private OIDC slice verifies RS256 and ES256 signatures using the existing locked ring implementation and the exact original JWS signing input. Key selection is performed against the supplied trusted JWKS, RSA uses PKCS#1 v1.5 SHA-256 and ES256 uses fixed-width JOSE signatures and uncompressed P-256 public points. Only successful verification yields a separate signature-verified payload type; identity claims are not yet validated. Tests exercise real signatures, tampering and wrong keys. JWKS retrieval, rotation, claims validation and login remain pending. PR #407 passed all 15 jobs.

The next private OIDC slice validates signature-verified claims against the consumed authorization transaction: exact issuer, client audience and authorized party, required integer expiry and issued-at timestamps, optional not-before, a fixed maximum 60-second skew, hashed nonce and nonempty bounded ASCII subject. It rejects duplicate recognized claims and ambiguous audience arrays. A separate redacted identity type retains only issuer, subject, expiry and optional JWT ID for subsequent replay enforcement. No account lookup, replay cache, JWKS retrieval or session issuance is enabled. PR #408 passed all 15 jobs.

The next private OIDC slice adds JWKS retrieval from an explicitly deployment-pinned HTTPS endpoint using the existing checked DNS, pinned TCP, verified TLS and bounded HTTP/1.1 response path. A credential-free GET accepts HTTP 200 application/json or application/jwk-set+json only; redirects are not followed. The same 10-second HTTP deadline, 32 KiB header buffer and 64 KiB streamed body limit apply. The result is parsed by the existing bounded JWKS admission layer. Discovery, cache lifetime, one-refresh rotation, full mock integration and login remain pending. PR #409 passed all 15 jobs.

The next private OIDC slice adds an endpoint-bound, single-document in-process JWKS cache with a five-minute monotonic lifetime and a 30-second minimum interval between fetch attempts. A missing kid may trigger one refresh when the cooldown permits; known but incompatible keys or invalid signatures never trigger refresh. Expired documents are not used, refresh failure clears the cached document, and successful replacement does not merge retired keys. The cache is mutable and requires caller serialization; shared service wiring, discovery, replay enforcement and login remain pending. PR #410 passed all 15 jobs.

The next private OIDC slice adds bounded provider discovery metadata admission. The issuer must exactly match deployment configuration. Authorization, token and JWKS URLs must pass the existing HTTPS endpoint checks and share the issuer origin. Explicit authorization-code, S256 PKCE and public-client support are required; the advertised signing algorithms are intersected with RS256 and ES256. Unknown extension fields are ignored and duplicate recognized fields fail closed. Discovery retrieval and runtime provider wiring remain pending; no public login is enabled. PR #411 passed all 15 jobs.

The next private OIDC slice retrieves discovery metadata from the configured issuer's appended /.well-known/openid-configuration path, preserving tenant paths and removing one trailing slash. The credential-free GET uses checked DNS, pinned TCP, verified TLS and the existing bounded HTTP reader; only HTTP 200 application/json is accepted, without redirects. The returned document must pass exact issuer and restricted endpoint admission before use. In-memory HTTP regressions cover request framing, wrong issuer and response rejection. Shared runtime provider wiring, replay enforcement and login remain pending. PR #412 passed all 15 jobs.

The next private OIDC slice composes deployment-owned configuration, verified discovery, authorization start, atomic callback consumption, token exchange, the discovered algorithm allowlist, serialized endpoint-bound JWKS cache and claims validation in one internal provider. The provider owns its configuration and retains a single cache across callbacks; cache lock acquisition and the whole callback have bounded deadlines. The final claims check uses the current time after network verification. The result is not a login or session and retains the original anonymous session binding for future acceptance. Replay enforcement, account linking, confidential clients, full mock integration and public routes remain pending. PR #413 passed all 15 jobs.

The next private OIDC slice adds integrated signed-token regression tests through the composed provider validation path. Test-only cache seeding supplies an in-memory JWKS without changing production endpoint or TLS policy. Real ES256 signatures exercise successful claims and anonymous-session binding, wrong issuer and audience, missing or wrong nonce, expiry, tampering, and wrong signing keys. No external provider is contacted. These tests begin after token exchange; full mock HTTP, rotation integration, replay enforcement, account linking and browser acceptance remain pending. PR #414 passed all 15 jobs.

The next private OIDC slice adds sealed auth migration 0008_oidc_links, preserving migrations 0001–0007 unchanged. The table stores a local user foreign key, exact issuer and subject, link ID and creation time, with a unique issuer/subject pair and user lookup index. No email, provider privileges or tokens are stored. This is schema preparation only: explicit reauthenticated linking, active-user resolution, unlink and transactional account-close cleanup remain pending. No remote login is enabled. PR #415 passed all 15 jobs.

The next private OIDC slice adds read-only account-link resolution from validated claims. A parameter-bound join uses the exact issuer/subject pair and requires an active local user; missing, foreign, case-mismatched or disabled identities fail closed. Only the local UUID is returned, never password hashes or provider privileges. No email lookup, automatic link creation or session issuance occurs. SQLite and disposable PostgreSQL regressions cover identity isolation, duplicate link rejection and disabled accounts. Reauthenticated linking, unlink, transactional close cleanup and final session acceptance remain pending. PR #416 passed all 15 jobs.

The next private OIDC slice deletes all external identity links for the closing local account inside the existing account-close transaction, alongside deactivation, session revocation and MFA cleanup. The local user row remains and other users' links are untouched. Failed password reauthentication leaves links unchanged. The shared SQLite/PostgreSQL link-store regression checks these boundaries and verifies that reactivating the local row cannot resurrect a removed link. Explicit authenticated linking, unlink, replay enforcement and session acceptance remain pending; no remote login is enabled. PR #417 passed all 15 jobs.

The next private OIDC slice introduces separate authenticated linking transaction material with explicit confirmation and fresh local password/second-factor reauthentication. It binds the pending authorization to both local user and session, checks exact provider configuration and expiry, and keeps login and linking material distinct. No link is written, no route is enabled and no durable linking transaction is yet stored. Atomic persistence and callback consumption, confirmation binding at final acceptance, unlink and login remain pending. PR #418 passed all 15 jobs.

The next private OIDC slice adds sealed auth migration 0009_oidc_link_transactions, preserving migrations 0001–0008 unchanged. The separate table stores hashed state and nonce, PKCE verifier, exact provider configuration, creation and expiry, and foreign keys to both the local user and authenticated session, with expiry/session/user indexes. The existing anonymous transaction table remains separate. Live ownership checks, atomic insertion and consumption, expiry cleanup and final confirmation remain pending. The schema alone does not establish that the session belongs to the user. No account link or remote login is enabled. PR #419 passed all 15 jobs.

The next private OIDC slice persists authenticated linking material and atomically consumes it with DELETE RETURNING. Both operations require an active local user and a live authenticated session owned by that user, with expiry and idle bounds. State, user, session and exact provider configuration bind consumption. A bounded cleanup removes expired transactions. Shared SQLite and disposable PostgreSQL tests cover replay, concurrent consumption, wrong session/provider, disabled users and cleanup. No route, token exchange for linking, final confirmation or link write is enabled. Final acceptance must independently recheck the actor. PR #420 passed all 15 jobs.

The next private OIDC slice adds an authenticated browser start and callback preflight. Start requires POST, a live user cookie, existing CSRF validation, local password/second-factor reauthentication and explicit confirmation. Callback requires GET, strict query parsing and the same live user/session and provider configuration; successful consumption produces a distinct, redacted, unverified linking exchange input. Anonymous login state cannot enter the linking path and vice versa. The existing shared SQLite/PostgreSQL authorization contract now covers missing CSRF, anonymous and foreign cookies, wrong session, malformed/provider-error responses, cross-flow state isolation and concurrent/replayed callbacks. No linking token exchange, final confirmation, account-link write, public route or session issuance is enabled. PR #421 passed all 15 jobs.

The next private OIDC slice completes the authenticated linking token exchange and claims candidate. The typed token request and exchange retain the distinct pending-link context; the existing pinned HTTPS transport, PKCE form encoding, provider algorithm allowlist, trusted JWKS cache, signature and claims validation are shared with login. A redacted linking candidate carries the validated issuer/subject claims, original local user/session and transaction expiry. The browser actor and transaction expiry are rechecked after the exchange; final acceptance must still recheck them inside the link-write boundary. Local signed-token composition tests cover successful binding, encoded codes and PKCE, wrong issuer/audience/nonce, expired or invalid claims, forged tokens, replay and logout during exchange, with no external provider. No link write, unlink, final confirmation, public route or session issuance is enabled. PR #422 passed all 15 jobs.

The next private OIDC slice adds explicit server-owned linking candidate confirmation and atomic link insertion. Confirmation consumes the candidate and a valid single-use local reauthentication proof, requires POST, existing CSRF validation, affirmative confirmation, the exact live user/session and unexpired claims/transaction. The write transaction locks the active user and owned non-revoked session in account-close order, rechecks expiry/idle bounds and refuses issuer/subject conflicts without reassignment. Only link metadata is inserted; email, privileges, roles and session issuance stay unchanged. Shared SQLite/disposable PostgreSQL tests exercise confirmation, proof replay, identity collision, different issuers, concurrent inserts, stale ownership, expiry, logout and account-close cleanup. The candidate is server-owned in memory: durable handoff across HTTP requests, public routes, unlink, remote login/MFA and complete browser/mock acceptance remain pending. PR #423 passed all 15 jobs.

The next private OIDC slice adds durable, server-owned linking candidate handoff via additive migration `0010_oidc_link_candidates`. The callback stages only verified issuer/subject, exact deployment binding, owning user/session and timestamps; the browser handle is independently random and only its digest is stored. The candidate expires within five minutes and never outlives the original verified claims or transaction. Confirmation requires POST, CSRF, explicit approval and matching live session/provider, atomically consumes the record once, and delegates to the existing single-use local reauthentication and atomic link write. Expired candidates are purged in bounded batches. No provider tokens, passwords or reauthentication proofs are persisted in the candidate table. Shared SQLite/disposable PostgreSQL coverage includes restart, ownership, expiry, provider mismatch, replay and concurrent consumption. Public routes, identity preview, unlink, remote login/MFA and complete browser/mock acceptance remain pending. PR #424 passed all 15 jobs.

The next private OIDC slice adds a read-only verified identity preview and explicit cancellation of a staged link. Both require POST, existing CSRF validation, the live owning user/session, exact issuer/client/callback configuration, the opaque handle and an unexpired candidate. Preview and atomic consumption share one database authorization predicate; preview returns only issuer, subject and expiry with redacted Debug and does not create links, extend expiry or consume the handle. Cancellation atomically consumes the record without a reauthentication proof or link mutation; confirmation and cancellation compete for the same record. Shared SQLite/disposable PostgreSQL tests cover repeat previews, rejected methods, missing CSRF, foreign sessions, mismatched provider, expiry, logout, cancellation/replay and confirmation races. Future HTTP integration must render identity strings only as escaped text, keep handles out of URLs/logs and use no-store responses; public routes, unlink, remote login/MFA and complete browser/mock acceptance remain pending. PR #425 passed all 15 jobs.

The next private OIDC slice adds explicit unlink for one owned link ID. POST, existing CSRF validation, affirmative confirmation and a single-use local reauthentication proof bind the operation to the live user/session; the proof deadline and session liveness are checked again under the same ordered user/session locks as link insertion and account close. Deletion is restricted to that user's selected link. An absent or structurally invalid password hash cannot justify deleting the last remaining external identity, and concurrent deletions serialize on the user row. The operation never deletes the user, changes their email or privileges, revokes unrelated sessions or alters other links. Shared SQLite/disposable PostgreSQL tests cover foreign ownership, proof replay, cancellation, last-link protection with missing password, concurrent deletion, expiry and logout. Passwordless accounts are not enabled. Public listing/unlink routes, safe HTML rendering, remote login/MFA and complete browser/mock acceptance remain pending. PR #426 passed CI, security and documentation checks and is merged into main.

The next private OIDC slice adds a bounded owner-only identity listing for authenticated GET requests. The query checks active user and live session ownership in the same statement as the projection, distinguishes an empty page from an invalid session, and returns at most 100 link IDs, issuers and subjects using an exclusive UUID cursor. No tokens or credentials are returned. Shared SQLite/PostgreSQL contract tests cover ownership, cursor traversal, empty pages, missing cookies, rejected methods and logout. Public routes, escaped rendering, remote login/MFA and complete browser/mock acceptance remain pending. PR #428 passed CI and is merged.

OIDC management HTTP slice (unreleased, PR #429 merged after successful CI): `GET /auth/oidc/links` accepts an optional exclusive UUID `after` cursor and returns JSON `links` (id, issuer, subject) and `next`. `POST /auth/oidc/unlink` accepts JSON `link_id`, `proof`, `confirmed` and the existing CSRF header; success is HTTP 204. Both require a local browser session and return no-store responses from the handlers. Unlink retains single-use reauthentication, ownership and last-login protection. Remote login, HTML rendering and complete mock/browser acceptance remain pending.

HTTP regression coverage (PR #430 merged after successful CI): shared SQLite/PostgreSQL tests check separate owner and foreign-account listing responses and reject malformed UUID pagination cursors with HTTP 400.

Read-only OIDC identity HTML page (unreleased, PR #436 merged after successful CI): `GET /auth/oidc/identities` uses the existing owner-bound live-session listing and optional UUID cursor. Issuer and subject are HTML-escaped; successful pages use no-store and a restrictive Content Security Policy. HTML unlink forms, remote login/MFA and complete browser acceptance remain pending.

HTML HTTP contract tests (PR #437 merged after successful CI): shared SQLite/PostgreSQL tests exercise the mounted identity page, account isolation, unauthenticated rejection, no-store and Content Security Policy headers.

HTML unlink forms (unreleased, PR #438 merged after successful CI): the identity page posts to `/auth/oidc/identities/unlink` with session CSRF, password, optional TOTP and explicit confirmation. The handler uses existing reauthentication and owner-bound last-login protection, then redirects to the listing on success. CSP restricts form submission to the same origin. Shared backend tests reject missing CSRF and absent affirmative confirmation; positive browser acceptance and remote login/MFA remain pending.

HTML unlink HTTP acceptance (PR #439 merged after successful CI): shared SQLite/PostgreSQL tests submit valid password and CSRF form data, reject foreign link removal, verify HTTP 303 redirect and no-store, and confirm persisted removal of only the owned identity. Real browser and remote login/MFA acceptance remain pending.

Reauthentication grants now issue nonce-bound v3 proofs to prevent same-second collisions; existing v1/v2 proofs remain verifiable until expiry. Single-use enforcement and the five-minute lifetime remain unchanged (PR #439 merged after successful CI).

### Pending OIDC login

[PR #443](https://github.com/Iam-Sanja/fexu-rs/pull/443) keeps the browser anonymous when a verified callback resolves a linked account with confirmed TOTP. The challenge expires at the earlier of the verified claims deadline and five minutes.

The private completion path uses the existing login challenge table. A random selector identifies the row and a separate random secret proves possession. The stored `oidc:` record includes the immutable link ID and a digest over the anonymous session ID, link ID and complete challenge. No raw challenge, provider token or factor code is persisted in that record. Password MFA looks up a bare digest and cannot redeem it.

Completion requires POST and a valid anonymous cookie and CSRF token. After checking the binding, the transaction locks the active account and confirmed factor and checks that the original link still belongs to that account. Removing and recreating an identical issuer/subject pair gives it a new ID and invalidates the old challenge. Invalid codes count toward the five-attempt limit. The existing per-client and per-account rate limits also apply.

A successful transaction records the TOTP step or spends a recovery code, consumes the challenge, revokes the live anonymous session and inserts a fresh local session. A failed insert rolls those writes back. [PR #444](https://github.com/Iam-Sanja/fexu-rs/pull/444) implemented this private completion path.

### Signed provider tests

Run `cargo test -p fexu-auth --lib sqlite_oidc_signed_login` for the network-free flow. The PostgreSQL CI job runs `postgres_oidc_signed_login` in a disposable database. Both tests use a task-local HTTP issuer with freshly generated ES256 keys. Only test builds can substitute an in-memory stream for DNS and TLS. The application still parses provider metadata, sends the PKCE verifier to the token endpoint, fetches JWKS and validates the signed token before reading an account link.

The issuer checks S256, the client ID and the exact callback URI. It spends an authorization code once. The tests exercise signature and claim failures, unknown and retired keys, different issuers, email collisions, privilege claims, session fixation, concurrent callbacks, logout replay, deactivation, unlink, closure and local MFA. A tracing capture checks for authorization codes, nonces, state, PKCE verifiers, access and ID tokens, local passwords and email. SQLite also exercises the token endpoint timeout.

The signed provider tests pass the callback parameters directly to the private provider. [PR #445](https://github.com/Iam-Sanja/fexu-rs/pull/445) completed the protocol and account-linking checks in #172 and #173.

### Browser acceptance

The Browser CI job runs `oidc_browser_login` separately from the signed database tests. A test-only Axum router serves the application and issuer through a loopback HTTPS proxy. Chromium maps two reserved names to that proxy and trusts a fresh certificate by its public key for this process only. The server-side discovery, key and token requests use the in-memory issuer.

- Missing or invalid CSRF on the start form must return 403 before contacting the issuer.
- The configured callback must stay fixed even when the start URL contains a competing redirect. The issuer must reject changed or duplicate callback parameters.
- The browser must send no application cookie to the issuer. The cross-site GET returns with the original anonymous cookie. A failed second factor leaves that cookie intact.
- A valid recovery code must replace the anonymous cookie with a fresh local session. Both cookies use the configured namespace, Secure, HttpOnly and SameSite=Lax. Replaying the callback must fail without a second token exchange.

This fixture exercises the private service through test routes. It adds no public login endpoints, external credentials or production network exceptions.

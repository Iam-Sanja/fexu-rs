# Authentication and admin

The fullstack generator enables the server-rendered administration interface and authentication, but does not create a default administrator.

**Password-hashing compatibility:** Published Fexu v0.2.0 uses the RustCrypto `argon2` 0.5 series. Unreleased development source uses `argon2` 0.6 after [PR #257](https://github.com/Iam-Sanja/fexu-rs/pull/257) passed CI. Existing password hashes use the PHC Argon2id encoding, including the salt and work parameters. Migration must preserve verification of hashes created by older releases; never reset existing account passwords or modify stored hashes merely because the dependency changes. The new dependency is not part of the v0.2.0 release tag.

## Create an administrator

After applying migrations:

```sh
fexu migrate plan
fexu migrate up
fexu admin create-user --email admin@example.com --staff --superuser
fexu dev
```

The CLI prompts for a password. Visit the development server's `/admin` route to sign in. Keep `--staff` when an account must access the admin; do not assume `--superuser` alone activates staff status.

## Admin language

In unreleased development source toward v0.3.0, the saved admin language preference (English or German) takes precedence. Without a saved preference, the admin uses the highest-ranked supported entry in the browser's `Accept-Language` header. Regional tags such as `en-US` match their base language; entries with `q=0` are ignored, and ties follow the browser's order.

If the header offers no supported language, the admin falls back to the configured project default, then the configured fallback, then English. The language preference changes the admin interface, not the content stored in your records.

## Widget configuration errors

In unreleased development source toward v0.3.0, widget registration and startup configuration errors are in English regardless of the admin language. For example, a textarea must allow 1 to 4000 characters and show 2 to 24 rows. If handling these errors in code, check `extension.widget` for invalid configuration or `extension.duplicate` for a duplicate widget. This does not change form validation or translate stored content.

## Filter lists by related records (development)

When a project registers a related-record filter, the native model list shows **Present** and **Missing**. For example, a journal can list articles that lack a published French translation. **Missing** includes articles with no translation and articles whose translation has not been published, if the filter checks for published translations. Only related records the current user can read count as present. This filter is opt-in and applies to the model list, not dashboard widgets.

## Roles and permissions

```sh
fexu auth create-role editor
fexu auth grant-permission books.read --role editor
fexu auth grant-permission books.update --role editor
fexu auth assign-role --email editor@example.com --role editor
fexu auth list-users
```

Model-level permissions, route authorization and CSRF are separate concerns. An app route added with `UrlSet` is not automatically protected because it shares the application with the admin.

For login, session expiry and form security, apply the framework's authentication checks to each relevant route. Use the [CLI reference](../reference/cli.md) for all user/role subcommands.

Development source toward 0.3.0 raises the mail transport dependency to lettre 0.11.26 (with email-encoding 0.4.4) in response to RUSTSEC-2026-0665 through RUSTSEC-2026-0669. All 19 checks passed in #353; published 0.2.0 is unchanged. Review the dependency audit before deploying development source.

PR #381 passed all 14 retrieved CI jobs, including the signed Ubuntu-only PostgreSQL client setup. Superseded #375, #376, #377 and #379 are closed. The next development slice upgrades AES-GCM to 0.11.1, preserving AES-256-GCM, 96-bit random nonces, user UUID associated data, hexadecimal ciphertext/tag and legacy/v2 nonce formats. The existing OS randomness API supplies the nonce and fails closed on entropy failure; malformed nonce lengths are rejected before decryption. An independent fixed ciphertext fixture checks both stored formats and rejection of invalid user/nonce/ciphertext. No key rotation, database migration or MFA reset is intended. PR #382 passed all 14 retrieved CI jobs; #378 is closed as superseded.

PR #382 passed all 14 retrieved CI jobs, including the fixed AES-GCM wire-format fixture and existing MFA tests. Its test-only CodeQL finding #230 was reviewed and resolved; Dependabot #378 is closed as superseded. No production security exception or key rotation is introduced.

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

The next private OIDC slice retrieves discovery metadata from the configured issuer's appended /.well-known/openid-configuration path, preserving tenant paths and removing one trailing slash. The credential-free GET uses checked DNS, pinned TCP, verified TLS and the existing bounded HTTP reader; only HTTP 200 application/json is accepted, without redirects. The returned document must pass exact issuer and restricted endpoint admission before use. In-memory HTTP regressions cover request framing, wrong issuer and response rejection. Shared runtime provider wiring, replay enforcement and login remain pending. CI pending.

# Authentication providers

[Overview](index.md) · Threat model: [auth-threat-model.md](auth-threat-model.md)

The development workspace supports password login, TOTP, recovery codes, session revocation, reauthentication and account closure. Applications can also enable [OpenID Connect](auth-oidc-contract.md) for active local accounts. The default `mount` keeps sign-in local.

## Provider

`IdentityProvider` verifies an email and a secret against the database and returns a `VerifiedIdentity`. It does not create a session. `PasswordProvider` is the only provider. It keeps the dummy-hash path for unknown emails. A provider is trusted in-process code. It is not loaded from a request or from a database row.

`RemoteProtocol::Oidc.is_implemented()` reports build support. Only an explicit call to `oidc_routes` performs discovery. Generic OAuth authorization code and passkeys still report `false`.

## Local account lifecycle

`LocalAccountLifecycle` is the first account boundary. `AuthService` implements it for `AccountOrigin::LocalPassword` only. `provision_local` creates the user and does not open a session. `suspend_local` deactivates the user, revokes sessions and deletes pending login challenges in one transaction. `restore_local` activates the user again and does not invent a session. `revoke_local_sessions` revokes open sessions and deletes pending login challenges in one transaction, and leaves the account active. None of these methods write a cookie or check CSRF. Existing `login` still creates the session.

`AccountOrigin::accepts_remote_assertion` remains false. Local provisioning cannot redeem a remote assertion or an MFA challenge.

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

## Enable OIDC

Use one deployment-configured public client supporting the authorization code flow with PKCE S256 and the `openid` scope. Serve one canonical HTTPS origin. Register its exact `/oidc/callback` URI with the issuer. Use the same `AuthService` for both routers, so they share the database, keys, cookie names and process-local limits.

```rust
let oidc = fexu_auth::oidc_routes(auth.clone(), &issuer, &client_id).await?;
let app = fexu_auth::mount(axum::Router::new())
    .with_state(state)
    .merge(oidc);
```

Merge at the application root. Provide a landing page at `/`. See the [complete example](../crates/fexu-auth/examples/oidc_login.rs) and [setup instructions](../manual/topics/auth-and-admin.md#try-openid-connect).

| Request | Behavior |
| --- | --- |
| `GET /oidc` | Present a CSRF-bound sign-in form or the signed-in owner's link form. |
| `POST /oidc/start` | Start anonymous authorization with the configured provider and callback. |
| `POST /oidc/link` | Require consent and fresh local credentials for authenticated linking. |
| `GET /oidc/callback` | Consume a browser-bound transaction once. Sign in a linked account, request local MFA or stage a link for review. |
| `POST /oidc/review` | Display the verified issuer and subject for the owning session. |
| `POST /oidc/confirm` or `POST /oidc/cancel` | Confirm with fresh credentials or discard the candidate. Return to `/auth/oidc/identities`. |
| `POST /oidc/mfa` | Complete the pending sign-in with TOTP or a recovery code. Successful sign-in redirects to `/`. |

All POST forms require the existing browser cookie, origin and CSRF checks. Keep form fields, cookies, redirect locations and callback queries out of logs. Browser responses use `no-store`. Invalid requests return a generic 403 and rate limits return 429. Startup fails if configuration or discovery fails.

The default auth router retains owner-only identity management. `GET /auth/oidc/links` lists up to 100 links with an optional UUID `after` cursor. `POST /auth/oidc/unlink` accepts a link ID, confirmation and reauthentication proof. The HTML page at `/auth/oidc/identities` submits local credentials and confirmation to `/auth/oidc/identities/unlink`.

Reauthentication grants now issue nonce-bound v3 proofs to prevent same-second collisions; existing v1/v2 proofs remain verifiable until expiry. Single-use enforcement and the five-minute lifetime remain unchanged (PR #439 merged after successful CI).

### Disabling the optional router

Remove the discovery call and the router merge together. Retain the same database, keys and cookie namespace. Verify that `GET /oidc` and `GET /oidc/callback` return 404 and the password routes still work. Existing local sessions survive this configuration change. To end one, use the CSRF-protected local logout route. Revoking sessions and removing identity links are separate operations. See the [HTTP session tests](auth-oidc-contract.md#http-session-lifecycle).

### Local MFA during OIDC sign-in

The internal login callback exchanges the one-time authorization code, validates the signature and claims, then issues a session only for a linked, active account. [PR #444](https://github.com/Iam-Sanja/fexu-rs/pull/444) added completion of the local second factor. A verified email or role claim cannot create a link or grant local privileges.

The [signed provider tests](auth-oidc-contract.md#signed-provider-tests) use in-memory HTTP with ephemeral keys. [Chromium](auth-oidc-contract.md#browser-acceptance) exercises the opt-in routes and example UI across two HTTPS sites.

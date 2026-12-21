# Authentication threat model

[Overview](index.md) · Providers: [auth-providers.md](auth-providers.md)

This page records attacks the current code is built to resist, and the protocols that are intentionally absent.

## In scope

| Threat | Control |
|---|---|
| Password guessing | Argon2id, dummy hash for unknown users, five failures per process and client key in 15 minutes |
| Session fixation | Login creates a new session. The anonymous session is revoked only when that session is issued, not when MFA is still pending |
| Stolen database | Session tokens and recovery codes are keyed hashes. TOTP secrets are AES-256-GCM with `FEXU_MFA_KEY` and the user id as AAD. A database copy without that key does not reveal the authenticator secret. Recovery codes are HMAC hashes, not ciphertext |
| TOTP replay | The accepted step is stored and a second writer cannot move it backwards or repeat it. The window is the previous, current and next 30-second step |
| Challenge as session | `authenticate_token` rejects the challenge. HTTP login sets no cookie while MFA is pending. A challenge expires after five attempts or 300 seconds, counted in the database |
| Disabled account | Deactivation revokes every session and deletes pending login challenges in one transaction. Login, MFA completion and session rotation refuse an inactive user |
| Cross-user session revoke | The stored superuser flag is read again. A non-superuser receives `Forbidden`. Staff does not bypass this. The actor session must still be live |
| MFA changes | Enrollment, confirmation, disable, password change, account close and reauthentication require the actor's live session |
| Reauthentication replay | The proof is bound to the user and the session, lasts at most 300 seconds, and is accepted once in the process |
| Privilege through staff | `authorize` still requires the permission code or a stored superuser flag |

## Opt-in OpenID Connect

Every linked account trusts the configured issuer to authenticate its subject. Compromise of that issuer can affect linked administrators. Keep local MFA enabled. The [OIDC contract](auth-oidc-contract.md) requires verified signatures and claims, single-use state, PKCE S256, nonce, a live browser and an active local account. Email equality and provider role claims grant no access.

Only merge [the optional routes](auth-providers.md#enable-oidc) at a dedicated HTTPS origin. Pin the public host at the proxy, prevent direct backend access and reject untrusted forwarded headers. Omit callback queries, Location values, request bodies and cookies from access logs and traces. Keep the application free of untrusted scripts. The browser may retain callback URLs in history even with no-store. Never paste them into support requests.

Linking uses a separate authenticated transaction, an opaque candidate handle, explicit confirmation and fresh local credentials. A local logout revokes the Fexu session. Provider logout does not revoke it. Removing a link prevents new logins through it. Revoke existing sessions separately if compromise is suspected.

If anonymous logout commits while the issuer is preparing a response, the callback must fail even for a validly signed identity. The browser binding is checked again before the local session is written. A revoked anonymous session also cannot redeem an MFA challenge. The [HTTP tests](auth-oidc-contract.md#http-session-lifecycle) exercise this ordering. A session that has already been issued requires its own revocation.

Generic OAuth login, passkeys and a shared replay cache remain outside this release scope.

## Residual risk

The login rate limit, the per-user factor limit and the remembered reauthentication proofs live in process memory. A restart clears them. The database also counts challenge attempts, so one challenge still stops after five tries even if the process restarts. A second process can still accept a reauthentication proof until it expires. Password change still revokes sessions.

Failed passwords and failed authenticator codes on a live session share one counter: five failures in the login window, then `RateLimited`. That counter is not shared across processes.

`FEXU_MFA_KEY` is 32 bytes, encoded as 64 hexadecimal characters with no prefix. Those bytes are the AES-256-GCM key. There is no `FEXU_MFA_KEY` alias. Production refuses to start when the variable is missing or not 64 hex characters, and the error does not include the value. Development reads `.fexu/mfa.key` as 32 raw bytes, or creates that file once. `AuthConfig::development` draws a process-local random MFA key. It is not the CSRF development key and it is not a published constant.

New TOTP rows store the nonce as `v2.` plus 24 hex characters. New recovery records store `v2.` plus a 64-hex HMAC-SHA256 over the label `fexu-recovery-v2`, the user id and the normalized code. A legacy nonce is exactly 24 hex characters and opens only with HMAC-SHA256 of the CSRF secret and the label `fexu-mfa-v1`. A legacy recovery record is exactly 64 hex characters and uses the label `fexu-recovery-v1` with that same derived key. A password hash, including an Argon2 PHC string, matches neither format and is not decrypted.

After a legacy TOTP secret decrypts, Fexu seals it again with `FEXU_MFA_KEY` and writes the `v2.` nonce. Confirmed state and the last accepted step stay in place. Recovery hashes are not rewritten. The plaintext code is not stored, so replacing the hash would either invent a new code or destroy the existing one. A legacy code still verifies once with the original CSRF secret and is then consumed. Unused legacy codes remain valid only while that CSRF secret is unchanged. Rotating `FEXU_CSRF_SECRET` after the TOTP row has moved to `v2.` does not make the authenticator unreadable. It does invalidate unused legacy recovery hashes. New `v2.` recovery codes and `v2.` reauthentication proofs do not depend on the CSRF secret. A `v1.` reauthentication proof still checks the CSRF-derived key and therefore fails after that rotation.

Deployments that already confirmed TOTP should keep the current CSRF secret until every unused legacy recovery code has been used. Do not generate a replacement set automatically. Do not add another advisory ignore for this residual.

Account close does not remove files. An application that skips `purge_owner` leaves the owner's bytes on disk.

Header checks on uploads are not a malware scanner. See [storage-remote.md](storage-remote.md).

PR #381 passed all 14 retrieved CI jobs, including the signed Ubuntu-only PostgreSQL client setup. Superseded #375, #376, #377 and #379 are closed. The next development slice upgrades AES-GCM to 0.11.1, preserving AES-256-GCM, 96-bit random nonces, user UUID associated data, hexadecimal ciphertext/tag and legacy/v2 nonce formats. The existing OS randomness API supplies the nonce and fails closed on entropy failure; malformed nonce lengths are rejected before decryption. An independent fixed ciphertext fixture checks both stored formats and rejection of invalid user/nonce/ciphertext. No key rotation, database migration or MFA reset is intended. PR #382 passed all 14 retrieved CI jobs; #378 is closed as superseded.

PR #382 passed all 14 retrieved CI jobs, including the fixed AES-GCM wire-format fixture and existing MFA tests. Its test-only CodeQL finding #230 was reviewed and resolved; Dependabot #378 is closed as superseded. No production security exception or key rotation is introduced.

//! External identity resolution, confirmed links and private callback sessions.

use super::claims::ValidatedClaims;
use super::provider::ConfirmedLink;
use crate::anonymous::BrowserActor;
use crate::error::AuthError;
use crate::service::{unix_now, AuthService, AuthUser};
use axum::http::{HeaderMap, Method};
use fexu_db::driver::{ConnectionTrait, DatabaseBackend, Statement, TransactionTrait, Value};
use uuid::Uuid;

// This is only an identity lookup. The final session transaction must
// independently recheck the link and active user before issuing a session.
#[allow(dead_code)]
pub(super) async fn resolve(
    db: &impl ConnectionTrait,
    claims: &ValidatedClaims,
) -> Result<Uuid, AuthError> {
    Ok(resolve_link(db, claims).await?.0)
}

async fn resolve_link(
    db: &impl ConnectionTrait,
    claims: &ValidatedClaims,
) -> Result<(Uuid, Uuid), AuthError> {
    let backend = db.get_database_backend();
    if !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres) {
        return Err(AuthError::InvalidCredentials);
    }
    let sql = "SELECT CAST(u.id AS TEXT) AS local_id, CAST(l.id AS TEXT) AS link_id, \
        l.issuer, l.subject \
        FROM _fexu_oidc_links l JOIN _fexu_users u ON u.id=l.user_id \
        WHERE l.issuer=$1 AND l.subject=$2 AND u.is_active=TRUE";
    let values = [claims.issuer.clone().into(), claims.subject.clone().into()];
    let row = db
        .query_one(Statement::from_sql_and_values(backend, sql, values))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?
        .ok_or(AuthError::InvalidCredentials)?;
    // Also compare the stored strings byte-for-byte, independent of collation.
    let issuer: String = row
        .try_get("", "issuer")
        .map_err(|_| AuthError::InvalidCredentials)?;
    let subject: String = row
        .try_get("", "subject")
        .map_err(|_| AuthError::InvalidCredentials)?;
    if issuer != claims.issuer || subject != claims.subject {
        return Err(AuthError::InvalidCredentials);
    }
    let id: String = row
        .try_get("", "local_id")
        .map_err(|_| AuthError::InvalidCredentials)?;
    let id = Uuid::parse_str(&id).map_err(|_| AuthError::InvalidCredentials)?;
    let link: String = row
        .try_get("", "link_id")
        .map_err(|_| AuthError::InvalidCredentials)?;
    let link = Uuid::parse_str(&link).map_err(|_| AuthError::InvalidCredentials)?;
    if id.is_nil() || link.is_nil() {
        return Err(AuthError::InvalidCredentials);
    }
    Ok((id, link))
}

// Only issuing a fresh session consumes the anonymous session.
#[allow(dead_code)]
pub(super) async fn issue_callback_session(
    auth: &AuthService,
    claims: &ValidatedClaims,
    user_id: Uuid,
    anonymous_id: Uuid,
    token: &str,
) -> Result<crate::service::IssuedSession, AuthError> {
    let backend = auth.db.get_database_backend();
    if !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres)
        || auth.config.idle_timeout_secs < 0
        || user_id.is_nil()
        || anonymous_id.is_nil()
    {
        return Err(AuthError::InvalidCredentials);
    }
    let tx = auth.db.begin().await.map_err(AuthError::database)?;
    if !lock_active(&tx, user_id).await? {
        return Err(AuthError::InvalidCredentials);
    }
    let (owner, link_id) = resolve_link(&tx, claims).await?;
    if owner != user_id {
        return Err(AuthError::InvalidCredentials);
    }
    let requires_mfa = crate::account_store::find_totp(&tx, user_id)
        .await?
        .is_some_and(|row| row.confirmed_at.is_some());
    let now = unix_now()?;
    if claims.expires_at <= now {
        return Err(AuthError::InvalidCredentials);
    }
    // A no-op update locks the live browser while MFA is pending.
    let revoke_at = (!requires_mfa).then_some(now);
    update_browser(&tx, auth, anonymous_id, token, now, revoke_at).await?;
    if claims.expires_at <= unix_now()? {
        return Err(AuthError::InvalidCredentials);
    }
    if requires_mfa {
        let expires_at = claims.expires_at.min(now.saturating_add(300));
        let pending =
            super::callback_mfa::stage(&tx, user_id, link_id, anonymous_id, now, expires_at)
                .await?;
        tx.commit().await.map_err(AuthError::database)?;
        return Err(AuthError::MfaPending(pending));
    }
    let issued = insert_callback_session(&tx, auth, user_id, now).await?;
    tx.commit().await.map_err(AuthError::database)?;
    Ok(issued)
}

pub(super) async fn lock_active(
    tx: &impl ConnectionTrait,
    user_id: Uuid,
) -> Result<bool, AuthError> {
    let backend = tx.get_database_backend();
    let locked = tx
        .execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_users SET is_active=is_active WHERE id=$1 AND is_active=TRUE",
            [uuid_value(backend, user_id)],
        ))
        .await
        .map_err(AuthError::database)?;
    Ok(locked.rows_affected() == 1)
}

pub(super) async fn update_browser(
    tx: &impl ConnectionTrait,
    auth: &AuthService,
    anonymous_id: Uuid,
    token: &str,
    now: i64,
    revoke_at: Option<i64>,
) -> Result<(), AuthError> {
    let backend = tx.get_database_backend();
    let browser = tx
        .execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_anonymous_sessions SET revoked_at=$1 \
             WHERE id=$2 AND token_hash=$3 AND revoked_at IS NULL \
             AND created_at<=$4 AND expires_at>$4 AND last_seen_at >= $5",
            [
                Value::BigInt(revoke_at),
                uuid_value(backend, anonymous_id),
                crate::service::digest(token).into(),
                now.into(),
                now.saturating_sub(auth.config.idle_timeout_secs).into(),
            ],
        ))
        .await
        .map_err(AuthError::database)?;
    if browser.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(())
}

pub(super) async fn insert_callback_session(
    tx: &impl ConnectionTrait,
    auth: &AuthService,
    user_id: Uuid,
    now: i64,
) -> Result<crate::service::IssuedSession, AuthError> {
    let account = crate::store::find_user_by_id(tx, user_id)
        .await?
        .ok_or(AuthError::InvalidCredentials)?;
    crate::store::update_last_login(tx, user_id, now).await?;
    let issued = crate::service::insert_session(
        tx,
        &auth.config.csrf_secret,
        user_id,
        now,
        now.saturating_add(auth.config.session_ttl_secs),
    )
    .await?;
    Ok(crate::service::IssuedSession {
        cookie: crate::cookie::set_cookie(
            &auth.config,
            &issued.token,
            auth.config.session_ttl_secs,
        ),
        token: issued.token,
        csrf_token: issued.csrf_token,
        clear_cookies: vec![auth.clear_anonymous_cookie()?],
        user: crate::service::public_user(&account),
    })
}

pub(super) fn uuid_value(backend: DatabaseBackend, id: Uuid) -> Value {
    match backend {
        DatabaseBackend::Postgres => Value::Uuid(Some(id)),
        _ => id.to_string().into(),
    }
}

// A bounded, owner-only projection. No provider tokens or local credentials.
#[allow(dead_code)]
pub(super) struct OwnedLink {
    pub(super) id: Uuid,
    pub(super) issuer: String,
    pub(super) subject: String,
}

// The session predicate and projection share one statement. A LEFT JOIN
// distinguishes an authenticated empty page from an invalid session.
#[allow(dead_code)]
pub(super) async fn list_owned(
    auth: &AuthService,
    headers: &HeaderMap,
    method: &Method,
    after: Option<Uuid>,
) -> Result<Vec<OwnedLink>, AuthError> {
    if method != Method::GET {
        return Err(AuthError::InvalidCredentials);
    }
    let BrowserActor::User(actor) = auth.authenticate_browser_form(headers, method, "").await?
    else {
        return Err(AuthError::InvalidCredentials);
    };
    let backend = auth.db.get_database_backend();
    if !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres)
        || auth.config.idle_timeout_secs < 0
    {
        return Err(AuthError::InvalidCredentials);
    }
    let now = unix_now()?;
    let rows = auth
        .db
        .query_all(Statement::from_sql_and_values(
            backend,
            "WITH live_actor AS (SELECT u.id FROM _fexu_sessions s \
             JOIN _fexu_users u ON u.id=s.user_id \
             WHERE s.id=$1 AND u.id=$2 AND u.is_active=TRUE AND s.revoked_at IS NULL \
             AND s.created_at<=$3 AND s.expires_at>$3 AND s.last_seen_at >= $4) \
             SELECT CAST(l.id AS TEXT) AS link_id, l.issuer, l.subject \
             FROM live_actor a LEFT JOIN _fexu_oidc_links l ON l.user_id=a.id AND l.id>$5 \
             ORDER BY l.id LIMIT 100",
            [
                uuid_value(backend, actor.session_id),
                uuid_value(backend, actor.id),
                now.into(),
                now.saturating_sub(auth.config.idle_timeout_secs).into(),
                uuid_value(backend, after.unwrap_or(Uuid::nil())),
            ],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if rows.is_empty() {
        return Err(AuthError::InvalidCredentials);
    }
    let mut links = Vec::new();
    for row in rows {
        let id: Option<String> = row
            .try_get("", "link_id")
            .map_err(|_| AuthError::InvalidCredentials)?;
        if let Some(id) = id {
            links.push(OwnedLink {
                id: Uuid::parse_str(&id).map_err(|_| AuthError::InvalidCredentials)?,
                issuer: row
                    .try_get("", "issuer")
                    .map_err(|_| AuthError::InvalidCredentials)?,
                subject: row
                    .try_get("", "subject")
                    .map_err(|_| AuthError::InvalidCredentials)?,
            });
        }
    }
    Ok(links)
}

// Keep insertion, unlink and account close in the same user/session lock order.
async fn lock_actor(
    transaction: &impl ConnectionTrait,
    user: &Value,
    session: &Value,
) -> Result<(), AuthError> {
    let backend = transaction.get_database_backend();
    let locked = transaction
        .execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_users SET is_active=is_active WHERE id=$1 AND is_active=TRUE",
            [user.clone()],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if locked.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }

    let locked = transaction
        .execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_sessions SET revoked_at=revoked_at \
             WHERE id=$1 AND user_id=$2 AND revoked_at IS NULL",
            [session.clone(), user.clone()],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if locked.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }
    Ok(())
}

// A proof has already been consumed; every failure leaves the grant unusable.
// No-op writes take the user and session locks in the same order as account
// close. SQLite acquires its write lock before any read. The final statement
// rechecks time and ownership after waiting for both locks.
#[allow(dead_code)]
pub(super) async fn insert_confirmed(
    db: &fexu_db::driver::DatabaseConnection,
    grant: ConfirmedLink,
    idle_secs: i64,
) -> Result<Uuid, AuthError> {
    let (claims, user_id, session_id, deadline) = grant.into_parts();
    if user_id.is_nil() || session_id.is_nil() || idle_secs < 0 || unix_now()? >= deadline {
        return Err(AuthError::InvalidCredentials);
    }
    let transaction = db
        .begin()
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    let backend = transaction.get_database_backend();
    if !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres) {
        return Err(AuthError::InvalidCredentials);
    }
    let user = uuid_value(backend, user_id);
    let session = uuid_value(backend, session_id);
    lock_actor(&transaction, &user, &session).await?;

    let now = unix_now()?;
    if now >= deadline {
        return Err(AuthError::InvalidCredentials);
    }
    let id = Uuid::new_v4();
    let sql = "INSERT INTO _fexu_oidc_links (id,user_id,issuer,subject,created_at) \
        SELECT $1,$2,$3,$4,$5 WHERE EXISTS \
        (SELECT 1 FROM _fexu_sessions s JOIN _fexu_users u ON u.id=s.user_id \
         WHERE s.id=$6 AND u.id=$2 AND u.is_active=TRUE AND s.revoked_at IS NULL \
         AND s.created_at<=$5 AND s.expires_at>$5 AND s.last_seen_at >= $7) \
        ON CONFLICT (issuer,subject) DO NOTHING";
    let values = [
        uuid_value(backend, id),
        user.clone(),
        claims.issuer.into(),
        claims.subject.into(),
        now.into(),
        session.clone(),
        now.saturating_sub(idle_secs).into(),
    ];
    let result = transaction
        .execute(Statement::from_sql_and_values(backend, sql, values))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if result.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }
    // A competing issuer/subject insert may have delayed the unique check.
    // Recheck the locked session and deadline before committing the new link.
    let now = unix_now()?;
    if now >= deadline {
        return Err(AuthError::InvalidCredentials);
    }
    let live = transaction
        .query_one(Statement::from_sql_and_values(
            backend,
            "SELECT 1 AS live FROM _fexu_sessions WHERE id=$1 AND user_id=$2 \
             AND revoked_at IS NULL AND created_at<=$3 AND expires_at>$3 AND last_seen_at >= $4",
            [
                session,
                user,
                now.into(),
                now.saturating_sub(idle_secs).into(),
            ],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if live.is_none() {
        return Err(AuthError::InvalidCredentials);
    }
    transaction
        .commit()
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    Ok(id)
}

// Link IDs are only selectors; authorization is always derived from the
// authenticated browser actor, never from a client-supplied user or issuer.
#[allow(dead_code)]
pub(super) struct UnlinkConfirmation<'a> {
    pub(super) link_id: Uuid,
    pub(super) csrf: &'a str,
    pub(super) proof: &'a str,
    pub(super) confirmed: bool,
}

#[allow(dead_code)]
pub(super) async fn unlink(
    auth: &AuthService,
    headers: &HeaderMap,
    method: &Method,
    confirmation: UnlinkConfirmation<'_>,
) -> Result<(), AuthError> {
    if method != Method::POST || !confirmation.confirmed || confirmation.link_id.is_nil() {
        return Err(AuthError::InvalidCredentials);
    }
    let actor = auth
        .authenticate_browser_form(headers, method, confirmation.csrf)
        .await?;
    let BrowserActor::User(actor) = actor else {
        return Err(AuthError::InvalidCredentials);
    };
    auth.require_reauth(&actor, confirmation.proof)?;
    let deadline = confirmation
        .proof
        .split('.')
        .nth(1)
        .and_then(|value| value.parse::<i64>().ok())
        .ok_or(AuthError::InvalidCredentials)?;
    unlink_bound(
        &auth.db,
        &actor,
        confirmation.link_id,
        deadline,
        auth.config.idle_timeout_secs,
    )
    .await
}

// The current schema requires a password hash. Treat missing or malformed
// credentials as unavailable, including for a future passwordless account.
// Do not disclose or log the stored credential.
fn has_password(encoded: &str) -> bool {
    encoded.starts_with("$argon2id$")
        && encoded.split('$').count() == 6
        && encoded
            .rsplit('$')
            .next()
            .is_some_and(|part| !part.is_empty())
        && argon2::password_hash::phc::PasswordHash::new(encoded).is_ok()
}

async fn unlink_bound(
    db: &fexu_db::driver::DatabaseConnection,
    actor: &AuthUser,
    link_id: Uuid,
    deadline: i64,
    idle_secs: i64,
) -> Result<(), AuthError> {
    if actor.id.is_nil()
        || actor.session_id.is_nil()
        || link_id.is_nil()
        || idle_secs < 0
        || unix_now()? >= deadline
    {
        return Err(AuthError::InvalidCredentials);
    }
    let transaction = db
        .begin()
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    let backend = transaction.get_database_backend();
    if !matches!(backend, DatabaseBackend::Sqlite | DatabaseBackend::Postgres) {
        return Err(AuthError::InvalidCredentials);
    }
    let user = uuid_value(backend, actor.id);
    let session = uuid_value(backend, actor.session_id);
    let link = uuid_value(backend, link_id);
    lock_actor(&transaction, &user, &session).await?;

    // The locked user serializes this guard with other link mutations.
    // Passwordless support is not enabled; an empty/invalid hash cannot
    // justify deleting a user's final alternative identity.
    let account = crate::store::find_user_by_id(&transaction, actor.id)
        .await
        .map_err(|_| AuthError::InvalidCredentials)?
        .ok_or(AuthError::InvalidCredentials)?;
    let password_available = has_password(&account.password_hash);
    let now = unix_now()?;
    if now >= deadline {
        return Err(AuthError::InvalidCredentials);
    }
    let sql = "DELETE FROM _fexu_oidc_links WHERE id=$1 AND user_id=$2 \
        AND EXISTS (SELECT 1 FROM _fexu_sessions s JOIN _fexu_users u ON u.id=s.user_id \
         WHERE s.id=$3 AND u.id=$2 AND u.is_active=TRUE AND s.revoked_at IS NULL \
         AND s.created_at<=$4 AND s.expires_at>$4 AND s.last_seen_at >= $5) \
        AND ($6=TRUE OR EXISTS (SELECT 1 FROM _fexu_oidc_links other \
         WHERE other.user_id=$2 AND other.id<>$1))";
    let result = transaction
        .execute(Statement::from_sql_and_values(
            backend,
            sql,
            [
                link,
                user.clone(),
                session.clone(),
                now.into(),
                now.saturating_sub(idle_secs).into(),
                password_available.into(),
            ],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if result.rows_affected() != 1 {
        return Err(AuthError::InvalidCredentials);
    }
    let now = unix_now()?;
    if now >= deadline {
        return Err(AuthError::InvalidCredentials);
    }
    let live = transaction
        .query_one(Statement::from_sql_and_values(
            backend,
            "SELECT 1 AS live FROM _fexu_sessions WHERE id=$1 AND user_id=$2 \
             AND revoked_at IS NULL AND created_at<=$3 AND expires_at>$3 AND last_seen_at >= $4",
            [
                session,
                user,
                now.into(),
                now.saturating_sub(idle_secs).into(),
            ],
        ))
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    if live.is_none() {
        return Err(AuthError::InvalidCredentials);
    }
    transaction
        .commit()
        .await
        .map_err(|_| AuthError::InvalidCredentials)?;
    Ok(())
}

#[derive(serde::Deserialize)]
pub(crate) struct ListQuery {
    after: Option<Uuid>,
}

#[derive(serde::Deserialize)]
pub(crate) struct UnlinkBody {
    link_id: Uuid,
    proof: String,
    confirmed: bool,
}

fn private_response(mut response: axum::response::Response) -> axum::response::Response {
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

pub(crate) async fn http_list(
    axum::extract::State(state): axum::extract::State<crate::routes::AppState>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<ListQuery>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let Some(auth) = state.auth.as_ref() else {
        return private_response(crate::routes::auth_error(AuthError::Forbidden));
    };
    if let Err(error) = auth.presented_origin_allowed(&headers) {
        return private_response(crate::routes::auth_error(error));
    }
    let response = match list_owned(auth, &headers, &Method::GET, query.after).await {
        Ok(links) => {
            let next = if links.len() == 100 {
                links.last().map(|link| link.id)
            } else {
                None
            };
            let links: Vec<_> = links
                .into_iter()
                .map(|link| {
                    serde_json::json!({
                        "id": link.id,
                        "issuer": link.issuer,
                        "subject": link.subject
                    })
                })
                .collect();
            axum::Json(serde_json::json!({"links": links, "next": next})).into_response()
        }
        Err(error) => crate::routes::auth_error(error),
    };
    private_response(response)
}

pub(super) fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub(crate) async fn http_page(
    axum::extract::State(state): axum::extract::State<crate::routes::AppState>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<ListQuery>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let Some(auth) = state.auth.as_ref() else {
        return private_response(crate::routes::auth_error(AuthError::Forbidden));
    };
    if let Err(error) = auth.presented_origin_allowed(&headers) {
        return private_response(crate::routes::auth_error(error));
    }
    let links = match list_owned(auth, &headers, &Method::GET, query.after).await {
        Ok(links) => links,
        Err(error) => return private_response(crate::routes::auth_error(error)),
    };
    let csrf = match auth.csrf_from_request(&headers).await {
        Ok(csrf) => csrf,
        Err(error) => return private_response(crate::routes::auth_error(error)),
    };
    let mut html = String::from(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
         <title>Linked identities</title><h1>Linked identities</h1><ul>",
    );
    for link in &links {
        html.push_str(&format!(
            "<li>{} — {}<form method=\"post\" action=\"/auth/oidc/identities/unlink\">\
             <input type=\"hidden\" name=\"link_id\" value=\"{}\">\
             <input type=\"hidden\" name=\"csrf\" value=\"{}\">\
             <label>Password <input type=\"password\" name=\"password\" required></label>\
             <label>TOTP (if enabled) <input name=\"code\" autocomplete=\"one-time-code\"></label>\
             <label><input type=\"checkbox\" name=\"confirmed\" value=\"yes\" required> Confirm removal</label>\
             <button type=\"submit\">Unlink</button></form></li>",
            escape_html(&link.issuer),
            escape_html(&link.subject),
            link.id,
            escape_html(&csrf)
        ));
    }
    html.push_str("</ul>");
    if links.is_empty() {
        html.push_str("<p>No identities on this page.</p>");
    }
    if links.len() == 100 {
        if let Some(last) = links.last() {
            html.push_str(&format!("<a href=\"?after={}\">Next page</a>", last.id));
        }
    }
    html.push_str("</html>");
    let mut response = axum::response::Html(html).into_response();
    response.headers_mut().insert(
        axum::http::header::CONTENT_SECURITY_POLICY,
        axum::http::HeaderValue::from_static(
            "default-src 'none'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'",
        ),
    );
    private_response(response)
}

#[derive(serde::Deserialize)]
pub(crate) struct UnlinkForm {
    link_id: Uuid,
    csrf: String,
    password: String,
    code: Option<String>,
    confirmed: Option<String>,
}

pub(crate) async fn http_unlink_form(
    axum::extract::State(state): axum::extract::State<crate::routes::AppState>,
    headers: HeaderMap,
    axum::Form(body): axum::Form<UnlinkForm>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let Some(auth) = state.auth.as_ref() else {
        return private_response(crate::routes::auth_error(AuthError::Forbidden));
    };
    if body.confirmed.as_deref() != Some("yes") || body.link_id.is_nil() {
        return private_response(crate::routes::auth_error(AuthError::InvalidCredentials));
    }
    let actor = match auth
        .authenticate_browser_form(&headers, &Method::POST, &body.csrf)
        .await
    {
        Ok(BrowserActor::User(actor)) => actor,
        Ok(_) => return private_response(crate::routes::auth_error(AuthError::InvalidCredentials)),
        Err(error) => return private_response(crate::routes::auth_error(error)),
    };
    let code = body.code.as_deref().filter(|code| !code.is_empty());
    let proof = match auth.reauthenticate(&actor, &body.password, code).await {
        Ok(proof) => proof,
        Err(error) => return private_response(crate::routes::auth_error(error)),
    };
    let response = match unlink(
        auth,
        &headers,
        &Method::POST,
        UnlinkConfirmation {
            link_id: body.link_id,
            csrf: &body.csrf,
            proof: &proof.proof,
            confirmed: true,
        },
    )
    .await
    {
        Ok(()) => axum::response::Redirect::to("/auth/oidc/identities").into_response(),
        Err(error) => crate::routes::auth_error(error),
    };
    private_response(response)
}

pub(crate) async fn http_unlink(
    axum::extract::State(state): axum::extract::State<crate::routes::AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<UnlinkBody>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let Some(auth) = state.auth.as_ref() else {
        return private_response(crate::routes::auth_error(AuthError::Forbidden));
    };
    let response = match unlink(
        auth,
        &headers,
        &Method::POST,
        UnlinkConfirmation {
            link_id: body.link_id,
            csrf: "",
            proof: &body.proof,
            confirmed: body.confirmed,
        },
    )
    .await
    {
        Ok(()) => axum::http::StatusCode::NO_CONTENT.into_response(),
        Err(error) => crate::routes::auth_error(error),
    };
    private_response(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::callback_mfa;
    use crate::security_tests::{codes, session_count};
    use crate::{AuthConfig, AuthService};
    use fexu_db::driver::DatabaseConnection;

    #[test]
    fn html_identity_values_are_escaped() {
        assert_eq!(escape_html("<&>\"'"), "&lt;&amp;&gt;&quot;&#39;");
    }

    fn claims(issuer: &str, subject: &str) -> ValidatedClaims {
        ValidatedClaims {
            issuer: issuer.to_owned(),
            subject: subject.to_owned(),
            expires_at: 1000,
            jwt_id: None,
        }
    }

    // Test fixture only. Production link writes need explicit reauthentication.
    async fn seed_id(
        db: &DatabaseConnection,
        user: Uuid,
        issuer: &str,
        subject: &str,
    ) -> Option<Uuid> {
        let backend = db.get_database_backend();
        let sql = "INSERT INTO _fexu_oidc_links \
            (id,user_id,issuer,subject,created_at) VALUES ($1,$2,$3,$4,$5)";
        let id = Uuid::new_v4();
        let values = [
            uuid_value(backend, id),
            uuid_value(backend, user),
            issuer.to_owned().into(),
            subject.to_owned().into(),
            100_i64.into(),
        ];
        db.execute(Statement::from_sql_and_values(backend, sql, values))
            .await
            .ok()
            .filter(|result| result.rows_affected() == 1)
            .map(|_| id)
    }

    async fn seed(db: &DatabaseConnection, user: Uuid, issuer: &str, subject: &str) -> bool {
        seed_id(db, user, issuer, subject).await.is_some()
    }

    struct PendingBrowser {
        headers: HeaderMap,
        id: Uuid,
        csrf: String,
        challenge: String,
    }

    impl PendingBrowser {
        async fn start(auth: &AuthService, issuer: &str, subject: &str) -> Self {
            let anonymous = auth
                .ensure_anonymous_session(&HeaderMap::new())
                .await
                .unwrap();
            let cookie = anonymous.cookie.unwrap();
            let mut headers = HeaderMap::new();
            headers.insert(
                axum::http::header::COOKIE,
                cookie.split(';').next().unwrap().parse().unwrap(),
            );
            let mut callback = super::super::provider::CallbackClaims {
                claims: claims(issuer, subject),
                anonymous_session_id: anonymous.session_id,
            };
            let deadline = unix_now().unwrap() + 120;
            callback.claims.expires_at = deadline;
            let Err(AuthError::MfaPending(pending)) =
                callback.issue_session(auth, &headers, &Method::GET).await
            else {
                panic!("confirmed TOTP must require a challenge");
            };
            assert_eq!(pending.expires_at, deadline);
            assert!(!format!("{pending:?}").contains(&pending.challenge));
            let browser = Self {
                headers,
                id: anonymous.session_id,
                csrf: anonymous.csrf_token,
                challenge: pending.challenge,
            };
            assert_eq!(browser.record(auth.database()).await.0.expires_at, deadline);
            browser
        }

        async fn record(
            &self,
            db: &DatabaseConnection,
        ) -> (crate::account_store::ChallengeRow, Uuid) {
            callback_mfa::lookup(db, self.id, &self.challenge)
                .await
                .unwrap()
        }

        async fn finish(
            &self,
            auth: &AuthService,
            code: &str,
        ) -> Result<crate::IssuedSession, AuthError> {
            callback_mfa::complete(
                auth,
                &self.headers,
                &Method::POST,
                &self.csrf,
                &self.challenge,
                code,
                "oidc",
            )
            .await
        }
    }

    async fn contract(db: &DatabaseConnection) {
        crate::apply_migrations(db).await.unwrap();
        let auth = AuthService::new(db.clone(), AuthConfig::development());
        let password = Uuid::new_v4().simple().to_string();
        let first = auth
            .create_user("first@example.test", &password, false, false)
            .await
            .unwrap();
        let second = auth
            .create_user("second@example.test", &password, true, true)
            .await
            .unwrap();
        let issuer = "https://identity.example.test";
        let other = "https://other.example.test";
        let subject = "first@example.test";
        let identity = claims(issuer, subject);
        assert!(resolve(db, &identity).await.is_err());
        assert!(seed(db, first.id, issuer, subject).await);
        assert!(!seed(db, second.id, issuer, subject).await);
        assert!(seed(db, second.id, other, subject).await);
        assert_eq!(resolve(db, &identity).await.unwrap(), first.id);
        let anonymous = auth
            .ensure_anonymous_session(&HeaderMap::new())
            .await
            .unwrap();
        let cookie = anonymous.cookie.unwrap();
        let mut browser = HeaderMap::new();
        browser.insert(
            axum::http::header::COOKIE,
            cookie.split(';').next().unwrap().parse().unwrap(),
        );
        let mut callback = super::super::provider::CallbackClaims {
            claims: claims(issuer, subject),
            anonymous_session_id: anonymous.session_id,
        };
        callback.claims.expires_at = unix_now().unwrap() + 300;
        assert_eq!(
            callback
                .resolve_browser_user(&auth, &browser, &Method::GET)
                .await
                .unwrap(),
            first.id
        );
        assert!(callback
            .resolve_browser_user(&auth, &browser, &Method::POST)
            .await
            .is_err());
        assert!(callback
            .resolve_browser_user(&auth, &HeaderMap::new(), &Method::GET)
            .await
            .is_err());
        callback.anonymous_session_id = Uuid::new_v4();
        assert!(callback
            .resolve_browser_user(&auth, &browser, &Method::GET)
            .await
            .is_err());
        callback.anonymous_session_id = anonymous.session_id;
        callback.claims.expires_at = unix_now().unwrap();
        assert!(callback
            .resolve_browser_user(&auth, &browser, &Method::GET)
            .await
            .is_err());
        callback.claims.expires_at = unix_now().unwrap() + 300;
        let replay = super::super::provider::CallbackClaims {
            claims: claims(issuer, subject),
            anonymous_session_id: anonymous.session_id,
        };
        let mut replay = replay;
        replay.claims.expires_at = callback.claims.expires_at;
        let issued = callback
            .issue_session(&auth, &browser, &Method::GET)
            .await
            .unwrap();
        let actor = auth.authenticate_token(&issued.token).await.unwrap();
        assert_eq!(actor.id, first.id);
        assert!(replay
            .issue_session(&auth, &browser, &Method::GET)
            .await
            .is_err());

        auth.begin_totp(&actor, &password).await.unwrap();
        let (current, _) = codes(&auth, first.id).await;
        let recovery = auth.confirm_totp(&actor, &current).await.unwrap();
        let before = session_count(&auth, first.id).await;
        let step = PendingBrowser::start(&auth, issuer, subject).await;
        let (challenge, link) = step.record(db).await;
        assert_eq!(challenge.user_id, first.id);
        assert!(challenge.consumed_at.is_none());
        assert_eq!(challenge.attempts, 0);
        assert_eq!(session_count(&auth, first.id).await, before);
        assert!(auth.authenticate_token(&step.challenge).await.is_err());
        let browser_actor = auth
            .authenticate_browser_form(&step.headers, &Method::GET, "")
            .await
            .unwrap();
        assert!(matches!(
            browser_actor,
            BrowserActor::Anonymous { session_id } if session_id == step.id
        ));

        let code = &recovery.codes[0];
        let result = auth
            .complete_pending_login(&step.challenge, code, "oidc", None)
            .await;
        assert!(matches!(result, Err(AuthError::InvalidCredentials)));
        let submit = |method, csrf| {
            callback_mfa::complete(
                &auth,
                &step.headers,
                method,
                csrf,
                &step.challenge,
                code,
                "oidc",
            )
        };
        assert!(submit(&Method::GET, &step.csrf).await.is_err());
        assert!(submit(&Method::POST, "").await.is_err());
        let mut foreign = PendingBrowser::start(&auth, issuer, subject).await;
        foreign.challenge.clone_from(&step.challenge);
        assert!(foreign.finish(&auth, code).await.is_err());
        assert_eq!(step.record(db).await.0.attempts, 0);
        assert!(step.finish(&auth, "invalid").await.is_err());
        assert_eq!(step.record(db).await.0.attempts, 1);
        assert_eq!(session_count(&auth, first.id).await, before);

        // Different valid factors race for one browser and one challenge.
        let (left, right) = tokio::join!(
            step.finish(&auth, code),
            step.finish(&auth, &recovery.codes[1]),
        );
        assert_ne!(left.is_ok(), right.is_ok());
        let issued = left.or(right).unwrap();
        let signed_in = auth.authenticate_token(&issued.token).await.unwrap();
        assert_eq!(signed_in.id, first.id);
        assert_ne!(signed_in.session_id, step.id);
        assert!(!signed_in.is_staff && !signed_in.is_superuser);
        assert_eq!(
            issued.clear_cookies,
            vec![auth.clear_anonymous_cookie().unwrap()]
        );
        assert_eq!(session_count(&auth, first.id).await, before + 1);
        assert!(step.record(db).await.0.consumed_at.is_some());
        assert!(step.finish(&auth, &recovery.codes[2]).await.is_err());
        assert!(auth
            .authenticate_browser_form(&step.headers, &Method::GET, "")
            .await
            .is_err());
        let remaining = crate::account_store::unused_recovery(db, first.id)
            .await
            .unwrap();
        assert_eq!(remaining.len(), recovery.codes.len() - 1);

        // Disabling and restoring access must not revive an old challenge.
        let disabled = PendingBrowser::start(&auth, issuer, subject).await;
        let now = unix_now().unwrap();
        let code = &recovery.codes[2];
        crate::store::set_active(db, first.id, false, now)
            .await
            .unwrap();
        assert!(disabled.finish(&auth, code).await.is_err());
        crate::store::set_active(db, first.id, true, now)
            .await
            .unwrap();
        assert!(disabled.record(db).await.0.consumed_at.is_some());

        let stale = PendingBrowser::start(&auth, issuer, subject).await;
        let idle = auth.config.idle_timeout_secs;
        unlink_bound(db, &actor, link, now + 300, idle)
            .await
            .unwrap();
        assert!(seed(db, first.id, issuer, subject).await);
        assert!(stale.finish(&auth, code).await.is_err());
        assert!(stale.record(db).await.0.consumed_at.is_some());

        let expired = PendingBrowser::start(&auth, issuer, subject).await;
        let id = expired.record(db).await.0.id;
        let backend = db.get_database_backend();
        db.execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_login_challenges SET expires_at=$1 WHERE id=$2",
            [now.into(), uuid_value(backend, id)],
        ))
        .await
        .unwrap();
        assert!(expired.finish(&auth, code).await.is_err());
        assert_eq!(session_count(&auth, first.id).await, before + 1);

        let valid = PendingBrowser::start(&auth, issuer, subject).await;
        let (_, next) = codes(&auth, first.id).await;
        let issued = valid.finish(&auth, &next).await.unwrap();
        assert_eq!(issued.user.id, first.id);
        assert_eq!(session_count(&auth, first.id).await, before + 2);
        // The rejected attempts must have left this recovery code usable.
        auth.disable_totp(&actor, &password, code).await.unwrap();

        let foreign = claims(other, subject);
        assert_eq!(resolve(db, &foreign).await.unwrap(), second.id);
        for invalid in [
            claims("https://IDENTITY.example.test", subject),
            claims(issuer, "FIRST@example.test"),
            claims(issuer, "second@example.test"),
            claims("https://unknown.example.test", subject),
        ] {
            assert!(resolve(db, &invalid).await.is_err());
        }
        crate::store::set_active(db, first.id, false, 101)
            .await
            .unwrap();
        assert!(resolve(db, &identity).await.is_err());
        assert_eq!(resolve(db, &foreign).await.unwrap(), second.id);
        let local = crate::store::find_user_by_id(db, first.id)
            .await
            .unwrap()
            .unwrap();
        assert!(!local.is_active);
        assert!(!local.is_staff);
        assert!(!local.is_superuser);
        assert_eq!(local.email, subject);

        // A disabled user can be reactivated locally, but closing the account
        // must remove links permanently, not merely hide them while disabled.
        crate::store::set_active(db, first.id, true, 102)
            .await
            .unwrap();
        let another = claims(issuer, "another-subject");
        assert!(seed(db, first.id, issuer, "another-subject").await);
        let issued = auth
            .login("first@example.test", &password, "oidc-close")
            .await
            .unwrap();
        let actor = auth.authenticate_token(&issued.token).await.unwrap();
        let wrong = Uuid::new_v4().simple().to_string();
        assert!(auth.close_account(&actor, &wrong).await.is_err());
        assert_eq!(resolve(db, &identity).await.unwrap(), first.id);
        assert_eq!(resolve(db, &another).await.unwrap(), first.id);
        auth.close_account(&actor, &password).await.unwrap();
        assert!(auth.authenticate_token(&issued.token).await.is_err());
        let closed = crate::store::find_user_by_id(db, first.id)
            .await
            .unwrap()
            .unwrap();
        assert!(!closed.is_active);
        assert_eq!(resolve(db, &foreign).await.unwrap(), second.id);
        crate::store::set_active(db, first.id, true, 103)
            .await
            .unwrap();
        assert!(resolve(db, &identity).await.is_err());
        assert!(resolve(db, &another).await.is_err());
        assert_eq!(resolve(db, &foreign).await.unwrap(), second.id);
    }

    async fn unlink_contract(db: &DatabaseConnection) {
        crate::apply_migrations(db).await.unwrap();
        let auth = AuthService::new(db.clone(), AuthConfig::development());
        let password = crate::password::ephemeral_password();
        let email = "unlink-owner@example.test";
        let foreign_email = "unlink-foreign@example.test";
        let owner = auth
            .create_user(email, &password, false, false)
            .await
            .unwrap();
        let foreign = auth
            .create_user(foreign_email, &password, true, true)
            .await
            .unwrap();
        let issued = auth.login(email, &password, "unlink").await.unwrap();
        let actor = auth.authenticate_token(&issued.token).await.unwrap();
        let other = auth
            .login(foreign_email, &password, "unlink")
            .await
            .unwrap();
        let other_actor = auth.authenticate_token(&other.token).await.unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            issued.cookie.split(';').next().unwrap().parse().unwrap(),
        );
        let mut foreign_headers = HeaderMap::new();
        foreign_headers.insert(
            axum::http::header::COOKIE,
            other.cookie.split(';').next().unwrap().parse().unwrap(),
        );
        let issuer = "https://issuer.example.test";
        let first = seed_id(db, owner.id, issuer, "remove").await.unwrap();
        let second = seed_id(db, owner.id, issuer, "keep").await.unwrap();
        let foreign_link = seed_id(db, foreign.id, issuer, "foreign").await.unwrap();
        use tower::ServiceExt;
        let router =
            crate::routes::mount(axum::Router::new()).with_state(crate::routes::AppState {
                db: db.clone(),
                auth: Some(auth.clone()),
                mail: None,
            });
        let response = router
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/auth/oidc/links")
                    .header(
                        axum::http::header::COOKIE,
                        headers[axum::http::header::COOKIE].clone(),
                    )
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response.headers()[axum::http::header::CACHE_CONTROL],
            "no-store"
        );
        let body = axum::body::to_bytes(response.into_body(), 65536)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["links"].as_array().unwrap().len(), 2);
        assert!(!body.to_string().contains(&foreign_link.to_string()));
        let response = router
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/auth/oidc/links")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::UNAUTHORIZED);
        for (request_headers, expected) in [(&headers, first), (&foreign_headers, foreign_link)] {
            let response = router
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .uri("/auth/oidc/links")
                        .header(
                            axum::http::header::COOKIE,
                            request_headers[axum::http::header::COOKIE].clone(),
                        )
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap();
            let page: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert!(page["links"]
                .as_array()
                .unwrap()
                .iter()
                .any(|link| link["id"] == expected.to_string()));
            if expected == foreign_link {
                assert_eq!(page["links"].as_array().unwrap().len(), 1);
            }
        }
        let response = router
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/auth/oidc/links?after=invalid")
                    .header(
                        axum::http::header::COOKIE,
                        headers[axum::http::header::COOKIE].clone(),
                    )
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::BAD_REQUEST);
        for (request_headers, expected, excluded) in [
            (&headers, "remove", "foreign"),
            (&foreign_headers, "foreign", "remove"),
        ] {
            let response = router
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .uri("/auth/oidc/identities")
                        .header(
                            axum::http::header::COOKIE,
                            request_headers[axum::http::header::COOKIE].clone(),
                        )
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            assert_eq!(
                response.headers()[axum::http::header::CACHE_CONTROL],
                "no-store"
            );
            assert_eq!(
                response.headers()[axum::http::header::CONTENT_SECURITY_POLICY],
                "default-src 'none'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'"
            );
            let bytes = axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap();
            let html = std::str::from_utf8(&bytes).unwrap();
            assert!(html.contains(expected));
            assert!(!html.contains(excluded));
        }
        let response = router
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/auth/oidc/identities")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::UNAUTHORIZED);
        for (csrf, confirmed) in [("", "yes"), (issued.csrf_token.as_str(), "no")] {
            let form = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("link_id", &first.to_string())
                .append_pair("csrf", csrf)
                .append_pair("password", &password)
                .append_pair("confirmed", confirmed)
                .finish();
            let response = router
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .method(Method::POST)
                        .uri("/auth/oidc/identities/unlink")
                        .header(
                            axum::http::header::COOKIE,
                            headers[axum::http::header::COOKIE].clone(),
                        )
                        .header(
                            axum::http::header::CONTENT_TYPE,
                            "application/x-www-form-urlencoded",
                        )
                        .body(axum::body::Body::from(form))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert!(response.status().is_client_error());
        }
        let links = list_owned(&auth, &headers, &Method::GET, None)
            .await
            .unwrap();
        assert_eq!(links.len(), 2);
        assert!(links
            .iter()
            .any(|link| link.id == first && link.issuer == issuer && link.subject == "remove"));
        assert!(links.iter().any(|link| link.id == second));
        assert!(links.iter().all(|link| link.id != foreign_link));
        let next = list_owned(&auth, &headers, &Method::GET, Some(links[0].id))
            .await
            .unwrap();
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].id, links[1].id);
        assert!(list_owned(&auth, &headers, &Method::GET, Some(links[1].id))
            .await
            .unwrap()
            .is_empty());
        assert!(list_owned(&auth, &HeaderMap::new(), &Method::GET, None)
            .await
            .is_err());
        assert!(list_owned(&auth, &headers, &Method::POST, None)
            .await
            .is_err());
        let html_link = seed_id(db, owner.id, issuer, "html-remove").await.unwrap();
        for (link_id, expected_success) in [(foreign_link, false), (html_link, true)] {
            let form = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("link_id", &link_id.to_string())
                .append_pair("csrf", &issued.csrf_token)
                .append_pair("password", &password)
                .append_pair("confirmed", "yes")
                .finish();
            let response = router
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .method(Method::POST)
                        .uri("/auth/oidc/identities/unlink")
                        .header(
                            axum::http::header::COOKIE,
                            headers[axum::http::header::COOKIE].clone(),
                        )
                        .header(
                            axum::http::header::CONTENT_TYPE,
                            "application/x-www-form-urlencoded",
                        )
                        .body(axum::body::Body::from(form))
                        .unwrap(),
                )
                .await
                .unwrap();
            if expected_success {
                assert_eq!(response.status(), axum::http::StatusCode::SEE_OTHER);
                assert_eq!(
                    response.headers()[axum::http::header::LOCATION],
                    "/auth/oidc/identities"
                );
            } else {
                assert!(response.status().is_client_error());
            }
            assert_eq!(
                response.headers()[axum::http::header::CACHE_CONTROL],
                "no-store"
            );
        }
        assert!(resolve(db, &claims(issuer, "html-remove")).await.is_err());
        assert_eq!(
            resolve(db, &claims(issuer, "foreign")).await.unwrap(),
            foreign.id
        );
        let proof = auth.reauthenticate(&actor, &password, None).await.unwrap();
        for (request_headers, method, csrf, confirmed) in [
            (&headers, &Method::GET, issued.csrf_token.as_str(), true),
            (&headers, &Method::POST, "", true),
            (&headers, &Method::POST, issued.csrf_token.as_str(), false),
            (
                &foreign_headers,
                &Method::POST,
                other.csrf_token.as_str(),
                true,
            ),
        ] {
            let denied = unlink(
                &auth,
                request_headers,
                method,
                UnlinkConfirmation {
                    link_id: first,
                    csrf,
                    proof: &proof.proof,
                    confirmed,
                },
            )
            .await;
            assert!(denied.is_err());
        }
        let foreign_proof = auth
            .reauthenticate(&other_actor, &password, None)
            .await
            .unwrap();
        let denied = unlink(
            &auth,
            &foreign_headers,
            &Method::POST,
            UnlinkConfirmation {
                link_id: first,
                csrf: &other.csrf_token,
                proof: &foreign_proof.proof,
                confirmed: true,
            },
        )
        .await;
        assert!(denied.is_err());
        assert_eq!(
            resolve(db, &claims(issuer, "remove")).await.unwrap(),
            owner.id
        );
        let proof = auth.reauthenticate(&actor, &password, None).await.unwrap();
        for csrf in ["", issued.csrf_token.as_str()] {
            let response = router
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .method(Method::POST)
                        .uri("/auth/oidc/unlink")
                        .header(
                            axum::http::header::COOKIE,
                            headers[axum::http::header::COOKIE].clone(),
                        )
                        .header(crate::service::csrf_header_name(), csrf)
                        .header(axum::http::header::CONTENT_TYPE, "application/json")
                        .body(axum::body::Body::from(
                            serde_json::json!({
                                "link_id": first,
                                "proof": proof.proof,
                                "confirmed": true
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                if csrf.is_empty() {
                    axum::http::StatusCode::FORBIDDEN
                } else {
                    axum::http::StatusCode::NO_CONTENT
                }
            );
        }
        assert!(resolve(db, &claims(issuer, "remove")).await.is_err());
        let replay = unlink(
            &auth,
            &headers,
            &Method::POST,
            UnlinkConfirmation {
                link_id: second,
                csrf: &issued.csrf_token,
                proof: &proof.proof,
                confirmed: true,
            },
        )
        .await;
        assert!(replay.is_err());
        assert_eq!(
            resolve(db, &claims(issuer, "keep")).await.unwrap(),
            owner.id
        );
        assert_eq!(
            resolve(db, &claims(issuer, "foreign")).await.unwrap(),
            foreign.id
        );
        let local = auth.authenticate_token(&issued.token).await.unwrap();
        assert_eq!(local.email, email);
        assert!(!local.is_staff);
        assert!(!local.is_superuser);

        // Model the database boundary after a formerly valid proof: a broken
        // or missing password must never allow removing the final identity.
        let backend = db.get_database_backend();
        db.execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_users SET password_hash=$1 WHERE id=$2",
            ["".to_owned().into(), uuid_value(backend, owner.id)],
        ))
        .await
        .unwrap();
        let third = seed_id(db, owner.id, issuer, "another").await.unwrap();
        let deadline = unix_now().unwrap() + 300;
        let idle = auth.config.idle_timeout_secs;
        let (left, right) = tokio::join!(
            unlink_bound(db, &actor, second, deadline, idle),
            unlink_bound(db, &actor, third, deadline, idle),
        );
        assert_ne!(left.is_ok(), right.is_ok());
        let last = if left.is_ok() { third } else { second };
        assert!(unlink_bound(db, &actor, last, deadline, idle)
            .await
            .is_err());
        assert!(unlink_bound(db, &actor, foreign_link, deadline, idle)
            .await
            .is_err());
        assert_eq!(
            resolve(db, &claims(issuer, "foreign")).await.unwrap(),
            foreign.id
        );
        let current = crate::store::find_user_by_id(db, owner.id)
            .await
            .unwrap()
            .unwrap();
        assert!(current.is_active);
        assert_eq!(current.email, email);
        assert!(auth.authenticate_token(&issued.token).await.is_ok());

        // Restore a valid local password, then the final link can be removed.
        db.execute(Statement::from_sql_and_values(
            backend,
            "UPDATE _fexu_users SET password_hash=$1 WHERE id=$2",
            [
                crate::password::hash_password(&password).unwrap().into(),
                uuid_value(backend, owner.id),
            ],
        ))
        .await
        .unwrap();
        assert!(unlink_bound(db, &actor, last, unix_now().unwrap(), idle)
            .await
            .is_err());
        unlink_bound(db, &actor, last, deadline, idle)
            .await
            .unwrap();
        assert!(resolve(db, &claims(issuer, "keep")).await.is_err());
        assert!(resolve(db, &claims(issuer, "another")).await.is_err());
        assert!(auth.login(email, &password, "unlink").await.is_ok());

        let stale = seed_id(db, owner.id, issuer, "stale").await.unwrap();
        auth.logout(Some(&issued.token)).await.unwrap();
        assert!(list_owned(&auth, &headers, &Method::GET, None)
            .await
            .is_err());
        assert!(unlink_bound(db, &actor, stale, deadline, idle)
            .await
            .is_err());
        assert_eq!(
            resolve(db, &claims(issuer, "stale")).await.unwrap(),
            owner.id
        );
    }

    #[tokio::test]
    async fn sqlite_oidc_link_store() {
        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        contract(&db).await;
        unlink_contract(&db).await;
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL"]
    async fn postgres_oidc_link_store() {
        let url = std::env::var("DATABASE_URL").unwrap();
        let fixture = fexu_db::DisposablePostgres::create(&url).await.unwrap();
        let db = fexu_db::connect(fixture.url()).await.unwrap();
        contract(&db).await;
        unlink_contract(&db).await;
        db.close().await.unwrap();
        fixture.drop_database().await.unwrap();
    }
}

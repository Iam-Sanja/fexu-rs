//! Lightweight responses for application views. Authentication stays in the existing service.

use crate::pages::{application_view_locale, message, Site};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use fexu_auth::{AuthService, AuthUser, ObjectPolicy};
use fexu_core::localize_detail;
use fexu_middleware::RequestId;
use tera::Context;

pub use crate::crud::{
    page_links, page_window, pagination_href, render_notice, require_scope, scoped_get,
    scoped_list, CrudError, PageLinks, PageQuery,
};
pub use crate::flash::{
    create_flash_table, push_flash, render_flashes, take_flashes, FlashLevel, FlashMessage,
};
pub use crate::generic::{
    crud_urls, crud_urls_for, crud_urls_with, CrudPart, HtmlResource, KeepRecord, RecordStamp,
};
pub use crate::seo::{canonical_url, conditional_response, robots_txt, sitemap_xml, CachePolicy};

#[derive(Debug)]
pub struct ViewError {
    pub status: StatusCode,
    pub code: &'static str,
    pub detail: String,
}

impl ViewError {
    pub fn new(status: StatusCode, code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            status,
            code,
            detail: detail.into(),
        }
    }
}

impl IntoResponse for ViewError {
    fn into_response(self) -> Response {
        respond(
            None,
            &HeaderMap::new(),
            None,
            self.status,
            self.code,
            &self.detail,
            false,
        )
    }
}

pub fn render(site: &Site, name: &str, context: &Context, debug: bool) -> Response {
    match site.render(name, context) {
        Ok(body) => Html(body).into_response(),
        Err(_error) => {
            let show_details = debug;
            tracing::warn!(
                show_details,
                code = "view.template",
                "template rendering failed"
            );
            respond(
                Some(site),
                &HeaderMap::new(),
                None,
                StatusCode::INTERNAL_SERVER_ERROR,
                "view.template",
                "Internal server error",
                false,
            )
        }
    }
}

pub fn json(value: &serde_json::Value) -> Response {
    Json(value).into_response()
}

/// Stores one session flash and answers 303, only when `target` is already a local path.
///
/// A rejected target or a rejected message does not write a row and does not set `Location`.
pub async fn redirect_with_flash(
    db: &fexu_db::driver::DatabaseConnection,
    session_id: uuid::Uuid,
    level: crate::flash::FlashLevel,
    text: &str,
    target: &str,
) -> Result<Response, ViewError> {
    let Some(target) = normalized_local(target) else {
        return Err(redirect_rejected());
    };
    if let Err(error) = crate::flash::push_flash(db, session_id, level, text).await {
        let status = if matches!(error, fexu_core::FexuError::Validation(_)) {
            StatusCode::UNPROCESSABLE_ENTITY
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        tracing::warn!(error = %error, "flash redirect was not stored");
        return Err(ViewError::new(
            status,
            "view.flash",
            "Die Meldung konnte nicht gespeichert werden.",
        ));
    }
    redirect_to(&target)
}

pub fn redirect_to(target: &str) -> Result<Response, ViewError> {
    let Some(target) = normalized_local(target) else {
        return Err(redirect_rejected());
    };
    Ok(Redirect::to(&target).into_response())
}

/// Redirects to `next` only when it stays under one allowed local prefix.
///
/// An empty `next` uses `fallback`. The prefix `/` allows any already-local path.
/// Schemes, protocol-relative paths, backslashes and encoded `.`, `/` or `\` are rejected,
/// including when those separators are encoded more than once.
pub fn redirect_next(
    next: Option<&str>,
    fallback: &str,
    allowed_prefixes: &[&str],
) -> Result<Response, ViewError> {
    let Some(fallback) = normalized_local(fallback) else {
        return Err(redirect_rejected());
    };
    let target = match next.map(str::trim).filter(|value| !value.is_empty()) {
        None => fallback,
        Some(value) => {
            let local = normalized_local(value).ok_or_else(redirect_rejected)?;
            if !allowed_prefixes
                .iter()
                .any(|prefix| prefix_match(&local, prefix))
            {
                return Err(redirect_rejected());
            }
            local
        }
    };
    redirect_to(&target)
}

fn redirect_rejected() -> ViewError {
    ViewError::new(
        StatusCode::BAD_REQUEST,
        "view.redirect",
        "Redirects must point to a local path.",
    )
}

pub fn fail(
    headers: &HeaderMap,
    request_id: Option<&RequestId>,
    status: StatusCode,
    code: &'static str,
    detail: &str,
    debug: bool,
) -> Response {
    fail_in(None, headers, request_id, status, code, detail, debug)
}

pub fn fail_in(
    site: Option<&Site>,
    headers: &HeaderMap,
    request_id: Option<&RequestId>,
    status: StatusCode,
    code: &'static str,
    detail: &str,
    debug: bool,
) -> Response {
    respond(site, headers, request_id, status, code, detail, debug)
}

pub async fn require_mutation(
    auth: Option<&AuthService>,
    headers: &HeaderMap,
    token: &str,
) -> Result<AuthUser, ViewError> {
    let Some(auth) = auth else {
        return Err(ViewError::new(
            StatusCode::UNAUTHORIZED,
            "auth.not_configured",
            "authentication is not configured",
        ));
    };
    auth.authenticate_csrf(headers, &axum::http::Method::POST, token)
        .await
        .map_err(from_auth)
}

pub async fn require_user(
    auth: Option<&AuthService>,
    headers: &HeaderMap,
) -> Result<AuthUser, ViewError> {
    let Some(auth) = auth else {
        return Err(ViewError::new(
            StatusCode::UNAUTHORIZED,
            "auth.not_configured",
            "authentication is not configured",
        ));
    };
    auth.authenticate(headers, &axum::http::Method::GET)
        .await
        .map_err(from_auth)
}

pub async fn require_staff(
    auth: Option<&AuthService>,
    headers: &HeaderMap,
) -> Result<AuthUser, ViewError> {
    let user = require_user(auth, headers).await?;
    if user.is_active && user.is_staff {
        Ok(user)
    } else {
        Err(ViewError::new(
            StatusCode::FORBIDDEN,
            "auth.forbidden",
            "Access denied",
        ))
    }
}

pub async fn require_permission(
    auth: Option<&AuthService>,
    headers: &HeaderMap,
    permission: &str,
) -> Result<AuthUser, ViewError> {
    let Some(auth) = auth else {
        return Err(ViewError::new(
            StatusCode::UNAUTHORIZED,
            "auth.not_configured",
            "authentication is not configured",
        ));
    };
    let user = require_user(Some(auth), headers).await?;
    match auth.holds(&user, permission).await {
        Ok(true) => Ok(user),
        Ok(false) => Err(ViewError::new(
            StatusCode::FORBIDDEN,
            "auth.forbidden",
            "Access denied",
        )),
        Err(_) => Err(ViewError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server.error",
            "Internal server error",
        )),
    }
}

pub fn require_object_read<T, P>(user: &AuthUser, object: &T) -> Result<(), ViewError>
where
    P: ObjectPolicy<T>,
{
    if P::can_read(user, object) {
        Ok(())
    } else {
        Err(ViewError::new(
            StatusCode::FORBIDDEN,
            "auth.forbidden",
            "Access denied",
        ))
    }
}

pub fn form_fields(body: &str) -> Result<Vec<(String, String)>, ViewError> {
    if body.len() > 8 * 1024 {
        return Err(ViewError::new(
            StatusCode::BAD_REQUEST,
            "request.rejected",
            "Request rejected",
        ));
    }
    let mut fields = Vec::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let Some((key, value)) = pair.split_once('=') else {
            return Err(ViewError::new(
                StatusCode::BAD_REQUEST,
                "request.rejected",
                "Request rejected",
            ));
        };
        fields.push((decode(key), decode(value)));
    }
    Ok(fields)
}

pub fn validation(headers: &HeaderMap, field: &str, detail: &str) -> Response {
    let body = format!("field:{field}: {detail}");
    respond(
        None,
        headers,
        None,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation.field",
        &body,
        false,
    )
}

fn respond(
    site: Option<&Site>,
    headers: &HeaderMap,
    request_id: Option<&RequestId>,
    status: StatusCode,
    code: &'static str,
    detail: &str,
    debug: bool,
) -> Response {
    let public_detail = public_detail(status, detail, debug);
    let id = request_id.map(|value| value.0.as_str()).unwrap_or("");
    tracing::warn!(
        request_id = %id,
        code,
        status = status.as_u16(),
        "view response"
    );
    if wants_html(headers) {
        let locale = application_view_locale(headers);
        let title = message(locale, status_key(status));
        let shown = localize_detail(locale, &public_detail);
        let body = site
            .and_then(|site| {
                crate::pages::render_status_template(
                    site,
                    template_name(status),
                    locale,
                    title,
                    &shown,
                    status.as_u16(),
                )
            })
            .or_else(|| {
                crate::pages::render_installed_status(
                    template_name(status),
                    locale,
                    title,
                    &shown,
                    status.as_u16(),
                )
            })
            .unwrap_or_else(|| {
                format!(
                    "<!DOCTYPE html><html lang=\"{locale}\"><head><meta charset=\"utf-8\"><title>{}</title></head><body><h1>{}</h1><p>{}</p></body></html>",
                    escape(title),
                    escape(title),
                    escape(&shown)
                )
            });
        (status, Html(body)).into_response()
    } else {
        crate::problem_http(status, status_title(status), &public_detail)
    }
}

fn public_detail(status: StatusCode, detail: &str, debug: bool) -> String {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("password")
        || lower.contains("secret")
        || lower.contains("token")
        || lower.contains("stack backtrace")
    {
        return "Request rejected".to_owned();
    }
    if status == StatusCode::INTERNAL_SERVER_ERROR && !debug {
        return "Internal server error".to_owned();
    }
    detail.to_owned()
}

fn wants_html(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("text/html") && !value.contains("application/json"))
}

fn template_name(status: StatusCode) -> &'static str {
    match status.as_u16() {
        400 => "errors/400.html",
        401 => "errors/401.html",
        403 => "errors/403.html",
        404 => "errors/404.html",
        405 => "errors/405.html",
        409 => "errors/409.html",
        422 => "errors/422.html",
        _ => "errors/500.html",
    }
}

fn status_key(status: StatusCode) -> &'static str {
    match status.as_u16() {
        400 => "bad_request",
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not_found",
        405 => "method_not_allowed",
        409 => "conflict",
        422 => "validation",
        _ => "server_error",
    }
}

fn status_title(status: StatusCode) -> &'static str {
    match status.as_u16() {
        400 => "Bad request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not found",
        405 => "Method not allowed",
        409 => "Conflict",
        422 => "Validation failed",
        _ => "Internal server error",
    }
}

pub(crate) fn from_auth(error: fexu_auth::AuthError) -> ViewError {
    let (status, code, detail) = match error {
        fexu_auth::AuthError::Unauthenticated => (
            StatusCode::UNAUTHORIZED,
            "auth.required",
            "Authentication required",
        ),
        fexu_auth::AuthError::Forbidden => {
            (StatusCode::FORBIDDEN, "auth.forbidden", "Access denied")
        }
        fexu_auth::AuthError::CsrfRejected => (
            StatusCode::FORBIDDEN,
            "auth.csrf",
            "csrf token is missing or invalid",
        ),
        fexu_auth::AuthError::OriginRejected => (
            StatusCode::FORBIDDEN,
            "auth.origin",
            "origin is not allowed",
        ),
        _ => (
            StatusCode::UNAUTHORIZED,
            "auth.required",
            "Authentication required",
        ),
    };
    ViewError::new(status, code, detail)
}

pub(crate) fn normalized_path(target: &str) -> Option<String> {
    normalized_local(target)
}

fn normalized_local(target: &str) -> Option<String> {
    if target.len() > 512
        || target
            .chars()
            .any(|char| char.is_control() || char.is_whitespace())
    {
        return None;
    }
    if nested_separator(target) {
        return None;
    }
    let decoded = strict_decode(target)?;
    if is_local_path(&decoded) {
        Some(decoded)
    } else {
        None
    }
}

/// Rejects encoded `.`, `/` and `\` at every nesting depth without turning them into a path.
fn nested_separator(value: &str) -> bool {
    let mut current = value.to_owned();
    for _ in 0..4 {
        if encoded_separator(&current) {
            return true;
        }
        if !current.as_bytes().contains(&b'%') {
            return false;
        }
        let Some(decoded) = strict_decode(&current) else {
            return true;
        };
        if decoded == current {
            return false;
        }
        current = decoded;
    }
    true
}

fn encoded_separator(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index + 2 < bytes.len() {
        if bytes[index] == b'%' {
            let hex = &bytes[index + 1..index + 3];
            if hex.eq_ignore_ascii_case(b"2e")
                || hex.eq_ignore_ascii_case(b"2f")
                || hex.eq_ignore_ascii_case(b"5c")
            {
                return true;
            }
        }
        index += 1;
    }
    false
}

fn is_local_path(target: &str) -> bool {
    target.starts_with('/')
        && !target.starts_with("//")
        && !target.contains("://")
        && !target.contains('\\')
        && !target.contains("..")
        && !target.contains('@')
        && !target.chars().any(|char| {
            char.is_control()
                || char.is_whitespace()
                || matches!(char, '"' | '\'' | '<' | '>' | '&')
        })
        && target.len() <= 512
}

fn prefix_match(path: &str, prefix: &str) -> bool {
    if prefix == "/" {
        return is_local_path(path);
    }
    let Some(prefix) = normalized_local(prefix) else {
        return false;
    };
    path == prefix || path.starts_with(&format!("{prefix}/"))
}

fn strict_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut output = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok()?;
            let byte = u8::from_str_radix(hex, 16).ok()?;
            if byte == 0 || byte == b'\\' || byte.is_ascii_control() {
                return None;
            }
            output.push(byte);
            index += 3;
            continue;
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(output).ok()
}

fn decode(value: &str) -> String {
    let value = value.replace('+', " ");
    percent_decode(&value)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(
                std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or(""),
                16,
            ) {
                output.push(byte);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::{
        fail, fail_in, form_fields, redirect_next, redirect_to, require_mutation, require_staff,
        validation,
    };
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use fexu_middleware::{apply, Standard};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn mutation_without_auth_stays_unauthorized() {
        let headers = axum::http::HeaderMap::new();
        let error = require_mutation(None, &headers, "token").await.unwrap_err();
        assert_eq!(error.status, StatusCode::UNAUTHORIZED);
        assert_eq!(error.code, "auth.not_configured");
    }

    #[test]
    fn redirect_rejects_external_targets() {
        assert!(redirect_to("/home").is_ok());
        assert!(redirect_to("https://example.invalid").is_err());
        assert!(redirect_to("//example.invalid").is_err());
        assert!(redirect_to("/%2e%2e/secret").is_err());
        assert!(redirect_to("/%2f%2fevil.example").is_err());
        assert!(redirect_to("/\\evil.example").is_err());
        assert!(redirect_to("/board/%255csecret").is_err());
        assert!(redirect_to("/%252f%252fevil.example").is_err());
        assert!(redirect_to("/board/%25252e%25252e/secret").is_err());
        let doubled = redirect_next(
            Some("/board/%252e%252e/secret"),
            "/board/items",
            &["/board"],
        );
        assert_eq!(doubled.unwrap_err().code, "view.redirect");
        assert!(redirect_next(Some("/boardevil"), "/board/items", &["/board"]).is_err());
        assert!(redirect_next(Some("/board"), "/board/items", &["/board"]).is_ok());
        let allowed = redirect_next(Some("/board/items/1"), "/board/items", &["/board"]).unwrap();
        assert_eq!(
            allowed.headers().get("location").unwrap().to_str().unwrap(),
            "/board/items/1"
        );
        assert!(redirect_next(Some("/board-evil"), "/board/items", &["/board"]).is_err());
        assert!(redirect_next(Some("https://evil.example"), "/board/items", &["/board"]).is_err());
        assert!(redirect_next(Some("//evil.example"), "/board/items", &["/"]).is_err());
        let fallback = redirect_next(None, "/board/items", &["/board"]).unwrap();
        assert_eq!(
            fallback
                .headers()
                .get("location")
                .unwrap()
                .to_str()
                .unwrap(),
            "/board/items"
        );
    }

    #[tokio::test]
    async fn responses_keep_problem_json_and_escape_html() {
        let headers = axum::http::HeaderMap::new();
        let mut html_headers = axum::http::HeaderMap::new();
        html_headers.insert("accept", "text/html".parse().unwrap());
        let (response, page, hidden) = {
            let _site = crate::pages::ERROR_SITE_TESTS.lock().unwrap();
            let response = validation(&headers, "name", "<script>");
            let page = fail(
                &html_headers,
                None,
                StatusCode::NOT_FOUND,
                "resource.not_found",
                "<script>",
                false,
            );
            let hidden = fail(
                &headers,
                None,
                StatusCode::INTERNAL_SERVER_ERROR,
                "server.error",
                "password=super-secret-value",
                true,
            );
            (response, page, hidden)
        };
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(body.contains("validation.field"));
        let bytes = page.into_body().collect().await.unwrap().to_bytes();
        let page = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(page.contains("&lt;script&gt;"));
        assert!(!page.contains("<script>"));
        let bytes = hidden.into_body().collect().await.unwrap().to_bytes();
        let hidden = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(!hidden.contains("super-secret-value"));
    }

    #[tokio::test]
    async fn html_errors_use_weighted_browser_languages() {
        let site = crate::pages::Site::from_named(
            &[(
                "errors/404.html".to_owned(),
                "<html lang=\"{{ locale }}\"><title>{{ title }}</title></html>".to_owned(),
            )],
            &crate::urls::RouteMap::default(),
        )
        .unwrap();
        for (language, expected) in [
            ("en;q=0, de-DE;q=0.7", "de"),
            ("de;q=0.2, en-GB;q=0.9", "en"),
            ("fr-FR", "de"),
        ] {
            let mut headers = axum::http::HeaderMap::new();
            headers.insert("accept", "text/html".parse().unwrap());
            headers.insert("accept-language", language.parse().unwrap());
            let response = fail_in(
                Some(&site),
                &headers,
                None,
                StatusCode::NOT_FOUND,
                "resource.not_found",
                "Not found",
                false,
            );
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let html = std::str::from_utf8(&bytes).unwrap();
            assert!(
                html.contains(&format!("<html lang=\"{expected}\">")),
                "{html}"
            );
        }
    }

    #[tokio::test]
    async fn staff_route_and_request_id_stay_closed() {
        assert!(require_staff(None, &axum::http::HeaderMap::new())
            .await
            .is_err());
        let app = apply(
            axum::Router::new().route(
                "/closed",
                axum::routing::get(|| async { StatusCode::FORBIDDEN }),
            ),
            Standard::default(),
        );
        let response = app
            .oneshot(Request::get("/closed").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(response.headers().get("x-request-id").is_some());
        assert!(form_fields("name=Ada")
            .unwrap()
            .iter()
            .any(|field| field.0 == "name"));
    }

    #[tokio::test]
    async fn custom_error_templates_hide_internal_details() {
        use axum::http::header::CONTENT_TYPE;
        let site = crate::pages::Site::from_named(
            &[
                (
                    "errors/422.html".to_owned(),
                    "<p>{{ status }} {{ detail }}</p>".to_owned(),
                ),
                (
                    "errors/500.html".to_owned(),
                    "<p>custom-down {{ detail }}</p>".to_owned(),
                ),
            ],
            &crate::urls::RouteMap::default(),
        )
        .unwrap();
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("accept", "text/html".parse().unwrap());
        let page = fail_in(
            Some(&site),
            &headers,
            None,
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation.field",
            "field:title: validation.required",
            false,
        );
        assert_eq!(page.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = String::from_utf8(
            page.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(body.contains("422"), "{body}");
        assert!(
            body.contains("required") || body.contains("erforderlich"),
            "{body}"
        );
        assert!(!body.contains("SELECT"), "{body}");
        let hidden = fail_in(
            Some(&site),
            &headers,
            None,
            StatusCode::INTERNAL_SERVER_ERROR,
            "server.error",
            "SELECT id FROM notes; stack backtrace",
            false,
        );
        assert_eq!(hidden.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let hidden_body = String::from_utf8(
            hidden
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(hidden_body.contains("custom-down"), "{hidden_body}");
        assert!(!hidden_body.contains("SELECT"), "{hidden_body}");
        assert!(!hidden_body.to_ascii_lowercase().contains("stack backtrace"));
        let json_headers = axum::http::HeaderMap::new();
        let api = fail_in(
            Some(&site),
            &json_headers,
            None,
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation.field",
            "field:title: validation.required",
            false,
        );
        assert_eq!(api.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(api
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .contains("application/problem+json"));
    }

    #[tokio::test]
    async fn fail_renders_the_installed_project_template() {
        use axum::http::header::CONTENT_TYPE;
        let site = crate::pages::Site::from_named(
            &[
                (
                    "errors/404.html".to_owned(),
                    "<p>PROJECT-404 {{ not_found }} {{ app_name }}</p>".to_owned(),
                ),
                (
                    "errors/500.html".to_owned(),
                    "<p>PROJECT-500 {{ detail }}</p>".to_owned(),
                ),
            ],
            &crate::urls::RouteMap::default(),
        )
        .unwrap();
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("accept", "text/html".parse().unwrap());
        headers.insert("accept-language", "de".parse().unwrap());
        let (page, hidden, api, fallback) = {
            let _site = crate::pages::ERROR_SITE_TESTS.lock().unwrap();
            let _guard = crate::pages::install_error_site(
                std::sync::Arc::new(site),
                crate::pages::ErrorLabels {
                    app_name: "TestShop".into(),
                    project_name: "TestShop".into(),
                    site_title: "TestShop".into(),
                    primary_color: "#112233".into(),
                    admin: false,
                    debug: false,
                },
            );
            (
                fail(
                    &headers,
                    None,
                    StatusCode::NOT_FOUND,
                    "resource.missing",
                    "gone",
                    false,
                ),
                fail(
                    &headers,
                    None,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "server.error",
                    "SELECT id FROM notes",
                    false,
                ),
                fail(
                    &axum::http::HeaderMap::new(),
                    None,
                    StatusCode::NOT_FOUND,
                    "resource.missing",
                    "gone",
                    false,
                ),
                fail(
                    &headers,
                    None,
                    StatusCode::FORBIDDEN,
                    "auth.forbidden",
                    "no",
                    false,
                ),
            )
        };
        let body = String::from_utf8(
            page.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(body.contains("PROJECT-404"), "{body}");
        assert!(body.contains("Diese Seite existiert nicht."), "{body}");
        assert!(body.contains("TestShop"), "{body}");
        let hidden_body = String::from_utf8(
            hidden
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(hidden_body.contains("PROJECT-500"), "{hidden_body}");
        assert!(
            hidden_body.contains("Internal server error"),
            "{hidden_body}"
        );
        assert!(!hidden_body.contains("SELECT"), "{hidden_body}");
        assert!(api
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .contains("application/problem+json"));
        let api_body =
            String::from_utf8(api.into_body().collect().await.unwrap().to_bytes().to_vec())
                .unwrap();
        assert!(!api_body.contains("PROJECT-404"), "{api_body}");
        let fallback_body = String::from_utf8(
            fallback
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(fallback_body.contains("<h1>"), "{fallback_body}");
        assert!(!fallback_body.contains("PROJECT-404"), "{fallback_body}");
    }

    #[tokio::test]
    async fn flash_redirect_stays_local_and_is_consumed_once() {
        use super::redirect_with_flash;
        use crate::flash::{create_flash_table, render_flashes, take_flashes, FlashLevel};

        let db = fexu_db::connect("sqlite::memory:").await.unwrap();
        create_flash_table(&db).await.unwrap();
        let session = uuid::Uuid::new_v4();
        let other = uuid::Uuid::new_v4();
        crate::flash::push_flash(&db, other, FlashLevel::Error, "other")
            .await
            .unwrap();

        let rejected = redirect_with_flash(
            &db,
            session,
            FlashLevel::Success,
            "saved",
            "https://evil.example/board",
        )
        .await
        .unwrap_err();
        assert_eq!(rejected.status, StatusCode::BAD_REQUEST);
        assert!(take_flashes(&db, session).await.unwrap().is_empty());

        for target in ["//evil.example", "/%2e%2e/secret", "/board/%255csecret"] {
            assert!(
                redirect_with_flash(&db, session, FlashLevel::Info, "saved", target)
                    .await
                    .is_err(),
                "{target}"
            );
        }
        assert!(take_flashes(&db, session).await.unwrap().is_empty());

        let control =
            redirect_with_flash(&db, session, FlashLevel::Info, "bad\nline", "/board/items")
                .await
                .unwrap_err();
        assert_eq!(control.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(take_flashes(&db, session).await.unwrap().is_empty());

        let missing = fexu_db::connect("sqlite::memory:").await.unwrap();
        let unavailable = redirect_with_flash(
            &missing,
            session,
            FlashLevel::Success,
            "saved",
            "/board/items",
        )
        .await
        .unwrap_err();
        assert_eq!(unavailable.status, StatusCode::INTERNAL_SERVER_ERROR);

        let response = redirect_with_flash(
            &db,
            session,
            FlashLevel::Warning,
            "<b>saved</b>",
            "/board/items?page=2",
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::LOCATION)
                .and_then(|value| value.to_str().ok()),
            Some("/board/items?page=2")
        );
        let taken = take_flashes(&db, session).await.unwrap();
        assert_eq!(taken.len(), 1);
        let html = render_flashes(&taken);
        assert!(html.contains("&lt;b&gt;saved&lt;/b&gt;"), "{html}");
        assert!(!html.contains("<b>"), "{html}");
        assert!(take_flashes(&db, session).await.unwrap().is_empty());
        let remaining = take_flashes(&db, other).await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].text, "other");
    }
}

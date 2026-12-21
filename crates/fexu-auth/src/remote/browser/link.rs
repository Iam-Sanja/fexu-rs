//! Keep the identity server-side until its owner explicitly approves the link.

use super::*;
use crate::remote::authorization::LinkCredentials;
use crate::remote::provider::LinkConfirmation;
use crate::{AuthUser, BrowserActor};

const CREDENTIALS: &str = "<label>Local password \
    <input type=password name=password autocomplete=current-password required></label>\
    <label>New authenticator or recovery code (if enabled) \
    <input name=code autocomplete=one-time-code></label>\
    <label><input type=checkbox name=confirmed value=yes required> I agree</label>";

pub(super) fn prompt(csrf: &str) -> Response {
    page(
        "Link an identity",
        format!(
            "<p>Verify your account to start. You will review the identity before linking.</p>\
             <form method=post action=/oidc/link>\
             <input type=hidden name=csrf value=\"{}\">{CREDENTIALS}\
             <button>Start linking</button></form>",
            escape_html(csrf)
        ),
    )
}

#[derive(Deserialize)]
pub(super) struct LinkForm {
    csrf: String,
    password: String,
    code: Option<String>,
    confirmed: Option<String>,
    handle: Option<String>,
}

impl LinkForm {
    async fn owner(&self, auth: &AuthService, headers: &HeaderMap) -> Result<AuthUser, AuthError> {
        if self.confirmed.as_deref() != Some("yes") {
            return Err(AuthError::Forbidden);
        }
        let actor = auth
            .authenticate_browser_form(headers, &Method::POST, &self.csrf)
            .await?;
        let BrowserActor::User(user) = actor else {
            return Err(AuthError::Forbidden);
        };
        let key = format!("oidc-link:{}", user.id);
        if auth.note_attempt(&key, auth.config().login_max_attempts)? {
            return Err(AuthError::RateLimited);
        }
        Ok(user)
    }

    fn factor(&self) -> Option<&str> {
        self.code.as_deref().filter(|value| !value.is_empty())
    }
}

pub(super) async fn start(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Form(form): Form<LinkForm>,
) -> Reply {
    form.owner(&app.auth, &headers).await?;
    let credentials = LinkCredentials {
        password: &form.password,
        second_factor: form.factor(),
        confirmed: true,
    };
    let url = app
        .provider
        .start_link(&app.auth, &headers, &Method::POST, &form.csrf, credentials)
        .await?;
    Ok(Redirect::to(url.as_str()).into_response())
}

fn fields(csrf: &str, handle: &str) -> String {
    format!(
        "<input type=hidden name=csrf value=\"{}\">\
         <input type=hidden name=handle value=\"{}\">",
        escape_html(csrf),
        escape_html(handle)
    )
}

pub(super) async fn callback(app: &App, headers: &HeaderMap, query: &str) -> Reply {
    let handle = app
        .provider
        .callback_link_for_confirmation(&app.auth, headers, &Method::GET, query)
        .await?;
    let csrf = app.auth.csrf_from_request(headers).await?;
    Ok(page(
        "Identity received",
        format!(
            "<form method=post action=/oidc/review>{}\
             <button>Review identity</button></form>",
            fields(&csrf, handle.as_str())
        ),
    ))
}

#[derive(Deserialize)]
pub(super) struct Candidate {
    csrf: String,
    handle: String,
}

pub(super) async fn review(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Form(form): Form<Candidate>,
) -> Reply {
    let identity = app
        .provider
        .preview_staged_link(&app.auth, &headers, &Method::POST, &form.csrf, &form.handle)
        .await?;
    let fields = fields(&form.csrf, &form.handle);
    Ok(page(
        "Review identity",
        format!(
            "<p>Issuer <bdi>{}</bdi></p><p>Subject <bdi>{}</bdi></p>\
             <p>Only link an identity you control. Verify your local account again.</p>\
             <form method=post action=/oidc/confirm>{fields}{CREDENTIALS}\
             <button>Confirm link</button></form>\
             <form method=post action=/oidc/cancel>{fields}<button>Cancel</button></form>",
            escape_html(&identity.issuer),
            escape_html(&identity.subject)
        ),
    ))
}

pub(super) async fn confirm(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Form(form): Form<LinkForm>,
) -> Reply {
    let handle = form.handle.as_deref().ok_or(AuthError::Forbidden)?;
    let owner = form.owner(&app.auth, &headers).await?;
    let grant = app
        .auth
        .reauthenticate(&owner, &form.password, form.factor())
        .await?;
    let confirmation = LinkConfirmation {
        handle,
        csrf: &form.csrf,
        proof: &grant.proof,
        confirmed: true,
    };
    app.provider
        .confirm_staged_link(&app.auth, &headers, &Method::POST, confirmation)
        .await?;
    Ok(Redirect::to("/auth/oidc/identities").into_response())
}

pub(super) async fn cancel(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Form(form): Form<Candidate>,
) -> Reply {
    app.provider
        .cancel_staged_link(&app.auth, &headers, &Method::POST, &form.csrf, &form.handle)
        .await?;
    Ok(Redirect::to("/auth/oidc/identities").into_response())
}

//! Browser client for the existing JSON password, MFA and logout endpoints.

use axum::http::header;
use axum::response::Html;
use axum::routing::get;
use axum::Router;

pub fn pages() -> Router {
    Router::new()
        .route("/", get(home))
        .route("/account.js", get(script))
}

async fn home() -> impl axum::response::IntoResponse {
    let policy = "default-src 'none'; script-src 'self'; connect-src 'self'; \
                  base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
    (
        [
            (header::CONTENT_SECURITY_POLICY, policy),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "origin"),
        ],
        Html(
            r#"<!doctype html><html lang="en"><meta charset="utf-8">
<title>Fexu sign-in</title><h1>Fexu sign-in</h1>
<p role="status"></p>
<section id="local" hidden>
  <form method="post">
    <label>Email <input type="email" name="email" autocomplete="username" required></label>
    <label>Password <input type="password" name="password" autocomplete="current-password" required></label>
    <button>Sign in locally</button>
  </form>
  <a href="/oidc">Sign in with OpenID Connect</a>
</section>
<form id="factor" method="post" hidden>
  <label>Authenticator or recovery code <input name="code" autocomplete="one-time-code" required></label>
  <button>Verify</button>
</form>
<section id="account" hidden>
  <p>Signed in</p>
  <a href="/oidc">Link an identity</a>
  <a href="/auth/oidc/identities">Manage identities</a>
  <button id="logout">Sign out</button>
</section>
<script src="/account.js"></script></html>"#,
        ),
    )
}

async fn script() -> impl axum::response::IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        r#"const local = document.querySelector('#local');
const account = document.querySelector('#account');
const factor = document.querySelector('#factor');
const failure = () => document.querySelector('[role=status]').textContent = 'Request failed';
let challenge;
async function init() {
  const response = await fetch('/auth/csrf', { cache: 'no-store' });
  if (!response.ok) {
    local.hidden = false;
    return;
  }
  const { csrf_token } = await response.json();
  account.hidden = false;
  document.querySelector('#logout').onclick = async () => {
    const result = await fetch('/auth/logout', {
      method: 'POST', headers: { 'x-csrf-token': csrf_token }
    });
    if (result.ok) location.replace('/');
    else failure();
  };
}
async function submit(event) {
  event.preventDefault();
  const form = event.target;
  const body = Object.fromEntries(new FormData(form));
  form.reset();
  if (form === factor) body.challenge = challenge;
  const path = form === factor ? '/auth/mfa/complete' : '/auth/login';
  const response = await fetch(path, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body)
  });
  if (response.ok) return location.replace('/');
  const result = await response.json();
  if (result.code !== 'auth.mfa_required' || !result.challenge) return failure();
  challenge = result.challenge;
  local.hidden = true;
  factor.hidden = false;
}
document.addEventListener('submit', event => submit(event).catch(failure));
init().catch(failure);"#,
    )
}

//! Run against a migrated database with a local account, behind an HTTPS proxy.

#[path = "oidc_login/site.rs"]
mod site;

use axum::Router;
use fexu_auth::{mount, oidc_routes, AppState, AuthConfig, AuthService};
use std::env;
use std::net::SocketAddr;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let settings = AuthConfig::try_from_env()?.with_cookie_namespace("oidcexample")?;
    let db = fexu_db::connect(&env::var("DATABASE_URL")?).await?;
    let auth = AuthService::new(db.clone(), settings);
    let issuer = env::var("OIDC_ISSUER")?;
    let client = env::var("OIDC_CLIENT_ID")?;
    let oidc = oidc_routes(auth.clone(), &issuer, &client).await?;
    let state = AppState {
        db,
        auth: Some(auth),
        mail: None,
    };
    let app = mount(Router::new())
        .with_state(state)
        .merge(oidc)
        .merge(site::pages());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3100").await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

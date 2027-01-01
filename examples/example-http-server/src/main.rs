mod controllers;
mod domain;
mod error;
mod state;

pub use domain::user::CurrentUser;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode, header::AUTHORIZATION};
use domain::permission::Permission;
use uad::auth::{Authorization, Context, HasPermissions, Policy};

/// Demo tokens: `Bearer admin`, `Bearer editor`, `Bearer viewer`.
fn build_authorization() -> Arc<Authorization<CurrentUser, Permission>> {
    let auth = Authorization::new(|headers: HeaderMap| async move {
        let token = headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))?;
        match token {
            "admin" => Some(CurrentUser {
                username: "admin".into(),
                permissions: vec![
                    Permission::UserRead,
                    Permission::UserWrite,
                    Permission::AdminAccess,
                ],
                is_admin: true,
            }),
            "editor" => Some(CurrentUser {
                username: "editor".into(),
                permissions: vec![Permission::UserRead, Permission::UserWrite],
                is_admin: false,
            }),
            "viewer" => Some(CurrentUser {
                username: "viewer".into(),
                permissions: vec![Permission::UserRead],
                is_admin: false,
            }),
            _ => None,
        }
    })
    .default_policy(Policy::require_all())
    .add_policy(
        "admin_only",
        Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin),
    )
    .add_policy(
        "my_policy",
        Policy::new(|ctx: &Context<CurrentUser, Permission>| {
            ctx.user.is_admin
                || (!ctx.permissions.is_empty() && ctx.permissions.iter().all(|p| ctx.user.has(p)))
        })
        .on_forbidden(|_| (StatusCode::FORBIDDEN, "my_policy: yetkiniz yok")),
    )
    .add_policy(
        "any_listed_permission",
        Policy::new(|ctx: &Context<CurrentUser, Permission>| {
            ctx.permissions.iter().any(|p| ctx.user.has(p))
        })
        .on_forbidden(|_| (StatusCode::FORBIDDEN, "listelenen izinlerden biri gerekli")),
    )
    .on_unauthorized(|_| {
        (
            StatusCode::UNAUTHORIZED,
            "giriş yapın (Authorization: Bearer admin|editor|viewer)",
        )
    })
    .on_forbidden(|_| (StatusCode::FORBIDDEN, "yetkiniz yok"));
    Arc::new(auth)
}

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3000);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    let app = uad::routing::build_router(
        Arc::new(state::AppState::new()),
        build_authorization(),
    );

    println!("example server: http://{addr}");
    println!("tokens: Authorization: Bearer admin | editor | viewer");
    println!("routes:");
    for reg in uad::inventory::iter::<uad::routing::RouteRegistrar>() {
        let payload = reg.payload::<state::AppState, Permission>();
        println!(
            "  {:7} {:28} public={} middlewares={:?} requirements={}",
            reg.method,
            reg.path,
            reg.public,
            reg.middlewares,
            payload.requirements.len()
        );
    }

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind failed");
    axum::serve(listener, app).await.expect("serve failed");
}

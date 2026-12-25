mod auth;
mod controllers;
mod domain;
mod error;
mod routing;
mod state;
mod validation_rules;

pub use domain::user::CurrentUser;

use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3000);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    let authorization = auth::build_authorization();
    let app = routing::build_router(authorization);

    println!("example server: http://{addr}");
    println!("tokens: Authorization: Bearer admin | editor | viewer");
    println!("routes:");
    for reg in inventory::iter::<routing::RouteRegistrar>() {
        println!(
            "  {:7} {:28} public={} middlewares={:?} requirements={}",
            reg.method,
            reg.path,
            reg.public,
            reg.middlewares,
            reg.requirements.len()
        );
    }

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind failed");
    axum::serve(listener, app).await.expect("serve failed");
}

#![cfg(feature = "openapi")]
#![allow(dead_code)]

use std::sync::Arc;

include!("support/app.rs");

use uad::routing::{RoutePayload, RouteRegistrar};

async fn dummy_handler() -> &'static str {
    "dummy"
}

fn dummy_router() -> uad::axum::routing::MethodRouter<Arc<state::AppState>> {
    uad::axum::routing::get(dummy_handler)
}

static PAYLOAD: RoutePayload<state::AppState, domain::permission::Permission> = RoutePayload {
    method_router_fn: dummy_router,
    requirements: &[],
};

uad::submit! {
    RouteRegistrar::new("GET", "/registered-without-metadata", &PAYLOAD, &[], true)
}

#[test]
fn from_bundle_rejects_route_registered_without_metadata() {
    let bundle =
        r#"{"info":{"title":"Test","version":"1"},"components":{"schemas":{}},"routes":[]}"#;
    let error = uad::openapi::OpenApi::from_bundle(bundle)
        .expect_err("route without metadata must fail")
        .to_string();
    assert!(
        error.contains("registered without OpenAPI metadata"),
        "{error}"
    );
    assert!(
        error.contains("GET /registered-without-metadata"),
        "{error}"
    );
}

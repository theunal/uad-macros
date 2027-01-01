#![allow(dead_code)]

include!("support/app.rs");

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use domain::permission::Permission;
use routing::{MiddlewareKind, RouteRegistrar};
use tower::ServiceExt;

#[uad_macros::head("/head")]
async fn head_only() -> &'static str {
    "head"
}

#[uad_macros::head("/head-secured")]
#[uad_macros::middleware(auth)]
#[uad_macros::authorize(Permission::UserRead)]
async fn head_secured() -> &'static str {
    "head-secured"
}

// HEAD responses have no body, so the handler cannot be identified by probing
// the response; this suite checks the method and the registration metadata.
#[tokio::test]
async fn head_routes_answer_head_requests() {
    for path in ["/head", "/head-secured"] {
        let req = Request::builder()
            .method(Method::HEAD)
            .uri(path)
            .body(Body::empty())
            .unwrap();
        let res = crate::build_router().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn head_routes_reject_other_methods() {
    for path in ["/head", "/head-secured"] {
        let req = Request::builder()
            .method(Method::GET)
            .uri(path)
            .body(Body::empty())
            .unwrap();
        let res = crate::build_router().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED, "{path}");
    }
}

#[test]
fn head_registrations_carry_middleware_and_permissions() {
    let secured = inventory::iter::<RouteRegistrar>
        .into_iter()
        .find(|reg| reg.path == "/head-secured")
        .expect("/head-secured is not registered");

    assert_eq!(secured.method, "HEAD");
    assert_eq!(secured.middlewares, [MiddlewareKind::Auth]);
    let payload = secured.payload::<crate::state::AppState, Permission>();
    assert_eq!(payload.requirements.len(), 1);
    assert_eq!(payload.requirements[0].policy, None);
    assert_eq!(payload.requirements[0].permissions, [Permission::UserRead]);
    assert!(!secured.public);
}

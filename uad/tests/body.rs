#![allow(dead_code)]

include!("support/app.rs");

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use domain::permission::Permission;
use tower::ServiceExt;

#[derive(uad::serde::Deserialize, uad::serde::Serialize)]
struct CreateUserBody {
    name: String,
}

struct CreateUserValidator;

impl uad::validation::Validator<CreateUserBody> for CreateUserValidator {
    fn check(&self, value: &CreateUserBody) -> Result<(), String> {
        if value.name.is_empty() {
            return Err("name cannot be empty".to_string());
        }
        Ok(())
    }
}

#[derive(uad::serde::Serialize)]
struct UserDto {
    name: String,
}

#[uad_macros::post("/binding-body")]
#[uad_macros::authorize(Permission::UserWrite)]
#[uad_macros::validator(CreateUserValidator, body)]
async fn binding_body(
    #[state] state: state::AppState,
    #[body] body: CreateUserBody,
) -> uad::ApiResult<UserDto> {
    let _ = &state;
    Ok(UserDto { name: body.name })
}

#[derive(Clone)]
struct Config {
    name: &'static str,
}

#[uad_macros::get("/binding-service")]
async fn binding_service(#[service] config: Config) -> String {
    config.name.to_string()
}

fn auth_with(user: Option<CurrentUser>) -> Arc<uad::auth::Authorization<CurrentUser, Permission>> {
    Arc::new(
        uad::auth::Authorization::new(move |_headers: axum::http::HeaderMap| {
            let user = user.clone();
            async move { user }
        })
        .default_policy(uad::auth::Policy::require_all()),
    )
}

#[tokio::test]
async fn body_and_api_result_work_end_to_end() {
    let user = Some(CurrentUser {
        permissions: vec![Permission::UserWrite],
        is_admin: false,
    });
    let app = crate::build_router_with_auth(auth_with(user));

    // Successful JSON round-trip.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/binding-body")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"name":"alice"}"#))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&body[..], br#"{"name":"alice"}"#);

    // Validation failure → 400 Problem Details.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/binding-body")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"name":""}"#))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert!(
        res.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("application/problem+json")
    );
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("name cannot be empty"), "{text}");
}

#[tokio::test]
async fn service_marker_injects_registered_extension() {
    let app = crate::build_router().layer(axum::Extension(Config { name: "hello" }));

    let req = Request::builder()
        .method(Method::GET)
        .uri("/binding-service")
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&body[..], b"hello");
}

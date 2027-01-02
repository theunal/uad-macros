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

#[derive(uad::serde::Deserialize, uad::Validate)]
struct ValidatedBody {
    #[validate(required, max_length = 10)]
    name: String,
    #[validate(range(min = 1, max = 150))]
    age: i32,
}

#[uad_macros::post("/binding-validate")]
#[uad_macros::authorize(Permission::UserWrite)]
async fn binding_validate(
    #[body]
    #[validate]
    body: ValidatedBody,
) -> uad::ApiResult<UserDto> {
    Ok(UserDto { name: body.name })
}

// `#[validate]` also works with an explicit `Result<T, E>` return type.
#[uad_macros::post("/binding-validate-result")]
#[uad_macros::authorize(Permission::UserWrite)]
async fn binding_validate_result(
    #[body]
    #[validate]
    body: ValidatedBody,
) -> Result<uad::axum::Json<UserDto>, uad::ApiError> {
    Ok(uad::axum::Json(UserDto { name: body.name }))
}

#[derive(uad::Validate)]
struct UnicodeName {
    #[validate(max_length = 3)]
    name: String,
}

#[derive(uad::Validate)]
struct Temperature {
    #[validate(range(min = -40, max = 50))]
    celsius: i32,
}

#[derive(uad::Validate)]
struct Cursor<T> {
    #[validate(required)]
    value: Option<T>,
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

#[tokio::test]
async fn derived_validate_rejects_invalid_payload() {
    let user = Some(CurrentUser {
        permissions: vec![Permission::UserWrite],
        is_admin: false,
    });
    let app = crate::build_router_with_auth(auth_with(user));

    // Valid payload.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/binding-validate")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"alice","age":30}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Empty name → 400 with field-level `errors`.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/binding-validate")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"","age":30}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("name is required"), "{text}");
    assert!(text.contains("\"errors\""), "{text}");

    // Out-of-range age → 400.
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/binding-validate")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"alice","age":200}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("age must be between 1 and 150"), "{text}");
}

#[tokio::test]
async fn validate_works_with_explicit_result_return() {
    let user = Some(CurrentUser {
        permissions: vec![Permission::UserWrite],
        is_admin: false,
    });
    let app = crate::build_router_with_auth(auth_with(user));

    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/binding-validate-result")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"","age":30}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("name is required"), "{text}");
}

#[test]
fn max_length_counts_characters_not_bytes() {
    let fits = UnicodeName {
        name: "şşş".to_string(),
    };
    assert!(uad::validation::Validate::validate(&fits).is_ok());

    let too_long = UnicodeName {
        name: "şşşş".to_string(),
    };
    let errors = uad::validation::Validate::validate(&too_long).unwrap_err();
    assert!(errors.fields["name"][0].contains("at most 3 characters"));
}

#[test]
fn negative_range_bounds_are_enforced() {
    assert!(uad::validation::Validate::validate(&Temperature { celsius: -40 }).is_ok());
    assert!(uad::validation::Validate::validate(&Temperature { celsius: 50 }).is_ok());

    let errors = uad::validation::Validate::validate(&Temperature { celsius: -41 }).unwrap_err();
    assert_eq!(
        errors.fields["celsius"],
        vec!["celsius must be between -40 and 50"]
    );
}

#[test]
fn generic_validated_struct_runs_checks() {
    let missing: Cursor<i32> = Cursor { value: None };
    assert!(uad::validation::Validate::validate(&missing).is_err());

    let present: Cursor<i32> = Cursor { value: Some(7) };
    assert!(uad::validation::Validate::validate(&present).is_ok());
}

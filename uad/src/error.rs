//! Application error type and the `ApiResult` alias.
//!
//! Handlers that return `ApiResult<T>` have their return type rewritten by the
//! route macros into `Result<Json<T>, ApiError>`: the `Ok` payload is
//! serialized to JSON and every error becomes an RFC 7807 Problem Details
//! response (`application/problem+json`).

use std::collections::HashMap;

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::validation::{ValidationError, ValidationErrors};

/// RFC 7807 problem details body.
#[derive(serde::Serialize)]
pub struct ProblemDetails {
    #[serde(rename = "type")]
    pub type_uri: &'static str,
    pub title: String,
    pub status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// Field-level validation errors, keyed by field name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<HashMap<String, Vec<String>>>,
}

/// A single error that serializes to Problem Details.
pub struct ApiError {
    status: StatusCode,
    type_uri: &'static str,
    title: &'static str,
    detail: Option<String>,
    field_errors: Option<HashMap<String, Vec<String>>>,
}

impl ApiError {
    fn new(status: StatusCode, type_uri: &'static str, title: &'static str) -> Self {
        Self {
            status,
            type_uri,
            title,
            detail: None,
            field_errors: None,
        }
    }

    /// Attaches a human-readable detail message.
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Builds a `400 Bad Request` with field-level validation errors.
    pub fn validation(errors: HashMap<String, Vec<String>>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            type_uri: "https://docs.rs/uad/errors/validation",
            title: "Validation Failed",
            detail: None,
            field_errors: Some(errors),
        }
    }

    pub fn bad_request() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "https://docs.rs/uad/errors/bad-request",
            "Bad Request",
        )
    }

    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "https://docs.rs/uad/errors/unauthorized",
            "Unauthorized",
        )
    }

    pub fn forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "https://docs.rs/uad/errors/forbidden",
            "Forbidden",
        )
    }

    pub fn not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "https://docs.rs/uad/errors/not-found",
            "Not Found",
        )
    }

    pub fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "https://docs.rs/uad/errors/internal",
            "Internal Server Error",
        )
    }

    fn into_problem_details(self) -> ProblemDetails {
        ProblemDetails {
            type_uri: self.type_uri,
            title: self.title.to_string(),
            status: self.status.as_u16(),
            detail: self.detail,
            instance: None,
            errors: self.field_errors,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status;
        let details = self.into_problem_details();
        let mut response = (status, Json(details)).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        response
    }
}

/// Validator rejections map to `400 Bad Request` with the message as detail.
impl From<ValidationError> for ApiError {
    fn from(e: ValidationError) -> Self {
        ApiError::bad_request().with_detail(e.0)
    }
}

/// Field-level validation errors (`#[derive(Validate)]`) map to `400` with the
/// RFC 7807 `errors` map.
impl From<ValidationErrors> for ApiError {
    fn from(e: ValidationErrors) -> Self {
        ApiError::validation(e.fields)
    }
}

/// The idiomatic handler return type: `Ok(T)` becomes `Json<T>`, `Err` becomes
/// Problem Details. The route macros rewrite `ApiResult<T>` into
/// `Result<Json<T>, ApiError>`.
pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_found_uses_404_and_problem_json() {
        let response = ApiError::not_found().with_detail("missing").into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/problem+json"
        );
    }

    #[test]
    fn validation_error_maps_to_400_bad_request() {
        let response = ApiError::from(ValidationError("name required".to_string())).into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn constructors_use_expected_statuses() {
        assert_eq!(ApiError::bad_request().status, StatusCode::BAD_REQUEST);
        assert_eq!(ApiError::unauthorized().status, StatusCode::UNAUTHORIZED);
        assert_eq!(ApiError::forbidden().status, StatusCode::FORBIDDEN);
        assert_eq!(ApiError::not_found().status, StatusCode::NOT_FOUND);
        assert_eq!(
            ApiError::internal().status,
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }
}

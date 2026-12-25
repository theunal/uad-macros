use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::validation_rules::ValidationError;

/// Handler'ların ortak hata tipi.
#[derive(Debug)]
pub enum AppError {
    Validation(ValidationError),
    NotFound(String),
}

/// Handler dönüş tipi.
///
/// `#[validator]` macro'su `return Into::into(e);` üretir; bu yüzden dönüş
/// tipinin kendisi `From<ValidationError>` uygular. `std::result::Result`
/// yabancı bir tip olduğu için burada küçük bir sarmalayıcı kullanılır.
pub struct AppResult<T>(std::result::Result<T, AppError>);

impl<T> AppResult<T> {
    pub fn ok(value: T) -> Self {
        Self(Ok(value))
    }
}

impl<T> From<AppError> for AppResult<T> {
    fn from(error: AppError) -> Self {
        Self(Err(error))
    }
}

impl<T> From<ValidationError> for AppResult<T> {
    fn from(error: ValidationError) -> Self {
        Self(Err(AppError::Validation(error)))
    }
}

impl<T: IntoResponse> IntoResponse for AppResult<T> {
    fn into_response(self) -> Response {
        match self.0 {
            Ok(value) => value.into_response(),
            Err(error) => error.into_response(),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Validation(ValidationError(message)) => (StatusCode::BAD_REQUEST, message),
            Self::NotFound(message) => (StatusCode::NOT_FOUND, message),
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

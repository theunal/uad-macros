//! `uad` — runtime crate and macro re-exports for the uad Axum framework.
//!
//! Applications add only this crate as a dependency. Route/controller/validator
//! macros are re-exported from `uad-macros`, while framework-owned runtime
//! types (routing, authorization, validation) live here. Application-owned types
//! (`CurrentUser`, `Permission`, `AppState`) stay in the consuming crate under
//! their `crate::...` paths.

pub mod auth;
pub mod error;
pub mod openapi;
pub mod routing;
pub mod server;
pub mod state;
pub mod validation;

pub use axum;
pub use inventory;
pub use inventory::{collect, submit};
pub use serde;
pub use tokio;
pub use uad_macros::*;

pub use crate::error::{ApiError, ApiResult};
pub use crate::server::serve;

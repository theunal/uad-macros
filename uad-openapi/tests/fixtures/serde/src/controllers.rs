use axum::extract::Extension;
use uad::prelude::*;
use uad::{ApiResult, Json};

use crate::auth::CurrentUser;
use crate::enums::Event;
use crate::models::User;
use crate::payloads::Health;

/// Admin endpoints for the v2 API.
#[controller("/api/v2")]
#[middleware(auth)]
#[authorize(Permission::Admin)]
pub mod admin {
    use super::*;

    /// List audit events.
    ///
    /// Requires the admin permission.
    #[get("/audit")]
    pub async fn audit() -> Json<Vec<Event>> {
        todo!()
    }

    /// Create an audit event.
    #[post("/audit")]
    pub async fn create_audit() -> ApiResult<Health> {
        todo!()
    }

    /// Public health probe inside the controller (opts out of all rules).
    #[get("/health")]
    #[public]
    pub async fn health() -> Json<Health> {
        todo!()
    }

    /// Authenticated-only handler (`#[skip_authorize]` drops policy checks).
    #[get("/me")]
    #[skip_authorize]
    pub async fn me(Extension(user): Extension<CurrentUser>) -> ApiResult<User> {
        todo!()
    }

    pub mod nested {
        use super::*;

        /// Nested plain module adds its name to the prefix.
        #[get("/ping")]
        pub async fn ping() -> Json<String> {
            todo!()
        }
    }
}

/// Public controller without auth rules.
#[controller("/public")]
pub mod public_api {
    use super::*;

    #[get("/status")]
    pub async fn status() -> Json<Health> {
        todo!()
    }
}

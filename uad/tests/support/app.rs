// Application-owned stand-in for the consuming crate's state, permission and
// user types. Framework-owned routing/auth/validation types come from `uad`.

pub mod state {
    #[derive(Clone, Debug, Default)]
    pub struct AppState;
}

pub mod domain {
    pub mod permission {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Permission {
            UserRead,
            UserWrite,
            AdminAccess,
        }
    }
}

pub mod auth {
    pub use ::uad::auth::*;
}

pub mod routing {
    pub use ::uad::routing::MiddlewareKind;
    pub use ::uad::routing::RouteRegistrar;
}

pub mod validation_rules {
    pub use ::uad::validation::*;
}

#[derive(Clone, Debug)]
pub struct CurrentUser {
    pub permissions: Vec<domain::permission::Permission>,
    pub is_admin: bool,
}

impl ::uad::auth::HasPermissions<domain::permission::Permission> for CurrentUser {
    fn has(&self, permission: &domain::permission::Permission) -> bool {
        self.permissions.contains(permission)
    }
}

fn default_authorization()
-> std::sync::Arc<::uad::auth::Authorization<CurrentUser, domain::permission::Permission>> {
    use domain::permission::Permission;

    let auth: ::uad::auth::Authorization<CurrentUser, Permission> =
        ::uad::auth::Authorization::new(|_headers: axum::http::HeaderMap| async move {
            Some(CurrentUser {
                permissions: vec![
                    Permission::UserRead,
                    Permission::UserWrite,
                    Permission::AdminAccess,
                ],
                is_admin: true,
            })
        })
        .add_policy(
            "my_policy",
            ::uad::auth::Policy::new(|ctx: &::uad::auth::Context<CurrentUser, Permission>| {
                ctx.user.is_admin
            }),
        )
        .add_policy(
            "admin_only",
            ::uad::auth::Policy::new(|ctx: &::uad::auth::Context<CurrentUser, Permission>| {
                ctx.user.is_admin
            }),
        );
    std::sync::Arc::new(auth)
}

/// Builds the router with the default stand-in authorization.
pub fn build_router_with_auth(
    auth: std::sync::Arc<
        ::uad::auth::Authorization<CurrentUser, domain::permission::Permission>,
    >,
) -> axum::Router {
    ::uad::routing::build_router::<
        crate::state::AppState,
        crate::CurrentUser,
        crate::domain::permission::Permission,
    >(std::sync::Arc::new(crate::state::AppState), auth)
}

pub fn build_router() -> axum::Router {
    build_router_with_auth(default_authorization())
}

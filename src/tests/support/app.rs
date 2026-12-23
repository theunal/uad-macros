// Minimal stand-in for the API server crate. The macros emit paths like
// `crate::routing::RouteRegistrar`, so these items must live at the crate
// root of every test binary: pull this file in with `include!`, not `mod`.

pub mod state {
    pub struct AppState;
}

pub mod domain {
    pub mod permission {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Permission {
            UserRead,
            UserWrite,
            AdminAccess,
        }
    }
}

pub mod routing {
    use std::sync::Arc;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MiddlewareKind {
        Auth,
        Authorize,
        Logging,
        RateLimit(u32),
        Cors,
    }

    pub struct RouteRegistrar {
        pub method: &'static str,
        pub path: &'static str,
        pub method_router_fn: fn() -> axum::routing::MethodRouter<Arc<crate::state::AppState>>,
        pub middlewares: &'static [MiddlewareKind],
        pub required_permissions: &'static [crate::domain::permission::Permission],
        pub public: bool,
    }

    inventory::collect!(RouteRegistrar);

    use axum::extract::Request;
    use axum::middleware::{Next, from_fn};
    use axum::response::{IntoResponse, Response};
    use axum::routing::MethodRouter;

    // Stand-ins for the server middleware layers. Auth inserts the CurrentUser
    // extension; Authorize refuses requests that have none. A wrong layer
    // order (Authorize before Auth) therefore fails with 403 in the tests.
    async fn auth_layer(mut req: Request, next: Next) -> Response {
        req.extensions_mut().insert(crate::CurrentUser);
        next.run(req).await
    }

    async fn authorize_layer(req: Request, next: Next) -> Response {
        if req.extensions().get::<crate::CurrentUser>().is_some() {
            next.run(req).await
        } else {
            axum::http::StatusCode::FORBIDDEN.into_response()
        }
    }

    async fn pass_through_layer(req: Request, next: Next) -> Response {
        next.run(req).await
    }

    fn apply_middlewares(mut router: MethodRouter<Arc<crate::state::AppState>>, reg: &RouteRegistrar) -> MethodRouter<Arc<crate::state::AppState>> {
        if reg.public {
            return router;
        }
        // Same order as server/src/routing.rs: layers are applied in reverse
        // declaration order so the first recorded layer runs first.
        for kind in reg.middlewares.iter().rev() {
            router = match kind {
                MiddlewareKind::Auth => router.layer(from_fn(auth_layer)),
                MiddlewareKind::Authorize => router.layer(from_fn(authorize_layer)),
                MiddlewareKind::Logging | MiddlewareKind::RateLimit(_) | MiddlewareKind::Cors => {
                    router.layer(from_fn(pass_through_layer))
                }
            };
        }
        router
    }

    /// Mirrors the startup flow of `server/src/routing.rs`: build each method
    /// router, apply its recorded middleware layers, merge routers that share
    /// a path, then attach the app state.
    pub fn build_router() -> axum::Router {
        use std::collections::BTreeMap;

        let mut by_path: BTreeMap<&'static str, MethodRouter<Arc<crate::state::AppState>>> =
            BTreeMap::new();
        for reg in inventory::iter::<RouteRegistrar>() {
            let router = apply_middlewares((reg.method_router_fn)(), reg);
            let merged = match by_path.remove(reg.path) {
                Some(existing) => existing.merge(router),
                None => router,
            };
            by_path.insert(reg.path, merged);
        }

        let mut app = axum::Router::new();
        for (path, router) in by_path {
            app = app.route(path, router);
        }
        app.with_state(Arc::new(crate::state::AppState))
    }
}

pub mod validation_rules {
    #[derive(Debug, PartialEq)]
    pub struct ValidationError(pub String);

    pub trait Validator<T> {
        fn check(&self, value: &T) -> Result<(), String>;
    }

    pub fn validate_entity<V: Validator<T>, T>(
        validator: &V,
        value: &T,
    ) -> Result<(), ValidationError> {
        validator.check(value).map_err(ValidationError)
    }
}

#[derive(Clone, Debug)]
pub struct CurrentUser;

pub use routing::build_router;

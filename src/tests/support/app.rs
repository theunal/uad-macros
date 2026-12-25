// Minimal stand-in for the API server crate. The macros emit paths like
// `crate::routing::RouteRegistrar` and `crate::auth::Requirement`, so these
// items must live at the crate root of every test binary: pull this file in
// with `include!`, not `mod`.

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

/// Stand-in for `server/src/auth.rs`: authorization policies, requirements
/// and the per-route middleware that authenticates and checks them.
pub mod auth {
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;

    use axum::extract::Request;
    use axum::http::{HeaderMap, StatusCode};
    use axum::middleware::{Next, from_fn};
    use axum::response::{IntoResponse, Response};
    use axum::routing::MethodRouter;

    /// The registration counterpart of one `#[authorize(...)]` attribute.
    #[derive(Debug)]
    pub struct Requirement<P: 'static> {
        pub policy: Option<&'static str>,
        pub permissions: &'static [P],
    }

    /// A requirement with no policy and no permissions: authentication only.
    /// Used for bare `#[authorize]` and standalone `#[middleware(auth)]`; the
    /// default policy is not run for it.
    pub const AUTHENTICATED_ONLY: &[Requirement<crate::domain::permission::Permission>] =
        &[Requirement {
            policy: None,
            permissions: &[],
        }];

    pub struct Context<'a, U, P: 'static> {
        pub user: &'a U,
        pub headers: &'a HeaderMap,
        pub permissions: &'static [P],
    }

    pub trait HasPermissions<P> {
        fn has(&self, permission: &P) -> bool;
    }

    type Check<U, P> = Box<dyn Fn(&Context<U, P>) -> bool + Send + Sync>;
    type Forbidden<U, P> = Box<dyn Fn(&Context<U, P>) -> Response + Send + Sync>;
    type Unauthorized = Box<dyn Fn(&HeaderMap) -> Response + Send + Sync>;
    type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
    type Authenticate<U> = Box<dyn Fn(HeaderMap) -> BoxFuture<Option<U>> + Send + Sync>;

    pub struct Policy<U, P: 'static> {
        check: Check<U, P>,
        on_forbidden: Option<Forbidden<U, P>>,
    }

    impl<U, P: 'static> Policy<U, P> {
        pub fn new(check: impl Fn(&Context<U, P>) -> bool + Send + Sync + 'static) -> Self {
            Self {
                check: Box::new(check),
                on_forbidden: None,
            }
        }

        pub fn require_all() -> Self
        where
            U: HasPermissions<P>,
        {
            Self::new(|ctx| ctx.permissions.iter().all(|p| ctx.user.has(p)))
        }

        pub fn on_forbidden<R: IntoResponse>(
            mut self,
            f: impl Fn(&Context<U, P>) -> R + Send + Sync + 'static,
        ) -> Self {
            self.on_forbidden = Some(Box::new(move |ctx| f(ctx).into_response()));
            self
        }
    }

    pub struct Authorization<U, P: 'static> {
        authenticate: Authenticate<U>,
        default: Policy<U, P>,
        named: HashMap<&'static str, Policy<U, P>>,
        on_unauthorized: Unauthorized,
        on_forbidden: Forbidden<U, P>,
    }

    impl<U, P> Authorization<U, P>
    where
        U: HasPermissions<P> + Clone + Send + Sync + 'static,
        P: Send + Sync + 'static,
    {
        pub fn new<F, Fut>(authenticate: F) -> Self
        where
            F: Fn(HeaderMap) -> Fut + Send + Sync + 'static,
            Fut: Future<Output = Option<U>> + Send + 'static,
        {
            Self {
                authenticate: Box::new(move |h| Box::pin(authenticate(h))),
                default: Policy::require_all(),
                named: HashMap::new(),
                on_unauthorized: Box::new(|_| StatusCode::UNAUTHORIZED.into_response()),
                on_forbidden: Box::new(|_| StatusCode::FORBIDDEN.into_response()),
            }
        }

        pub fn default_policy(mut self, policy: Policy<U, P>) -> Self {
            self.default = policy;
            self
        }

        pub fn add_policy(mut self, name: &'static str, policy: Policy<U, P>) -> Self {
            assert!(
                self.named.insert(name, policy).is_none(),
                "policy added twice: {name}"
            );
            self
        }

        pub fn on_unauthorized<R: IntoResponse>(
            mut self,
            f: impl Fn(&HeaderMap) -> R + Send + Sync + 'static,
        ) -> Self {
            self.on_unauthorized = Box::new(move |h| f(h).into_response());
            self
        }

        pub fn on_forbidden<R: IntoResponse>(
            mut self,
            f: impl Fn(&Context<U, P>) -> R + Send + Sync + 'static,
        ) -> Self {
            self.on_forbidden = Box::new(move |ctx| f(ctx).into_response());
            self
        }

        /// Adds authentication and the recorded policy/permission checks to
        /// the route. An undefined policy name panics at startup.
        pub fn protect<S>(
            self: &Arc<Self>,
            route: MethodRouter<S>,
            requirements: &'static [Requirement<P>],
        ) -> MethodRouter<S>
        where
            S: Clone + Send + Sync + 'static,
        {
            for name in requirements.iter().filter_map(|r| r.policy) {
                assert!(
                    self.named.contains_key(name),
                    "undefined policy: {name}"
                );
            }
            let auth = self.clone();
            route.route_layer(from_fn(move |mut req: Request, next: Next| {
                let auth = auth.clone();
                async move {
                    let headers = req.headers().clone();
                    let Some(user) = (auth.authenticate)(headers.clone()).await else {
                        return (auth.on_unauthorized)(&headers);
                    };
                    for requirement in requirements {
                        // Bare #[authorize]: authentication alone is enough;
                        // no policy (including the default) is executed.
                        if requirement.policy.is_none() && requirement.permissions.is_empty() {
                            continue;
                        }
                        let policy = requirement
                            .policy
                            .map_or(&auth.default, |n| &auth.named[n]);
                        let ctx = Context {
                            user: &user,
                            headers: &headers,
                            permissions: requirement.permissions,
                        };
                        if !(policy.check)(&ctx) {
                            return match &policy.on_forbidden {
                                Some(f) => f(&ctx),
                                None => (auth.on_forbidden)(&ctx),
                            };
                        }
                    }
                    req.extensions_mut().insert(user);
                    next.run(req).await
                }
            }))
        }
    }
}

pub mod routing {
    use std::sync::Arc;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MiddlewareKind {
        Auth,
        Logging,
        RateLimit(u32),
        Cors,
    }

    pub struct RouteRegistrar {
        pub method: &'static str,
        pub path: &'static str,
        pub method_router_fn: fn() -> axum::routing::MethodRouter<Arc<crate::state::AppState>>,
        pub requirements: &'static [crate::auth::Requirement<crate::domain::permission::Permission>],
        pub middlewares: &'static [MiddlewareKind],
        pub public: bool,
    }

    inventory::collect!(RouteRegistrar);

    use axum::extract::Request;
    use axum::middleware::{Next, from_fn};
    use axum::response::Response;
    use axum::routing::MethodRouter;

    async fn pass_through_layer(req: Request, next: Next) -> Response {
        next.run(req).await
    }

    fn default_authorization()
    -> Arc<crate::auth::Authorization<crate::CurrentUser, crate::domain::permission::Permission>> {
        use crate::CurrentUser;
        use crate::auth::{Authorization, Context, Policy};
        use crate::domain::permission::Permission;

        let auth: Authorization<CurrentUser, Permission> = Authorization::new(
            |_headers: axum::http::HeaderMap| async move {
                Some(CurrentUser {
                    permissions: vec![
                        Permission::UserRead,
                        Permission::UserWrite,
                        Permission::AdminAccess,
                    ],
                    is_admin: true,
                })
            },
        )
        .add_policy(
            "my_policy",
            Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin),
        )
        .add_policy(
            "admin_only",
            Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin),
        );
        Arc::new(auth)
    }

    /// Mirrors the startup flow of `server/src/routing.rs`: build each method
    /// router, protect routes that require authentication/authorization, apply
    /// pass-through middleware layers, merge routers that share a path, then
    /// attach the app state.
    pub fn build_router_with_auth(
        auth: Arc<crate::auth::Authorization<crate::CurrentUser, crate::domain::permission::Permission>>,
    ) -> axum::Router {
        use std::collections::BTreeMap;

        let mut by_path: BTreeMap<&'static str, MethodRouter<Arc<crate::state::AppState>>> =
            BTreeMap::new();
        for reg in inventory::iter::<RouteRegistrar>() {
            let mut router = (reg.method_router_fn)();
            if !reg.public {
                if !reg.requirements.is_empty() {
                    router = auth.protect(router, reg.requirements);
                } else if reg.middlewares.contains(&MiddlewareKind::Auth) {
                    // Standalone #[middleware(auth)] authenticates only.
                    router = auth.protect(router, crate::auth::AUTHENTICATED_ONLY);
                }
            }
            // Logging, rate_limit and cors apply to public routes too.
            for kind in reg.middlewares.iter().rev() {
                match kind {
                    MiddlewareKind::Logging
                    | MiddlewareKind::RateLimit(_)
                    | MiddlewareKind::Cors => {
                        router = router.layer(from_fn(pass_through_layer));
                    }
                    MiddlewareKind::Auth => {}
                }
            }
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

    pub fn build_router() -> axum::Router {
        build_router_with_auth(default_authorization())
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
pub struct CurrentUser {
    pub permissions: Vec<domain::permission::Permission>,
    pub is_admin: bool,
}

impl auth::HasPermissions<domain::permission::Permission> for CurrentUser {
    fn has(&self, permission: &domain::permission::Permission) -> bool {
        self.permissions.contains(permission)
    }
}

pub use routing::{build_router, build_router_with_auth};

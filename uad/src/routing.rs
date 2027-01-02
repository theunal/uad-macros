//! Route registration, middleware types and router construction.

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;
use tower_http::cors::CorsLayer;

use crate::auth::{Authorization, HasPermissions, Requirement, authenticated_only};

/// Middleware kinds recorded on a route registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiddlewareKind {
    Auth,
    Logging,
    RateLimit(u32),
    Cors,
}

/// Typed data of one route registration, stored type-erased in
/// [`RouteRegistrar`] because `inventory::collect!` requires a concrete type in
/// the crate that defines it while `S` and `P` belong to the application.
pub struct RoutePayload<S, P: 'static> {
    pub method_router_fn: fn() -> MethodRouter<Arc<S>>,
    pub requirements: &'static [Requirement<P>],
}

/// One `inventory` registration emitted by a route macro.
pub struct RouteRegistrar {
    pub method: &'static str,
    pub path: &'static str,
    pub middlewares: &'static [MiddlewareKind],
    pub public: bool,
    #[cfg(feature = "openapi")]
    openapi: Option<&'static crate::openapi::RouteMeta>,
    payload: &'static (dyn Any + Send + Sync),
}

impl RouteRegistrar {
    pub const fn new(
        method: &'static str,
        path: &'static str,
        payload: &'static (dyn Any + Send + Sync),
        middlewares: &'static [MiddlewareKind],
        public: bool,
    ) -> Self {
        Self {
            method,
            path,
            middlewares,
            public,
            #[cfg(feature = "openapi")]
            openapi: None,
            payload,
        }
    }

    /// Attaches the OpenAPI metadata recorded by the route macro.
    #[cfg(feature = "openapi")]
    pub const fn with_openapi(mut self, meta: &'static crate::openapi::RouteMeta) -> Self {
        self.openapi = Some(meta);
        self
    }

    /// OpenAPI metadata recorded by the route macro, if the `openapi` feature
    /// was enabled when this route was expanded.
    #[cfg(feature = "openapi")]
    pub fn openapi_meta(&self) -> Option<&'static crate::openapi::RouteMeta> {
        self.openapi
    }

    /// Returns the typed payload, panicking with a clear message when the
    /// application built the router with different `AppState`/`Permission`
    /// types than the route was emitted for.
    pub fn payload<S: 'static, P: 'static>(&self) -> &RoutePayload<S, P> {
        self.payload
            .downcast_ref::<RoutePayload<S, P>>()
            .unwrap_or_else(|| {
                panic!(
                    "route {} {} was registered for a different AppState/Permission type",
                    self.method, self.path
                )
            })
    }
}

inventory::collect!(RouteRegistrar);

async fn logging_layer(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let started = Instant::now();
    let response = next.run(request).await;
    eprintln!(
        "[logging] {method} {path} -> {} ({} ms)",
        response.status().as_u16(),
        started.elapsed().as_millis()
    );
    response
}

struct RateLimiter {
    limit: u32,
    window: Mutex<(Instant, u32)>,
}

impl RateLimiter {
    fn new(limit: u32) -> Self {
        Self {
            limit,
            window: Mutex::new((Instant::now(), 0)),
        }
    }

    fn allow(&self) -> bool {
        let mut window = self.window.lock().expect("rate limit lock");
        if window.0.elapsed() >= Duration::from_secs(60) {
            *window = (Instant::now(), 0);
        }
        if window.1 >= self.limit {
            return false;
        }
        window.1 += 1;
        true
    }
}

/// Builds the Axum router from all `inventory` registrations.
///
/// Startup flow: build each method router, protect routes that require
/// authentication/authorization, apply logging/rate-limit/CORS layers in
/// declaration order, merge routers that share a path, then attach the state.
pub fn build_router<S, U, P>(state: Arc<S>, auth: Arc<Authorization<U, P>>) -> Router
where
    S: Send + Sync + 'static,
    U: HasPermissions<P> + Clone + Send + Sync + 'static,
    P: Send + Sync + 'static,
{
    let mut by_path: BTreeMap<&'static str, MethodRouter<Arc<S>>> = BTreeMap::new();

    for reg in inventory::iter::<RouteRegistrar>() {
        let payload = reg.payload::<S, P>();
        let mut router = (payload.method_router_fn)();

        if !reg.public {
            if !payload.requirements.is_empty() {
                router = auth.protect(router, payload.requirements);
            } else if reg.middlewares.contains(&MiddlewareKind::Auth) {
                // Standalone #[middleware(auth)] authenticates only.
                router = auth.protect(router, authenticated_only::<P>());
            }
        }

        // Ters sırada uygulanır; böylece listedeki ilk middleware en dışta
        // (ilk çalışan) olur.
        for kind in reg.middlewares.iter().rev() {
            router = match kind {
                MiddlewareKind::Auth => router,
                MiddlewareKind::Logging => router.layer(from_fn(logging_layer)),
                MiddlewareKind::Cors => router.layer(CorsLayer::permissive()),
                MiddlewareKind::RateLimit(limit) => {
                    let limiter = Arc::new(RateLimiter::new(*limit));
                    router.layer(from_fn(move |request: Request, next: Next| {
                        let limiter = limiter.clone();
                        async move {
                            if !limiter.allow() {
                                return (StatusCode::TOO_MANY_REQUESTS, "rate limit exceeded")
                                    .into_response();
                            }
                            next.run(request).await
                        }
                    }))
                }
            };
        }

        let merged = match by_path.remove(reg.path) {
            Some(existing) => existing.merge(router),
            None => router,
        };
        by_path.insert(reg.path, merged);
    }

    let mut app = Router::new();
    for (path, router) in by_path {
        app = app.route(path, router);
    }
    app.with_state(state)
}

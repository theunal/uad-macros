//! `server/src/routing.rs` dosyasının örnek karşılığı: `inventory`
//! kayıtlarını okur, yetki katmanını ve middleware'leri uygular, aynı yoldaki
//! method router'larını birleştirir.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;

use crate::CurrentUser;
use crate::auth::{AUTHENTICATED_ONLY, Authorization};
use crate::domain::permission::Permission;
use crate::state::AppState;

/// Registrations carry these kinds; `Authorize` no longer exists because
/// authorization runs through `RouteRegistrar.requirements`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiddlewareKind {
    Auth,
    Logging,
    RateLimit(u32),
    Cors,
}

/// `inventory` collection point. The route macros emit this struct.
pub struct RouteRegistrar {
    pub method: &'static str,
    pub path: &'static str,
    pub method_router_fn: fn() -> MethodRouter<Arc<AppState>>,
    pub requirements: &'static [crate::auth::Requirement<Permission>],
    pub middlewares: &'static [MiddlewareKind],
    pub public: bool,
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

async fn cors_layer(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET,POST,PUT,PATCH,DELETE,HEAD,OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("authorization,content-type"),
    );
    response
}

/// Basit sabit pencere hız sınırı: her rota için dakikada `limit` istek.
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

/// Startup akışı: her kayıt için method router kur, auth/authorize uygula,
/// middleware katmanlarını yazıldığı sırayla ekle, aynı yolu birleştir.
pub fn build_router(auth: Arc<Authorization<CurrentUser, Permission>>) -> axum::Router {
    let mut by_path: BTreeMap<&'static str, MethodRouter<Arc<AppState>>> = BTreeMap::new();

    for reg in inventory::iter::<RouteRegistrar>() {
        let mut router = (reg.method_router_fn)();

        if !reg.public {
            if !reg.requirements.is_empty() {
                router = auth.protect(router, reg.requirements);
            } else if reg.middlewares.contains(&MiddlewareKind::Auth) {
                // Tek başına #[middleware(auth)]: yalnızca kimlik doğrulama.
                router = auth.protect(router, AUTHENTICATED_ONLY);
            }
        }

        // Ters sırada uygulanır; böylece listedeki ilk middleware en dışta
        // (ilk çalışan) olur.
        for kind in reg.middlewares.iter().rev() {
            router = match kind {
                MiddlewareKind::Auth => router,
                MiddlewareKind::Logging => router.layer(from_fn(logging_layer)),
                MiddlewareKind::Cors => router.layer(from_fn(cors_layer)),
                MiddlewareKind::RateLimit(limit) => {
                    let limiter = Arc::new(RateLimiter::new(*limit));
                    router.layer(from_fn(move |request: Request, next: Next| {
                        let limiter = limiter.clone();
                        async move {
                            if !limiter.allow() {
                                return (StatusCode::TOO_MANY_REQUESTS, "rate limit aşıldı")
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

    let mut app = axum::Router::new();
    for (path, router) in by_path {
        app = app.route(path, router);
    }
    app.with_state(Arc::new(AppState::new()))
}

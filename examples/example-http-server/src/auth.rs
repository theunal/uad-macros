//! `server/src/auth.rs` dosyasının örnek karşılığı.
//!
//! Macro'lar `crate::auth::Requirement` kaydını üretir. Bu modül
//! `Requirement`, `AUTHENTICATED_ONLY`, `Context`, `HasPermissions`, `Policy`
//! ve `Authorization::protect` davranışını sağlar.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::extract::Request;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;

use crate::CurrentUser;
use crate::domain::permission::Permission;

/// Kayıtlı bir `#[authorize(...)]` attribute'unun karşılığı.
#[derive(Debug)]
pub struct Requirement<P: 'static> {
    pub policy: Option<&'static str>,
    pub permissions: &'static [P],
}

/// Politikasız ve izinsiz gereksinim: yalnızca kimlik doğrulama.
/// Çıplak `#[authorize]` ve tek başına `#[middleware(auth)]` bunu kullanır;
/// varsayılan politika çalışmaz.
pub const AUTHENTICATED_ONLY: &[Requirement<Permission>] = &[Requirement {
    policy: None,
    permissions: &[],
}];

pub struct Context<'a, U, P: 'static> {
    pub user: &'a U,
    /// Politikalar istek başlıklarına da bakabilir (ör. API anahtarı).
    #[allow(dead_code)]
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

    /// Varsayılan politika: listelenen izinlerin tamamı gerekir.
    pub fn require_all() -> Self
    where
        U: HasPermissions<P>,
    {
        Self::new(|ctx| {
            ctx.permissions
                .iter()
                .all(|permission| ctx.user.has(permission))
        })
    }

    /// Bu politikaya özel 403 yanıtı; global `on_forbidden` yerine geçer.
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
            authenticate: Box::new(move |headers| Box::pin(authenticate(headers))),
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
        self.on_unauthorized = Box::new(move |headers| f(headers).into_response());
        self
    }

    pub fn on_forbidden<R: IntoResponse>(
        mut self,
        f: impl Fn(&Context<U, P>) -> R + Send + Sync + 'static,
    ) -> Self {
        self.on_forbidden = Box::new(move |ctx| f(ctx).into_response());
        self
    }

    /// Rotaya kimlik doğrulama ve kayıtlı politika/izin kontrollerini ekler.
    /// Tanımsız politika adı startup'ta panic eder.
    pub fn protect<S>(
        self: &Arc<Self>,
        route: MethodRouter<S>,
        requirements: &'static [Requirement<P>],
    ) -> MethodRouter<S>
    where
        S: Clone + Send + Sync + 'static,
    {
        for name in requirements
            .iter()
            .filter_map(|requirement| requirement.policy)
        {
            assert!(self.named.contains_key(name), "undefined policy: {name}");
        }
        let auth = self.clone();
        route.route_layer(from_fn(move |mut request: Request, next: Next| {
            let auth = auth.clone();
            async move {
                let headers = request.headers().clone();
                let Some(user) = (auth.authenticate)(headers.clone()).await else {
                    return (auth.on_unauthorized)(&headers);
                };
                for requirement in requirements {
                    // Çıplak #[authorize]: kimlik doğrulama yeterli, politika çalışmaz.
                    if requirement.policy.is_none() && requirement.permissions.is_empty() {
                        continue;
                    }
                    let policy = requirement
                        .policy
                        .map_or(&auth.default, |name| &auth.named[name]);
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
                request.extensions_mut().insert(user);
                next.run(request).await
            }
        }))
    }
}

/// Demo token'ları: `Bearer admin`, `Bearer editor`, `Bearer viewer`.
pub fn build_authorization() -> Arc<Authorization<CurrentUser, Permission>> {
    let auth = Authorization::new(|headers: HeaderMap| async move {
        let token = headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))?;
        match token {
            "admin" => Some(CurrentUser {
                username: "admin".into(),
                permissions: vec![
                    Permission::UserRead,
                    Permission::UserWrite,
                    Permission::AdminAccess,
                ],
                is_admin: true,
            }),
            "editor" => Some(CurrentUser {
                username: "editor".into(),
                permissions: vec![Permission::UserRead, Permission::UserWrite],
                is_admin: false,
            }),
            "viewer" => Some(CurrentUser {
                username: "viewer".into(),
                permissions: vec![Permission::UserRead],
                is_admin: false,
            }),
            _ => None,
        }
    })
    .default_policy(Policy::require_all())
    .add_policy(
        "admin_only",
        Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin),
    )
    .add_policy(
        "my_policy",
        Policy::new(|ctx: &Context<CurrentUser, Permission>| {
            ctx.user.is_admin
                || (!ctx.permissions.is_empty() && ctx.permissions.iter().all(|p| ctx.user.has(p)))
        })
        .on_forbidden(|_| (StatusCode::FORBIDDEN, "my_policy: yetkiniz yok")),
    )
    .add_policy(
        "any_listed_permission",
        Policy::new(|ctx: &Context<CurrentUser, Permission>| {
            ctx.permissions.iter().any(|p| ctx.user.has(p))
        })
        .on_forbidden(|_| (StatusCode::FORBIDDEN, "listelenen izinlerden biri gerekli")),
    )
    .on_unauthorized(|_| {
        (
            StatusCode::UNAUTHORIZED,
            "giriş yapın (Authorization: Bearer admin|editor|viewer)",
        )
    })
    .on_forbidden(|_| (StatusCode::FORBIDDEN, "yetkiniz yok"));
    Arc::new(auth)
}

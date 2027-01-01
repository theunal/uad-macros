//! Authorization runtime: requirements, policies and the per-route protect layer.
//!
//! The `#[authorize(...)]` macro emits [`Requirement`] values into the route
//! registration. The application builds an [`Authorization`] with an
//! `authenticate` closure (for example JWT verification) and optional named
//! policies, then [`uad::routing::build_router`] calls [`Authorization::protect`]
//! for every route that carries requirements.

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
///
/// Bare `#[authorize]` emits this shape and standalone `#[middleware(auth)]`
/// uses it internally, so the default policy is not executed.
pub const fn authenticated_only<P: 'static>() -> &'static [Requirement<P>] {
    &[Requirement {
        policy: None,
        permissions: &[],
    }]
}

/// Everything a policy can inspect.
pub struct Context<'a, U, P: 'static> {
    pub user: &'a U,
    pub headers: &'a HeaderMap,
    pub permissions: &'static [P],
}

/// Implemented by the application's authenticated user type.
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

    /// Default policy: every listed permission is required.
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

    /// Policy-specific forbidden response; overrides the global one.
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

    /// Authenticates the request and checks the registered requirements.
    ///
    /// Every requirement must pass, in order. An undefined policy name panics
    /// at router build time. Passing an empty slice authenticates only.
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
                    // Bare #[authorize]: authentication is enough; the default
                    // policy is not executed.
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

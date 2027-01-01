#![allow(dead_code)]

include!("support/app.rs");

use std::collections::HashMap;
use std::sync::Arc;

use crate::auth::{Authorization, Context, Policy, Requirement};
use axum::Extension;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use domain::permission::Permission;
use routing::{MiddlewareKind, RouteRegistrar};
use tower::ServiceExt;

#[uad_macros::controller("/users")]
#[uad_macros::middleware(auth)]
mod users {
    use crate::CurrentUser;
    use axum::Extension;
    use uad_macros::*;

    // `list` / `list_disabled` share method + path but are gated by mutually
    // exclusive cfgs (`test` is set for integration tests): not a conflict.
    #[cfg(test)]
    #[get]
    async fn list(Extension(_user): Extension<CurrentUser>) -> &'static str {
        "users:list"
    }

    #[cfg(not(test))]
    #[get]
    async fn list_disabled() -> &'static str {
        "users:list_disabled"
    }

    #[post]
    #[authorize(Permission::UserWrite)]
    async fn create() -> &'static str {
        "users:create"
    }

    #[get("/{id}")]
    async fn show() -> &'static str {
        "users:show"
    }

    // Written above the route macro and with a duplicate permission.
    #[authorize(Permission::UserRead, Permission::UserRead)]
    #[delete("{id}")]
    async fn remove() -> &'static str {
        "users:remove"
    }

    #[public]
    #[get("/health")]
    async fn health() -> &'static str {
        "users:health"
    }

    // Explicit auth on top of the controller-level one must not be duplicated.
    #[get("/me")]
    #[middleware(auth)]
    async fn me() -> &'static str {
        "users:me"
    }
}

#[uad_macros::controller("/admin")]
#[uad_macros::middleware(auth)]
#[uad_macros::authorize(Permission::AdminAccess)]
mod admin {
    use uad_macros::*;

    #[get]
    async fn dashboard() -> &'static str {
        "admin:dashboard"
    }

    // Route-level permissions are added after the controller-level ones.
    #[post("/users")]
    #[authorize(Permission::UserWrite)]
    async fn create_user() -> &'static str {
        "admin:create_user"
    }

    // Repeating the controller permission must not duplicate it.
    #[authorize(Permission::AdminAccess, Permission::UserRead)]
    #[get("/users")]
    async fn list_users() -> &'static str {
        "admin:list_users"
    }

    #[public]
    #[get("/status")]
    async fn status() -> &'static str {
        "admin:status"
    }

    // Opts out of controller-level permissions but keeps controller middleware.
    #[skip_authorize]
    #[get("/profile")]
    async fn profile() -> &'static str {
        "admin:profile"
    }

    // Opts out of controller-level permissions but keeps its own.
    #[get("/audit")]
    #[skip_authorize]
    #[authorize(Permission::UserRead)]
    async fn audit() -> &'static str {
        "admin:audit"
    }
}

#[uad_macros::controller("/nested")]
#[uad_macros::middleware(auth)]
#[uad_macros::authorize(Permission::AdminAccess)]
mod nested {
    use uad_macros::*;

    #[get]
    async fn root() -> &'static str {
        "nested:root"
    }

    // A plain inline module adds its name to the prefix and inherits the
    // controller middleware and permissions.
    mod users {
        use uad_macros::*;

        #[get]
        async fn list() -> &'static str {
            "nested:users:list"
        }

        #[get("/{id}")]
        #[skip_authorize]
        async fn show() -> &'static str {
            "nested:users:show"
        }

        #[get("/{id}/audit")]
        #[authorize(Permission::UserRead)]
        async fn audit() -> &'static str {
            "nested:users:audit"
        }

        mod admin {
            use uad_macros::*;

            #[get("/stats")]
            async fn stats() -> &'static str {
                "nested:users:admin:stats"
            }
        }
    }

    // Public wins over skip_authorize: no middleware, no permissions.
    #[public]
    #[skip_authorize]
    #[get("/mixed")]
    async fn mixed() -> &'static str {
        "nested:mixed"
    }

    // A nested #[controller] joins its prefix with the outer one and inherits
    // the outer middleware and permissions as controller-level rules.
    #[controller("/posts")]
    mod posts {
        use uad_macros::*;

        #[get]
        async fn feed() -> &'static str {
            "nested:posts:feed"
        }

        #[post]
        #[skip_authorize]
        async fn create() -> &'static str {
            "nested:posts:create"
        }

        #[public]
        #[get("/open")]
        async fn open() -> &'static str {
            "nested:posts:open"
        }
    }
}

#[uad_macros::controller("/ordered")]
#[uad_macros::middleware(auth)]
#[uad_macros::authorize(Permission::UserRead)]
mod ordered {
    use uad_macros::*;

    // The inner middleware is written ABOVE the inner controller, but the
    // inherited outer rules must still run first.
    #[middleware(logging)]
    #[controller("/inner")]
    mod inner {
        use uad_macros::*;

        #[get]
        async fn index() -> &'static str {
            "ordered:inner:index"
        }
    }

    // Same, for a middleware written below the inner controller.
    #[controller("/more")]
    #[middleware(cors)]
    mod more {
        use uad_macros::*;

        #[get]
        #[authorize(Permission::AdminAccess)]
        async fn index() -> &'static str {
            "ordered:more:index"
        }
    }
}

// An external submodule (`mod name;`) inside a controller is ignored: its
// routes are not prefixed and it does not inherit controller rules.
#[uad_macros::controller("/external")]
mod external_controller {
    use uad_macros::*;

    mod handlers;

    #[get]
    async fn root() -> &'static str {
        "external:root"
    }
}

// Controller-level attributes written ABOVE #[controller] relocate below it.
#[uad_macros::authorize(Permission::UserRead)]
#[uad_macros::middleware(auth)]
#[uad_macros::controller("/reports")]
mod reports {
    use uad_macros::*;

    #[get]
    async fn index() -> &'static str {
        "reports:index"
    }
}

#[uad_macros::controller("/posts/")]
mod posts {
    use uad_macros::*;

    #[get]
    async fn list() -> &'static str {
        "posts:list"
    }

    #[post("")]
    async fn create() -> &'static str {
        "posts:create"
    }

    #[middleware(auth)]
    #[get("/{id}")]
    async fn show() -> &'static str {
        "posts:show"
    }

    #[put("//{id}//edit")]
    async fn edit() -> &'static str {
        "posts:edit"
    }

    #[patch("/{id}")]
    #[public]
    async fn touch() -> &'static str {
        "posts:touch"
    }

    // Plain helper without a route macro is left alone.
    pub fn helper() -> u8 {
        1
    }
}

#[uad_macros::controller]
mod root {
    use uad_macros::*;

    #[get]
    async fn index() -> &'static str {
        "root:index"
    }
}

#[uad_macros::controller("/dedupe")]
#[uad_macros::middleware(auth)]
#[uad_macros::middleware(auth_middleware)]
mod dedupe {
    use uad_macros::*;

    #[get]
    async fn index() -> &'static str {
        "dedupe:index"
    }
}

#[uad_macros::controller("/perms")]
#[uad_macros::middleware(auth)]
#[uad_macros::authorize(Permission::UserRead)]
#[uad_macros::authorize(Permission::UserWrite, Permission::UserRead)]
mod perms {
    use uad_macros::*;

    #[get]
    async fn index() -> &'static str {
        "perms:index"
    }

    #[get("/extra")]
    #[authorize(Permission::AdminAccess)]
    async fn extra() -> &'static str {
        "perms:extra"
    }
}

#[uad_macros::controller("/")]
mod slash_prefix {
    use uad_macros::*;

    #[get("/slash-route")]
    async fn index() -> &'static str {
        "prefix:slash"
    }
}

#[uad_macros::controller("   ")]
mod blank_prefix {
    use uad_macros::*;

    #[get("/blank-route")]
    async fn route() -> &'static str {
        "prefix:blank"
    }

    #[post]
    async fn root() -> &'static str {
        "prefix:blank-root"
    }
}

#[uad_macros::controller("/api/")]
mod trailing_prefix {
    use uad_macros::*;

    #[get("/items")]
    async fn items() -> &'static str {
        "prefix:trailing-items"
    }

    #[post]
    async fn root() -> &'static str {
        "prefix:trailing-root"
    }
}

// An empty controller is valid and registers no routes.
#[uad_macros::controller("/empty")]
mod empty {}

#[uad_macros::controller("/mw")]
#[uad_macros::middleware(auth, logging)]
#[uad_macros::middleware(rate_limit(100), auth, rate_limit(100))]
mod middleware_controller {
    use uad_macros::*;

    // Controller middleware is applied first; the duplicate `auth` in the
    // route-level list is dropped while `cors` is appended.
    #[get]
    #[middleware(cors, auth)]
    async fn index() -> &'static str {
        "mw:index"
    }

    // Auth need not be the first entry; route-level authorize still sees it.
    #[post("/ordered")]
    #[middleware(logging, auth)]
    #[authorize(Permission::UserWrite)]
    async fn ordered() -> &'static str {
        "mw:ordered"
    }

    #[put("/public")]
    #[public]
    async fn public_route() -> &'static str {
        "mw:public"
    }
}

#[uad_macros::get("/standalone-mw")]
#[uad_macros::middleware(cors, rate_limit(25), logging, cors)]
async fn standalone_multi_middleware() -> &'static str {
    "standalone:multi-mw"
}

#[uad_macros::middleware(auth, rate_limit(5))]
#[uad_macros::get("/above-mw")]
async fn middleware_above_route_with_args() -> &'static str {
    "above:mw"
}

#[uad_macros::controller("/qualified")]
#[uad_macros::middleware(auth)]
#[uad_macros::authorize(crate::domain::permission::Permission::UserRead)]
mod qualified_permissions {
    use uad_macros::*;

    #[get]
    async fn index() -> &'static str {
        "qualified:index"
    }

    // Fully qualified path on the route, without importing `Permission`.
    #[put("/fully")]
    #[authorize(crate::domain::permission::Permission::AdminAccess)]
    async fn fully() -> &'static str {
        "qualified:fully"
    }

    // The same variant written both ways is deduplicated by variant.
    #[post("/mixed")]
    #[authorize(Permission::UserRead, crate::domain::permission::Permission::UserWrite)]
    async fn mixed() -> &'static str {
        "qualified:mixed"
    }
}

#[uad_macros::authorize(
    crate::domain::permission::Permission::UserRead,
    crate::domain::permission::Permission::UserWrite
)]
#[uad_macros::get("/qualified-standalone")]
#[uad_macros::middleware(auth)]
async fn fully_qualified_standalone() -> &'static str {
    "qualified:standalone"
}

#[uad_macros::get("/distinct/")]
async fn distinct_with_slash() -> &'static str {
    "distinct:slash"
}

#[uad_macros::get("/distinct")]
async fn distinct_without_slash() -> &'static str {
    "distinct:no-slash"
}

#[uad_macros::get("/standalone")]
async fn standalone() -> &'static str {
    "standalone"
}

#[uad_macros::options]
async fn bare_outside_controller() -> &'static str {
    "bare_outside"
}

// Standalone routes for the authorization-policy tests.
#[uad_macros::get("/auth/bare")]
#[uad_macros::authorize]
async fn auth_bare() -> &'static str {
    "auth:bare"
}

#[uad_macros::authorize]
#[uad_macros::get("/auth/bare-above")]
async fn auth_bare_above() -> &'static str {
    "auth:bare-above"
}

#[uad_macros::get("/auth/named")]
#[uad_macros::authorize("my_policy")]
async fn auth_named() -> &'static str {
    "auth:named"
}

#[uad_macros::get("/auth/named-perm")]
#[uad_macros::authorize("my_policy", Permission::UserRead)]
async fn auth_named_perm() -> &'static str {
    "auth:named-perm"
}

#[uad_macros::get("/auth/admin-only")]
#[uad_macros::authorize("admin_only")]
async fn auth_admin_only() -> &'static str {
    "auth:admin-only"
}

#[uad_macros::authorize("my_policy")]
#[uad_macros::get("/auth/above")]
async fn auth_above() -> &'static str {
    "auth:above"
}

#[uad_macros::get("/auth/and")]
#[uad_macros::authorize(Permission::UserRead)]
#[uad_macros::authorize("admin_only")]
async fn auth_and() -> &'static str {
    "auth:and"
}

#[uad_macros::get("/auth/current-user")]
#[uad_macros::authorize]
async fn auth_current_user(Extension(_user): Extension<CurrentUser>) -> &'static str {
    "auth:current-user"
}

// #[authorize] alone supplies authentication: no #[middleware(auth)] needed.
#[uad_macros::get("/authorize-only")]
#[uad_macros::authorize(Permission::UserRead)]
async fn authorize_only() -> &'static str {
    "authorize-only"
}

#[derive(serde::Deserialize)]
struct BindingSearch {
    #[serde(default)]
    verbose: bool,
}

#[uad_macros::get("/binding/{id}")]
#[uad_macros::authorize(Permission::UserRead)]
async fn binding_all(
    #[path] id: i32,
    #[query] q: BindingSearch,
    #[auth] user: CurrentUser,
) -> &'static str {
    if id.0 == 42 && q.0.verbose && !user.0.is_admin {
        "42:true:false"
    } else {
        "binding:all"
    }
}

#[uad_macros::get("/binding-auth")]
#[uad_macros::middleware(auth)]
async fn binding_auth_only(#[auth] user: CurrentUser) -> &'static str {
    if user.0.is_admin {
        "binding:admin"
    } else {
        "binding:user"
    }
}

#[uad_macros::controller("/policy")]
#[uad_macros::authorize("my_policy")]
mod policy_controller {
    use uad_macros::*;

    #[get]
    async fn guarded() -> &'static str {
        "policy:guarded"
    }

    #[get("/extra")]
    #[authorize(Permission::UserRead)]
    async fn extra() -> &'static str {
        "policy:extra"
    }

    #[get("/open")]
    #[skip_authorize]
    async fn open() -> &'static str {
        "policy:open"
    }
}

#[derive(Debug)]
struct Resolved {
    method: Method,
    path: &'static str,
    middlewares: &'static [MiddlewareKind],
    requirements: &'static [Requirement<Permission>],
    public: bool,
}

type RequirementSummary = (Option<&'static str>, Vec<Permission>);

fn summarized(requirements: &[Requirement<Permission>]) -> Vec<RequirementSummary> {
    requirements
        .iter()
        .map(|r| (r.policy, r.permissions.to_vec()))
        .collect()
}

fn perm(permissions: &[Permission]) -> RequirementSummary {
    (None, permissions.to_vec())
}

fn policy(name: &'static str, permissions: &[Permission]) -> RequirementSummary {
    (Some(name), permissions.to_vec())
}

fn empty_req() -> RequirementSummary {
    (None, Vec::new())
}

/// Each route is probed once with the HTTP method stored on its registration
/// through the shared server-like router (`build_router` merges routers that
/// share a path and applies the recorded middleware layers). The response
/// body identifies the handler, so a wrong method metadata value fails the
/// request instead of being silently papered over.
async fn resolve(reg: &RouteRegistrar) -> (String, Method) {
    let method = Method::from_bytes(reg.method.as_bytes()).unwrap_or_else(|e| {
        panic!(
            "invalid registered method {:?} for {}: {e}",
            reg.method, reg.path
        )
    });
    let uri = reg.path.replace("{id}", "1");
    let req = Request::builder()
        .method(method.clone())
        .uri(&uri)
        .body(Body::empty())
        .unwrap();
    let res = crate::build_router().oneshot(req).await.unwrap();
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "route {} {} did not answer with its registered method",
        reg.method,
        reg.path
    );
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (String::from_utf8(bytes.to_vec()).unwrap(), method)
}

async fn routes() -> HashMap<String, Resolved> {
    let mut out = HashMap::new();
    for reg in inventory::iter::<RouteRegistrar> {
        let (handler, method) = resolve(reg).await;
        let previous = out.insert(
            handler.clone(),
            Resolved {
                method,
                path: reg.path,
                middlewares: reg.middlewares,
                requirements: reg
                    .payload::<crate::state::AppState, Permission>()
                    .requirements,
                public: reg.public,
            },
        );
        assert!(previous.is_none(), "handler {handler} registered twice");
    }
    out
}

async fn route(handler: &str) -> Resolved {
    routes()
        .await
        .remove(handler)
        .unwrap_or_else(|| panic!("handler {handler} is not registered"))
}

#[tokio::test]
async fn registers_every_route_exactly_once() {
    let mut handlers: Vec<_> = routes().await.into_keys().collect();
    handlers.sort();
    assert_eq!(
        handlers,
        [
            "above:mw",
            "admin:audit",
            "admin:create_user",
            "admin:dashboard",
            "admin:list_users",
            "admin:profile",
            "admin:status",
            "auth:above",
            "auth:admin-only",
            "auth:and",
            "auth:bare",
            "auth:bare-above",
            "auth:current-user",
            "auth:named",
            "auth:named-perm",
            "authorize-only",
            "bare_outside",
            "binding:admin",
            "binding:all",
            "dedupe:index",
            "distinct:no-slash",
            "distinct:slash",
            "external:root",
            "mw:index",
            "mw:ordered",
            "mw:public",
            "nested:mixed",
            "nested:posts:create",
            "nested:posts:feed",
            "nested:posts:open",
            "nested:root",
            "nested:users:admin:stats",
            "nested:users:audit",
            "nested:users:list",
            "nested:users:show",
            "ordered:inner:index",
            "ordered:more:index",
            "perms:extra",
            "perms:index",
            "policy:extra",
            "policy:guarded",
            "policy:open",
            "posts:create",
            "posts:edit",
            "posts:list",
            "posts:show",
            "posts:touch",
            "prefix:blank",
            "prefix:blank-root",
            "prefix:slash",
            "prefix:trailing-items",
            "prefix:trailing-root",
            "qualified:fully",
            "qualified:index",
            "qualified:mixed",
            "qualified:standalone",
            "reports:index",
            "root:index",
            "standalone",
            "standalone:multi-mw",
            "users:create",
            "users:health",
            "users:list",
            "users:me",
            "users:remove",
            "users:show",
        ]
    );
}

#[tokio::test]
async fn bare_route_maps_to_controller_prefix() {
    let r = route("users:list").await;
    assert_eq!((r.method, r.path), (Method::GET, "/users"));

    let r = route("users:create").await;
    assert_eq!((r.method, r.path), (Method::POST, "/users"));
}

#[tokio::test]
async fn empty_string_path_maps_to_controller_prefix() {
    let r = route("posts:create").await;
    assert_eq!((r.method, r.path), (Method::POST, "/posts"));
}

#[tokio::test]
async fn controller_prefix_and_paths_are_normalized() {
    assert_eq!(route("users:show").await.path, "/users/{id}");
    assert_eq!(route("users:remove").await.path, "/users/{id}");
    assert_eq!(route("posts:list").await.path, "/posts");

    let r = route("posts:edit").await;
    assert_eq!((r.method, r.path), (Method::PUT, "/posts/{id}/edit"));

    let r = route("posts:touch").await;
    assert_eq!((r.method, r.path), (Method::PATCH, "/posts/{id}"));
}

#[tokio::test]
async fn controller_without_prefix_and_bare_route_outside_controller_map_to_root() {
    let r = route("root:index").await;
    assert_eq!((r.method, r.path), (Method::GET, "/"));

    let r = route("bare_outside").await;
    assert_eq!((r.method, r.path), (Method::OPTIONS, "/"));

    let r = route("standalone").await;
    assert_eq!((r.method, r.path), (Method::GET, "/standalone"));
}

#[tokio::test]
async fn controller_middleware_is_applied_to_every_route() {
    for handler in ["users:list", "users:show", "users:me"] {
        assert_eq!(
            route(handler).await.middlewares,
            [MiddlewareKind::Auth],
            "{handler}"
        );
    }
}

#[tokio::test]
async fn explicit_and_controller_middleware_are_deduplicated() {
    assert_eq!(route("users:me").await.middlewares, [MiddlewareKind::Auth]);
}

#[tokio::test]
async fn authorize_becomes_requirement_without_authorize_middleware() {
    let r = route("users:create").await;
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(summarized(r.requirements), [perm(&[Permission::UserWrite])]);
}

#[tokio::test]
async fn authorize_above_route_macro_works_and_dedupes_permissions() {
    let r = route("users:remove").await;
    assert_eq!(r.method, Method::DELETE);
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(summarized(r.requirements), [perm(&[Permission::UserRead])]);
}

#[tokio::test]
async fn public_routes_opt_out_of_controller_middleware() {
    let r = route("users:health").await;
    assert!(r.public);
    assert!(r.middlewares.is_empty());
    assert!(r.requirements.is_empty());
}

#[tokio::test]
async fn public_below_route_macro_is_recognized() {
    assert!(route("posts:touch").await.public);
}

#[tokio::test]
async fn route_level_middleware_without_controller_middleware() {
    assert_eq!(
        route("posts:show").await.middlewares,
        [MiddlewareKind::Auth]
    );
    assert!(route("posts:list").await.middlewares.is_empty());
    assert!(route("standalone").await.middlewares.is_empty());
}

#[tokio::test]
async fn non_public_routes_default_to_not_public() {
    for handler in ["users:list", "posts:list", "standalone"] {
        assert!(!route(handler).await.public, "{handler}");
    }
}

#[tokio::test]
async fn controller_authorize_is_applied_to_every_route() {
    let r = route("admin:dashboard").await;
    assert_eq!((r.method, r.path), (Method::GET, "/admin"));
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(r.requirements),
        [perm(&[Permission::AdminAccess])]
    );
}

#[tokio::test]
async fn controller_and_route_requirements_are_kept_separate_in_order() {
    let r = route("admin:create_user").await;
    assert_eq!((r.method, r.path), (Method::POST, "/admin/users"));
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(r.requirements),
        [
            perm(&[Permission::AdminAccess]),
            perm(&[Permission::UserWrite]),
        ]
    );
}

#[tokio::test]
async fn repeated_controller_permission_exists_in_separate_requirements() {
    let r = route("admin:list_users").await;
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(r.requirements),
        [
            perm(&[Permission::AdminAccess]),
            perm(&[Permission::AdminAccess, Permission::UserRead]),
        ]
    );
}

#[tokio::test]
async fn public_routes_opt_out_of_controller_authorize() {
    let r = route("admin:status").await;
    assert!(r.public);
    assert!(r.middlewares.is_empty());
    assert!(r.requirements.is_empty());
}

#[tokio::test]
async fn controller_attributes_above_controller_macro_are_applied() {
    let r = route("reports:index").await;
    assert_eq!((r.method, r.path), (Method::GET, "/reports"));
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(summarized(r.requirements), [perm(&[Permission::UserRead])]);
}

#[test]
fn all_routes_merge_into_one_router_without_conflicts() {
    let _: axum::Router = crate::build_router();
}

#[test]
fn handlers_stay_callable_and_helpers_are_untouched() {
    assert_eq!(posts::helper(), 1);
}

#[tokio::test]
async fn nested_controller_runs_inherited_middleware_first() {
    // Inner `#[middleware(logging)]` is written above the inner controller.
    let r = route("ordered:inner:index").await;
    assert_eq!((r.method, r.path), (Method::GET, "/ordered/inner"));
    assert_eq!(
        r.middlewares,
        [MiddlewareKind::Auth, MiddlewareKind::Logging]
    );
    assert_eq!(summarized(r.requirements), [perm(&[Permission::UserRead])]);

    // Inner `#[middleware(cors)]` is written below the inner controller; the
    // inherited auth still comes first, and route permissions follow the
    // controller ones.
    let r = route("ordered:more:index").await;
    assert_eq!((r.method, r.path), (Method::GET, "/ordered/more"));
    assert_eq!(r.middlewares, [MiddlewareKind::Auth, MiddlewareKind::Cors]);
    assert_eq!(
        summarized(r.requirements),
        [
            perm(&[Permission::UserRead]),
            perm(&[Permission::AdminAccess]),
        ]
    );
}

#[tokio::test]
async fn public_route_with_skip_authorize_is_public_only() {
    let r = route("nested:mixed").await;
    assert_eq!((r.method, r.path), (Method::GET, "/nested/mixed"));
    assert!(r.public);
    assert!(r.middlewares.is_empty());
    assert!(r.requirements.is_empty());
}

#[test]
fn external_submodule_inside_controller_is_ignored() {
    let paths: Vec<&'static str> = inventory::iter::<RouteRegistrar>()
        .map(|reg| reg.path)
        .collect();
    assert!(paths.contains(&"/external"));
    assert!(
        paths
            .iter()
            .all(|path| !path.starts_with("/external/handlers")),
        "external module routes must stay unprefixed: {paths:?}"
    );
}

#[tokio::test]
async fn shared_path_methods_merge_and_middleware_layers_apply() {
    let app = crate::build_router();

    // GET and POST on /nested/posts are two registrations merged by path.
    for (method, expected) in [
        (Method::GET, "nested:posts:feed"),
        (Method::POST, "nested:posts:create"),
    ] {
        let req = Request::builder()
            .method(method)
            .uri("/nested/posts")
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(String::from_utf8(bytes.to_vec()).unwrap(), expected);
    }

    // Public route: no layers run, no CurrentUser extension is needed.
    let req = Request::builder()
        .method(Method::GET)
        .uri("/users/health")
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn controller_duplicate_middleware_attributes_are_deduplicated() {
    let r = route("dedupe:index").await;
    assert_eq!((r.method, r.path), (Method::GET, "/dedupe"));
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
}

#[tokio::test]
async fn multiple_controller_authorize_attributes_merge_in_order() {
    let r = route("perms:index").await;
    assert_eq!((r.method, r.path), (Method::GET, "/perms"));
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(r.requirements),
        [
            perm(&[Permission::UserRead]),
            perm(&[Permission::UserWrite, Permission::UserRead]),
        ]
    );

    let extra = route("perms:extra").await;
    assert_eq!((extra.method, extra.path), (Method::GET, "/perms/extra"));
    assert_eq!(extra.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(extra.requirements),
        [
            perm(&[Permission::UserRead]),
            perm(&[Permission::UserWrite, Permission::UserRead]),
            perm(&[Permission::AdminAccess]),
        ]
    );
}

#[tokio::test]
async fn nested_modules_and_controllers_inherit_prefix_middleware_and_permissions() {
    let root = route("nested:root").await;
    assert_eq!((root.method, root.path), (Method::GET, "/nested"));
    assert_eq!(root.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(root.requirements),
        [perm(&[Permission::AdminAccess])]
    );

    let list = route("nested:users:list").await;
    assert_eq!((list.method, list.path), (Method::GET, "/nested/users"));
    assert_eq!(
        summarized(list.requirements),
        [perm(&[Permission::AdminAccess])]
    );

    let show = route("nested:users:show").await;
    assert_eq!(
        (show.method, show.path),
        (Method::GET, "/nested/users/{id}")
    );
    assert_eq!(show.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(summarized(show.requirements), [empty_req()]);

    let audit = route("nested:users:audit").await;
    assert_eq!(
        (audit.method, audit.path),
        (Method::GET, "/nested/users/{id}/audit")
    );
    assert_eq!(
        summarized(audit.requirements),
        [
            perm(&[Permission::AdminAccess]),
            perm(&[Permission::UserRead]),
        ]
    );

    let stats = route("nested:users:admin:stats").await;
    assert_eq!(
        (stats.method, stats.path),
        (Method::GET, "/nested/users/admin/stats")
    );
    assert_eq!(stats.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(stats.requirements),
        [perm(&[Permission::AdminAccess])]
    );

    let feed = route("nested:posts:feed").await;
    assert_eq!((feed.method, feed.path), (Method::GET, "/nested/posts"));
    assert_eq!(feed.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(feed.requirements),
        [perm(&[Permission::AdminAccess])]
    );

    let create = route("nested:posts:create").await;
    assert_eq!(
        (create.method, create.path),
        (Method::POST, "/nested/posts")
    );
    assert_eq!(create.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(summarized(create.requirements), [empty_req()]);

    let open = route("nested:posts:open").await;
    assert_eq!(
        (open.method, open.path),
        (Method::GET, "/nested/posts/open")
    );
    assert!(open.public);
    assert!(open.middlewares.is_empty());
    assert!(open.requirements.is_empty());
}

#[tokio::test]
async fn skip_authorize_opts_out_of_controller_permissions_only() {
    let profile = route("admin:profile").await;
    assert_eq!(
        (profile.method, profile.path),
        (Method::GET, "/admin/profile")
    );
    assert_eq!(profile.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(summarized(profile.requirements), [empty_req()]);

    let audit = route("admin:audit").await;
    assert_eq!((audit.method, audit.path), (Method::GET, "/admin/audit"));
    assert_eq!(audit.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(audit.requirements),
        [empty_req(), perm(&[Permission::UserRead])]
    );
}

#[tokio::test]
async fn controller_prefix_forms_are_normalized() {
    let r = route("prefix:slash").await;
    assert_eq!((r.method, r.path), (Method::GET, "/slash-route"));

    let r = route("prefix:blank").await;
    assert_eq!((r.method, r.path), (Method::GET, "/blank-route"));

    let r = route("prefix:blank-root").await;
    assert_eq!((r.method, r.path), (Method::POST, "/"));

    let r = route("prefix:trailing-items").await;
    assert_eq!((r.method, r.path), (Method::GET, "/api/items"));

    let r = route("prefix:trailing-root").await;
    assert_eq!((r.method, r.path), (Method::POST, "/api"));
}

#[tokio::test]
async fn trailing_slash_is_a_distinct_route_from_no_slash() {
    let slash = route("distinct:slash").await;
    let no_slash = route("distinct:no-slash").await;
    assert_eq!((slash.method, slash.path), (Method::GET, "/distinct/"));
    assert_eq!((no_slash.method, no_slash.path), (Method::GET, "/distinct"));
}

#[test]
fn empty_controller_registers_no_routes() {
    assert!(
        inventory::iter::<RouteRegistrar>()
            .into_iter()
            .all(|reg| reg.path != "/empty")
    );
}

#[tokio::test]
async fn route_middleware_list_preserves_order_and_deduplicates() {
    let r = route("standalone:multi-mw").await;
    assert_eq!((r.method, r.path), (Method::GET, "/standalone-mw"));
    assert_eq!(
        r.middlewares,
        [
            MiddlewareKind::Cors,
            MiddlewareKind::RateLimit(25),
            MiddlewareKind::Logging,
        ]
    );
}

#[tokio::test]
async fn parameterized_middleware_above_route_is_relocated() {
    let r = route("above:mw").await;
    assert_eq!((r.method, r.path), (Method::GET, "/above-mw"));
    assert_eq!(
        r.middlewares,
        [MiddlewareKind::Auth, MiddlewareKind::RateLimit(5)]
    );
}

#[tokio::test]
async fn controller_middleware_list_propagates_in_order() {
    let r = route("mw:index").await;
    assert_eq!((r.method, r.path), (Method::GET, "/mw"));
    assert_eq!(
        r.middlewares,
        [
            MiddlewareKind::Auth,
            MiddlewareKind::Logging,
            MiddlewareKind::RateLimit(100),
            MiddlewareKind::Cors,
        ]
    );
}

#[tokio::test]
async fn controller_lists_merge_with_route_middleware_before_authorize() {
    let r = route("mw:ordered").await;
    assert_eq!((r.method, r.path), (Method::POST, "/mw/ordered"));
    assert_eq!(
        r.middlewares,
        [
            MiddlewareKind::Auth,
            MiddlewareKind::Logging,
            MiddlewareKind::RateLimit(100),
        ]
    );
    assert_eq!(summarized(r.requirements), [perm(&[Permission::UserWrite])]);
}

#[tokio::test]
async fn public_route_opts_out_of_controller_middleware_list() {
    let r = route("mw:public").await;
    assert_eq!((r.method, r.path), (Method::PUT, "/mw/public"));
    assert!(r.public);
    assert!(r.middlewares.is_empty());
    assert!(r.requirements.is_empty());
}

#[tokio::test]
async fn fully_qualified_permission_paths_work_on_controller_and_route() {
    let r = route("qualified:index").await;
    assert_eq!((r.method, r.path), (Method::GET, "/qualified"));
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(summarized(r.requirements), [perm(&[Permission::UserRead])]);

    let r = route("qualified:fully").await;
    assert_eq!((r.method, r.path), (Method::PUT, "/qualified/fully"));
    assert_eq!(
        summarized(r.requirements),
        [
            perm(&[Permission::UserRead]),
            perm(&[Permission::AdminAccess]),
        ]
    );

    let r = route("qualified:standalone").await;
    assert_eq!((r.method, r.path), (Method::GET, "/qualified-standalone"));
    assert_eq!(
        summarized(r.requirements),
        [perm(&[Permission::UserRead, Permission::UserWrite])]
    );
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
}

#[tokio::test]
async fn fully_qualified_and_short_permissions_deduplicate_by_variant() {
    let r = route("qualified:mixed").await;
    assert_eq!((r.method, r.path), (Method::POST, "/qualified/mixed"));
    assert_eq!(r.middlewares, [MiddlewareKind::Auth]);
    assert_eq!(
        summarized(r.requirements),
        [
            perm(&[Permission::UserRead]),
            perm(&[Permission::UserRead, Permission::UserWrite]),
        ]
    );
}

#[tokio::test]
async fn model_binding_extractors_work_end_to_end() {
    let user = Some(CurrentUser {
        permissions: vec![Permission::UserRead],
        is_admin: false,
    });
    let (status, body) = respond(
        test_auth_with(user),
        Method::GET,
        "/binding/42?verbose=true",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "42:true:false");

    // #[auth] with #[middleware(auth)] authenticates without running a policy.
    let app = crate::build_router();
    let req = Request::builder()
        .method(Method::GET)
        .uri("/binding-auth")
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&body[..], b"binding:admin");
}

type TestAuth = Arc<Authorization<CurrentUser, Permission>>;

fn test_auth_with(user: Option<CurrentUser>) -> TestAuth {
    Arc::new(
        Authorization::new(move |_headers: axum::http::HeaderMap| {
            let user = user.clone();
            async move { user }
        })
        .default_policy(Policy::require_all())
        .add_policy(
            "my_policy",
            Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin),
        )
        .add_policy(
            "admin_only",
            Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin),
        )
        .on_unauthorized(|_| (StatusCode::UNAUTHORIZED, "giriş yapın"))
        .on_forbidden(|_| (StatusCode::FORBIDDEN, "yetkiniz yok")),
    )
}

fn test_auth_with_policy_forbidden(user: Option<CurrentUser>) -> TestAuth {
    Arc::new(
        Authorization::new(move |_headers: axum::http::HeaderMap| {
            let user = user.clone();
            async move { user }
        })
        .default_policy(Policy::require_all())
        .add_policy(
            "my_policy",
            Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin),
        )
        .add_policy(
            "admin_only",
            Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin)
                .on_forbidden(|_| (StatusCode::FORBIDDEN, "admin gerekli")),
        )
        .on_unauthorized(|_| (StatusCode::UNAUTHORIZED, "giriş yapın"))
        .on_forbidden(|_| (StatusCode::FORBIDDEN, "yetkiniz yok")),
    )
}

async fn respond(auth: TestAuth, method: Method, uri: &str) -> (StatusCode, String) {
    let app = crate::build_router_with_auth(auth);
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn authorization_returns_custom_unauthorized_response() {
    for uri in ["/auth/bare", "/authorize-only", "/policy/open"] {
        let (status, body) = respond(test_auth_with(None), Method::GET, uri).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(body, "giriş yapın", "{uri}");
    }
}

#[tokio::test]
async fn authorization_returns_custom_forbidden_response() {
    let user = Some(CurrentUser {
        permissions: vec![],
        is_admin: false,
    });
    let (status, body) = respond(test_auth_with(user), Method::GET, "/authorize-only").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body, "yetkiniz yok");
}

#[tokio::test]
async fn named_policy_forbidden_response_overrides_global() {
    let user = Some(CurrentUser {
        permissions: vec![],
        is_admin: false,
    });
    let (status, body) = respond(
        test_auth_with_policy_forbidden(user),
        Method::GET,
        "/auth/admin-only",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body, "admin gerekli");
}

#[tokio::test]
async fn named_policy_replaces_default_policy() {
    let admin = Some(CurrentUser {
        permissions: vec![],
        is_admin: true,
    });
    let (status, body) = respond(test_auth_with(admin), Method::GET, "/auth/admin-only").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "auth:admin-only");

    let admin = Some(CurrentUser {
        permissions: vec![],
        is_admin: true,
    });
    let (status, _) = respond(test_auth_with(admin), Method::GET, "/authorize-only").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn bare_authorize_skips_default_policy() {
    let auth: TestAuth = Arc::new(
        Authorization::new(|_headers: axum::http::HeaderMap| async move {
            Some(CurrentUser {
                permissions: vec![],
                is_admin: false,
            })
        })
        .default_policy(Policy::new(|_ctx: &Context<CurrentUser, Permission>| false))
        .add_policy(
            "my_policy",
            Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin),
        )
        .add_policy(
            "admin_only",
            Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin),
        ),
    );
    for uri in ["/auth/bare", "/auth/bare-above", "/policy/open"] {
        let (status, _) = respond(auth.clone(), Method::GET, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
    }
}

#[tokio::test]
async fn bare_authorize_rejects_invalid_credentials() {
    let auth: TestAuth = Arc::new(
        Authorization::new(|_headers: axum::http::HeaderMap| async move { None::<CurrentUser> })
            .add_policy(
                "my_policy",
                Policy::new(|_ctx: &Context<CurrentUser, Permission>| true),
            )
            .add_policy(
                "admin_only",
                Policy::new(|_ctx: &Context<CurrentUser, Permission>| true),
            ),
    );
    let (status, _) = respond(auth, Method::GET, "/auth/bare").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn controller_and_route_requirements_are_both_enforced() {
    let not_admin = Some(CurrentUser {
        permissions: vec![Permission::UserRead],
        is_admin: false,
    });
    let (status, _) = respond(test_auth_with(not_admin), Method::GET, "/policy/extra").await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let admin_without_read = Some(CurrentUser {
        permissions: vec![],
        is_admin: true,
    });
    let (status, _) = respond(
        test_auth_with(admin_without_read),
        Method::GET,
        "/policy/extra",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let admin = Some(CurrentUser {
        permissions: vec![],
        is_admin: true,
    });
    let (status, body) = respond(test_auth_with(admin), Method::GET, "/policy").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "policy:guarded");

    let admin_with_read = Some(CurrentUser {
        permissions: vec![Permission::UserRead],
        is_admin: true,
    });
    let (status, body) = respond(
        test_auth_with(admin_with_read),
        Method::GET,
        "/policy/extra",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "policy:extra");
}

#[tokio::test]
async fn skip_authorize_keeps_authentication_only() {
    let user = Some(CurrentUser {
        permissions: vec![],
        is_admin: false,
    });
    let (status, body) = respond(test_auth_with(user), Method::GET, "/policy/open").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "policy:open");
}

#[test]
fn undefined_policy_panics_at_startup() {
    let auth: TestAuth = Arc::new(Authorization::new(
        |_headers: axum::http::HeaderMap| async move { None::<CurrentUser> },
    ));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = crate::build_router_with_auth(auth);
    }));
    let payload = result.expect_err("undefined policy must panic at startup");
    let msg = if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_string()
    } else {
        panic!("unexpected panic payload");
    };
    assert!(msg.contains("undefined policy"), "{msg}");
    assert!(
        msg.contains("my_policy") || msg.contains("admin_only"),
        "{msg}"
    );
}

#[tokio::test]
async fn authorize_policies_and_permissions_are_recorded() {
    let r = route("auth:named").await;
    assert!(r.middlewares.is_empty());
    assert_eq!(summarized(r.requirements), [policy("my_policy", &[])]);

    let r = route("auth:named-perm").await;
    assert_eq!(
        summarized(r.requirements),
        [policy("my_policy", &[Permission::UserRead])]
    );

    let r = route("auth:bare").await;
    assert!(r.middlewares.is_empty());
    assert_eq!(summarized(r.requirements), [empty_req()]);

    let r = route("auth:and").await;
    assert_eq!(
        summarized(r.requirements),
        [perm(&[Permission::UserRead]), policy("admin_only", &[])]
    );

    let r = route("auth:current-user").await;
    assert_eq!(summarized(r.requirements), [empty_req()]);

    let r = route("authorize-only").await;
    assert!(r.middlewares.is_empty());
    assert_eq!(summarized(r.requirements), [perm(&[Permission::UserRead])]);

    let r = route("policy:guarded").await;
    assert_eq!(summarized(r.requirements), [policy("my_policy", &[])]);

    let r = route("policy:extra").await;
    assert_eq!(
        summarized(r.requirements),
        [policy("my_policy", &[]), perm(&[Permission::UserRead])]
    );

    let r = route("policy:open").await;
    assert_eq!(summarized(r.requirements), [empty_req()]);
}

#[tokio::test]
async fn authorize_above_and_below_route_macro_are_equivalent() {
    assert_eq!(
        summarized(route("auth:above").await.requirements),
        summarized(route("auth:named").await.requirements),
    );
    assert_eq!(
        summarized(route("auth:bare-above").await.requirements),
        summarized(route("auth:bare").await.requirements),
    );
}

# uad

`uad` is a batteries-included Axum framework for writing REST APIs with
attribute macros. The repository is a Cargo workspace with three publishable
crates and an example crate:

- **`uad`** (`uad/`) — runtime crate: route registration and router builder,
  authorization policies, validation helpers, default state and OpenAPI
  runtime merging. It re-exports every macro, so an application adds **only
  `uad`** as a normal dependency. The optional `openapi` feature enables typed
  route metadata and runtime merging of build-time schemas.
- **`uad-macros`** (`uad-macros/`) — the `proc-macro` crate: `get`/`post`/…,
  `controller`, `middleware`, `authorize`, `public`, `skip_authorize`,
  `validator`. It emits framework types through `::uad::...` and keeps
  application-owned types (`crate::state::AppState`,
  `crate::domain::permission::Permission`) on their `crate::` paths. With its
  `openapi` feature (forwarded by `uad/openapi`) route macros also record
  OpenAPI metadata on each registration.
- **`uad-openapi`** (`uad-openapi/`) — build-time OpenAPI 3.1 schema scanner.
  Applications add it as a **`build-dependency`** only; it scans the
  application's Rust sources with `syn`, resolves modules, imports, re-exports,
  type aliases and single-field newtypes, reads serde/validation attributes
  when present (otherwise using Rust names), and writes
  `$OUT_DIR/schemas.json` for the `uad` runtime to merge. It never modifies
  source files and does not require or generate serde derives/implementations.

```toml
[dependencies]
uad = "0.4.2"
```

## Quick start

```rust
// Cargo.toml: uad = "0.4.2" (the only dependency you add)
use std::sync::Arc;
use axum::Extension;
use uad::auth::{Authorization, HasPermissions, Policy};
use uad::*;

pub mod state {
    #[derive(Clone)]
    pub struct AppState;
}

pub mod domain {
    pub mod permission {
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Permission {
            UserRead,
        }
    }
}

#[derive(Clone)]
pub struct CurrentUser {
    pub permissions: Vec<domain::permission::Permission>,
}

impl HasPermissions<domain::permission::Permission> for CurrentUser {
    fn has(&self, permission: &domain::permission::Permission) -> bool {
        self.permissions.contains(permission)
    }
}

#[get("/users")]
#[authorize(domain::permission::Permission::UserRead)]
async fn list_users(Extension(user): Extension<CurrentUser>) -> &'static str {
    let _ = user;
    "users"
}

#[tokio::main]
async fn main() {
    let auth = Arc::new(Authorization::new(|_headers| async {
        Some(CurrentUser {
            permissions: vec![domain::permission::Permission::UserRead],
        })
    }));
    let app = uad::routing::build_router(Arc::new(state::AppState), auth);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
```

Only `state`/`Permission`/`CurrentUser` are application-owned. Routing,
authorization, validation error handling and middleware layers are provided by
`uad`; see `examples/example-http-server` for the full runnable app.

## Why it exists

- **No manual route list.** Each `#[get]`/`#[post]`/… submits a
  `::uad::routing::RouteRegistrar` through `inventory`; `uad::routing::build_router`
  merges the entries by full path.
- **Authorization travels with the route.** The macro records each
  `#[authorize(...)]` requirement (named policy and `Permission` variants) and
  the middleware kinds in the registration, and the router applies them, so a
  handler cannot forget its `#[authorize]`.
- **Compile-time guards.** Duplicate method + path pairs, extracting
  `CurrentUser` without auth, `#[public]` combined with auth or `#[authorize]`,
  malformed `#[authorize(...)]` arguments and `#[cfg_attr]` routes (also
  nested ones) inside a controller are rejected while compiling, not at
  runtime.
- **Startup duplicate check.** The compiler sees one module at a time, so the
  generated `method_router_fn` scans `inventory` entries when the router is
  built. A route that matches another registration (same method and route
  shape, in any module or controller) panics with both paths instead of
  letting Axum fail with a generic message.
- **Controllers without a boilerplate prefix.** `#[controller("/api/users")]`
  prefixes every route in the module and maps bare `#[get]` to the prefix
  itself.

## Expansion flow

Attribute macros expand outside-in, so `#[controller]` runs before the route
macros inside it:

```text
handlers/users.rs
        │
        │  #[controller("/api/users")]       uad-macros/src/router/controller.rs
        ├─ prefix route paths, detect duplicate method+path pairs
        ├─ copy controller-level #[middleware]/#[authorize] onto every
        │  non-#[public] route
        ▼
        │  #[get] / #[post] ...             uad-macros/src/router/route.rs
        ├─ consume #[middleware], #[authorize], #[public]
        ├─ validate auth/authorize/CurrentUser combinations
        ├─ emit the original fn
        ├─ emit __route_method_router_<fn>() -> MethodRouter<Arc<AppState>>
        └─ inventory::submit! { RouteRegistrar::new(..) }
        ▼
uad::routing::build_router (startup)
        ├─ inventory::iter::<RouteRegistrar>()
        ├─ authenticate and check #[authorize(...)] requirements unless public
        ├─ apply logging / rate_limit / cors layers
        ├─ merge MethodRouters that share a path
        └─ with_state(Arc<AppState>)
        ▼
Axum Router
```

`#[middleware]`, `#[authorize]` and `#[public]` are inert markers: they are read
by the route macro (or by `#[controller]`). When written **above** their owner,
they expand first, so `uad-macros/src/router/common.rs::relocate_below_owner` re-emits them
directly below the owner instead of using a thread-local side channel.

## Crate layout

| Path | Responsibility |
|---|---|
| `uad/src/lib.rs` | Runtime re-exports (`axum`, `inventory`, `uad-macros::*`) and modules. |
| `uad/src/routing.rs` | `RouteRegistrar`, `RoutePayload`, `MiddlewareKind`, `build_router`, logging/rate-limit/CORS layers. |
| `uad/src/auth.rs` | `Requirement`, `Authorization`, `Policy`, `Context`, `HasPermissions`, `protect`. |
| `uad/src/validation.rs` | `Validator`, `validate_entity`, `ValidationError`. |
| `uad/src/state.rs` | Default extensible `AppState`. |
| `uad/src/error.rs` | `ApiError`, `ApiResult`, RFC 7807 `ProblemDetails`. |
| `uad/src/openapi.rs` | Minimal `OpenApi::from_inventory` document (feature off) and `OpenApi::from_bundle` runtime merge/verification plus `schemas!` (feature `openapi`). |
| `uad-macros/src/lib.rs` | Proc-macro entry points (`get`, `post`, …, `controller`, `middleware`, `authorize`, `public`, `validator`). |
| `uad-macros/src/router/*.rs` | Route/controller/middleware/authorize expansion and attribute helpers. |
| `uad-macros/src/validator/mod.rs` | `#[validator(Validator, param)]` expansion and parameter lookup. |
| `uad-openapi/src/*.rs` | Build-time source scanner, `openapi.toml` parser, type resolver, schema/component generator and `Builder` (`uad-openapi` crate). |
| `uad/tests/` | Route, body, head, validator, conflict, OpenAPI and trybuild UI tests (see [Tests](#tests)). |
| `examples/restaurant-menu/` | End-to-end OpenAPI example: `uad` with `openapi`, `uad-openapi` in `build.rs`, `openapi.toml`, runtime merge and an OpenAPI 3.1 validator test. |

## Macros

### Route macros

`get`, `post`, `put`, `delete`, `patch`, `head`, `options`.

```rust
// Outside a controller the path is absolute; bare means "/".
#[get("/health")]
pub async fn health_check(State(_state): State<Arc<AppState>>) -> &'static str {
    "ok"
}
```

```rust
#[controller("/api/users")]
pub mod users_controller {
    use super::*;

    // Bare #[get] is the controller prefix: GET /api/users
    #[get]
    #[authorize(Permission::UserRead)]
    pub async fn search_users(
        State(state): State<Arc<AppState>>,
        Query(q): Query<AdQuery>,
    ) -> AppResult<Json<Vec<AdUser>>> {
        users::search_users(&state, q).await
    }

    // GET /api/users/page
    #[get("page")]
    #[authorize(Permission::UserRead)]
    pub async fn search_users_page(/* … */) -> /* … */ {
        // …
    }

    // POST /api/users
    #[post]
    #[authorize(Permission::UserCreate)]
    #[validator(CreateUserBodyValidator, body)]
    pub async fn create_user(
        State(state): State<Arc<AppState>>,
        Extension(current_user): Extension<CurrentUser>,
        Json(body): Json<CreateUserBody>,
    ) -> AppResult<Json<String>> {
        users::create_user(&state, &current_user, body).await
    }
}
```

`#[authorize]` includes authentication: a controller- or route-level
`#[authorize(...)]` protects a route without a separate `#[middleware(auth)]`.
`#[middleware(auth)]` alone authenticates without running a policy. A
controller that mixes public and session-only routes keeps the controller-level
`#[authorize(...)]` and marks the exception `#[public]` (see the
`oidc_identity_controller` example below).

Rules:

- The attribute takes a string literal path or nothing (bare). Bare inside a
  controller means the prefix; bare outside means `/`.
- A handler may have **exactly one** route macro.
- A route macro may coexist with `#[middleware]`, `#[authorize]`, `#[public]`
  and `#[validator]`; those are consumed or kept as appropriate.
- `#[authorize]` includes authentication. A handler that extracts `CurrentUser`
  must have `#[authorize]` or `#[middleware(auth)]` on the route or its
  controller.
- `#[public]` cannot be combined with `#[middleware(auth)]` or `#[authorize]`
  on the same route.

What the macro emits (simplified):

```rust
#[doc(hidden)]
fn __route_method_router_search_users() -> axum::routing::MethodRouter<Arc<AppState>> {
    // scans inventory::iter::<RouteRegistrar>() and panics when another
    // registration has the same method and route shape
    axum::routing::get(search_users)
}

inventory::submit! {
    ::uad::routing::RouteRegistrar {
        method: "GET",
        path: "/api/users",
        method_router_fn: __route_method_router_search_users,
        requirements: &[::uad::auth::Requirement {
            policy: None,
            permissions: &[crate::domain::permission::Permission::UserRead],
        }],
        middlewares: &[],
        public: false,
    }
}
```

When permissions are present, a hidden `const _: () = { use Permission; … };`
is also emitted that re-emits the original permission paths (short or fully
qualified), so IDE "go to definition" inside the attribute still lands on the
enum.

### Model binding (`#[query]`, `#[path]`, `#[auth]`, `#[body]`, `#[state]`, `#[service]`)

Route macros read parameter attributes and wrap the parameter in the matching
Axum extractor (both the pattern and the type), so the bound variable holds the
extractor's inner value — no `.0` access needed:

```rust
#[post("/users")]
#[authorize(Permission::UserCreate)]
#[validator(CreateUserValidator, body)]
pub async fn create_user(
    state: State<Arc<AppState>>,      // explicit extractor: unchanged
    #[body] body: CreateUserBody,     // -> Json(body): Json<CreateUserBody> (moved last)
) -> ApiResult<UserDto> {              // -> Result<Json<UserDto>, ApiError>
    // `body` is the inner `CreateUserBody`, `user` the inner `CurrentUser`, …
    users::create(&state, body).await?  // `?` -> ApiError / Problem Details
}
```

| Marker | Transformation | Requirement |
|---|---|---|
| `#[query] name: T` | `Query(name): Query<T>` | `T: Deserialize` |
| `#[path] name: T` | `Path(name): Path<T>` | `T: Deserialize` |
| `#[auth] name: T` | `Extension(name): Extension<T>` | `T: Clone + Send + Sync + 'static`; marks the route as needing auth |
| `#[service] name: T` | `Extension(name): Extension<T>` | `T: Clone + Send + Sync + 'static`; injected from an axum extension layer |
| `#[body] name: T` | `Json(name): Json<T>` | `T: Deserialize`; moved to the last parameter |
| `#[state] name: T` | `State(name): State<Arc<T>>` | none (application state, attached by `build_router`) |

Rules and diagnostics:

- Markers are bare (`#[query]`, not `#[query(...)]`); arguments are a compile
  error: `#[query] takes no arguments`.
- A parameter can carry at most one marker: `a parameter can carry at most one
  of #[query], #[path], #[auth], #[body], #[state], #[service]`. A handler can carry at most one
  `#[body]`.
- The binding must be a simple name (`#[path] id: i32`); destructuring like
  `#[path] Item { id }: Item` is rejected with `#[path] requires a simple
  binding, e.g. #[path] value: Type`.
- `Query`, `Path` and `Extension` implement `FromRequestParts`; `Json` implements
  `FromRequest` (it consumes the body). The route macro therefore moves any
  `#[body]` parameter to the end of the list, so Axum's body-last rule is always
  satisfied. Explicit `State<…>`/`Extension<…>` extractors keep working.
- `#[auth]` triggers the same "auth required" check as extracting
  `CurrentUser`: the handler needs `#[authorize]` or `#[middleware(auth)]` on
  the route or its controller, regardless of the bound type's name.

### `ApiResult<T>` and errors

A handler returning `ApiResult<T>` (an alias for
`Result<T, ::uad::error::ApiError>`) is adapted by the route macro: the `Ok(T)`
payload is serialized to JSON and every `Err` becomes an RFC 7807 Problem
Details response (`application/problem+json`).

```rust
use uad::{ApiError, ApiResult};

#[get("/users/{id}")]
#[authorize(Permission::UserRead)]
pub async fn get_user(#[path] id: i32) -> ApiResult<UserDto> {
    let user = users::find(id).await.map_err(|_| ApiError::not_found())?; // ? -> ApiError
    if user.is_banned {
        return Err(ApiError::forbidden().with_detail("account is banned"));
    }
    Ok(user) // serialized as JSON
}
```

`ApiError` constructors: `bad_request()`, `unauthorized()`, `forbidden()`,
`not_found()`, `internal()`, `validation(errors)`, plus `.with_detail(…)` for a
human-readable detail string. A validation rejection maps to `400 Bad Request`
automatically (`ApiError: From<ValidationError>`), and `#[validator]` composes
with `ApiResult` handlers — the injected early return becomes `Err(…)`.
Anything returning `Func<T, E>` where `E: From<ValidationError> + IntoResponse`
keeps working with `#[validator]`, as do bare custom error types implementing
`From<ValidationError>`.

### `#[controller("/prefix")]`

A module-level macro for an **inline** module (`mod name { … }`).

```rust
#[controller("/api/auth/oidc/identity")]
#[middleware(auth)]
pub mod oidc_identity_controller {
    use super::*;

    #[get("link/start")]
    pub async fn link_start(/* … */) { /* … */ }

    // Entra reaches this one with a browser redirect, before any session:
    // #[public] opts out of the controller-level middleware.
    #[get("link/callback")]
    #[public]
    pub async fn link_callback(/* … */) { /* … */ }
}
```

Nested inline modules:

```rust
#[controller("/api")]
#[middleware(auth)]
#[authorize(Permission::UserRead)]
pub mod api_controller {
    use super::*;

    // GET /api/users: inherits auth and UserRead.
    pub mod users {
        use super::*;

        #[get]
        pub async fn list(/* … */) { /* … */ }
    }

    // POST /api/posts: combined prefix, inherits auth and UserRead.
    #[controller("/posts")]
    pub mod posts {
        use super::*;

        #[post]
        #[skip_authorize]
        pub async fn create(/* … */) { /* … */ }
    }
}
```

What it does:

1. **Prefixes paths.** `#[get("/{id}")]` inside `#[controller("/users")]` becomes
   `GET /users/{id}`. A bare route, `#[get("")]` and `#[get("/")]` all become
   `GET /users`. Controller prefixes are normalized and lose a trailing slash
   (`#[controller("/posts/")]` → `/posts`).
2. **Detects duplicate method + path pairs** among the module's functions. Path
   parameters are erased for comparison, so `/{id}` and `/{user_id}` conflict
   (Axum would panic on them anyway). `#[cfg]`-gated definitions are compared by
   their cfg sets: mutually exclusive variants such as `#[cfg(test)]` /
   `#[cfg(not(test))]` coexist; an unconditional duplicate or two identical
   cfgs fail.
3. **Propagates controller-level `#[middleware]` and `#[authorize]`** onto every
   route macro that is not `#[public]`. Explicit route middleware is
   de-duplicated. Each controller `#[authorize(...)]` attribute is copied as
   written and becomes its own requirement before the route's own ones; all
   requirements must pass (AND). `#[skip_authorize]` routes replace the
   controller requirements with a bare `#[authorize]` (authentication only).
4. **Rejects `#[cfg_attr(..., <route macro>)]` inside a controller** — the
   attribute would expand after the controller copied prefixes and rules, so
   the route would register unprefixed and unprotected. Nested forms such as
   `#[cfg_attr(all(), cfg_attr(all(), get("/x")))]` are rejected too.
5. **Descends into nested inline modules.** A plain `mod users { … }` inside
   `#[controller("/api")]` adds its name to the prefix (`GET /api/users`),
   inherits the controller middleware and permissions, and takes part in the
   same duplicate detection. A nested `#[controller("/posts")]` module gets
   the combined prefix (`/api/posts`) and inherits the outer controller's
   middleware and permissions as controller-level rules; it then expands on
   its own (its routes still see `#[public]` and `#[skip_authorize]`).
   The outer controller's rules always come first; a nested controller's own
   `#[middleware]` / `#[authorize]` markers are placed after the inherited
   ones, whether they are written above or below the nested `#[controller]`.
   Modules nested three or more levels deep, and mixings of plain and
   controller modules, work the same way.

Functions without a route macro are left untouched, so helper functions can
live next to the handlers.

### `#[middleware(...)]`

Declares one or more layers as a comma-separated list. Each entry is a bare
name or, for parameterized middleware, `name(arguments)`:

```rust
#[middleware(auth, logging, rate_limit(100), cors)]
```

Supported entries:

| Entry | Registered as | Arguments |
|---|---|---|
| `auth` / `auth_middleware` | `MiddlewareKind::Auth` | none |
| `logging` | `MiddlewareKind::Logging` | none |
| `rate_limit(N)` | `MiddlewareKind::RateLimit(N)` | one `u32` integer |
| `cors` | `MiddlewareKind::Cors` | none |

- Order is preserved as written; identical entries are de-duplicated keeping
  the first occurrence.
- `rate_limit` requires a single integer argument (`rate_limit(0)` is
  accepted); giving arguments to `auth`, `logging` or `cors` is a compile
  error.
- Any other name is a compile error listing the supported entries.
- On a route: applied to that route. On a `#[controller]` module: applies to
  every non-`#[public]` route; controller entries are emitted first and the
  route macro drops duplicates from the route-level list.
- It can be written above or below the route/controller macro; above, it
  relocates itself below the owner.
- A trailing comma after the last entry is accepted.
- `#[authorize]` is not written as a middleware by hand and there is no
  `MiddlewareKind::Authorize`: authorization requirements are stored on
  `RouteRegistrar.requirements` and checked by the application's auth layer.

### `#[authorize]`, policies and permissions

Accepted forms:

```rust
#[authorize]                                    // authenticated only
#[authorize("my_policy")]                       // named policy
#[authorize(Permission::UserRead)]              // default policy + permission
#[authorize("my_policy", Permission::UserRead)] // named policy + permission
```

Rules:

- `#[authorize]` includes authentication: no `#[middleware(auth)]` is needed.
  It runs no policy; a valid `authenticate` result is enough. If `authenticate`
  returns `None`, the route answers `401` (`on_unauthorized`).
- Multiple `#[authorize]` attributes (controller + route included) combine
  with AND: every requirement must pass, in order.
- The default policy runs only when permissions are given without a policy name.
  The default is `Policy::require_all()`: every listed permission must be
  granted (use a custom default policy for any-of semantics).
- A named policy **replaces** the default policy; it is not added to it. If it
  also needs the listed permissions, check `ctx.permissions` inside its closure.
- Permissions are comma-separated paths: `Permission::Variant` or
  `crate::domain::permission::Permission::Variant`. Other module prefixes
  (e.g. `other::Permission::X`) and bare names are compile errors.
- The policy name must be the leading argument, at most once, and non-empty.
  A second string or a trailing string is a compile error.
- Duplicate permission variants within one attribute are removed across short
  and fully qualified spellings; order of first appearance is kept.
- Registration always emits the canonical
  `crate::domain::permission::Permission::Variant` path; original paths are kept
  in a hidden navigation anchor so IDE "go to definition" works.
- `#[public]` and `#[authorize]` on the same route are a compile error.
- `#[skip_authorize]` drops controller-level policies and permissions but keeps
  authentication (equivalent to a bare `#[authorize]`).
- An undefined policy name panics when the application builds the router.
- Policies are synchronous; only `authenticate` is async.

Each attribute becomes one `::uad::auth::Requirement` in the registration:

```rust
inventory::submit! {
    ::uad::routing::RouteRegistrar {
        method: "GET",
        path: "/users",
        method_router_fn: __route_method_router_list,
        requirements: &[::uad::auth::Requirement {
            policy: Some("my_policy"),
            permissions: &[crate::domain::permission::Permission::UserRead],
        }],
        middlewares: &[],
        public: false,
    }
}
```

Policy setup in the application (see `uad/tests/support/app.rs` for a stand-in):

```rust
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Permission { UserRead, UserWrite }

#[derive(Clone)]
pub struct CurrentUser { permissions: Vec<Permission>, is_admin: bool }

impl HasPermissions<Permission> for CurrentUser {
    fn has(&self, p: &Permission) -> bool { self.permissions.contains(p) }
}

let auth = Authorization::new(|headers: HeaderMap| async move {
        // read cookie / JWT, verify signature and expiry
        load_user(&headers).await          // Option<CurrentUser>
    })
    .default_policy(Policy::require_all())
    .add_policy(
        "my_policy",
        Policy::new(|ctx: &Context<CurrentUser, Permission>| ctx.user.is_admin)
            .on_forbidden(|_| (StatusCode::FORBIDDEN, "admin gerekli")),
    )
    .on_unauthorized(|_| (StatusCode::UNAUTHORIZED, "giriş yapın"))
    .on_forbidden(|_| (StatusCode::FORBIDDEN, "yetkiniz yok"));
```

A policy's own `on_forbidden` response replaces the global one for that policy.

### `#[public]`

A bare marker (no arguments) for a route that must be reachable without a
session: login, refresh, health checks, identity-provider callbacks.

- Sets `RouteRegistrar.public = true`; the router builder then skips authentication,
  authorization and every middleware layer for that route.
- On a controller it opts the route out of controller-level middleware **and**
  controller-level `#[authorize(...)]`.
- It cannot be combined with `#[middleware(auth)]` or `#[authorize]` on the
  same route.
- It is not valid on a module; only on a route handler.

### `#[skip_authorize]`

A bare marker (no arguments) for a route that must not inherit the
controller-level `#[authorize(...)]` policies and permissions:

```rust
#[controller("/admin")]
#[authorize(Permission::AdminAccess)]
mod admin_controller {
    use super::*;

    // Admin-only: inherits AdminAccess.
    #[get("dashboard")]
    pub async fn dashboard(/* … */) { /* … */ }

    // Any signed-in user: keeps auth, drops AdminAccess.
    #[get("profile")]
    #[skip_authorize]
    pub async fn profile(/* … */) { /* … */ }

    // Drops AdminAccess but keeps its own route-level permission.
    #[get("audit")]
    #[skip_authorize]
    #[authorize(Permission::UserRead)]
    pub async fn audit(/* … */) { /* … */ }
}
```

- Authentication is kept: when the controller has `#[authorize(...)]`, the route
  receives a single bare `#[authorize]` instead, which authenticates and runs no
  policy. Controller-level `#[middleware(...)]` is still applied.
- Route-level `#[authorize(...)]` is unaffected and is checked after the bare
  requirement.
- It can be written above or below the route macro; above, it relocates
  itself below the owner.
- Valid only on a route handler inside a `#[controller]` module. On a
  standalone route, on a module, or with arguments it is a compile error.
- `#[public]` already opts out of controller permissions and middleware; do
  not use both unless you also want the route public.

### `#[validator(...)]`

Injects validation calls at the top of the function body. Accepted forms:

| Form | Meaning |
|---|---|
| `#[validator(V, p)]` | One validator on one parameter. |
| `#[validator(V, a, b)]` | One validator on several parameters, checked in the order written. |
| `#[validator((V, a), (W, b))]` | Several checks in one attribute; each check is parenthesized and may list several parameters: `#[validator((V, a, b), (W, c))]`. |
| `#[validator(V, a, (W, b))]` | First check bare, further checks parenthesized. |

Stacking several `#[validator(...)]` attributes on one function also works;
they run top to bottom, before the body. Trailing commas are accepted.

```rust
#[post]
#[middleware(auth)]
#[authorize(Permission::UserCreate)]
#[validator(CreateUserBodyValidator, body)]
pub async fn create_user(
    State(state): State<Arc<AppState>>,
    Extension(current_user): Extension<CurrentUser>,
    Json(body): Json<CreateUserBody>,
) -> AppResult<Json<String>> {
    users::create_user(&state, &current_user, body).await
}
```

expands to the equivalent of:

```rust
pub async fn create_user(/* … */) -> AppResult<Json<String>> {
    if let Err(e) = ::uad::validation::validate_entity(
        &CreateUserBodyValidator,
        &body,
    ) {
        return ::core::convert::Into::into(e);
    }
    users::create_user(&state, &current_user, body).await
}
```

One validator on two parameters, and two validators in one attribute:

```rust
#[validator(CreateUserBodyValidator, body, profile)]
#[validator((CreateUserBodyValidator, body), (NoBlockedNameValidator, body))]
pub async fn create_user(/* … */) { /* … */ }
```

expands to one `if let Err(e) = validate_entity(&Validator, &param) { return Into::into(e); }`
block per check, in order; the first failure returns.

The error is converted with `::core::convert::Into::into(e)`, so the
handler's return type must implement `From<ValidationError>` (for example
`AppError`); a handler can use its own error type without a custom macro
option.

- The parameter must be a named binding. Destructured extractors such as
  `Json(body): Json<CreateUserBody>` are supported (the pattern is walked
  recursively); a typo is reported with the function's available parameter
  names. Every listed parameter is checked, so a typo in any check fails
  compilation.
- Works on `async` and `sync` functions.
- Validators are synchronous: `validate_entity` and the `Validator` trait
  are sync, so an `async` validator cannot be awaited here. Run async checks
  inside the handler body after the sync validation.

### `#[derive(Validate)]` and `#[validate]`

Declarative, .NET-style model validation: derive `Validate` on a struct and
annotate fields, then add a bare `#[validate]` on the binding. The route macro
injects a validation call at the start of the handler body, so it runs on every
request after extraction and authorization.

```rust
#[derive(uad::serde::Deserialize, uad::Validate)]
struct CreateUserBody {
    #[validate(required, max_length = 100)]
    name: String,
    #[validate(range(min = 18, max = 120))]
    age: i32,
}

#[post("/users")]
#[authorize(Permission::UserCreate)]
pub async fn create_user(
    #[body] #[validate] body: CreateUserBody,   // auto-validated on binding
) -> ApiResult<UserDto> {
    Ok(users::create(&body).await?)
}
```

Supported rules: `required` (`Option`/`String`/`Vec`), `max_length = N`
(`String`/`Vec`; counts Unicode characters for `String` and elements for `Vec`),
`range(min = N, max = N)` (integers; `min`/`max` are optional, negative bounds
are supported, and `min > max` is rejected at compile time). Failures become an
`ApiError::validation(...)` with the field errors, serialized as Problem Details
`errors` (a `400 Bad Request`). `#[validate]` requires a binding marker
(`#[body]`, `#[query]`, `#[path]`, `#[state]`, `#[service]`) and an
`ApiResult<T>` (or `Result<T, E>` where `E: From<ValidationErrors>`) return
type; any other return type is rejected by the route macro with a clear error.
`#[derive(Validate)]` can be used on generic structs; their type parameters and
`where` clause are preserved on the generated impl.

## Path normalization and conflict rules

`router/common.rs`:

| Input | Result |
|---|---|
| `""` | `/` |
| `"users"` | `/users` |
| `"//users///{id}"` | `/users/{id}` |
| `"/users/"` | stays `/users/` (a trailing slash is a distinct Axum route) |
| controller prefix `"/posts/"` | `/posts` |
| `#[controller("/posts")]` + `#[get("//{id}//edit")]` | `/posts/{id}/edit` |
| `#[controller("/users")]` + `#[get]` / `#[get("")]` / `#[get("/")]` | `/users` |

Conflict detection uses `route_shape`, which erases parameter names and syntax:
`/{id}` ≡ `/{user_id}` ≡ `/:id`; `/{*rest}` ≡ `/*path`; `{{literal}}` is a
literal brace segment, not a parameter. `/users` and `/users/` are different
routes.

`#[controller]` compares routes at compile time inside one controller (and
its plain nested inline modules). Routes in different modules or controllers
cannot be compared at compile time; each generated `method_router_fn` runs the
same shape comparison over every `inventory::iter::<RouteRegistrar>()` entry
when the application builds the router, and panics with both paths when two
registrations share a method and shape. Only registrations compiled into the
binary are checked, so `#[cfg]`-gated variants are compared as built.

## Framework-owned vs application-owned types

The macros emit framework types through `::uad::...`; the application keeps
only its own domain types under `crate::...`:

| Item | Owner | Used for |
|---|---|---|
| `::uad::routing::{RouteRegistrar, RoutePayload, MiddlewareKind}` | `uad` | The `inventory` entry (`method`, `path`, `middlewares`, `public`; typed `method_router_fn` and `requirements` live in the erased payload) and middleware list. |
| `::uad::auth::{Requirement, Authorization, Policy, Context, HasPermissions, authenticated_only}` | `uad` | `#[authorize(...)]` requirements and the per-route authentication/policy layer (`protect`). |
| `::uad::validation::{validate_entity, Validator, ValidationError, Validate, ValidationErrors}` | `uad` | `#[validator]` injection and `#[derive(Validate)]` field validation. |
| `::uad::error::{ApiError, ApiResult}` | `uad` | `ApiResult<T>` return adaptation and RFC 7807 Problem Details error responses. |
| `crate::state::AppState` | application | `MethodRouter<Arc<AppState>>` return type; must be a local type (for `inventory` coherence). `uad::state::AppState` is available to re-export or wrap. |
| `crate::domain::permission::Permission` | application | `#[authorize(...)]` variants; only `Permission::Variant` and `crate::domain::permission::Permission::Variant` are accepted. |
| `CurrentUser` | application | The authenticated user type implementing `uad::auth::HasPermissions<Permission>`. |

Startup is a single runtime call:

```rust
let auth = std::sync::Arc::new(
    uad::auth::Authorization::new(|headers| async move {
        // verify the JWT/cookie, return Some(CurrentUser { .. })
        # None::<CurrentUser>
    })
    .default_policy(uad::auth::Policy::require_all())
    .add_policy("admin_only", uad::auth::Policy::new(|ctx| ctx.user.is_admin)),
);

let app = uad::routing::build_router(std::sync::Arc::new(AppState), auth);
```

Serving is one more call (`uad::serve` builds the router and serves it), and
`#[uad::main]` is a drop-in for `#[tokio::main]` that pulls the runtime from
`uad` so the application needs no `tokio` dependency:

```rust
#[uad::main]
async fn main() {
    uad::serve(Arc::new(AppState::new()), auth, "127.0.0.1:3000")
        .await
        .expect("server error");
}
```

`build_router` iterates all registrations, downcasts each payload to
`(AppState, Permission)`, authenticates routes with requirements or
`MiddlewareKind::Auth`, applies `Logging`/`RateLimit(limit)`/`Cors` (also to
public routes), merges same-path method routers and attaches the state.
`protect` authenticates first (`401` + `on_unauthorized` when `authenticate`
returns `None`), then checks each requirement in order (`403` + policy/global
`on_forbidden`). Bare `#[authorize]` and standalone `#[middleware(auth)]` use
`authenticated_only::<Permission>()` (no default policy). An undefined policy
name panics at startup.

### Compile-time diagnostics

The macros reject, among others:

- two route macros on one handler;
- duplicate method + path pairs in a controller (including two bare routes);
- `#[controller]` on a non-inline module;
- `#[middleware]` with an empty or malformed list, an unknown name, invalid
  `rate_limit` arguments, arguments on a no-argument kind, or on something
  that is not a route or controller;
- `#[authorize]` with an empty policy name, a second (or non-leading) policy
  name, or permission paths other than `Permission::Variant` or
  `crate::domain::permission::Permission::Variant`;
- handlers that extract `CurrentUser` without `#[authorize]` or
  `#[middleware(auth)]`;
- `#[public]` with arguments, on a module, or together with
  `#[middleware(auth)]` or `#[authorize]`;
- `#[cfg_attr(..., <route macro>)]` (also nested `#[cfg_attr(...,
  cfg_attr(..., <route macro>))]`) inside a `#[controller]`;
- `#[skip_authorize]` with arguments, on a module, or on a route outside a
  `#[controller]`;
- `#[validator]` with malformed arguments or naming a parameter that does
  not exist;
- `#[validate]` without a binding marker, used more than once on a parameter,
  with arguments, or on a handler that does not return `ApiResult<T>` /
  `Result<T, E>`;
- `#[derive(Validate)]` on a tuple/unit struct or enum, with an unknown rule,
  a malformed or empty `range`, or `range` with `min > max`.

## OpenAPI export

OpenAPI 3.1 generation has two layers. Without the `openapi` feature, the
existing minimal `OpenApi::from_inventory(title, version)` remains available
unchanged: it lists every registered path and method with a `200 OK` response
and nothing else.

With the `openapi` feature enabled on `uad`, route macros also record typed
metadata (handler, `module_path!()`, file/line, extractors, return type,
validation/auth flags, doc comment) and the application merges that runtime
registration with schemas generated at build time by `uad-openapi`.
`uad-openapi` does not require any derive on application structs or enums: it
finds types with `syn` anywhere under `src` and reads serde attributes when
they are present, otherwise it uses Rust field/variant names and serde's
default layout. It never changes source files and never generates serde
derives or implementations; runtime serialization remains the application's
responsibility (for example with its own serde derives or manual impls).

### Setup

```toml
[dependencies]
uad = { version = "0.4.2", features = ["openapi"] }

[build-dependencies]
uad-openapi = "0.4.2"
```

`build.rs` in the application crate:

```rust
fn main() {
    if let Err(error) = uad_openapi::Builder::new().generate() {
        panic!("failed to generate OpenAPI metadata: {error}");
    }
}
```

`Builder` defaults to `CARGO_MANIFEST_DIR/src` as the source root,
`<manifest>/openapi.toml` as the configuration and `$OUT_DIR/schemas.json` as
the output. The optional methods are:

| Method | Effect |
|---|---|
| `.manifest_dir(dir)` | Application directory used to resolve `src/`, `openapi.toml` and relative extra crates. |
| `.src(dir_or_root)` | Override the source root (a directory containing `lib.rs`/`main.rs`, or a single file). |
| `.extra_crate(dir_or_src)` | Scan an additional workspace crate (its `Cargo.toml` gives the crate name; repeatable). |
| `.config(path)` | Use a different `openapi.toml`. |
| `.generate_to(dir)` | Write `schemas.json` to `dir` instead of `$OUT_DIR`. |

`generate()` writes pretty-printed, deterministically sorted JSON and emits
`cargo:rerun-if-changed` for the application `Cargo.toml`, `openapi.toml`, every
scanned source file and every extra crate directory. Schemas are embedded at
compile time with `uad::openapi::schemas!()` (expands to
`include_str!(concat!(env!("OUT_DIR"), "/schemas.json"))`; call it in the
application crate whose build script generated the bundle) and merged with the
binary's route registrations:

```rust
use uad::openapi::OpenApi;

let api = OpenApi::from_bundle(uad::openapi::schemas!())
    .expect("schemas.json is out of date; rebuild the application");
let json: String = api.to_json();

// Or serve it directly (`OpenApi` implements `Serialize`):
#[get("/openapi.json")]
#[public]
async fn openapi() -> uad::axum::Json<OpenApi> {
    uad::axum::Json(
        OpenApi::from_bundle(uad::openapi::schemas!())
            .expect("schemas.json is out of date; rebuild the application"),
    )
}
```

`from_bundle` returns `Result<OpenApi, OpenApiError>` and refuses to guess: a
runtime-registered route missing from `schemas.json`, a route registered
without metadata (for example when `uad`'s `openapi` feature is not enabled),
stale `public`/`validate`/auth metadata, an `operationId` mismatch, duplicate
runtime registrations, malformed JSON or a missing required 400/401/403 response
or security entry all fail with the route and source location. `from_inventory`
still works as the minimal runtime-only document when the feature is on.

### `openapi.toml`

All non-derivable information lives here. An `[info]` table with string `title`
and `version` is required; other info keys (`description`, etc.) are copied
verbatim. Unknown top-level keys, route-override keys and response-override
keys are errors, and every route override must match a scanned route
(`METHOD /full/openapi/path`, including controller prefixes). The supported
tables are:

```toml
[info]
title = "My API"
version = "1.0.0"
description = "Copied into the OpenAPI info object"

[[servers]]
url = "https://api.example.test"
description = "Production"

[[tags]]
name = "orders"
description = "Order operations"

[security_schemes.bearerAuth]
type = "http"
scheme = "bearer"
bearerFormat = "JWT"

# Default requirement for protected operations (not emitted at document root).
[[security]]
bearerAuth = []

# Schema for a manually serialized/custom type or newtype override. Keys are
# canonical paths (`crate::...` is resolved against the scanned crate; the
# module path without the crate prefix also matches). The table itself is the
# schema, or wrap it as `schema = { ... }`.
[types."crate::models::CustomId"]
type = "string"
format = "uuid"
pattern = "^[0-9a-fA-F-]{36}$"

[routes."GET /restaurants/{restaurant_id}/menu"]
summary = "Override the doc-comment summary"
description = "Override the doc-comment description"
tags = ["orders"]
success_status = 200              # default is 200; any 100-599 code or "default"
security = [{ bearerAuth = [] }]  # overrides [security] for this operation
# `extra_responses` is accepted as an alias for `responses`.
[routes."GET /restaurants/{restaurant_id}/menu".responses.404]
description = "Restaurant not found"
content_type = "application/problem+json" # default application/json
schema = { "$ref" = "#/components/schemas/ProblemDetails" }
```

`[security_schemes.<name>]` objects are emitted as OpenAPI security schemes
verbatim. `[security]` is applied per protected operation rather than at the
document root, so `#[public]` and unauthenticated operations never inherit it.
A protected route must resolve to a non-empty `[security]` (or route-level
`security` override); every referenced scheme must be defined under
`[security_schemes]`. A `#[public]` or unauthenticated route cannot set
security. Error responses in `openapi.toml` replace/supplement generated ones;
a response override can change `description`, `content_type` and `schema`.

### What is scanned and generated

- **Modules and names.** The scanner starts at `src/lib.rs` or `src/main.rs`,
  reads modules declared as `mod name;` from `name.rs`/`name/mod.rs`,
  `#[path = "..."]` modules, inline modules and nested modules, and extra
  crates passed to `.extra_crate`. It resolves local `use` imports, glob
  imports, `pub use` re-exports and type aliases (expanded inline). The crate
  name comes from `[lib].name` or `[package].name` with `-` normalized to `_`.
- **Route macros.** `#[get]`, `#[post]`, `#[put]`, `#[delete]`, `#[patch]`,
  `#[head]`, `#[options]` (including qualified forms such as `#[uad::get]`),
  controller prefixes/nesting, controller `#[middleware(auth)]` /
  `#[authorize]` inheritance, `#[public]`, `#[skip_authorize]`, and `///` doc
  comments (first paragraph becomes `summary`, remaining paragraphs
  `description`; `openapi.toml` overrides both). `operationId` is
  `module_path!()::handler`.
- **Rust types.** Primitives (`bool`, `char`, `str`/`String`, `i8`–`i128`,
  `u8`–`u128`, `isize`/`usize` as 64-bit, `f32`/`f64`), `()`, `Option`, `Vec`,
  slices, arrays with literal lengths, tuples, `HashMap`/`BTreeMap` (JSON object
  keys may be string-like, integer, or a `[types]` override whose schema type is
  `string` or `integer`), `Box`/`Arc`/`Rc`, `uuid::Uuid`,
  `chrono::DateTime<Tz>`/`NaiveDateTime`/`NaiveDate`/`NaiveTime`,
  `serde_json::Value`, type aliases, and user structs/enums. Named-field,
  tuple, newtype, unit and `#[serde(transparent)]` structs are supported.
  Single-field tuple structs (including private fields such as
  `struct Id(String);`) and `#[serde(transparent)]` structs with one active
  field are newtypes: their inner type's schema (or an explicit `[types]`
  override) is used inline at every use site, recursively through nested
  newtypes, generic wrappers and aliases, and they do not get a component of
  their own. Named single-field structs without `transparent` remain objects.
  If a newtype has a hand-written `Serialize`/`Deserialize` impl (short or
  qualified trait path) or a serde conversion marker (container
  `from`/`try_from`/`into` or field
  `with`/`serialize_with`/`deserialize_with`), inference is refused with a
  `file:line` error naming the required `[types."crate::..."]` override; the
  override takes precedence and is emitted inline. Recursive newtype cycles are
  located errors rather than silent `$ref` fallbacks. Generic types are
  instantiated for the concrete arguments used. Recursive types use `$ref` and
  are supported; a recursive type that would have to be inlined (e.g. through
  `#[serde(flatten)]`) is rejected.
- **Component naming.** Components are named by the canonical path with `.` as
  the module separator, e.g. `serde_demo.models.User` or
  `serde_demo.models.Money`. Request and response schemas are generated
  separately when a type serializes differently in each direction; if they are
  equivalent they share the base name, otherwise the response keeps the base
  name and the request gets `.Input` (`serde_demo.models.User.Input`). Generic
  instantiations append `.Of.<canonical arg names>`
  (`serde_demo.models.Page.Of.serde_demo.models.User`). Name collisions are an
  error, type aliases expand inline to their target type and do not get a
  component of their own, unreachable components are pruned, and
  `ProblemDetails` is always emitted.
- **Serde.** Container: `rename`, `rename_all`, `rename_all_fields` (including
  directional `(serialize = ..., deserialize = ...)`), `tag`, `content`,
  `untagged`, `transparent`, `deny_unknown_fields`, `default`. Container
  conversion markers `from`, `try_from` and `into`, and field custom serde
  markers `with`, `serialize_with` and `deserialize_with`, are detected and
  require a `[types]` override for the containing type; for newtypes they fail
  at the marker location without one. All serde rename
  rules (`lowercase`, `UPPERCASE`, `PascalCase`, `camelCase`, `snake_case`,
  `SCREAMING_SNAKE_CASE`, `kebab-case`, `SCREAMING-KEBAB-CASE`) are supported
  for fields and variants. Field: `rename`,
  `skip`, `skip_serializing`, `skip_deserializing`, `skip_serializing_if`
  (omitted from `required` in response schemas and strips `null` from an
  optional field there), `default`, `flatten` (named-field structs and maps).
  Variant: `rename`, `rename_all` (for fields of struct variants), `skip`,
  `skip_serializing`, `skip_deserializing`. Enums support all serde tagging
  forms: external, internal (`tag`), adjacent (`tag` + `content`) and
  `untagged`, including unit, newtype, tuple and struct variants. None of
  these attributes or a serde derive is required: the scanner discovers every
  struct/enum under `src` (and extra crates), applies serde attributes when
  present, and otherwise uses the Rust identifiers with serde's default
  external enum tagging. It does not generate serde implementations or modify
  source files.
- **Validation.** `#[derive(Validate)]` field rules are converted into schema
  constraints: `required` adds the field to `required` (and makes an
  `Option<T>` non-nullable, or adds `minLength`/`minItems` 1 for strings/arrays),
  `max_length = N` becomes `maxLength` (strings) or `maxItems` (arrays), and
  `range(min = N, max = N)` becomes `minimum`/`maximum` (integer bounds are also
  intersected with the primitive type's range). Invalid rule/type combinations
  are errors.
- **Extractors.** `#[body]` or an explicit `Json<T>` body becomes
  `requestBody` with `application/json` and `required: true` (at most one body);
  parameter markers `#[query]`/`Query<T>` produce query parameters from a
  named-field struct; `#[path]`/`Path<T>` produce path parameters matching the
  route's `{placeholders}` (single scalar, tuple of matching length, or
  named-field struct matched by serialized field names); `#[auth]`/`#[service]`/
  `#[state]` and `State`/`Extension` extractors are ignored for schemas while
  `CurrentUser`/`#[auth]` still count as requiring auth.
- **Return types.** `ApiResult<T>` (also with a nested `Json<T>`), `Json<T>`,
  `Result<Json<T>, E>`, `Result<(), E>`, `&str`/`String` (`text/plain`
  string), and `()`/no return type (no content) are supported. Any other return
  type is a build error. Successful responses default to `200`;
  `success_status` can change it and `204` omits the body. `#[validate]` adds
  `400 Validation Failed`, auth adds `401 Unauthorized`, and policy/permission
  authorization adds `403 Forbidden`, all as `application/problem+json` with
  `#/components/schemas/ProblemDetails`. `#[validator(...)]` custom validators
  are not modeled as a status code (only the `#[validate]` marker triggers
  `400`).
- **Security and statuses.** `#[authorize]` (including controller-inherited and
  `#[skip_authorize]`), `#[middleware(auth)]`, `#[auth]` or `CurrentUser`
  determine whether a route is protected and gets a `security` requirement;
  bare `#[authorize]`/auth yields `401`, policy or permission requirements also
  yield `403`. `#[public]` routes get neither `security` nor 401/403.
- **Runtime verification.** `OpenApi::from_bundle` uses the compiled
  `inventory` registrations as the source of truth for paths/methods and
  verifies each against the bundle: route presence, `modulePath`/handler,
  public/validate/auth flags, `operationId`, security presence/absence and the
  required 400/401/403 responses. Inactive `#[cfg]`-gated routes present in
  `schemas.json` but not compiled into the binary are not emitted in the final
  document.

### Explicitly unsupported / limitations

These are diagnosed as errors (with `file:line` when source-related) or noted
approximations, not silently guessed:

- **Unresolved or unsupported Rust types.** Types from crates that are neither
  the application, built-in (std/alloc, `uuid`, `chrono`, `serde_json`, `uad`
  wrappers), nor listed via `.extra_crate` must be described with
  `[types."..."]`; otherwise generation fails. Associated types (`T::Assoc`),
  const generic arguments, unsupported generic arguments, unresolved imports,
  re-exports or type aliases, and unusual Rust type forms (trait objects,
  `impl Trait`, function pointers, etc.) fail with file and line. Types are
  inferred from their Rust definitions whether or not they derive
  `Serialize`/`Deserialize`. Hand-written `Serialize`/`Deserialize` impls are
  scanned: for newtypes, inference from the inner field is refused without a
  `[types]` override (the error points at the impl and names the required
  override key); with an override, schema generation uses the override inline.
  For non-newtype types, manual implementations that change the wire format
  relative to their definitions are never executed or inferred - describe them
  with `[types]`. The scanner only reads sources: it never modifies a source
  file and never generates serde derives or implementations.
- **Unsupported serde attributes.** Container attributes outside the supported
  list (`remote`, `bound`, `expecting`, `crate`, etc.), field attributes
  outside the list (`borrow`, `bound`, `getter`, etc.), and variant attributes
  such as `other` or `untagged` are rejected. Manual conversion markers
  (container `from`/`try_from`/`into`; field
  `with`/`serialize_with`/`deserialize_with`) are recognized as custom
  serialization and rejected with a located error unless the containing type
  has a `[types]` override. Qualified serde attributes (`#[serde::...]`) are
  rejected. `tag`/`content`/`untagged`
  on a struct, `content` without `tag`, `untagged` with `tag`, `tag == content`,
  `transparent` on an enum, and `transparent` without exactly one non-skipped
  field are errors.
- **`#[serde(flatten)]` limits.** Only named-field structs and
  `HashMap`/`BTreeMap` with representable JSON keys are supported; tuple/enum
  flatten targets, `Option<HashMap/BTreeMap>`, flatten on tuple fields, validate
  rules on flattened fields and recursive flattened objects are errors.
  Multiple flattened maps must have identical value schemas, and duplicate
  resulting property names are errors. `#[serde(flatten)] Option<Struct>` is
  approximated by inlining the struct with all its fields optional (cleared
  `required`) — it does not model an all-or-nothing optional object. Flattened
  children's `deny_unknown_fields` is ignored by the outer object.
- **Extractor/path limits.** Only one `Path` extractor per handler is supported;
  multiple `Path` extractors are an error, as are route placeholders without a
  path extractor or a path extractor without placeholders. `Path<Struct>` maps
  parameters by serialized field names and rejects overrides, flatten and
  non-named-field structs. `Query` requires a named-field struct: maps,
  tuples/scalars, overrides, flatten of maps and duplicate query parameter names
  are errors. Axum escaped literal braces (`{{...}}`) cannot be represented as
  OpenAPI path templates and are rejected. There is no way to mark a request
  body optional; `requestBody.required` is always true.
- **Return/status limits.** Custom success statuses and extra error responses
  come only from `openapi.toml`; they are never guessed from handler code.
  `#[validator(...)]` custom validators do not imply a status code. Response
  examples, headers, callbacks, webhooks, links, parameter descriptions and
  non-JSON request content types are not generated by this implementation, and
  route/response overrides in `openapi.toml` reject unknown keys rather than
  accepting raw OpenAPI fragments.
- **Scanning limits.** Only route macros visible in source (`get`, `post`,
  `put`, `delete`, `patch`, `head`, `options` by attribute name, including
  controller expansion rules) are scanned; routes generated by other macros
  (`macro_rules!`) or renamed route-macro imports are not recognized.
  `#[cfg_attr(..., <route macro>)]` is rejected. `#[controller]` requires an
  inline module, and plain external modules inside a controller are not
  prefixed/inherited. `#[cfg]` attributes are not evaluated by the scanner:
  all branches are scanned (routes with different `#[cfg]` attributes may share
  a scanned shape; conflicting or unconditional duplicates are errors), and
  the runtime merge only emits routes compiled into the binary. Dependencies
  are not scanned automatically.
- **Component naming.** Generic component names use full canonical argument
  names, which can be long; a component name collision is an error. Request/
  response divergence uses the `.Input` convention; there is no custom
  component-name setting.
- **Missing security/configuration.** A protected route with no `[security]` or
  route override fails; so do unknown security schemes, empty security arrays on
  protected routes, security on public/unauthenticated routes, unmatched route
  overrides, malformed status codes/methods and unknown top-level, route or
  response override keys. The feature-off minimal `from_inventory` document
  does not include schemas, security, tags or servers.

## Tests

`cargo test --workspace` runs every default-feature suite;
`cargo test --workspace --all-features` also enables `uad/openapi` and runs the
metadata/runtime-merge tests (`cargo test -p uad --test openapi` runs the 2
feature-off tests when the example workspace member is not built). Integration tests live in `uad/tests/`,
`uad-openapi/tests/` and `examples/restaurant-menu/tests/`; proc-macro and
scanner unit tests live in `uad-macros/src/` and `uad-openapi/src/`. CI runs
`cargo test --workspace --all-features --lib --test routes --test head --test
validator --test conflicts --test body --test openapi --test
openapi_missing_meta --test openapi_duplicate --test schema --test diagnostics
--test fixtures --test validation` on stable, natively on both x86_64 and arm64
Ubuntu 26.04 runners; the UI snapshots run in the pinned Rust 1.100.1 job.

| Suite | Tests | What it covers |
|---|---|---|
| `uad-macros/src/router/common.rs`, `authorize.rs`, `binding.rs`, `validator/mod.rs`, `validate.rs` (unit) | 74 | Path normalization/joining, route-shape conflict rules, attribute detection and marker relocation, middleware list/kind parsing/emission (including parameters), model-binding marker transformation and diagnostics, `#[derive(Validate)]` rule parsing/rendering (including negative ranges, bounds validation and generic structs), `#[authorize]` policy/permission argument parsing, short and fully qualified permission path parsing, validator argument parsing (single/multiple parameters, grouped checks, malformed input), binding walk and parameter diagnostics. |
| `uad/src/error.rs`, `openapi.rs`, `validation.rs` (unit) | 7 | `ApiError` constructors and Problem Details mapping, OpenAPI path-item method insertion, character-based `String` length, `Vec` length and `ValidationErrors` accumulation. |
| `uad/tests/routes.rs` | 50 | Full expansion against the `uad` runtime: controller prefixes and normalization, middleware/authorize propagation, middleware lists and parameterized entries, multiple controller attributes, public opt-out, deduplication, cfg-gated duplicates, trailing-slash distinction, short/fully qualified permission paths and cross-spelling deduplication, named policies and bare `#[authorize]`, policy-specific/global `on_forbidden`, 401/403 bodies, controller + route AND checks, `#[skip_authorize]` auth retention, undefined-policy startup panic, `#[authorize]` above/below the route macro, registered `method` metadata, GET/POST/PUT/DELETE/PATCH/OPTIONS routing, model binding (`#[path]`, `#[query]`, `#[auth]`) end-to-end. |
| `uad/tests/body.rs` | 7 | `#[body]`, `#[state]`, `#[service]`, `ApiResult<T>` adaptation, RFC 7807 validation errors, `#[derive(Validate)]`/`#[validate]` (including explicit `Result` return, Unicode `max_length`, negative `range` bounds and generic structs). |
| `uad/tests/openapi.rs` | 10 with `--features openapi` (2 without) | Feature-off `OpenApi::from_inventory` document generation and controller-prefixed paths; with `openapi`, `OpenApi::from_bundle` merging of runtime registrations with generated schemas, exclusion of scanned `#[cfg]`-gated routes that are not compiled into the binary, rejection of missing routes, stale metadata, operationId mismatches, absent 400/401/403 responses, security/public/auth inconsistencies and malformed bundles. |
| `uad/tests/openapi_missing_meta.rs` | 1 | `from_bundle` rejects a runtime route registered without OpenAPI metadata. |
| `uad/tests/openapi_duplicate.rs` | 1 | `from_bundle` rejects duplicate runtime route registrations. |
| `uad/tests/head.rs` | 3 | `#[head]` routes answer `HEAD` requests through the shared router, reject other methods, carry their middleware/permissions and record `method = "HEAD"`. |
| `uad/tests/conflicts.rs` | 2 | Duplicate routes in different modules and in different controllers panic when the method router is built, with both paths, the conflict count and the current handler in the message. |
| `uad/tests/validator.rs` | 17 | `#[validator]` injection on sync/async functions, destructured/struct/tuple/slice/paren/subpattern/reference parameters, trailing comma, several parameters per validator, several validators in one attribute (order and error), parenthesized first check, stacked attributes, route macro combination and generic validator paths. |
| `uad/tests/ui.rs` | 44 fixtures | Trybuild compile-fail snapshots for the diagnostics above. |
| `uad-openapi/src/attrs.rs` (unit) | 2 | Every serde rename rule applied to fields (`lowercase`, `UPPERCASE`, `PascalCase`, `camelCase`, `snake_case`, `SCREAMING_SNAKE_CASE`, `kebab-case`, `SCREAMING-KEBAB-CASE`) and variants, including leading underscores and acronym splitting. |
| `uad-openapi/src/config.rs` (unit) | 2 | Parses `info`, `servers`, `tags`, `security_schemes`, `security`, `[types]` and `[routes]` overrides; rejects unknown route override keys. |
| `uad-openapi/src/lib.rs` (unit) | 3 | `Builder` uses the manifest `src` and `openapi.toml` defaults, honors custom source/config paths, does not modify source/manifest/config files, and emits rerun directives for the resolved manifest `Cargo.toml`, config, every scanned source file and relative/absolute extra crates. |
| `uad-openapi/tests/fixtures.rs` | 3 | Scans the `tests/fixtures/serde` application and compares the complete bundle with `tests/snapshots/serde.json`, covering plain types without serde derives (Rust names and default external enum tagging), serde attributes without derives, serde enum tags, directional field/variant renames, `rename_all_fields(serialize, deserialize)` request/response `.Input` divergence, `Rc<T>`, `Result<(), E>`, skip/default/flatten/newtype/tuple/unit/transparent structs with newtype and override schemas inlined at use sites, generics/recursion, containers, chrono/uuid/`Value`, validation constraints, aliases/reexports, controllers/nesting/inheritance/`#[skip_authorize]`/`#[public]`, route/doc overrides, success statuses 201/204, extra responses, security overrides, path/query/body extractors, tuple/struct path params, text/plain and unit responses. |
| `uad-openapi/tests/validation.rs` | 1 | Validates the fixture bundle against the official OpenAPI 3.1 JSON Schema (`tests/schemas/openapi-3.1-schema.json`) with `jsonschema`; the shared helper in `tests/common/mod.rs` also validates every successful bundle produced by `schema.rs` and `diagnostics.rs`. |
| `uad-openapi/tests/schema.rs` | 2 | Generates struct/query/path/body/validation bundles, validates them as OpenAPI 3.1, checks inline `ProtectedId` newtype override schemas, security/status responses; rejects unresolved types with `file:line`. |
| `uad-openapi/tests/diagnostics.rs` | 21 | External/private modules, imports/reexports/aliases/extra crates, plain types without serde derives and with serde attributes, qualified attributes, cfg-gated route coexistence/conflicts and `#[cfg_attr]` rejection, invalid route macro combinations/extractor shapes/return types/map keys/flatten/enum/serde/validate forms, recursive newtype unwrapping in path/query/body/response/flatten positions (private fields, transparent, aliases, generic wrappers, derived newtypes, non-transparent named structs remaining objects), hand-written `Serialize`/`Deserialize` (short/qualified/extra-crate) and `from`/`try_from`/`into`/`with`/`serialize_with`/`deserialize_with` newtype diagnostics and overrides, transparent marker diagnostics, recursive newtype cycle errors, non-newtype manual marker overrides, unresolved imports/aliases/type overrides with `file:line`, invalid security/route/config files, `Builder::generate_to` output, and OpenAPI 3.1 validation of every successful bundle. |
| `examples/restaurant-menu/tests/openapi.rs` | 2 | End-to-end `GET /restaurants/{restaurant_id}/menu` (`State + Extension<CurrentUser> + Path<ProtectedId> -> ApiResult<FullMenuResponse>`, `#[authorize]`): merges `uad::openapi::schemas!` at runtime, validates the full document against OpenAPI 3.1, asserts paths, operationId, direct `{"type":"string"}` path schema (no `ProtectedId` component), doc summary/description, security, 401 without 403, and component refs; also runs the exporter binary and compares the written JSON. |

The `include!("support/app.rs")` resolves relative to the test source file.
`uad/tests/support/app.rs` defines only the application-owned stand-in types
(`state::AppState`, `domain::permission::Permission`, `CurrentUser`) and
delegates routing to `uad::routing::build_router`; the generated code uses
`::uad::...` framework paths and `crate::...` application paths.

`uad/tests/ui.rs` compiles every fixture in `uad/tests/ui/*.rs` and compares the
compiler output with the adjacent `.stderr` file. After an intentional change to
a diagnostic, regenerate the snapshots with:

```sh
TRYBUILD=overwrite cargo test -p uad --test ui
```

Compiler diagnostics are toolchain-specific, so CI runs the UI target on the
pinned Rust 1.100.1 toolchain it was generated with, while the other suites run on
stable. A release requires all suites to pass.

## Example project

`examples/example-http-server` is a runnable Axum server that uses every
feature of the framework: all route macros, controllers with prefixes, nested
modules and nested controllers, the middleware kinds, every `#[authorize]`
form with named policies and permissions, `#[public]`, `#[skip_authorize]` and
all `#[validator]` forms. Its only framework dependency is `uad`; it keeps only
the application-owned `state`, `domain::permission` and `CurrentUser` types and
calls `uad::routing::build_router` from `main`. See its README for the route
table and curl examples.

```sh
cd examples/example-http-server
cargo run
```

`examples/restaurant-menu` is the workspace example for the full OpenAPI
pipeline. It enables `uad = { features = ["openapi"] }`, uses `uad-openapi` in
`build.rs`, defines `ProtectedId` as a single-field newtype whose schema is
unwrapped inline to `{"type":"string"}` for the path parameter without a
`[types]` override or component, and registers
`GET /restaurants/{restaurant_id}/menu` with `#[authorize]`. Its binary merges
`uad::openapi::schemas!()` at runtime and exports the finished document as
pretty-printed JSON (`openapi.json` by default, or the path given as the first
argument), and its test validates the merged document against the official
OpenAPI 3.1 schema:

```sh
cargo run -p restaurant-menu -- examples/restaurant-menu/openapi.json
cargo test -p restaurant-menu
```

## Migrating from 0.3.x to 0.4.0

`0.4.0` turns the repository into a workspace and adds the `uad` runtime crate:

- Depend on `uad = "0.4.2"` instead of `uad-macros`; the macros are re-exported by
  `uad`.
- Delete the application's `routing.rs`, `auth.rs` and `validation_rules.rs`
  files. Build the router with `uad::routing::build_router(state, auth)`.
- Framework types moved from `crate::...` to `::uad::...`
  (`routing::RouteRegistrar`, `auth::*`, `validation::*`); application-owned
  `crate::state::AppState`, `crate::domain::permission::Permission` and
  `CurrentUser` stay in the application.
- `RouteRegistrar` is non-generic and stores typed `RoutePayload<S, P>` behind
  a type-erased pointer, so no per-application `inventory::collect!` line is
  needed.

## Migrating from 0.2.0

`0.3.0` is a breaking release for consuming crates:

- `#[authorize]` now includes authentication and supports named policies:
  `#[authorize]`, `#[authorize("policy")]`,
  `#[authorize(Permission::X)]`, `#[authorize("policy", Permission::X)]`.
  Multiple `#[authorize]` attributes combine with AND.
- `RouteRegistrar.required_permissions` is replaced by
  `requirements: &'static [::uad::auth::Requirement<Permission>]`.
- `MiddlewareKind::Authorize` is removed. Authorization runs inside
  `Authorization::protect`; standalone `#[middleware(auth)]` must protect with
  `AUTHENTICATED_ONLY`.
- The consuming crate must provide `crate::auth::{Requirement, Authorization,
  Policy, Context, HasPermissions, AUTHENTICATED_ONLY}` (see
  `src/tests/support/app.rs` for the reference implementation) and call
  `auth.protect` when building routes.
- Controller-level `#[authorize]` no longer requires `#[middleware(auth)]`.
- `#[skip_authorize]` keeps authentication (bare `#[authorize]`); use
  `#[public]` to opt out completely.
- `#[public]` combined with `#[authorize]` is a compile error.
- Permission paths outside `Permission::Variant` and
  `crate::domain::permission::Permission::Variant` are rejected.

## Releasing

Publishing runs in `.github/workflows/ci.yml`. A `pull_request` or manual run
only performs the checks; pushing a `v<version>` tag runs the same checks plus
the release jobs, which verify that the tag matches the version in all three
publishable workspace `Cargo.toml` files (`uad-macros`, `uad-openapi` and
`uad`), then package and publish them in dependency order (`uad-macros`,
`uad-openapi`, then `uad`). Before either dependency exists on crates.io,
`cargo package --locked --workspace --exclude restaurant-menu` verifies the
three publishable crates against a temporary local registry; resuming a partial
release packages each crate directly. The publish step checks the crates.io
index with `cargo info --registry crates-io` and skips crates whose version is
already published, so re-running a tag push after a partial release only
uploads the missing crate.

1. Bump `version` in `uad-macros/Cargo.toml`, `uad-openapi/Cargo.toml` and
   `uad/Cargo.toml` (and the `uad-macros` dependency version in `uad/Cargo.toml`)
   and commit the change.
2. Tag the commit and push the tag:

   ```sh
   git tag v0.4.2
   git push origin 0.4.x
   git push origin v0.4.2
   ```

One-time setup: create a token at <https://crates.io/settings/tokens> and store
it as the `CARGO_REGISTRY_TOKEN` repository secret (Settings → Secrets and
variables → Actions). The publish job runs in the `crates-io` environment, so
required reviewers or a deployment branch rule can be added there.

If the tag and the `Cargo.toml` version differ, or any check fails, the crate is
not published. The workflow does not run on `main` branch pushes: a release tag
push is a single run that already contains the full check suite and the MSRV
check against Rust 1.100.1.

## Extending the crate

**A new HTTP method** (e.g. `trace`):

1. Add `#[proc_macro_attribute] pub fn trace(...)` in `uad-macros/src/lib.rs`,
   calling `router::route::generate_route_impl(attr, item, "TRACE")`.
2. Add `"trace"` to `ROUTE_MACROS` in `uad-macros/src/router/common.rs` so it
   is detected, consumed and included in duplicate checks.
3. Nothing else: the route macro emits `::uad::axum::routing::trace(...)`, and
   `uad::routing::build_router` already consumes the registration.

**A new middleware kind** (e.g. `metrics`):

1. Add a variant to `MiddlewareKind` in `uad-macros/src/router/common.rs` (with
   a payload such as `u32` if it takes arguments), handle it in `from_path` /
   `middleware_kind_from_meta`, and add its `to_tokens` and `to_attr_tokens`
   arms.
2. Add the same variant to `uad::routing::MiddlewareKind` and a layer arm in
   `uad/src/routing.rs`.
3. If the kind takes arguments, extend `middleware_kind_from_meta` to parse and
   validate them. Existing `#[middleware(metrics)]` or
   `#[middleware(metrics(100))]` uses then expand without further route or
   controller changes.

## Limitations

- **Renamed route macros are not recognized.** Inside a `#[controller]`,
  `use uad_macros::get as http_get;` with `#[http_get("/items")]` is not seen
  as a route macro. The controller does not prefix the path and does not copy
  its `#[middleware]` or `#[authorize]` rules, so the route registers
  unprefixed and unprotected, and no compile error is raised. Write
  `#[get(...)]`, `#[post(...)]` and so on by their own names.
- **Handlers generated by `macro_rules!` are not recognized.** A function
  emitted by a `macro_rules!` invocation inside a `#[controller]` expands
  after the controller has run. Its route macro gets no controller prefix and
  no controller middleware or permissions, and no compile error is raised.
  Write the route macro directly in the module, or add the middleware,
  `#[authorize]` and full path on the generated handler yourself.
- `#[controller]` only accepts an inline module, not `mod name;`. Plain
  submodules declared as `mod name;` (external files) inside a controller are
  ignored: their paths are not prefixed and they do not inherit controller
  rules.
- A plain nested inline module inherits the controller rules as they are; it
  cannot carry its own `#[middleware]` or `#[authorize]` (write those on the
  route, or make the nested module its own `#[controller]`).
- Duplicate detection covers the controller and its plain nested inline
  modules. Routes of a nested `#[controller]` module are checked by that inner
  controller, so a conflict between an outer route and an inner controller
  route is not detected at compile time.
- Middleware names and arguments are validated at compile time: only `auth`
  (or `auth_middleware`), `logging`, `rate_limit(N)` and `cors` are known, and
  `rate_limit` takes a single `u32` argument.
- Route paths must be string literals or absent; a non-literal is left for the
  route macro to report.
- Controller-level `#[public]` is not a concept; public is a per-route marker.
- Controller-level `#[authorize]` is applied to every route that is not
  `#[public]` and not `#[skip_authorize]`. A route that needs no controller
  policy or permission uses `#[skip_authorize]` (it stays authenticated); a
  route that needs different permissions keeps `#[authorize]` at route level
  (or the controller splits them).
- Policies are synchronous. Only `authenticate` is async, so a policy cannot
  await a database call; run such checks before `authenticate` or in the
  handler.
- There is no `any(...)` permission combinator: "one of these is enough" is
  written inside a custom policy closure with `ctx.permissions`.
- Permission paths stay tied to `crate::domain::permission::Permission`.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

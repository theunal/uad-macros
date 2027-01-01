# uad-macros

General-purpose procedural macros for Axum applications. They replace
hand-written route registration: a handler annotated with a route macro emits
an `inventory` registration that the application's router builder turns into
the Axum router at startup. The same crate also provides the `#[validator]`
attribute used by request handlers.

The crate contains **no runtime code** of its own — it only expands to code that
the consuming crate compiles. It depends on `syn`, `quote` and `proc-macro2`.

```toml
[lib]
proc-macro = true

[dependencies]
syn = { version = "3.0.9", features = ["full"] }
quote = "1.0.47"
proc-macro2 = "1.0.107"
```

## Why it exists

- **No manual route list.** Each `#[get]`/`#[post]`/… submits a
  `crate::routing::RouteRegistrar` through `inventory`; routing merges the
  entries by full path.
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
        │  #[controller("/api/users")]          router/controller.rs
        ├─ prefix route paths, detect duplicate method+path pairs
        ├─ copy controller-level #[middleware]/#[authorize] onto every
        │  non-#[public] route
        ▼
        │  #[get] / #[post] ...                    router/route.rs
        ├─ consume #[middleware], #[authorize], #[public]
        ├─ validate auth/authorize/CurrentUser combinations
        ├─ emit the original fn
        ├─ emit __route_method_router_<fn>() -> MethodRouter<Arc<AppState>>
        └─ inventory::submit! { RouteRegistrar { .. } }
        ▼
application router builder (startup)
        ├─ inventory::iter::<RouteRegistrar>()
        ├─ merge MethodRouters that share a path
        └─ authenticate and check #[authorize(...)] requirements unless public
        ▼
Axum Router<Arc<AppState>>
```

`#[middleware]`, `#[authorize]` and `#[public]` are inert markers: they are read
by the route macro (or by `#[controller]`). When written **above** their owner,
they expand first, so `router/common.rs::relocate_below_owner` re-emits them
directly below the owner instead of using a thread-local side channel.

## Crate layout

| Path | Responsibility |
|---|---|
| `src/lib.rs` | Proc-macro entry points (`get`, `post`, …, `controller`, `middleware`, `authorize`, `public`, `validator`). |
| `src/router/route.rs` | Route macro expansion: parse path, consume markers, validate, emit method router + `inventory` entry. |
| `src/router/controller.rs` | Module-level prefixing, bare-route mapping, duplicate detection, controller middleware/authorize propagation. |
| `src/router/common.rs` | Attribute helpers, middleware list parsing, `MiddlewareKind`, path normalization/joining/shape, marker relocation. |
| `src/router/middleware.rs` | Validates `#[middleware(...)]` lists and relocates the attribute below its owner. |
| `src/router/authorize.rs` | Parses `#[authorize]` policy names and `Permission::Variant` lists (short or fully qualified) and relocates `#[authorize]` below its owner. |
| `src/validator/mod.rs` | `#[validator(Validator, param)]` expansion and parameter lookup. |
| `src/tests/` | Route, head, validator and trybuild UI test sources (see [Tests](#tests)). |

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
    crate::routing::RouteRegistrar {
        method: "GET",
        path: "/api/users",
        method_router_fn: __route_method_router_search_users,
        requirements: &[crate::auth::Requirement {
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

Each attribute becomes one `crate::auth::Requirement` in the registration:

```rust
inventory::submit! {
    crate::routing::RouteRegistrar {
        method: "GET",
        path: "/users",
        method_router_fn: __route_method_router_list,
        requirements: &[crate::auth::Requirement {
            policy: Some("my_policy"),
            permissions: &[crate::domain::permission::Permission::UserRead],
        }],
        middlewares: &[],
        public: false,
    }
}
```

Policy setup in the application (see `src/tests/support/app.rs` for a stand-in):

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
    if let Err(e) = crate::validation_rules::validate_entity(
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

## Contract with the consuming crate

Because the macros emit paths rooted at `crate`, the consuming crate must
provide:

| Item | Used for |
|---|---|
| `crate::routing::RouteRegistrar` | The `inventory` entry (`method`, `path`, `method_router_fn`, `requirements`, `middlewares`, `public`). `method` is the uppercase HTTP method string (e.g. `"GET"`). |
| `inventory::collect!(RouteRegistrar)` | Collection point in the consuming crate's routing module. The generated `method_router_fn` also iterates it through the `inventory` crate, which must stay a dependency of the consuming crate. |
| `crate::routing::MiddlewareKind::{Auth, Logging, RateLimit(u32), Cors}` | Middleware list in the registration; `RateLimit` carries its configured limit. `Authorize` no longer exists. |
| `crate::auth::{Requirement, Authorization, Policy, Context, HasPermissions, AUTHENTICATED_ONLY}` | `#[authorize(...)]` requirements and the per-route authentication/policy layer (`protect`). |
| `crate::state::AppState` | `MethodRouter<Arc<AppState>>` return type. |
| `crate::domain::permission::Permission` | `#[authorize(...)]` variants; only `Permission::Variant` and `crate::domain::permission::Permission::Variant` are accepted. |
| `crate::validation_rules::{validate_entity, Validator}` and `ValidationError` | `#[validator]` injection. |

Expected startup flow in the consuming crate's routing module:

```rust
for reg in inventory::iter::<RouteRegistrar>() {
    let mut route = (reg.method_router_fn)();

    if !reg.public {
        if !reg.requirements.is_empty() {
            route = auth.protect(route, reg.requirements);
        } else if reg.middlewares.contains(&MiddlewareKind::Auth) {
            // #[middleware(auth)] alone = authentication only
            route = auth.protect(route, AUTHENTICATED_ONLY);
        }
    }
    // logging, rate_limit and cors apply to public routes too
    // ... merge routers that share a path
}
```

`AUTHENTICATED_ONLY` is a single `Requirement` with `policy: None` and empty
`permissions`; it behaves like a bare `#[authorize]` and does not run the
default policy. `protect` authenticates first (`401` + `on_unauthorized` when
`authenticate` returns `None`), then checks each requirement in order (`403` +
policy/global `on_forbidden`). An undefined policy name panics at startup.
`Logging`, `RateLimit(limit)` and `Cors` layers still apply to every route.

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
  not exist.

## Tests

`cargo test` runs every suite; the integration targets are declared in
`Cargo.toml` (`[[test]]`), so `cargo test --all-targets` and
`cargo clippy --all-targets` cover them too. `cargo test --lib --test routes --test
head --test validator --test conflicts` is the set CI runs on stable, natively on
both x86_64 and arm64 Ubuntu 26.04 runners.

| Suite | Tests | What it covers |
|---|---|---|
| `src/router/common.rs`, `src/router/authorize.rs`, `src/validator/mod.rs` (unit) | 43 | Path normalization/joining, route-shape conflict rules, attribute detection and marker relocation, middleware list/kind parsing/emission (including parameters), `#[authorize]` policy/permission argument parsing, short and fully qualified permission path parsing, validator argument parsing (single/multiple parameters, grouped checks, malformed input), binding walk and parameter diagnostics. |
| `src/tests/routes.rs` | 49 | Full expansion against a stand-in `AppState`/`RouteRegistrar`: controller prefixes and normalization, middleware/authorize propagation, middleware lists and parameterized entries, multiple controller attributes, public opt-out, deduplication, cfg-gated duplicates, trailing-slash distinction, short/fully qualified permission paths and cross-spelling deduplication, named policies and bare `#[authorize]`, policy-specific/global `on_forbidden`, 401/403 bodies, controller + route AND checks, `#[skip_authorize]` auth retention, undefined-policy startup panic, `#[authorize]` above/below the route macro, registered `method` metadata, GET/POST/PUT/DELETE/PATCH/OPTIONS routing. |
| `src/tests/head.rs` | 3 | `#[head]` routes answer `HEAD` requests through the shared router, reject other methods, carry their middleware/permissions and record `method = "HEAD"`. |
| `src/tests/conflicts.rs` | 2 | Duplicate routes in different modules and in different controllers panic when the method router is built, with both paths, the conflict count and the current handler in the message. |
| `src/tests/validator.rs` | 17 | `#[validator]` injection on sync/async functions, destructured/struct/tuple/slice/paren/subpattern/reference parameters, trailing comma, several parameters per validator, several validators in one attribute (order and error), parenthesized first check, stacked attributes, route macro combination and generic validator paths. |
| `src/tests/ui.rs` | 29 fixtures | Trybuild compile-fail snapshots for the diagnostics above. |

The `include!("support/app.rs")` resolves relative to the test source file, so
keep `src/tests/support/app.rs` next to `routes.rs`/`head.rs`/`validator.rs`; the
included items become crate-root items in the test binary, which is what the
generated `crate::routing::…` paths expect.

The stand-in also exposes `crate::build_router()` and
`crate::build_router_with_auth(auth)`, which mirror the expected startup flow:
each registration is wrapped with `auth.protect(route, reg.requirements)`
when it has requirements, or with `AUTHENTICATED_ONLY` when it only has
`MiddlewareKind::Auth`; `Logging`, `RateLimit` and `Cors` pass through and apply
to public routes too; `public` routes skip authentication and authorization;
routers that share a path are merged and `AppState` is attached. The route and
HEAD suites send their requests through this router, so authentication (401),
policy checks (403, policy-specific `on_forbidden`), bare `#[authorize]`,
undefined-policy startup panic, method routing, path merging, layer order and
the public bypass are all exercised end to end.

`src/tests/ui.rs` compiles every fixture in `src/tests/ui/*.rs` and compares the
compiler output with the adjacent `.stderr` file. After an intentional change to
a diagnostic, regenerate the snapshots with:

```sh
TRYBUILD=overwrite cargo test --test ui
```

Compiler diagnostics are toolchain-specific, so CI runs the UI target on the
pinned Rust 1.100.1 toolchain it was generated with, while the other suites run on
stable. A release requires all suites to pass.

## Example project

`examples/example-http-server` is a runnable Axum server that uses every
feature of the crate: all route macros, controllers with prefixes, nested
modules and nested controllers, the middleware kinds, every `#[authorize]`
form with named policies and permissions, `#[public]`, `#[skip_authorize]` and
all `#[validator]` forms. It also contains a minimal reference implementation
of the runtime contract (`auth`, `routing`, `state`, `domain::permission`,
`validation_rules`). See its README for the route table and curl examples.

```sh
cd examples/example-http-server
cargo run
```

## Migrating from 0.2.0

`0.3.0` is a breaking release for consuming crates:

- `#[authorize]` now includes authentication and supports named policies:
  `#[authorize]`, `#[authorize("policy")]`,
  `#[authorize(Permission::X)]`, `#[authorize("policy", Permission::X)]`.
  Multiple `#[authorize]` attributes combine with AND.
- `RouteRegistrar.required_permissions` is replaced by
  `requirements: &'static [crate::auth::Requirement<Permission>]`.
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
the release jobs, which verify that the tag matches the version in
`Cargo.toml`, build the package, and publish it to crates.io.

1. Bump `version` in `Cargo.toml` and commit the change.
2. Tag the commit and push the tag:

   ```sh
   git tag v0.3.0
   git push origin main
   git push origin v0.3.0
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

1. Add `#[proc_macro_attribute] pub fn trace(...)` in `src/lib.rs`, calling
   `router::route::generate_route_impl(attr, item, "TRACE")`.
2. Add `"trace"` to `ROUTE_MACROS` in `src/router/common.rs` so it is detected,
   consumed and included in duplicate checks.
3. Nothing else: the route macro emits `axum::routing::trace(...)`, and the
   consuming crate's router builder already consumes the registration.

**A new middleware kind** (e.g. `metrics`):

1. Add a variant to `MiddlewareKind` in `src/router/common.rs` (with a payload
   such as `u32` if it takes arguments), handle it in `from_path` /
   `middleware_kind_from_meta`, and add its `to_tokens` and `to_attr_tokens`
   arms.
2. Add the same variant to `crate::routing::MiddlewareKind` and a layer arm in
   the consuming crate's router builder.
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

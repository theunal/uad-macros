# uad-macros

Procedural macros for the `uad-server` crate. They replace hand-written route
registration: a handler annotated with a route macro emits an `inventory`
registration that `server/src/routing.rs` turns into the Axum router at startup.
The same crate also provides the `#[validator]` attribute used by request
handlers.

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
- **Permissions and middleware travel with the route.** The macro records the
  middleware kinds and `Permission` variants in the registration, and the router
  applies them, so a handler cannot forget its `#[authorize]`.
- **Compile-time guards.** Duplicate method + path pairs, `#[authorize]` without
  auth, extracting `CurrentUser` without auth, and `#[public]` combined with
  auth are rejected while compiling, not at runtime.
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
server/src/routing.rs (startup)
        ├─ inventory::iter::<RouteRegistrar>()
        ├─ merge MethodRouters that share a path
        └─ apply recorded #[middleware(...)] layers then #[authorize] unless public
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
| `src/router/authorize.rs` | Parses permission lists ending in `Permission::Variant` (short or fully qualified) and relocates `#[authorize]` below its owner. |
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
#[middleware(auth)]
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

Auth is declared once at controller level and inherited by every route. A
controller that mixes public and session-only routes keeps the controller-level
declaration and marks the exception `#[public]` (see the `oidc_identity_controller`
example below); a route-level `#[middleware(auth)]` is only for a single
exception, not a second copy of the controller's rule.

Rules:

- The attribute takes a string literal path or nothing (bare). Bare inside a
  controller means the prefix; bare outside means `/`.
- A handler may have **exactly one** route macro.
- A route macro may coexist with `#[middleware]`, `#[authorize]`, `#[public]`
  and `#[validator]`; those are consumed or kept as appropriate.
- `#[authorize]` requires auth on the route or its controller, and a handler
  that extracts `CurrentUser` must also have auth.
- `#[public]` and explicit `#[middleware(auth)]` on the same route are a
  compile error.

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
        middlewares: &[
            crate::routing::MiddlewareKind::Auth,
            crate::routing::MiddlewareKind::Authorize,
        ],
        required_permissions: &[crate::domain::permission::Permission::UserRead],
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
   de-duplicated; route permissions are appended after controller permissions
   and de-duplicated by variant.
4. **Requires auth for controller-level `#[authorize]`** — rejected once at the
   controller attribute even if the module has many routes.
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
- `#[authorize]` is not written as a middleware by hand - the macro adds
  `MiddlewareKind::Authorize` after the explicit middleware when permissions
  are present. The server applies layers so `Auth` runs before `Authorize`.

### `#[authorize(Permission::UserRead, Permission::UserWrite)]`

One or more permission paths, comma-separated. Each path must end in
`Permission::Variant`; a module prefix is optional, so both of these work:

```rust
#[authorize(Permission::UserRead)]
#[authorize(crate::domain::permission::Permission::UserRead)]
```

The handler no longer needs a `use` for `Permission`; a path with fewer than
two segments, a different penultimate segment (e.g. `Role::Admin`), or extra
segments after the variant is a compile error.

- Route-level permissions are added after controller-level ones.
- Duplicate variants are removed across short and fully qualified spellings;
  order of first appearance is kept.
- Registration always emits the canonical
  `crate::domain::permission::Permission::Variant` path; the original paths
  are kept in a hidden navigation anchor so IDE "go to definition" works for
  fully qualified paths too.
- The macro adds `MiddlewareKind::Authorize` automatically; the router runs auth
  first (it inserts `CurrentUser`) and authorize second.
- `#[authorize]` with no per-route auth is only valid if the controller supplies
  `#[middleware(auth)]`. This is checked for the route and for the controller.
- `#[public]` and `#[skip_authorize]` routes opt out of controller-level
  permissions as well; `#[skip_authorize]` still keeps controller middleware.

### `#[public]`

A bare marker (no arguments) for a route that must be reachable without a
session: login, refresh, health checks, identity-provider callbacks.

- Sets `RouteRegistrar.public = true`; `routing.rs` then skips every middleware
  layer for that route.
- On a controller it opts the route out of controller-level middleware **and**
  controller-level permissions.
- It cannot be combined with explicit `#[middleware(auth)]` on the same route.
- It is not valid on a module; only on a route handler.

### `#[skip_authorize]`

A bare marker (no arguments) for a route that must not inherit the
controller-level `#[authorize(...)]` permissions:

```rust
#[controller("/admin")]
#[authorize(Permission::AdminAccess)]
#[middleware(auth)]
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

- Controller-level `#[middleware(...)]` (including `auth`) is still applied,
  so the route keeps the `CurrentUser` extension.
- Route-level `#[authorize(...)]` is unaffected and still requires auth.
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
handler's return type must implement `From<ValidationError>` (in the server
this is `AppError`); a handler can use its own error type without a custom
macro option.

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
when the server builds the router, and panics with both paths when two
registrations share a method and shape. Only registrations compiled into the
binary are checked, so `#[cfg]`-gated variants are compared as built.

## Contract with the server crate

Because the macros emit paths rooted at `crate`, the consuming crate must
provide:

| Item | Used for |
|---|---|
| `crate::routing::RouteRegistrar` | The `inventory` entry (`method`, `path`, `method_router_fn`, `middlewares`, `required_permissions`, `public`). `method` is the uppercase HTTP method string (e.g. `"GET"`). |
| `inventory::collect!(RouteRegistrar)` | Collection point in `server/src/routing.rs`. The generated `method_router_fn` also iterates it through the `inventory` crate, which must stay a dependency of the consuming crate. |
| `crate::routing::MiddlewareKind::{Auth, Authorize, Logging, RateLimit(u32), Cors}` | Middleware list in the registration; `RateLimit` carries its configured limit. |
| `crate::state::AppState` | `MethodRouter<Arc<AppState>>` return type. |
| `crate::domain::permission::Permission` | `#[authorize(...)]` variants; short (`Permission::Variant`) and module-prefixed paths are both accepted. |
| `crate::validation_rules::{validate_entity, Validator}` and `ValidationError` | `#[validator]` injection. |

`server/src/routing.rs` iterates the registrations, merges entries that share a
path, and applies layers in reverse declaration order so the first registered
layer runs first (in particular `Auth` runs before `Authorize`, since auth
inserts the `CurrentUser` extension the permission check reads). It must add
layer arms for `Logging`, `RateLimit(limit)` and `Cors`. Public registrations
bypass the middleware block entirely.

### Compile-time diagnostics

The macros reject, among others:

- two route macros on one handler;
- duplicate method + path pairs in a controller (including two bare routes);
- `#[controller]` on a non-inline module;
- `#[middleware]` with an empty or malformed list, an unknown name, invalid
  `rate_limit` arguments, arguments on a no-argument kind, or on something
  that is not a route or controller;
- `#[authorize]` with no permissions, or with paths that do not end in
  `Permission::Variant`;
- `#[authorize]` without auth (on the route or its controller);
- handlers that extract `CurrentUser` without auth;
- `#[public]` with arguments, on a module, or together with
  `#[middleware(auth)]`;
- `#[skip_authorize]` with arguments, on a module, or on a route outside a
  `#[controller]`;
- `#[validator]` with malformed arguments or naming a parameter that does
  not exist.

## Tests

`cargo test` runs every suite; the integration targets are declared in
`Cargo.toml` (`[[test]]`), so `cargo test --all-targets` and
`cargo clippy --all-targets` cover them too. `cargo test --lib --test routes --test
head --test validator --test conflicts` is the set CI runs on stable.

| Suite | Tests | What it covers |
|---|---|---|
| `src/router/common.rs`, `src/router/authorize.rs`, `src/validator/mod.rs` (unit) | 31 | Path normalization/joining, route-shape conflict rules, attribute detection and marker relocation, middleware list/kind parsing/emission (including parameters), short and fully qualified permission path parsing, validator argument parsing (single/multiple parameters, grouped checks, malformed input), binding walk and parameter diagnostics. |
| `src/tests/routes.rs` | 38 | Full expansion against a stand-in `AppState`/`RouteRegistrar`: controller prefixes and normalization, middleware/authorize propagation, middleware lists and parameterized entries, multiple controller attributes, public opt-out, deduplication, cfg-gated duplicates, trailing-slash distinction, short/fully qualified permission paths and cross-spelling deduplication, registered `method` metadata, GET/POST/PUT/DELETE/PATCH/OPTIONS routing. |
| `src/tests/head.rs` | 3 | `#[head]` routes answer `HEAD` requests through the shared router, reject other methods, carry their middleware/permissions and record `method = "HEAD"`. |
| `src/tests/conflicts.rs` | 2 | Duplicate routes in different modules and in different controllers panic when the method router is built, with both paths, the conflict count and the current handler in the message. |
| `src/tests/validator.rs` | 16 | `#[validator]` injection on sync/async functions, destructured/struct/tuple/slice/paren/subpattern/reference parameters, trailing comma, several parameters per validator, several validators in one attribute (order and error), parenthesized first check, stacked attributes, route macro combination and generic validator paths. |
| `src/tests/ui.rs` | 29 fixtures | Trybuild compile-fail snapshots for the diagnostics above. |

The `include!("support/app.rs")` resolves relative to the test source file, so
keep `src/tests/support/app.rs` next to `routes.rs`/`head.rs`/`validator.rs`; the
included items become crate-root items in the test binary, which is what the
generated `crate::routing::…` paths expect.

The stand-in also exposes `crate::build_router()`, which mirrors
`server/src/routing.rs` at startup: it calls every `method_router_fn`, applies
the recorded middlewares in reverse declaration order (`Auth` inserts the
`CurrentUser` extension, `Authorize` answers `403` without it, `Logging`,
`RateLimit` and `Cors` pass through, `public` routes skip the block), merges
method routers that share a path, and attaches `AppState`. The route and HEAD
suites send their requests through this router, so method routing, path
merging, layer order and the public bypass are all exercised end to end.

`src/tests/ui.rs` compiles every fixture in `src/tests/ui/*.rs` and compares the
compiler output with the adjacent `.stderr` file. After an intentional change to
a diagnostic, regenerate the snapshots with:

```sh
TRYBUILD=overwrite cargo test --test ui
```

Compiler diagnostics are toolchain-specific, so CI runs the UI target on the
pinned Rust 1.100.1 toolchain it was generated with, while the other suites run on
stable. A release requires all suites to pass.

## Releasing

Publishing runs in `.github/workflows/ci.yml`. A `pull_request` or manual run
only performs the checks; pushing a `v<version>` tag runs the same checks plus
the release jobs, which verify that the tag matches the version in
`Cargo.toml`, build the package, and publish it to crates.io.

1. Bump `version` in `Cargo.toml` and commit the change.
2. Tag the commit and push the tag:

   ```sh
   git tag v0.2.0
   git push origin main
   git push origin v0.2.0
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
   server's `routing.rs` already consumes the registration.

**A new middleware kind** (e.g. `metrics`):

1. Add a variant to `MiddlewareKind` in `src/router/common.rs` (with a payload
   such as `u32` if it takes arguments), handle it in `from_path` /
   `middleware_kind_from_meta`, and add its `to_tokens` and `to_attr_tokens`
   arms.
2. Add the same variant to `crate::routing::MiddlewareKind` in the server and a
   layer arm in `server/src/routing.rs`.
3. If the kind takes arguments, extend `middleware_kind_from_meta` to parse and
   validate them. Existing `#[middleware(metrics)]` or
   `#[middleware(metrics(100))]` uses then expand without further route or
   controller changes.

## Limitations

- `#[cfg_attr(..., <route macro>)]` (also nested `#[cfg_attr(..., cfg_attr(...,
  <route macro>))]`) inside a `#[controller]` is rejected at compile time: the
  attribute would expand after the controller copied prefixes and rules, so the
  route would register unprefixed and unprotected. Write the route macro
  directly on the handler so its prefix and rules apply.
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
  `#[public]` and not `#[skip_authorize]`. A route that needs no permission
  from the controller uses `#[skip_authorize]`; a route that needs different
  permissions keeps `#[authorize]` at route level (or the controller splits
  them).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

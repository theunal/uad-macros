use proc_macro2::{Literal, Span, TokenStream};
use quote::quote;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, Item, Meta, MetaList, Path};

pub const ROUTE_MACROS: &[&str] = &["get", "post", "put", "delete", "patch", "head", "options"];

/// Last path segment of an attribute, so both `#[get]` and `#[uad_macros::get]` match.
pub fn attr_name(attr: &Attribute) -> Option<String> {
    attr.path().segments.last().map(|s| s.ident.to_string())
}

pub fn is_route_attr(attr: &Attribute) -> bool {
    attr_name(attr).is_some_and(|n| ROUTE_MACROS.contains(&n.as_str()))
}

pub fn has_attr(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|a| attr_name(a).as_deref() == Some(name))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MiddlewareKind {
    Auth,
    Authorize,
    Logging,
    RateLimit(u32),
    Cors,
}

const MIDDLEWARE_LIST_USAGE: &str = "middleware expects a comma-separated list of middleware names, e.g. #[middleware(auth, rate_limit(100))]";
const RATE_LIMIT_USAGE: &str = "middleware `rate_limit` expects a single integer argument, e.g. #[middleware(rate_limit(100))]";

fn path_name(path: &Path) -> String {
    path.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

fn unknown_middleware(path: &Path, name: &str) -> syn::Error {
    syn::Error::new_spanned(
        path,
        format!(
            "Unknown middleware: '{name}'. Supported: auth, auth_middleware, logging, rate_limit, cors"
        ),
    )
}

fn parse_rate_limit(list: &MetaList) -> syn::Result<MiddlewareKind> {
    let args = Punctuated::<syn::LitInt, syn::Token![,]>::parse_terminated
        .parse2(list.tokens.clone())
        .map_err(|e| syn::Error::new(e.span(), RATE_LIMIT_USAGE))?;
    if args.len() != 1 {
        return Err(syn::Error::new_spanned(list, RATE_LIMIT_USAGE));
    }
    let limit = args
        .into_iter()
        .next()
        .expect("length checked above")
        .base10_parse::<u32>()
        .map_err(|e| syn::Error::new(e.span(), RATE_LIMIT_USAGE))?;
    Ok(MiddlewareKind::RateLimit(limit))
}

fn middleware_kind_from_meta(meta: &Meta) -> syn::Result<MiddlewareKind> {
    match meta {
        Meta::Path(path) => MiddlewareKind::from_path(path),
        Meta::List(list) => {
            let name = path_name(&list.path);
            match name.as_str() {
                "rate_limit" => parse_rate_limit(list),
                "auth" | "auth_middleware" | "logging" | "cors" => Err(syn::Error::new_spanned(
                    meta,
                    format!("middleware `{name}` does not take arguments"),
                )),
                other => Err(unknown_middleware(&list.path, other)),
            }
        }
        Meta::NameValue(nv) => Err(syn::Error::new_spanned(
            meta,
            format!(
                "middleware `{}` expects a name or `name(args)`, not `= value`",
                path_name(&nv.path)
            ),
        )),
    }
}

/// Parses the argument list of `#[middleware(...)]`: one or more comma-separated
/// entries, each a bare name (`auth`, `logging`, `cors`) or a parameterized
/// entry (`rate_limit(100)`). Trailing commas are accepted; duplicates are left
/// for the caller to collapse so the first occurrence keeps its position.
pub fn parse_middleware_list(tokens: TokenStream) -> syn::Result<Vec<MiddlewareKind>> {
    if tokens.is_empty() {
        return Err(syn::Error::new(Span::call_site(), MIDDLEWARE_LIST_USAGE));
    }
    let items = Punctuated::<Meta, syn::Token![,]>::parse_terminated
        .parse2(tokens)
        .map_err(|e| syn::Error::new(e.span(), MIDDLEWARE_LIST_USAGE))?;
    let mut kinds = Vec::new();
    for meta in items {
        kinds.push(middleware_kind_from_meta(&meta)?);
    }
    if kinds.is_empty() {
        return Err(syn::Error::new(Span::call_site(), MIDDLEWARE_LIST_USAGE));
    }
    Ok(kinds)
}

/// Parses a `#[middleware(...)]` attribute as written on a route or controller.
pub fn parse_middleware_attr(attr: &Attribute) -> syn::Result<Vec<MiddlewareKind>> {
    match &attr.meta {
        Meta::List(list) => {
            let tokens = list.tokens.clone();
            parse_middleware_list(tokens).map_err(|e| {
                if list.tokens.is_empty() {
                    syn::Error::new_spanned(attr, e.to_string())
                } else {
                    e
                }
            })
        }
        _ => Err(syn::Error::new_spanned(attr, MIDDLEWARE_LIST_USAGE)),
    }
}

impl MiddlewareKind {
    /// Parses a bare (unparameterized) middleware name.
    pub fn from_path(path: &Path) -> syn::Result<Self> {
        let name = path_name(path);
        match name.as_str() {
            "auth_middleware" | "auth" => Ok(Self::Auth),
            "logging" => Ok(Self::Logging),
            "cors" => Ok(Self::Cors),
            "rate_limit" => Err(syn::Error::new_spanned(path, RATE_LIMIT_USAGE)),
            other => Err(unknown_middleware(path, other)),
        }
    }

    /// Tokens for the server registration (`crate::routing::MiddlewareKind::...`).
    pub fn to_tokens(self) -> TokenStream {
        match self {
            Self::Auth => quote! { crate::routing::MiddlewareKind::Auth },
            Self::Authorize => quote! { crate::routing::MiddlewareKind::Authorize },
            Self::Logging => quote! { crate::routing::MiddlewareKind::Logging },
            Self::RateLimit(limit) => {
                let limit = Literal::u32_unsuffixed(limit);
                quote! { crate::routing::MiddlewareKind::RateLimit(#limit) }
            }
            Self::Cors => quote! { crate::routing::MiddlewareKind::Cors },
        }
    }

    /// Syntax accepted by `#[middleware(...)]`, used when controller-level
    /// middleware is copied onto its routes.
    pub fn to_attr_tokens(self) -> TokenStream {
        match self {
            Self::Auth => quote!(auth),
            Self::Authorize => quote!(authorize),
            Self::Logging => quote!(logging),
            Self::RateLimit(limit) => {
                let limit = Literal::u32_unsuffixed(limit);
                quote!(rate_limit(#limit))
            }
            Self::Cors => quote!(cors),
        }
    }
}

/// `#[middleware]`, `#[authorize]` and `#[public]` are read by the route
/// macro (or `#[controller]`) as inert attributes. Attribute macros expand
/// top-down, so when one of them is written ABOVE its owner it expands first.
/// Instead of a thread-local side channel (which leaks into whichever route
/// expands next), re-emit the attribute directly below the owner so the owner
/// reads it on its own expansion.
pub fn relocate_below_owner(
    attr_name: &str,
    args: TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    let item: Item = match syn::parse(item) {
        Ok(i) => i,
        Err(e) => return e.to_compile_error().into(),
    };
    match relocate_below_owner_item(attr_name, args, item) {
        Ok(item) => quote! { #item }.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn relocate_below_owner_item(attr_name: &str, args: TokenStream, item: Item) -> syn::Result<Item> {
    let ident = syn::Ident::new(attr_name, Span::call_site());
    let marker: Attribute = if args.is_empty() {
        syn::parse_quote!(#[#ident])
    } else {
        syn::parse_quote!(#[#ident(#args)])
    };

    match item {
        Item::Fn(mut func) => match func.attrs.iter().position(is_route_attr) {
            Some(idx) => {
                func.attrs.insert(idx + 1, marker);
                Ok(Item::Fn(func))
            }
            None => Err(syn::Error::new(
                Span::call_site(),
                format!(
                    "#[{attr_name}] must be used together with a route macro \
                     (#[get], #[post], #[put], #[delete], #[patch], #[head], #[options])"
                ),
            )),
        },
        Item::Mod(mut item_mod) if allowed_on_controller(attr_name) => {
            match item_mod
                .attrs
                .iter()
                .position(|a| attr_name_is(a, "controller"))
            {
                Some(idx) => {
                    item_mod.attrs.insert(idx + 1, marker);
                    Ok(Item::Mod(item_mod))
                }
                None => Err(syn::Error::new(
                    Span::call_site(),
                    format!("#[{attr_name}] on a module requires #[controller(...)]"),
                )),
            }
        }
        _ => Err(syn::Error::new(
            Span::call_site(),
            format!(
                "#[{attr_name}] can only be applied to route handler functions{}",
                if allowed_on_controller(attr_name) {
                    " or #[controller] modules"
                } else {
                    ""
                }
            ),
        )),
    }
}

fn allowed_on_controller(attr_name: &str) -> bool {
    matches!(attr_name, "middleware" | "authorize")
}

pub fn attr_name_is(attr: &Attribute, name: &str) -> bool {
    attr_name(attr).as_deref() == Some(name)
}

/// Guarantees a leading `/` and collapses repeated slashes
/// (`users//{id}` -> `/users/{id}`, `""` -> `/`).
pub fn normalize_route_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 1);
    out.push('/');
    for segment in path.trim().split('/').filter(|s| !s.is_empty()) {
        if !out.ends_with('/') {
            out.push('/');
        }
        out.push_str(segment);
    }
    if path.trim().len() > 1 && path.trim().ends_with('/') && !out.ends_with('/') {
        out.push('/');
    }
    out
}

/// `""` and `"/"` both resolve to the prefix itself, so `#[get]`,
/// `#[get("")]` and `#[get("/")]` inside `#[controller("/users")]` are all
/// `/users` (and therefore conflict with each other).
pub fn join_paths(prefix: &str, path: &str) -> String {
    let prefix = prefix.trim().trim_end_matches('/');
    let path = path.trim();
    if path.is_empty() || path == "/" {
        return normalize_route_path(prefix);
    }
    normalize_route_path(&format!("{prefix}/{path}"))
}

/// Route shape used for conflict detection: parameter names are erased, so
/// `/{id}` and `/{user_id}` (or axum 0.7 style `/:id`) are treated as the same
/// route — axum would panic on them at startup anyway.
pub fn route_shape(path: &str) -> String {
    normalize_route_path(path)
        .split('/')
        .map(|seg| {
            if seg.starts_with("{*") || seg.starts_with('*') {
                "{*}"
            } else if (seg.starts_with('{') && seg.ends_with('}') && !seg.starts_with("{{"))
                || seg.starts_with(':')
            {
                "{}"
            } else {
                seg
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_adds_leading_slash_and_collapses_repeats() {
        assert_eq!(normalize_route_path(""), "/");
        assert_eq!(normalize_route_path("/"), "/");
        assert_eq!(normalize_route_path("users"), "/users");
        assert_eq!(normalize_route_path("//users///{id}"), "/users/{id}");
        assert_eq!(normalize_route_path("  /users  "), "/users");
    }

    #[test]
    fn normalize_keeps_a_single_trailing_slash() {
        assert_eq!(normalize_route_path("/users/"), "/users/");
        assert_eq!(normalize_route_path("/users///"), "/users/");
    }

    #[test]
    fn join_empty_or_root_path_is_the_prefix() {
        assert_eq!(join_paths("/users", ""), "/users");
        assert_eq!(join_paths("/users", "/"), "/users");
        assert_eq!(join_paths("/users/", ""), "/users");
        assert_eq!(join_paths("", ""), "/");
        assert_eq!(join_paths("", "/"), "/");
    }

    #[test]
    fn join_avoids_double_slashes() {
        assert_eq!(join_paths("/users", "/{id}"), "/users/{id}");
        assert_eq!(join_paths("/users", "{id}"), "/users/{id}");
        assert_eq!(join_paths("/users/", "/{id}"), "/users/{id}");
        assert_eq!(join_paths("", "/health"), "/health");
        assert_eq!(join_paths("/api", "//v1//users"), "/api/v1/users");
    }

    #[test]
    fn shape_ignores_parameter_names_and_syntax() {
        assert_eq!(route_shape("/users/{id}"), route_shape("/users/{user_id}"));
        assert_eq!(route_shape("/users/{id}"), route_shape("/users/:id"));
        assert_eq!(route_shape("/files/{*rest}"), route_shape("/files/*path"));
    }

    #[test]
    fn shape_distinguishes_different_routes() {
        assert_ne!(route_shape("/users/{id}"), route_shape("/users/me"));
        assert_ne!(route_shape("/users/{id}"), route_shape("/users/{id}/posts"));
        assert_ne!(route_shape("/files/{id}"), route_shape("/files/{*rest}"));
        assert_ne!(route_shape("/users"), route_shape("/users/"));
        // `{{` is an escaped literal brace in axum, not a parameter.
        assert_ne!(route_shape("/{{literal}}"), route_shape("/{id}"));
    }

    #[test]
    fn route_attr_detection_accepts_qualified_paths() {
        let bare: Attribute = syn::parse_quote!(#[get]);
        let qualified: Attribute = syn::parse_quote!(#[uad_macros::post("/x")]);
        let other: Attribute = syn::parse_quote!(#[middleware(auth)]);
        assert!(is_route_attr(&bare));
        assert!(is_route_attr(&qualified));
        assert!(!is_route_attr(&other));
    }

    #[test]
    fn middleware_kind_parsing() {
        let auth: Path = syn::parse_quote!(auth);
        let long: Path = syn::parse_quote!(auth_middleware);
        let logging: Path = syn::parse_quote!(logging);
        let cors: Path = syn::parse_quote!(cors);
        let unknown: Path = syn::parse_quote!(telemetry);
        assert_eq!(
            MiddlewareKind::from_path(&auth).unwrap(),
            MiddlewareKind::Auth
        );
        assert_eq!(
            MiddlewareKind::from_path(&long).unwrap(),
            MiddlewareKind::Auth
        );
        assert_eq!(
            MiddlewareKind::from_path(&logging).unwrap(),
            MiddlewareKind::Logging
        );
        assert_eq!(
            MiddlewareKind::from_path(&cors).unwrap(),
            MiddlewareKind::Cors
        );
        let err = MiddlewareKind::from_path(&unknown).unwrap_err().to_string();
        assert!(err.contains("Unknown middleware: 'telemetry'"), "{err}");
        assert!(err.contains("logging, rate_limit, cors"), "{err}");

        let rate_limit: Path = syn::parse_quote!(rate_limit);
        let err = MiddlewareKind::from_path(&rate_limit)
            .unwrap_err()
            .to_string();
        assert!(err.contains("expects a single integer argument"), "{err}");
    }

    #[test]
    fn parse_middleware_list_accepts_lists_parameters_and_aliases() {
        assert_eq!(
            parse_middleware_list(quote!(auth, rate_limit(100), logging, cors)).unwrap(),
            [
                MiddlewareKind::Auth,
                MiddlewareKind::RateLimit(100),
                MiddlewareKind::Logging,
                MiddlewareKind::Cors,
            ]
        );
        assert_eq!(
            parse_middleware_list(quote!(auth_middleware, rate_limit(7,))).unwrap(),
            [MiddlewareKind::Auth, MiddlewareKind::RateLimit(7)]
        );
        assert_eq!(
            parse_middleware_list(quote!(rate_limit(0), rate_limit(4294967295))).unwrap(),
            [
                MiddlewareKind::RateLimit(0),
                MiddlewareKind::RateLimit(u32::MAX),
            ]
        );
    }

    #[test]
    fn parse_middleware_list_rejects_invalid_entries() {
        let empty = parse_middleware_list(quote!()).unwrap_err().to_string();
        assert!(empty.contains("comma-separated list"), "{empty}");
        let malformed = parse_middleware_list(quote!(auth auth))
            .unwrap_err()
            .to_string();
        assert!(malformed.contains("comma-separated list"), "{malformed}");

        for tokens in [
            quote!(rate_limit),
            quote!(rate_limit()),
            quote!(rate_limit("100")),
            quote!(rate_limit(100, 200)),
            quote!(rate_limit(4294967296)),
        ] {
            let err = parse_middleware_list(tokens.clone())
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("expects a single integer argument"),
                "{tokens}: {err}"
            );
        }

        for tokens in [
            quote!(auth(1)),
            quote!(auth_middleware(1)),
            quote!(logging(1)),
            quote!(cors(1)),
        ] {
            let err = parse_middleware_list(tokens.clone())
                .unwrap_err()
                .to_string();
            assert!(err.contains("does not take arguments"), "{tokens}: {err}");
        }

        let value = parse_middleware_list(quote!(auth = "x"))
            .unwrap_err()
            .to_string();
        assert!(value.contains("not `= value`"), "{value}");

        let unknown = parse_middleware_list(quote!(auth, telemetry))
            .unwrap_err()
            .to_string();
        assert!(
            unknown.contains("Unknown middleware: 'telemetry'"),
            "{unknown}"
        );
    }

    #[test]
    fn middleware_kind_to_attr_tokens_round_trips() {
        for kind in [
            MiddlewareKind::Auth,
            MiddlewareKind::Logging,
            MiddlewareKind::RateLimit(100),
            MiddlewareKind::Cors,
        ] {
            let parsed = parse_middleware_list(kind.to_attr_tokens()).unwrap();
            assert_eq!(parsed, [kind]);
        }
    }

    #[test]
    fn normalize_handles_blank_root_and_repeated_slashes() {
        assert_eq!(normalize_route_path("   "), "/");
        assert_eq!(normalize_route_path("/"), "/");
        assert_eq!(normalize_route_path("///"), "/");
        assert_eq!(normalize_route_path("//users//"), "/users/");
        assert_eq!(normalize_route_path("//users//posts//"), "/users/posts/");
        assert_eq!(normalize_route_path(" //users///{id} "), "/users/{id}");
        assert_eq!(normalize_route_path("users/{id}/"), "/users/{id}/");
    }

    #[test]
    fn join_handles_trailing_slashes_and_empty_prefix() {
        assert_eq!(join_paths("", "/users/"), "/users/");
        assert_eq!(join_paths("/", ""), "/");
        assert_eq!(join_paths("/", "/"), "/");
        assert_eq!(join_paths("/api/", "//{id}"), "/api/{id}");
        assert_eq!(join_paths("/api", "/users/"), "/api/users/");
        assert_eq!(join_paths("/api", "  /users/{id}  "), "/api/users/{id}");
    }

    #[test]
    fn shape_handles_wildcard_forms() {
        assert_eq!(route_shape("/files/{*rest}"), route_shape("/files/*path"));
        assert_eq!(route_shape("/files/{*}"), route_shape("/files/*path"));
        assert_eq!(route_shape("/*path"), route_shape("/{*rest}"));
        assert_ne!(route_shape("/files/:id"), route_shape("/files/*path"));
        assert_ne!(route_shape("/files/{*rest}"), route_shape("/files/{id}"));
    }

    #[test]
    fn has_attr_matches_qualified_attribute_paths_only() {
        let attrs: Vec<syn::Attribute> = vec![
            syn::parse_quote!(#[uad_macros::public]),
            syn::parse_quote!(#[get("/users")]),
        ];
        assert!(has_attr(&attrs, "public"));
        assert!(has_attr(&attrs, "get"));
        assert!(!has_attr(&attrs, "post"));
        assert!(!has_attr(&attrs, "publicly"));
        assert!(!has_attr(&[], "public"));
    }

    #[test]
    fn parse_middleware_attr_handles_list_path_and_name_value_forms() {
        let list: syn::Attribute = syn::parse_quote!(#[middleware(auth, cors)]);
        assert_eq!(
            parse_middleware_attr(&list).unwrap(),
            [MiddlewareKind::Auth, MiddlewareKind::Cors]
        );

        for attr in [
            syn::parse_quote!(#[middleware]),
            syn::parse_quote!(#[middleware = "auth"]),
        ] {
            let err = parse_middleware_attr(&attr).unwrap_err().to_string();
            assert!(err.contains("comma-separated list"), "{err}");
        }
    }

    #[test]
    fn authorize_kind_renders_the_authorize_marker() {
        // Only the macro adds this kind; it is not accepted in #[middleware] and
        // therefore has no round-trip test.
        assert_eq!(
            MiddlewareKind::Authorize.to_attr_tokens().to_string(),
            quote!(authorize).to_string()
        );
    }

    #[test]
    fn middleware_kind_to_tokens_emits_routing_paths() {
        assert_eq!(
            MiddlewareKind::Auth.to_tokens().to_string(),
            quote!(crate::routing::MiddlewareKind::Auth).to_string()
        );
        assert_eq!(
            MiddlewareKind::Authorize.to_tokens().to_string(),
            quote!(crate::routing::MiddlewareKind::Authorize).to_string()
        );
        assert_eq!(
            MiddlewareKind::Logging.to_tokens().to_string(),
            quote!(crate::routing::MiddlewareKind::Logging).to_string()
        );
        assert_eq!(
            MiddlewareKind::RateLimit(100).to_tokens().to_string(),
            quote!(crate::routing::MiddlewareKind::RateLimit(100)).to_string()
        );
        assert_eq!(
            MiddlewareKind::Cors.to_tokens().to_string(),
            quote!(crate::routing::MiddlewareKind::Cors).to_string()
        );
    }

    fn attr_strings(attrs: &[syn::Attribute]) -> Vec<String> {
        attrs.iter().map(|a| quote!(#a).to_string()).collect()
    }

    #[test]
    fn relocate_moves_middleware_marker_below_route_macro() {
        let item: Item = syn::parse_quote! {
            #[get("/users")]
            async fn list() {}
        };
        let moved: Item = relocate_below_owner_item("middleware", quote!(auth), item).unwrap();
        let Item::Fn(func) = moved else {
            panic!("expected a function item");
        };
        assert_eq!(
            attr_strings(&func.attrs),
            vec![
                quote!(#[get("/users")]).to_string(),
                quote!(#[middleware(auth)]).to_string(),
            ]
        );
    }

    #[test]
    fn relocate_moves_bare_public_marker_below_route_macro() {
        let item: Item = syn::parse_quote! {
            #[post("/items")]
            async fn create() {}
        };
        let moved: Item = relocate_below_owner_item("public", TokenStream::new(), item).unwrap();
        let Item::Fn(func) = moved else {
            panic!("expected a function item");
        };
        assert_eq!(
            attr_strings(&func.attrs),
            vec![
                quote!(#[post("/items")]).to_string(),
                quote!(#[public]).to_string(),
            ]
        );
    }

    #[test]
    fn relocate_moves_marker_below_controller_on_module() {
        let item: Item = syn::parse_quote! {
            #[controller("/api")]
            mod api {}
        };
        let moved: Item =
            relocate_below_owner_item("authorize", quote!(Permission::UserRead), item).unwrap();
        let Item::Mod(item_mod) = moved else {
            panic!("expected a module item");
        };
        assert_eq!(
            attr_strings(&item_mod.attrs),
            vec![
                quote!(#[controller("/api")]).to_string(),
                quote!(#[authorize(Permission::UserRead)]).to_string(),
            ]
        );
    }

    fn relocate_err(result: syn::Result<Item>) -> String {
        match result {
            Ok(_) => panic!("expected relocation to fail"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn relocate_rejects_markers_without_owner() {
        let fn_without_route: Item = syn::parse_quote! {
            async fn bare() {}
        };
        let err = relocate_err(relocate_below_owner_item(
            "middleware",
            quote!(auth),
            fn_without_route,
        ));
        assert!(
            err.contains("#[middleware] must be used together with a route macro"),
            "{err}"
        );

        let mod_without_controller: Item = syn::parse_quote! {
            mod plain {}
        };
        let err = relocate_err(relocate_below_owner_item(
            "middleware",
            quote!(auth),
            mod_without_controller,
        ));
        assert!(
            err.contains("#[middleware] on a module requires #[controller(...)]"),
            "{err}"
        );

        let mod_with_controller: Item = syn::parse_quote! {
            #[controller("/x")]
            mod x {}
        };
        let err = relocate_err(relocate_below_owner_item(
            "public",
            TokenStream::new(),
            mod_with_controller,
        ));
        assert!(
            err.contains("#[public] can only be applied to route handler functions"),
            "{err}"
        );

        let struct_item: Item = syn::parse_quote! {
            struct NotAFunction;
        };
        let err = relocate_err(relocate_below_owner_item(
            "authorize",
            quote!(Permission::UserRead),
            struct_item,
        ));
        assert!(
            err.contains(
                "#[authorize] can only be applied to route handler functions or #[controller] modules"
            ),
            "{err}"
        );
    }
}

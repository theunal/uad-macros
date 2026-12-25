use std::collections::HashMap;

use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::quote;
use syn::{Attribute, ItemFn, ItemMod, LitStr};

use super::authorize::parse_authorize_attr;
use super::common::{
    MiddlewareKind, ROUTE_MACROS, attr_name, attr_name_is, has_attr, is_route_attr, join_paths,
    normalize_route_path, parse_middleware_attr, route_shape,
};

/// `#[controller("/users")]` on an inline module:
/// - prefixes every route path in the module (`#[get("/{id}")]` -> `/users/{id}`),
/// - maps bare route macros (`#[get]`) to the prefix itself,
/// - rejects duplicate method + path pairs (including two bare `#[get]`s),
/// - applies controller-level `#[middleware(...)]` and `#[authorize(...)]` to
///   every route that isn't `#[public]`,
/// - descends into nested inline modules (a plain `mod users { .. }` adds its
///   name to the prefix) and into nested `#[controller]` modules (whose prefix
///   is joined with this controller's prefix and which inherit this
///   controller's middleware and permissions).
pub fn controller_impl(attr: TokenStream, item: TokenStream) -> TokenStream {
    match expand(attr, item) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

struct SeenRoute {
    fn_name: String,
    bare: bool,
}

/// Shared across every nesting level of one controller, so conflicts between
/// routes of different nested modules are found too.
struct Ctx {
    seen: HashMap<(String, String), Vec<(String, SeenRoute)>>,
    errors: Option<syn::Error>,
}

impl Ctx {
    fn new() -> Self {
        Self {
            seen: HashMap::new(),
            errors: None,
        }
    }

    fn push_error(&mut self, e: syn::Error) {
        match &mut self.errors {
            Some(existing) => existing.combine(e),
            None => self.errors = Some(e),
        }
    }
}

fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<proc_macro2::TokenStream> {
    let prefix = if attr.is_empty() {
        String::new()
    } else {
        let lit: LitStr = syn::parse(attr).map_err(|e| {
            syn::Error::new(
                e.span(),
                "controller expects a string literal prefix, e.g. #[controller(\"/users\")]",
            )
        })?;
        normalize_route_path(&lit.value())
            .trim_end_matches('/')
            .to_string()
    };

    let mut item_mod: ItemMod = syn::parse(item)?;

    let mut controller_middlewares: Vec<MiddlewareKind> = Vec::new();
    let mut controller_authorize_attrs: Vec<Attribute> = Vec::new();
    let mut kept_mod_attrs: Vec<Attribute> = Vec::new();
    for a in item_mod.attrs.drain(..) {
        if attr_name_is(&a, "middleware") {
            for kind in parse_middleware_attr(&a)? {
                if !controller_middlewares.contains(&kind) {
                    controller_middlewares.push(kind);
                }
            }
        } else if attr_name_is(&a, "authorize") {
            // Validate now so the error points at the controller attribute,
            // then copy the attribute as written onto every route.
            parse_authorize_attr(&a)?;
            controller_authorize_attrs.push(a);
        } else {
            kept_mod_attrs.push(a);
        }
    }
    item_mod.attrs = kept_mod_attrs;

    let Some((_, content)) = &mut item_mod.content else {
        return Err(syn::Error::new_spanned(
            &item_mod.ident,
            "#[controller] requires an inline module: `mod name { ... }`",
        ));
    };

    let mut ctx = Ctx::new();
    process_items(
        content,
        &prefix,
        &controller_middlewares,
        &controller_authorize_attrs,
        &mut ctx,
    );

    if let Some(e) = ctx.errors {
        return Err(e);
    }

    Ok(quote! { #item_mod })
}

fn process_items(
    content: &mut [syn::Item],
    prefix: &str,
    controller_middlewares: &[MiddlewareKind],
    controller_authorize_attrs: &[Attribute],
    ctx: &mut Ctx,
) {
    for item in content.iter_mut() {
        match item {
            syn::Item::Fn(func) => process_fn(
                func,
                prefix,
                controller_middlewares,
                controller_authorize_attrs,
                ctx,
            ),
            syn::Item::Mod(sub) => process_submodule(
                sub,
                prefix,
                controller_middlewares,
                controller_authorize_attrs,
                ctx,
            ),
            _ => {}
        }
    }
}

/// Raw prefix argument of a `#[controller]` attribute, `""` for the bare form.
/// `None` means the argument is malformed; the inner controller reports it.
fn controller_attr_path(attr: &Attribute) -> Option<String> {
    match &attr.meta {
        syn::Meta::Path(_) => Some(String::new()),
        syn::Meta::List(ml) if ml.tokens.is_empty() => Some(String::new()),
        syn::Meta::List(ml) => syn::parse2::<LitStr>(ml.tokens.clone())
            .ok()
            .map(|lit| lit.value()),
        syn::Meta::NameValue(_) => None,
    }
}

fn process_submodule(
    sub: &mut ItemMod,
    prefix: &str,
    controller_middlewares: &[MiddlewareKind],
    controller_authorize_attrs: &[Attribute],
    ctx: &mut Ctx,
) {
    if sub.content.is_none() {
        return;
    }

    // A nested `#[controller]` expands on its own afterwards. Give it the
    // combined prefix and this controller's rules so its routes inherit both.
    if let Some(idx) = sub.attrs.iter().position(|a| attr_name_is(a, "controller")) {
        let Some(inner_path) = controller_attr_path(&sub.attrs[idx]) else {
            return;
        };
        let combined = join_paths(prefix, &inner_path);
        let path = sub.attrs[idx].path().clone();
        let lit = LitStr::new(&combined, Span::call_site());

        // The inner module's own `#[middleware]` / `#[authorize]` markers are
        // taken out and put back AFTER the inherited ones, so the outer
        // controller's rules always run first no matter where the inner
        // markers were written (above or below the inner `#[controller]`).
        let mut own_markers: Vec<Attribute> = Vec::new();
        let mut kept: Vec<Attribute> = Vec::with_capacity(sub.attrs.len());
        for (i, a) in sub.attrs.drain(..).enumerate() {
            if i != idx && (attr_name_is(&a, "middleware") || attr_name_is(&a, "authorize")) {
                own_markers.push(a);
            } else {
                kept.push(a);
            }
        }
        sub.attrs = kept;
        let ctrl_idx = sub
            .attrs
            .iter()
            .position(|a| attr_name_is(a, "controller"))
            .unwrap_or(0);
        sub.attrs[ctrl_idx] = syn::parse_quote!(#[#path(#lit)]);

        let mut insert_at = ctrl_idx + 1;
        for kind in controller_middlewares {
            let marker = kind.to_attr_tokens();
            sub.attrs
                .insert(insert_at, syn::parse_quote!(#[middleware(#marker)]));
            insert_at += 1;
        }
        for authorize_attr in controller_authorize_attrs {
            sub.attrs.insert(insert_at, authorize_attr.clone());
            insert_at += 1;
        }
        for marker in own_markers {
            sub.attrs.insert(insert_at, marker);
            insert_at += 1;
        }
        return;
    }

    // A plain inline module contributes its name to the prefix and inherits
    // the controller rules directly.
    let combined = join_paths(prefix, &sub.ident.to_string());
    if let Some((_, nested)) = &mut sub.content {
        process_items(
            nested,
            &combined,
            controller_middlewares,
            controller_authorize_attrs,
            ctx,
        );
    }
}

/// Route-level marker attributes written above the route macro would be
/// relocated below it by their own proc macros after this controller expands,
/// which would put them ahead of the controller-level rules copied in here.
/// Move them below the route macro now (keeping their relative order) so the
/// controller rules always come first whether written above or below.
fn is_route_marker(attr: &Attribute) -> bool {
    matches!(
        attr_name(attr).as_deref(),
        Some("middleware" | "authorize" | "public" | "skip_authorize")
    )
}

fn normalize_route_marker_order(func: &mut ItemFn) {
    let Some(route_pos) = func.attrs.iter().position(is_route_attr) else {
        return;
    };
    let mut early = Vec::new();
    let mut kept = Vec::with_capacity(func.attrs.len());
    for (i, attr) in func.attrs.drain(..).enumerate() {
        if i < route_pos && is_route_marker(&attr) {
            early.push(attr);
        } else {
            kept.push(attr);
        }
    }
    func.attrs = kept;
    if early.is_empty() {
        return;
    }
    let route_idx = func
        .attrs
        .iter()
        .position(is_route_attr)
        .expect("route macro still present");
    for (offset, attr) in early.into_iter().enumerate() {
        func.attrs.insert(route_idx + 1 + offset, attr);
    }
}

/// `#[cfg_attr(..., get("/x"))]` would only expand after this controller
/// copied prefixes and rules, so the route would register unprefixed and
/// unprotected. Nested `#[cfg_attr(all(), cfg_attr(all(), get("/x")))]` has the
/// same problem, so walk the whole attribute tree. Reject it instead.
fn cfg_attr_contains_route(attr: &Attribute) -> bool {
    attr.path().is_ident("cfg_attr") && carries_route(&attr.meta)
}

fn carries_route(meta: &syn::Meta) -> bool {
    use syn::{Meta, Token, punctuated::Punctuated};

    if meta.path().is_ident("cfg_attr") {
        let Meta::List(list) = meta else {
            return false;
        };
        return list
            .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            .is_ok_and(|items| items.iter().skip(1).any(carries_route));
    }
    meta.path()
        .segments
        .last()
        .is_some_and(|s| ROUTE_MACROS.contains(&s.ident.to_string().as_str()))
}

fn process_fn(
    func: &mut ItemFn,
    prefix: &str,
    controller_middlewares: &[MiddlewareKind],
    controller_authorize_attrs: &[Attribute],
    ctx: &mut Ctx,
) {
    normalize_route_marker_order(func);
    let fn_name = func.sig.ident.to_string();
    if let Some(bad) = func.attrs.iter().find(|a| cfg_attr_contains_route(a)) {
        ctx.push_error(syn::Error::new_spanned(
            bad,
            "#[cfg_attr] cannot carry a route macro inside a #[controller]: write the route \
             macro directly on the handler so its prefix and rules apply",
        ));
    }
    let is_public = has_attr(&func.attrs, "public");
    // `#[cfg]` is not evaluated before an outer attribute macro runs, so
    // cfg-gated handlers are visible here. Two definitions conflict when
    // either one is unconditional (it exists in every build) or both have
    // the same cfg set; differently gated variants such as
    // `#[cfg(a)]` / `#[cfg(not(a))]` are allowed.
    let cfg_key = func
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("cfg"))
        .map(|a| quote!(#a).to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let mut route_idx: Option<usize> = None;

    for (idx, a) in func.attrs.iter_mut().enumerate() {
        if !is_route_attr(a) {
            continue;
        }
        route_idx.get_or_insert(idx);
        let method = attr_name(a).unwrap_or_default();

        let (raw_path, bare, lit_span) = match &a.meta {
            syn::Meta::Path(_) => (String::new(), true, Span::call_site()),
            syn::Meta::List(ml) if ml.tokens.is_empty() => (String::new(), true, Span::call_site()),
            syn::Meta::List(ml) => match syn::parse2::<LitStr>(ml.tokens.clone()) {
                Ok(lit) => (lit.value(), false, lit.span()),
                // Leave it untouched; the route macro reports the error.
                Err(_) => continue,
            },
            syn::Meta::NameValue(_) => continue,
        };

        let full_path = join_paths(prefix, &raw_path);
        let key = (method.clone(), route_shape(&full_path));
        let entries = ctx.seen.entry(key).or_default();
        let conflict = entries
            .iter()
            .find(|(other_cfg, _)| {
                other_cfg.is_empty() || cfg_key.is_empty() || *other_cfg == cfg_key
            })
            .map(|(_, prev)| prev);

        if let Some(prev) = conflict {
            let msg = if bare && prev.bare {
                format!(
                    "only one bare #[{method}] is allowed per controller: `{}` already uses it",
                    prev.fn_name
                )
            } else {
                format!(
                    "duplicate route {} {full_path}: already defined by `{}`",
                    method.to_uppercase(),
                    prev.fn_name
                )
            };
            ctx.push_error(syn::Error::new_spanned(&*a, msg));
        } else {
            entries.push((
                cfg_key.clone(),
                SeenRoute {
                    fn_name: fn_name.clone(),
                    bare,
                },
            ));
        }

        let new_lit = LitStr::new(&full_path, lit_span);
        let path = a.path().clone();
        *a = syn::parse_quote!(#[#path(#new_lit)]);
    }

    // Controller-level middleware goes directly below the route macro so
    // the route macro consumes it. `#[public]` routes opt out of
    // everything; `#[skip_authorize]` routes opt out of controller-level
    // permissions only and keep the controller middleware.
    let Some(route_idx) = route_idx else { return };

    let skip_authorize = func
        .attrs
        .iter()
        .filter(|a| attr_name_is(a, "skip_authorize"))
        .any(|a| {
            if matches!(a.meta, syn::Meta::Path(_)) {
                true
            } else {
                ctx.push_error(syn::Error::new_spanned(
                    a,
                    "#[skip_authorize] takes no arguments",
                ));
                false
            }
        });

    if !is_public {
        let mut insert_at = route_idx + 1;
        // Always emit controller middleware first; the route macro removes
        // duplicates while keeping the first occurrence, so controller entries
        // keep their declaration order ahead of route-specific extras.
        for kind in controller_middlewares {
            let marker = kind.to_attr_tokens();
            func.attrs
                .insert(insert_at, syn::parse_quote!(#[middleware(#marker)]));
            insert_at += 1;
        }
        if skip_authorize {
            // `#[skip_authorize]` drops controller policy/permissions but
            // authentication remains: a single bare `#[authorize]` (auth only,
            // no policy check) is equivalent to the dropped rules for auth.
            if !controller_authorize_attrs.is_empty() {
                func.attrs
                    .insert(insert_at, syn::parse_quote!(#[authorize]));
            }
        } else {
            // Copy controller-level authorize attributes as written so named
            // policies and permission lists survive; each becomes its own
            // Requirement on the route and all of them must pass.
            for authorize_attr in controller_authorize_attrs {
                func.attrs.insert(insert_at, authorize_attr.clone());
                insert_at += 1;
            }
        }
    }

    // Consumed here so the route macro never sees it.
    func.attrs.retain(|a| !attr_name_is(a, "skip_authorize"));
}

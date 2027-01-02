use proc_macro::TokenStream;
use quote::quote;
use syn::{ItemFn, LitStr};

use super::authorize::{AuthorizeArgs, parse_authorize_attr, permission_variant};
use super::common::{
    MiddlewareKind, attr_name, is_route_attr, normalize_route_path, parse_middleware_attr,
};

/// `#[get("/path")]` or bare `#[get]`. Inside a `#[controller]` the bare form
/// is rewritten to the controller prefix before this runs; outside a
/// controller it maps to `/`.
fn parse_route_path(attr: TokenStream) -> syn::Result<String> {
    if attr.is_empty() {
        return Ok("/".to_string());
    }
    let lit: LitStr = syn::parse(attr).map_err(|e| {
        syn::Error::new(
            e.span(),
            "route macro expects a string literal path, e.g. #[get(\"/users\")], or no argument: #[get]",
        )
    })?;
    Ok(normalize_route_path(&lit.value()))
}

pub fn generate_route_impl(attr: TokenStream, item: TokenStream, http_method: &str) -> TokenStream {
    match expand(attr, item, http_method) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn expand(
    attr: TokenStream,
    item: TokenStream,
    http_method: &str,
) -> syn::Result<proc_macro2::TokenStream> {
    let path = parse_route_path(attr)?;
    let mut func: ItemFn = syn::parse(item)?;

    let fn_name = func.sig.ident.clone();
    let method_router_fn_name =
        syn::Ident::new(&format!("__route_method_router_{fn_name}"), fn_name.span());

    // Attribute macros expand top-down, so the `#[middleware]` / `#[authorize]`
    // / `#[public]` attributes are still on the item here (attributes written
    // above the route macro relocate themselves below it). Consume them.
    let mut middleware_kinds: Vec<MiddlewareKind> = Vec::new();
    let mut authorize_args: Vec<AuthorizeArgs> = Vec::new();
    let mut first_authorize_attr: Option<syn::Attribute> = None;
    let mut kept_attrs: Vec<syn::Attribute> = Vec::new();
    let mut public_attr: Option<syn::Attribute> = None;
    let mut explicit_auth: Option<syn::Attribute> = None;

    for a in func.attrs.drain(..) {
        if is_route_attr(&a) {
            return Err(syn::Error::new_spanned(
                a.path(),
                format!(
                    "`{fn_name}` already has a route macro (#[{}]); a handler can only have one",
                    http_method.to_lowercase()
                ),
            ));
        }
        match attr_name(&a).as_deref() {
            Some("public") => {
                if !matches!(a.meta, syn::Meta::Path(_)) {
                    return Err(syn::Error::new_spanned(&a, "#[public] takes no arguments"));
                }
                public_attr = Some(a);
            }
            // `#[controller]` removes this marker from routes it processes; a
            // route that still has it is not inside a controller.
            Some("skip_authorize") => {
                return Err(syn::Error::new_spanned(
                    &a,
                    "#[skip_authorize] only opts out of controller-level permissions inside a \
                     #[controller] module: remove it, or move the handler into a #[controller]",
                ));
            }
            Some("middleware") => {
                for kind in parse_middleware_attr(&a)? {
                    if kind == MiddlewareKind::Auth && explicit_auth.is_none() {
                        explicit_auth = Some(a.clone());
                    }
                    middleware_kinds.push(kind);
                }
            }
            Some("authorize") => {
                authorize_args.push(parse_authorize_attr(&a)?);
                first_authorize_attr.get_or_insert(a);
            }
            // e.g. `#[validator(...)]` must stay so it can still expand.
            _ => kept_attrs.push(a),
        }
    }
    func.attrs = kept_attrs;

    // Wrap #[query]/#[path]/#[auth]/#[body]/#[state]/#[service] parameters in
    // their Axum extractors and collect `#[validate]` bindings.
    let transform = super::binding::transform_inputs(&mut func.sig.inputs)?;
    let has_auth_marker = transform.has_auth_marker;

    // Inject a self-validation call at the top of the handler body for every
    // `#[validate]`-marked parameter.
    if !transform.validate.is_empty() {
        // The injected `return Err(Into::into(e))` needs an error type that can
        // absorb `ValidationErrors`; reject other return types at the macro so
        // the user gets a clear diagnostic instead of a type error in the body.
        if super::binding::api_result_payload(&func.sig.output).is_none()
            && !super::binding::returns_result(&func.sig.output)
        {
            const MESSAGE: &str = "#[validate] requires the handler to return ApiResult<T> or \
                                   Result<T, E> where E: From<uad::validation::ValidationErrors>";
            return Err(match &func.sig.output {
                syn::ReturnType::Type(..) => syn::Error::new_spanned(&func.sig.output, MESSAGE),
                syn::ReturnType::Default => syn::Error::new(fn_name.span(), MESSAGE),
            });
        }

        let checks: Vec<_> = transform
            .validate
            .iter()
            .map(|binding| {
                quote! {
                    if let ::core::result::Result::Err(e) =
                        ::uad::validation::Validate::validate(&#binding)
                    {
                        return ::core::result::Result::Err(::core::convert::Into::into(e));
                    }
                }
            })
            .collect();
        let original_block = &func.block;
        let injected_block: syn::Block = syn::parse_quote!({
            #(#checks)*
            #original_block
        });
        *func.block = injected_block;
    }

    // If the handler returns ApiResult<T>, generate a hidden JSON wrapper so
    // `Ok(T)` is serialized as JSON on the wire while the handler itself keeps
    // its `Ok(...)` / `?` ergonomics.
    let mut json_wrapper_tokens = proc_macro2::TokenStream::new();
    let handler_name = match super::binding::api_result_payload(&func.sig.output) {
        Some(payload) => {
            let (wrapper_name, wrapper_tokens) =
                super::binding::json_wrapper(&fn_name, &func.sig.inputs, &payload)?;
            json_wrapper_tokens = wrapper_tokens;
            wrapper_name
        }
        None => fn_name.clone(),
    };

    let mut seen = std::collections::HashSet::new();
    middleware_kinds.retain(|k| seen.insert(*k));

    let is_public = public_attr.is_some();
    let has_authorize = !authorize_args.is_empty();
    if is_public && has_authorize {
        return Err(syn::Error::new_spanned(
            first_authorize_attr
                .as_ref()
                .expect("authorize arguments present"),
            "#[public] routes cannot use #[authorize]: remove one of them",
        ));
    }
    if let (Some(_), Some(auth)) = (&public_attr, &explicit_auth) {
        return Err(syn::Error::new_spanned(
            auth,
            "#[public] routes cannot use #[middleware(auth)]: remove one of them",
        ));
    }

    // Authentication comes from explicit `#[middleware(auth)]` or from any
    // `#[authorize...]` (which includes authentication). `CurrentUser` is only
    // inserted when one of them protects the route.
    let has_auth = middleware_kinds.contains(&MiddlewareKind::Auth) || has_authorize;

    let extracts_current_user = func.sig.inputs.iter().any(|arg| match arg {
        syn::FnArg::Typed(pat) => {
            let ty = &pat.ty;
            type_mentions(ty, "CurrentUser")
        }
        syn::FnArg::Receiver(_) => false,
    });
    let needs_auth = extracts_current_user || has_auth_marker;
    if needs_auth && !has_auth {
        return Err(syn::Error::new(
            fn_name.span(),
            "handler extracts CurrentUser (or uses #[auth]) but has no #[middleware(auth)] or \
             #[authorize]: the extension is only inserted by the auth middleware, so every \
             request would fail with a missing-extension error. Add #[authorize] or \
             #[middleware(auth)] to the handler or its #[controller].",
        ));
    }

    // IDE navigation anchor: re-emits the original permission paths (same
    // spans) in a compile-time-only const so Ctrl+Click reaches the enum.
    let anchor_permission_paths: Vec<syn::Path> = authorize_args
        .iter()
        .flat_map(|args| args.permissions.iter().cloned())
        .collect();

    // Each `#[authorize...]` attribute becomes one `Requirement`; multiple
    // attributes combine with AND. Permissions within one attribute are
    // deduplicated by variant, preserving first-appearance order.
    let requirement_tokens: Vec<_> = authorize_args
        .iter()
        .map(|args| {
            let mut perm_variants: Vec<syn::Ident> = Vec::new();
            for p in &args.permissions {
                let ident = permission_variant(p).clone();
                if !perm_variants.contains(&ident) {
                    perm_variants.push(ident);
                }
            }
            let perm_literals = perm_variants
                .iter()
                .map(|ident| quote! { crate::domain::permission::Permission::#ident });
            let policy = match &args.policy {
                Some(lit) => quote!(Some(#lit)),
                None => quote!(None),
            };
            quote! {
                ::uad::auth::Requirement::<crate::domain::permission::Permission> {
                    policy: #policy,
                    permissions: &[#(#perm_literals),*],
                }
            }
        })
        .collect();

    let middleware_tokens: Vec<_> = middleware_kinds.iter().map(|k| k.to_tokens()).collect();

    let method_ident = syn::Ident::new(&http_method.to_lowercase(), fn_name.span());
    let method_literal = LitStr::new(http_method, fn_name.span());
    let fn_name_str = fn_name.to_string();
    let payload_name = syn::Ident::new(&format!("__UAD_ROUTE_PAYLOAD_{fn_name}"), fn_name.span());
    let state_path: syn::Path = syn::parse_quote!(std::sync::Arc<crate::state::AppState>);

    let anchor = if anchor_permission_paths.is_empty() {
        quote! {}
    } else {
        quote! {
            #[doc(hidden)]
            #[allow(unused_imports)]
            const _: () = {
                use crate::domain::permission::Permission;
                let _ = ( #(#anchor_permission_paths,)* );
            };
        }
    };

    Ok(quote! {
        #anchor
        #func
        #json_wrapper_tokens

        #[doc(hidden)]
        fn #method_router_fn_name() -> ::uad::axum::routing::MethodRouter<#state_path> {
            // The compiler only sees one module at a time, so a duplicate
            // route in another controller or module cannot be rejected at
            // compile time. Scan every registration when the router is built
            // and panic with the conflicting paths instead of letting Axum
            // fail with a generic message.
            fn __uad_route_shape(path: &str) -> ::std::string::String {
                let trimmed = path.trim();
                let mut out = ::std::string::String::with_capacity(trimmed.len() + 1);
                out.push('/');
                for segment in trimmed.split('/').filter(|s| !s.is_empty()) {
                    if !out.ends_with('/') {
                        out.push('/');
                    }
                    out.push_str(segment);
                }
                if trimmed.len() > 1 && trimmed.ends_with('/') && !out.ends_with('/') {
                    out.push('/');
                }
                out.split('/')
                    .map(|seg| {
                        if seg.starts_with("{*") || seg.starts_with('*') {
                            "{*}"
                        } else if (seg.starts_with('{')
                            && seg.ends_with('}')
                            && !seg.starts_with("{{"))
                            || seg.starts_with(':')
                        {
                            "{}"
                        } else {
                            seg
                        }
                    })
                    .collect::<::std::vec::Vec<_>>()
                    .join("/")
            }
            {
                let my_shape = __uad_route_shape(#path);
                let mut conflicts: ::std::vec::Vec<&'static str> = ::std::vec::Vec::new();
                for reg in ::uad::inventory::iter::<::uad::routing::RouteRegistrar>() {
                    if reg.method == #method_literal && __uad_route_shape(reg.path) == my_shape {
                        conflicts.push(reg.path);
                    }
                }
                if conflicts.len() > 1 {
                    ::std::panic!(
                        "duplicate route {} {}: {} registrations resolve to the same method and \
                         route shape (paths: {}); handler `{}` is one of them",
                        #method_literal,
                        #path,
                        conflicts.len(),
                        conflicts.join(", "),
                        #fn_name_str,
                    );
                }
            }
            ::uad::axum::routing::#method_ident(#handler_name)
        }

        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        static #payload_name: ::uad::routing::RoutePayload<
            crate::state::AppState,
            crate::domain::permission::Permission,
        > = ::uad::routing::RoutePayload {
            method_router_fn: #method_router_fn_name,
            requirements: &[#(#requirement_tokens),*],
        };

        ::uad::submit! {
            ::uad::routing::RouteRegistrar::new(
                #method_literal,
                #path,
                &#payload_name,
                &[#(#middleware_tokens),*],
                #is_public,
            )
        }
    })
}

/// True if any path segment in the type is exactly `name`
/// (`Extension<CurrentUser>`, `Option<Extension<auth::CurrentUser>>`, ...),
/// without matching unrelated names like `CurrentUserDto`.
fn type_mentions(ty: &syn::Type, name: &str) -> bool {
    fn walk(tokens: proc_macro2::TokenStream, name: &str) -> bool {
        tokens.into_iter().any(|tt| match tt {
            proc_macro2::TokenTree::Ident(i) => i == name,
            proc_macro2::TokenTree::Group(g) => walk(g.stream(), name),
            _ => false,
        })
    }
    walk(quote!(#ty), name)
}

#[cfg(test)]
mod tests {
    use super::type_mentions;

    fn mentions(ty: syn::Type) -> bool {
        type_mentions(&ty, "CurrentUser")
    }

    #[test]
    fn type_mentions_finds_current_user_in_nested_types() {
        assert!(mentions(syn::parse_quote!(Extension<CurrentUser>)));
        assert!(mentions(syn::parse_quote!(
            Option<Extension<auth::CurrentUser>>
        )));
        assert!(mentions(syn::parse_quote!((
            State<Arc<AppState>>,
            Extension<CurrentUser>
        ))));
    }

    #[test]
    fn type_mentions_ignores_similar_and_unrelated_names() {
        assert!(!mentions(syn::parse_quote!(Extension<CurrentUserDto>)));
        assert!(!mentions(syn::parse_quote!(Extension<MyCurrentUser>)));
        assert!(!mentions(syn::parse_quote!(State<Arc<AppState>>)));
        assert!(!mentions(syn::parse_quote!(u8)));
    }
}

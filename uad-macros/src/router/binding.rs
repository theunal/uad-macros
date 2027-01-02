use quote::quote;
use syn::punctuated::Punctuated;
use syn::{FnArg, Ident, Meta, Pat, ReturnType, Token, Type};

use super::common::attr_name;

/// Result of transforming handler parameters.
#[derive(Debug)]
pub struct Transform {
    /// `#[auth]` was seen: the route needs authentication.
    pub has_auth_marker: bool,
    /// Binding names marked with `#[validate]`: the route macro injects a
    /// self-validation call for each.
    pub validate: Vec<Ident>,
}

/// Reads the `#[query]`/`#[path]`/`#[auth]`/`#[body]`/`#[state]`/`#[service]`
/// markers on each parameter, wraps the parameter in the matching Axum
/// extractor (both the pattern and the type) and removes the marker. `#[body]`
/// parameters move to the end of the list so the body-consuming extractor stays
/// last. `#[validate]` (bare) marks a parameter for self-validation and is
/// reported through [`Transform::validate`].
pub fn transform_inputs(inputs: &mut Punctuated<FnArg, Token![,]>) -> syn::Result<Transform> {
    let mut has_auth_marker = false;
    let mut validate: Vec<Ident> = Vec::new();

    let mut kept: Vec<FnArg> = Vec::new();
    let mut body_args: Vec<FnArg> = Vec::new();

    for arg in std::mem::take(inputs) {
        match arg {
            FnArg::Typed(mut pat_type) => {
                let mut found: Option<(usize, String)> = None;
                let mut validate_idx: Option<usize> = None;
                for (i, attr) in pat_type.attrs.iter().enumerate() {
                    let Some(name) = attr_name(attr) else {
                        continue;
                    };
                    if matches!(
                        name.as_str(),
                        "query" | "path" | "auth" | "body" | "state" | "service"
                    ) {
                        if found.is_some() {
                            return Err(syn::Error::new_spanned(
                                attr,
                                "a parameter can carry at most one of \
                                 #[query], #[path], #[auth], #[body], #[state], #[service]",
                            ));
                        }
                        found = Some((i, name));
                    } else if name == "validate" {
                        if validate_idx.is_some() {
                            return Err(syn::Error::new_spanned(
                                attr,
                                "a parameter can carry at most one #[validate]",
                            ));
                        }
                        validate_idx = Some(i);
                    }
                }

                let Some((idx, name)) = found else {
                    if validate_idx.is_some() {
                        return Err(syn::Error::new_spanned(
                            &pat_type,
                            "#[validate] requires a binding marker such as #[body], #[query], \
                             #[path], #[state], #[service]",
                        ));
                    }
                    kept.push(FnArg::Typed(pat_type));
                    continue;
                };

                let attr = &pat_type.attrs[idx];
                if !matches!(attr.meta, Meta::Path(_)) {
                    return Err(syn::Error::new_spanned(
                        attr,
                        format!("#[{name}] takes no arguments"),
                    ));
                }
                if !matches!(&*pat_type.pat, Pat::Ident(_)) {
                    return Err(syn::Error::new_spanned(
                        &*pat_type.pat,
                        format!("#[{name}] requires a simple binding, e.g. #[{name}] value: Type"),
                    ));
                }

                let binding_ident = match &*pat_type.pat {
                    Pat::Ident(pat_ident) => pat_ident.ident.clone(),
                    _ => unreachable!("checked above"),
                };
                if let Some(vi) = validate_idx
                    && !matches!(pat_type.attrs[vi].meta, Meta::Path(_))
                {
                    return Err(syn::Error::new_spanned(
                        &pat_type.attrs[vi],
                        "#[validate] takes no arguments",
                    ));
                }

                let is_body = name == "body";
                if is_body && !body_args.is_empty() {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "a handler can have at most one #[body] parameter",
                    ));
                }

                // Wrap both the pattern (`Query(q)`) and the type (`Query<T>`)
                // so the binding holds the extractor's inner value, matching
                // idiomatic Axum and keeping `#[validator]` parameter names valid.
                let extractor: proc_macro2::TokenStream = match name.as_str() {
                    "query" => quote!(::uad::axum::extract::Query),
                    "path" => quote!(::uad::axum::extract::Path),
                    "auth" => {
                        has_auth_marker = true;
                        quote!(::uad::axum::Extension)
                    }
                    "service" => quote!(::uad::axum::Extension),
                    "body" => quote!(::uad::axum::Json),
                    "state" => quote!(::uad::axum::extract::State),
                    _ => unreachable!(),
                };

                let inner_pat: Pat = (*pat_type.pat).clone();
                let inner_ty: Type = (*pat_type.ty).clone();
                let wrapped_pat: Pat = syn::parse::Parser::parse2(
                    syn::Pat::parse_multi,
                    quote!(#extractor(#inner_pat)),
                )?;
                // The application state is stored as `Arc<AppState>`, so the
                // handler is given `State<Arc<AppState>>` while the user only
                // writes the bare state type under `#[state]`.
                let wrapped_ty: Type = if name == "state" {
                    syn::parse2(quote!(#extractor<std::sync::Arc<#inner_ty>>))?
                } else {
                    syn::parse2(quote!(#extractor<#inner_ty>))?
                };
                *pat_type.pat = wrapped_pat;
                *pat_type.ty = wrapped_ty;
                if let Some(vi) = validate_idx {
                    validate.push(binding_ident);
                    // Remove `#[validate]` and the binding marker by index, in
                    // descending order so earlier removals don't shift later ones.
                    let mut remove = [idx, vi];
                    remove.sort_unstable();
                    for &ri in remove.iter().rev() {
                        pat_type.attrs.remove(ri);
                    }
                } else {
                    pat_type.attrs.remove(idx);
                }

                if is_body {
                    body_args.push(FnArg::Typed(pat_type));
                } else {
                    kept.push(FnArg::Typed(pat_type));
                }
            }
            receiver => kept.push(receiver),
        }
    }

    kept.extend(body_args);
    *inputs = kept.into_iter().collect();

    Ok(Transform {
        has_auth_marker,
        validate,
    })
}

/// Returns the payload type `T` when the function returns `ApiResult<T>`
/// (last path segment `ApiResult` with exactly one type argument), otherwise
/// `None`.
pub fn api_result_payload(output: &ReturnType) -> Option<Type> {
    let ReturnType::Type(_, ty) = output else {
        return None;
    };
    let Type::Path(type_path) = &**ty else {
        return None;
    };
    let last = type_path.path.segments.last()?;
    if last.ident != "ApiResult" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    if args.args.len() != 1 {
        return None;
    }
    let syn::GenericArgument::Type(inner) = &args.args[0] else {
        return None;
    };
    Some(inner.clone())
}

/// Returns `true` when the function returns `Result<T, E>` (any path ending in
/// `Result` with exactly two type arguments). Used to allow `#[validate]` on
/// handlers returning an explicit `Result` in addition to `ApiResult<T>`.
pub fn returns_result(output: &ReturnType) -> bool {
    let ReturnType::Type(_, ty) = output else {
        return false;
    };
    let Type::Path(type_path) = &**ty else {
        return false;
    };
    let Some(last) = type_path.path.segments.last() else {
        return false;
    };
    if last.ident != "Result" {
        return false;
    }
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return false;
    };
    args.args.len() == 2
        && args
            .args
            .iter()
            .all(|arg| matches!(arg, syn::GenericArgument::Type(_)))
}

/// Generates a hidden wrapper that adapts an `ApiResult<T>` handler into an
/// axum handler returning `Result<Json<T>, ApiError>`.
///
/// The wrapper takes the same extractors (with synthetic `__arg0`, `__arg1`,
/// … names), forwards them to the inner handler, and maps `Ok(T)` to
/// `Ok(Json(T))`. This keeps `Ok(...)` and `?` ergonomics inside the handler
/// while producing JSON on the wire.
pub fn json_wrapper(
    fn_name: &Ident,
    inputs: &Punctuated<FnArg, Token![,]>,
    payload: &Type,
) -> syn::Result<(Ident, proc_macro2::TokenStream)> {
    let wrapper_name = Ident::new(
        &format!("__uad_json_{fn_name}"),
        proc_macro2::Span::call_site(),
    );

    let mut wrapper_params: Vec<FnArg> = Vec::new();
    let mut forward: Vec<Ident> = Vec::new();
    for (i, arg) in inputs.iter().enumerate() {
        let FnArg::Typed(pat_type) = arg else {
            return Err(syn::Error::new_spanned(
                arg,
                "a route handler cannot have a receiver",
            ));
        };
        let ident = Ident::new(&format!("__arg{i}"), proc_macro2::Span::call_site());
        let ty = &pat_type.ty;
        wrapper_params.push(syn::parse_quote!(#ident: #ty));
        forward.push(ident);
    }

    let wrapper = quote! {
        #[doc(hidden)]
        async fn #wrapper_name(#(#wrapper_params),*) -> ::core::result::Result<::uad::axum::Json<#payload>, ::uad::error::ApiError> {
            match #fn_name(#(#forward),*).await {
                ::core::result::Result::Ok(value) => ::core::result::Result::Ok(::uad::axum::Json(value)),
                ::core::result::Result::Err(err) => ::core::result::Result::Err(err),
            }
        }
    };

    Ok((wrapper_name, wrapper))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proc_macro2::TokenStream;
    use syn::ItemFn;

    fn parse_fn(input: TokenStream) -> ItemFn {
        syn::parse2(quote! {
            async fn handler(#input) {}
        })
        .unwrap()
    }

    fn ty_string(func: &ItemFn, idx: usize) -> String {
        let FnArg::Typed(pat_type) = &func.sig.inputs[idx] else {
            panic!("expected typed arg");
        };
        let ty = &pat_type.ty;
        quote!(#ty).to_string()
    }

    fn pat_string(func: &ItemFn, idx: usize) -> String {
        let FnArg::Typed(pat_type) = &func.sig.inputs[idx] else {
            panic!("expected typed arg");
        };
        let pat = &pat_type.pat;
        quote!(#pat).to_string()
    }

    #[test]
    fn query_marker_wraps_pattern_and_type() {
        let mut func = parse_fn(quote!(#[query] q: Search));
        assert!(
            !transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(
            pat_string(&func, 0),
            quote!(::uad::axum::extract::Query(q)).to_string()
        );
        assert_eq!(
            ty_string(&func, 0),
            quote!(::uad::axum::extract::Query<Search>).to_string()
        );
        let FnArg::Typed(pat_type) = &func.sig.inputs[0] else {
            unreachable!()
        };
        assert!(pat_type.attrs.is_empty());
    }

    #[test]
    fn path_marker_wraps_pattern_and_type() {
        let mut func = parse_fn(quote!(#[path] id: i32));
        assert!(
            !transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(
            pat_string(&func, 0),
            quote!(::uad::axum::extract::Path(id)).to_string()
        );
        assert_eq!(
            ty_string(&func, 0),
            quote!(::uad::axum::extract::Path<i32>).to_string()
        );
    }

    #[test]
    fn auth_marker_wraps_in_extension_and_requests_auth() {
        let mut func = parse_fn(quote!(#[auth] user: CurrentUser));
        assert!(
            transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(
            pat_string(&func, 0),
            quote!(::uad::axum::Extension(user)).to_string()
        );
        assert_eq!(
            ty_string(&func, 0),
            quote!(::uad::axum::Extension<CurrentUser>).to_string()
        );
    }

    #[test]
    fn auth_marker_is_not_tied_to_current_user_name() {
        let mut func = parse_fn(quote!(#[auth] principal: Principal));
        assert!(
            transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(
            ty_string(&func, 0),
            quote!(::uad::axum::Extension<Principal>).to_string()
        );
    }

    #[test]
    fn state_marker_wraps_in_state_with_arc() {
        let mut func = parse_fn(quote!(#[state] state: AppState));
        assert!(
            !transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(
            pat_string(&func, 0),
            quote!(::uad::axum::extract::State(state)).to_string()
        );
        let ty = ty_string(&func, 0);
        assert!(ty.contains("State"), "{ty}");
        assert!(ty.contains("Arc"), "{ty}");
        assert!(ty.contains("AppState"), "{ty}");
    }

    #[test]
    fn service_marker_wraps_in_extension_without_requiring_auth() {
        let mut func = parse_fn(quote!(#[service] db: Db));
        // Returns `false`: #[service] injects an extension but does not mark the
        // route as needing authentication.
        assert!(
            !transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(
            pat_string(&func, 0),
            quote!(::uad::axum::Extension(db)).to_string()
        );
        assert_eq!(
            ty_string(&func, 0),
            quote!(::uad::axum::Extension<Db>).to_string()
        );
    }

    #[test]
    fn validate_marker_is_recorded_and_does_not_require_auth() {
        let mut func = parse_fn(quote!(#[body] #[validate] body: CreateUser));
        let transform = transform_inputs(&mut func.sig.inputs).unwrap();
        assert!(!transform.has_auth_marker);
        assert_eq!(transform.validate.len(), 1);
        assert_eq!(transform.validate[0].to_string(), "body");
        // The body marker still wraps in Json, and both markers are stripped.
        assert_eq!(
            ty_string(&func, 0),
            quote!(::uad::axum::Json<CreateUser>).to_string()
        );
        let FnArg::Typed(pat_type) = &func.sig.inputs[0] else {
            unreachable!()
        };
        assert!(pat_type.attrs.is_empty());
    }

    #[test]
    fn body_marker_wraps_in_json_and_moves_last() {
        let mut func = parse_fn(quote!(
            #[body] body: CreateUser,
            State(state): State<AppState>
        ));
        assert!(
            !transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        // The State parameter stays first; the body parameter is moved last.
        assert_eq!(ty_string(&func, 0), quote!(State<AppState>).to_string());
        assert_eq!(
            pat_string(&func, 1),
            quote!(::uad::axum::Json(body)).to_string()
        );
        assert_eq!(
            ty_string(&func, 1),
            quote!(::uad::axum::Json<CreateUser>).to_string()
        );
    }

    #[test]
    fn multiple_body_parameters_are_rejected() {
        let mut func = parse_fn(quote!(
            #[body] first: CreateUser,
            #[body] second: OtherUser
        ));
        let err = transform_inputs(&mut func.sig.inputs).unwrap_err();
        assert!(err.to_string().contains("at most one #[body]"), "{err}");
    }

    #[test]
    fn qualified_marker_paths_are_recognized() {
        let mut func = parse_fn(quote!(#[uad_macros::path] id: u64));
        assert!(
            !transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(
            ty_string(&func, 0),
            quote!(::uad::axum::extract::Path<u64>).to_string()
        );
    }

    #[test]
    fn explicit_extractors_are_left_untouched() {
        let mut func = parse_fn(quote!(
            State(state): State<AppState>,
            Path(id): Path<i32>,
            Query(q): Query<Search>,
            Extension(user): Extension<CurrentUser>
        ));
        let before = quote!(#func).to_string();
        assert!(
            !transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(quote!(#func).to_string(), before);
    }

    #[test]
    fn non_marker_parameter_attributes_are_preserved() {
        let mut func = parse_fn(quote!(#[allow(unused)] #[query] q: Search));
        let _ = transform_inputs(&mut func.sig.inputs).unwrap();
        let FnArg::Typed(pat_type) = &func.sig.inputs[0] else {
            unreachable!()
        };
        assert_eq!(pat_type.attrs.len(), 1);
        assert_eq!(attr_name(&pat_type.attrs[0]).as_deref(), Some("allow"));
    }

    #[test]
    fn marker_arguments_are_rejected() {
        for input in [
            quote!(#[query(foo)] q: Search),
            quote!(#[path(a = "b")] id: i32),
            quote!(#[auth()] user: CurrentUser),
            quote!(#[body(x)] body: CreateUser),
        ] {
            let mut func = parse_fn(input);
            let err = transform_inputs(&mut func.sig.inputs).unwrap_err();
            assert!(err.to_string().contains("takes no arguments"), "{err}");
        }
    }

    #[test]
    fn destructuring_binding_is_rejected() {
        for input in [
            quote!(#[path] User { id }: User),
            quote!(#[query] (a, b): (i32, i32)),
            quote!(#[auth] _: CurrentUser),
            quote!(#[body] User { name }: User),
        ] {
            let mut func = parse_fn(input);
            let err = transform_inputs(&mut func.sig.inputs).unwrap_err();
            assert!(
                err.to_string().contains("requires a simple binding"),
                "{err}"
            );
        }
    }

    #[test]
    fn multiple_markers_on_one_parameter_are_rejected() {
        let mut func = parse_fn(quote!(#[query] #[path] value: String));
        let err = transform_inputs(&mut func.sig.inputs).unwrap_err();
        assert!(
            err.to_string().contains(
                "at most one of #[query], #[path], #[auth], #[body], #[state], #[service]"
            ),
            "{err}"
        );
    }

    #[test]
    fn missing_marker_leaves_type_alone() {
        let mut func = parse_fn(quote!(id: i32));
        assert!(
            !transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(ty_string(&func, 0), quote!(i32).to_string());
    }

    #[test]
    fn marker_on_one_of_several_parameters_only_touches_that_one() {
        let mut func = parse_fn(quote!(
            State(state): State<AppState>,
            #[path] id: i32,
            #[query] q: Search
        ));
        assert!(
            !transform_inputs(&mut func.sig.inputs)
                .unwrap()
                .has_auth_marker
        );
        assert_eq!(ty_string(&func, 0), quote!(State<AppState>).to_string());
        assert_eq!(
            ty_string(&func, 1),
            quote!(::uad::axum::extract::Path<i32>).to_string()
        );
        assert_eq!(
            ty_string(&func, 2),
            quote!(::uad::axum::extract::Query<Search>).to_string()
        );
    }

    fn payload(output: ReturnType) -> Option<String> {
        api_result_payload(&output).map(|t| quote!(#t).to_string())
    }

    #[test]
    fn api_result_payload_detects_bare_and_qualified() {
        assert_eq!(
            payload(syn::parse_quote!(-> ApiResult<UserDto>)),
            Some(quote!(UserDto).to_string())
        );
        assert_eq!(
            payload(syn::parse_quote!(-> uad::ApiResult<UserDto>)),
            Some(quote!(UserDto).to_string())
        );
    }

    #[test]
    fn api_result_payload_ignores_other_returns() {
        assert_eq!(payload(syn::parse_quote!(-> Json<UserDto>)), None);
        assert_eq!(payload(syn::parse_quote!(-> &'static str)), None);
        assert_eq!(
            payload(syn::parse_quote!(-> Result<Json<UserDto>, ApiError>)),
            None
        );
        assert_eq!(payload(ReturnType::Default), None);
    }

    #[test]
    fn returns_result_accepts_bare_and_qualified_result() {
        assert!(returns_result(&syn::parse_quote!(
            -> Result<UserDto, ApiError>
        )));
        assert!(returns_result(&syn::parse_quote!(
            -> std::result::Result<Json<UserDto>, ApiError>
        )));
        assert!(!returns_result(&syn::parse_quote!(-> ApiResult<UserDto>)));
        assert!(!returns_result(&syn::parse_quote!(-> Json<UserDto>)));
        assert!(!returns_result(&syn::parse_quote!(
            -> Result<UserDto>
        )));
        assert!(!returns_result(&ReturnType::Default));
    }

    #[test]
    fn json_wrapper_forwards_arguments_and_wraps_ok() {
        let func = parse_fn(quote!(
            #[body] body: CreateUser,
            State(state): State<AppState>
        ));
        let mut inputs = func.sig.inputs.clone();
        transform_inputs(&mut inputs).unwrap();
        let payload: Type = syn::parse_quote!(UserDto);
        let (wrapper, tokens) =
            json_wrapper(&syn::parse_quote!(create_user), &inputs, &payload).unwrap();
        let rendered = tokens.to_string();
        assert_eq!(wrapper.to_string(), "__uad_json_create_user");
        // Forwards both args by their synthetic names and wraps Ok in Json.
        assert!(rendered.contains("__arg0"), "{rendered}");
        assert!(rendered.contains("__arg1"), "{rendered}");
        assert!(rendered.contains("Json"), "{rendered}");
        assert!(rendered.contains("UserDto"), "{rendered}");
    }
}

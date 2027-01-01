use quote::quote;
use syn::punctuated::Punctuated;
use syn::{FnArg, Meta, Pat, Token, Type};

use super::common::attr_name;

/// Reads the `#[query]` / `#[path]` / `#[auth]` marker on each parameter,
/// wraps the parameter type in the matching Axum extractor and removes the
/// marker. Returns `true` when `#[auth]` was seen (the route needs auth).
pub fn transform_inputs(inputs: &mut Punctuated<FnArg, Token![,]>) -> syn::Result<bool> {
    let mut has_auth_marker = false;

    for input in inputs.iter_mut() {
        let FnArg::Typed(pat_type) = input else {
            continue;
        };

        let mut found: Option<(usize, String)> = None;
        for (i, attr) in pat_type.attrs.iter().enumerate() {
            if let Some(name) = attr_name(attr)
                && matches!(name.as_str(), "query" | "path" | "auth")
            {
                if found.is_some() {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "a parameter can carry at most one of #[query], #[path], #[auth]",
                    ));
                }
                found = Some((i, name));
            }
        }
        let Some((idx, name)) = found else { continue };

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

        let inner = pat_type.ty.clone();
        let wrapped: Type = match name.as_str() {
            "query" => syn::parse2(quote!(::uad::axum::extract::Query<#inner>))?,
            "path" => syn::parse2(quote!(::uad::axum::extract::Path<#inner>))?,
            "auth" => {
                has_auth_marker = true;
                syn::parse2(quote!(::uad::axum::Extension<#inner>))?
            }
            _ => unreachable!(),
        };
        *pat_type.ty = wrapped;
        pat_type.attrs.remove(idx);
    }

    Ok(has_auth_marker)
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

    fn ty_string(func: &ItemFn) -> String {
        let FnArg::Typed(pat_type) = &func.sig.inputs[0] else {
            panic!("expected typed arg");
        };
        let ty = &pat_type.ty;
        quote!(#ty).to_string()
    }

    #[test]
    fn query_marker_wraps_in_query_extractor() {
        let mut func = parse_fn(quote!(#[query] q: Search));
        assert!(!transform_inputs(&mut func.sig.inputs).unwrap());
        assert_eq!(
            ty_string(&func),
            quote!(::uad::axum::extract::Query<Search>).to_string()
        );
        let FnArg::Typed(pat_type) = &func.sig.inputs[0] else {
            unreachable!()
        };
        assert!(pat_type.attrs.is_empty());
    }

    #[test]
    fn path_marker_wraps_in_path_extractor() {
        let mut func = parse_fn(quote!(#[path] id: i32));
        assert!(!transform_inputs(&mut func.sig.inputs).unwrap());
        assert_eq!(
            ty_string(&func),
            quote!(::uad::axum::extract::Path<i32>).to_string()
        );
    }

    #[test]
    fn auth_marker_wraps_in_extension_and_requests_auth() {
        let mut func = parse_fn(quote!(#[auth] user: CurrentUser));
        assert!(transform_inputs(&mut func.sig.inputs).unwrap());
        assert_eq!(
            ty_string(&func),
            quote!(::uad::axum::Extension<CurrentUser>).to_string()
        );
    }

    #[test]
    fn auth_marker_is_not_tied_to_current_user_name() {
        let mut func = parse_fn(quote!(#[auth] principal: Principal));
        assert!(transform_inputs(&mut func.sig.inputs).unwrap());
        assert_eq!(
            ty_string(&func),
            quote!(::uad::axum::Extension<Principal>).to_string()
        );
    }

    #[test]
    fn qualified_marker_paths_are_recognized() {
        let mut func = parse_fn(quote!(#[uad_macros::path] id: u64));
        assert!(!transform_inputs(&mut func.sig.inputs).unwrap());
        assert_eq!(
            ty_string(&func),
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
        assert!(!transform_inputs(&mut func.sig.inputs).unwrap());
        assert_eq!(quote!(#func).to_string(), before);
    }

    #[test]
    fn non_marker_parameter_attributes_are_preserved() {
        let mut func = parse_fn(quote!(#[allow(unused)] #[query] q: Search));
        transform_inputs(&mut func.sig.inputs).unwrap();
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
            err.to_string()
                .contains("at most one of #[query], #[path], #[auth]"),
            "{err}"
        );
    }

    #[test]
    fn missing_marker_leaves_type_alone() {
        let mut func = parse_fn(quote!(id: i32));
        assert!(!transform_inputs(&mut func.sig.inputs).unwrap());
        assert_eq!(ty_string(&func), quote!(i32).to_string());
    }

    #[test]
    fn marker_on_one_of_several_parameters_only_touches_that_one() {
        let mut func = parse_fn(quote!(
            State(state): State<AppState>,
            #[path] id: i32,
            #[query] q: Search
        ));
        assert!(!transform_inputs(&mut func.sig.inputs).unwrap());
        let FnArg::Typed(state_arg) = &func.sig.inputs[0] else {
            unreachable!()
        };
        let state_ty = &state_arg.ty;
        assert_eq!(
            quote!(#state_ty).to_string(),
            quote!(State<AppState>).to_string()
        );
        let FnArg::Typed(path_arg) = &func.sig.inputs[1] else {
            unreachable!()
        };
        let path_ty = &path_arg.ty;
        assert_eq!(
            quote!(#path_ty).to_string(),
            quote!(::uad::axum::extract::Path<i32>).to_string()
        );
        let FnArg::Typed(query_arg) = &func.sig.inputs[2] else {
            unreachable!()
        };
        let query_ty = &query_arg.ty;
        assert_eq!(
            quote!(#query_ty).to_string(),
            quote!(::uad::axum::extract::Query<Search>).to_string()
        );
    }
}

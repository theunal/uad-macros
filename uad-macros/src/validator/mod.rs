use proc_macro::TokenStream;
use quote::quote;
use syn::{Ident, ItemFn, Pat, Path, parse_macro_input};

pub fn validator_impl(attr: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(attr as ValidationAspectInput);

    let mut func = parse_macro_input!(item as ItemFn);

    for (_, params) in &input.checks {
        for param in params {
            if let Err(e) = ensure_param_exists(&func, param) {
                return e.to_compile_error().into();
            }
        }
    }

    let returns_result = matches!(
        &func.sig.output,
        syn::ReturnType::Type(_, ty) if result_like(ty)
    );

    let mut calls = Vec::new();
    for (validator, params) in &input.checks {
        let validator_path = validator_expression(validator);
        for param in params {
            let early_return = if returns_result {
                quote! { return ::core::result::Result::Err(::core::convert::Into::into(e)); }
            } else {
                quote! { return ::core::convert::Into::into(e); }
            };
            calls.push(quote! {
                if let Err(e) = ::uad::validation::validate_entity(&#validator_path, &#param) {
                    #early_return
                }
            });
        }
    }

    let original_block = &func.block;

    let injected_block: syn::Block = syn::parse_quote!({
        #(#calls)*
        #original_block
    });

    *func.block = injected_block;

    TokenStream::from(quote! { #func })
}

/// Without this a typo produces rustc's generic "cannot find value" error
/// pointing into macro-generated code.
fn ensure_param_exists(func: &ItemFn, param: &Ident) -> syn::Result<()> {
    let mut bound = Vec::new();
    for arg in &func.sig.inputs {
        if let syn::FnArg::Typed(pat_type) = arg {
            collect_bindings(&pat_type.pat, &mut bound);
        }
    }
    // An or-pattern can bind the same name in several cases; list it once.
    let mut seen = std::collections::HashSet::new();
    bound.retain(|name| seen.insert(name.clone()));
    if bound.iter().any(|name| param == name) {
        return Ok(());
    }

    let fn_name = &func.sig.ident;
    let available = if bound.is_empty() {
        format!("`{fn_name}` has no named parameters")
    } else {
        format!("available: {}", bound.join(", "))
    };
    Err(syn::Error::new(
        param.span(),
        format!("#[validator] parameter `{param}` is not a parameter of `{fn_name}`; {available}"),
    ))
}

/// Names bound by a parameter pattern, including destructured extractors
/// such as `Json(body)`, `State(AppState { db, .. })` or `(a, b)`.
fn collect_bindings(pat: &Pat, out: &mut Vec<String>) {
    match pat {
        Pat::Ident(p) => {
            out.push(p.ident.to_string());
            if let Some((_, sub)) = &p.subpat {
                collect_bindings(sub, out);
            }
        }
        Pat::TupleStruct(p) => p.elems.iter().for_each(|e| collect_bindings(e, out)),
        Pat::Tuple(p) => p.elems.iter().for_each(|e| collect_bindings(e, out)),
        Pat::Slice(p) => p.elems.iter().for_each(|e| collect_bindings(e, out)),
        Pat::Struct(p) => p.fields.iter().for_each(|f| collect_bindings(&f.pat, out)),
        Pat::Reference(p) => collect_bindings(&p.pat, out),
        Pat::Type(p) => collect_bindings(&p.pat, out),
        Pat::Paren(p) => collect_bindings(&p.pat, out),
        Pat::Or(p) => p.cases.iter().for_each(|case| collect_bindings(case, out)),
        _ => {}
    }
}

/// True when the return type is `Result<_, _>` or `ApiResult<_>` (both are
/// `Result`-shaped), so the injected early return can use `Err(...)`.
fn result_like(ty: &syn::Type) -> bool {
    let syn::Type::Path(type_path) = ty else {
        return false;
    };
    type_path
        .path
        .segments
        .last()
        .is_some_and(|s| s.ident == "Result" || s.ident == "ApiResult")
}

/// Parsed `#[validator(...)]` arguments: one or more `(Validator, param...)`
/// checks, applied in the order written.
struct ValidationAspectInput {
    checks: Vec<(Path, Vec<Ident>)>,
}

const USAGE: &str = "expected #[validator(ValidatorPath, param_name)]";

/// Renders a validator path in expression position. Generic arguments parsed
/// from the attribute arrive as type-style `Validator<T>`; in an expression
/// that needs the turbofish form `Validator::<T>`.
fn validator_expression(path: &Path) -> proc_macro2::TokenStream {
    let mut path = path.clone();
    if let Some(last) = path.segments.last_mut()
        && let syn::PathArguments::AngleBracketed(args) = &mut last.arguments
    {
        args.colon2_token = Some(Default::default());
    }
    quote!(#path)
}

fn invalid_path(e: syn::Error) -> syn::Error {
    syn::Error::new(e.span(), format!("{USAGE}: invalid validator path"))
}

fn missing_comma(e: syn::Error) -> syn::Error {
    syn::Error::new(e.span(), format!("{USAGE}: missing comma"))
}

fn invalid_param(e: syn::Error) -> syn::Error {
    syn::Error::new(e.span(), format!("{USAGE}: invalid parameter name"))
}

impl syn::parse::Parse for ValidationAspectInput {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let mut checks = Vec::new();
        if input.peek(syn::token::Paren) {
            checks.push(parse_group(input)?);
        } else {
            checks.push(parse_head(input)?);
        }
        while input.peek(syn::Token![,]) {
            let _: syn::Token![,] = input.parse()?;
            if input.is_empty() {
                // Trailing comma.
                break;
            }
            if !input.peek(syn::token::Paren) {
                return Err(syn::Error::new(
                    input.span(),
                    format!("{USAGE}: unexpected tokens"),
                ));
            }
            checks.push(parse_group(input)?);
        }
        if !input.is_empty() {
            return Err(syn::Error::new(
                input.span(),
                format!("{USAGE}: unexpected tokens"),
            ));
        }
        Ok(ValidationAspectInput { checks })
    }
}

/// Leading check without parentheses: `ValidatorPath, param (, param)*`.
/// A comma followed by `(` starts the next check and is left for the caller.
fn parse_head(input: syn::parse::ParseStream) -> syn::Result<(Path, Vec<Ident>)> {
    let validator: Path = input.parse().map_err(invalid_path)?;
    let _: syn::Token![,] = input.parse().map_err(missing_comma)?;
    let mut params = Vec::new();
    loop {
        let param: Ident = input.parse().map_err(invalid_param)?;
        params.push(param);
        if !input.peek(syn::Token![,]) {
            break;
        }
        // Only consume the comma when another parameter follows.
        let fork = input.fork();
        let _: syn::Token![,] = fork.parse()?;
        if fork.is_empty() || fork.peek(syn::token::Paren) {
            break;
        }
        let _: syn::Token![,] = input.parse()?;
    }
    Ok((validator, params))
}

/// Additional checks are parenthesized: `(ValidatorPath, param (, param)*)`.
fn parse_group(input: syn::parse::ParseStream) -> syn::Result<(Path, Vec<Ident>)> {
    let content;
    syn::parenthesized!(content in input);
    let validator: Path = content.parse().map_err(invalid_path)?;
    let _: syn::Token![,] = content.parse().map_err(missing_comma)?;
    let mut params = Vec::new();
    loop {
        let param: Ident = content.parse().map_err(invalid_param)?;
        params.push(param);
        if content.peek(syn::Token![,]) {
            let _: syn::Token![,] = content.parse()?;
            if content.is_empty() {
                break;
            }
        } else {
            break;
        }
    }
    Ok((validator, params))
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    fn bindings(tokens: proc_macro2::TokenStream) -> Vec<String> {
        let pat = syn::parse::Parser::parse2(syn::Pat::parse_multi, tokens).expect("valid pattern");
        let mut out = Vec::new();
        collect_bindings(&pat, &mut out);
        out
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn collect_bindings_walks_struct_tuple_and_tuple_struct_patterns() {
        assert_eq!(bindings(quote!(Json(body))), strings(&["body"]));
        assert_eq!(bindings(quote!(AppState { db, .. })), strings(&["db"]));
        assert_eq!(bindings(quote!((a, b))), strings(&["a", "b"]));
        assert_eq!(
            bindings(quote!([first, second, ..])),
            strings(&["first", "second"])
        );
    }

    #[test]
    fn collect_bindings_walks_reference_paren_and_subpattern_forms() {
        assert_eq!(bindings(quote!(&inner)), strings(&["inner"]));
        assert_eq!(
            bindings(quote!((parenthesized))),
            strings(&["parenthesized"])
        );
        assert_eq!(
            bindings(quote!(whole @ (a, b))),
            strings(&["whole", "a", "b"])
        );
        assert!(bindings(quote!(_)).is_empty());
    }

    #[test]
    fn collect_bindings_walks_or_patterns() {
        assert_eq!(
            bindings(quote!(Ok(value) | Err(value))),
            strings(&["value", "value"])
        );
        assert_eq!(
            bindings(quote!(first | second)),
            strings(&["first", "second"])
        );
    }

    #[test]
    fn ensure_param_exists_finds_or_pattern_bindings() {
        let func: ItemFn = syn::parse_quote! {
            fn handler((Ok(value) | Err(value)): Result<u8, u8>) {}
        };
        let param = Ident::new("value", proc_macro2::Span::call_site());
        assert!(ensure_param_exists(&func, &param).is_ok());

        // The available-names list keeps one copy of the shared binding.
        let missing = Ident::new("missing", proc_macro2::Span::call_site());
        let err = ensure_param_exists(&func, &missing)
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "#[validator] parameter `missing` is not a parameter of `handler`; available: value"
        );
    }

    #[test]
    fn collect_bindings_walks_type_ascription_patterns() {
        // `Pat::Type` is not produced by the pattern parser; construct one
        // directly from the `PatType` parser to cover the branch.
        let typed: syn::PatType = syn::parse2(quote!(typed: u8)).expect("valid PatType");
        let mut out = Vec::new();
        collect_bindings(&Pat::Type(typed), &mut out);
        assert_eq!(out, strings(&["typed"]));
    }

    #[test]
    fn ensure_param_exists_reports_available_named_bindings() {
        let func: ItemFn = syn::parse_quote! {
            fn handler(Json(body): Json<NewUser>, _: u8, (a, _b): (u8, u8)) {}
        };
        let missing = Ident::new("missing", proc_macro2::Span::call_site());
        let err = ensure_param_exists(&func, &missing)
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "#[validator] parameter `missing` is not a parameter of `handler`; available: body, a, _b"
        );

        let no_params: ItemFn = syn::parse_quote! {
            fn empty(_: u8) {}
        };
        let err = ensure_param_exists(&no_params, &missing)
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "#[validator] parameter `missing` is not a parameter of `empty`; `empty` has no named parameters"
        );
    }

    fn checks(tokens: proc_macro2::TokenStream) -> Vec<(String, Vec<String>)> {
        let input: ValidationAspectInput = syn::parse2(tokens).expect("valid validator arguments");
        input
            .checks
            .iter()
            .map(|(validator, params)| {
                (
                    quote!(#validator).to_string(),
                    params.iter().map(|p| p.to_string()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn parses_single_check_with_one_or_more_params() {
        assert_eq!(
            checks(quote!(SomeValidator, body)),
            [("SomeValidator".to_string(), strings(&["body"]))]
        );
        assert_eq!(
            checks(quote!(SomeValidator, first, second,)),
            [("SomeValidator".to_string(), strings(&["first", "second"]))]
        );
    }

    #[test]
    fn parses_multiple_parenthesized_checks_in_order() {
        assert_eq!(
            checks(quote!(
                AValidator,
                a,
                (BValidator, b, c),
                (crate::v::CValidator, d),
            )),
            [
                ("AValidator".to_string(), strings(&["a"])),
                ("BValidator".to_string(), strings(&["b", "c"])),
                ("crate :: v :: CValidator".to_string(), strings(&["d"])),
            ]
        );
        assert_eq!(
            checks(quote!((AValidator, a), (BValidator, b))),
            [
                ("AValidator".to_string(), strings(&["a"])),
                ("BValidator".to_string(), strings(&["b"])),
            ]
        );
    }

    #[test]
    fn rejects_malformed_validator_arguments() {
        for (tokens, expected) in [
            (quote!(), "invalid validator path"),
            (quote!(42, body), "invalid validator path"),
            (quote!(SomeValidator), "missing comma"),
            (quote!(SomeValidator, 42), "invalid parameter name"),
            (quote!((SomeValidator)), "missing comma"),
            (quote!((SomeValidator,)), "invalid parameter name"),
            (quote!(SomeValidator, body extra), "unexpected tokens"),
        ] {
            let err = syn::parse2::<ValidationAspectInput>(tokens.clone())
                .err()
                .unwrap_or_else(|| panic!("{tokens} should fail"))
                .to_string();
            assert!(err.contains(expected), "{tokens}: {err}");
        }
    }
}

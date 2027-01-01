use proc_macro2::Span;
use quote::quote;
use syn::punctuated::Punctuated;
use syn::{Data, DataStruct, DeriveInput, Field, Fields, Ident, LitStr, Meta, Token};

enum Rule {
    Required,
    MaxLength(String),
    Range {
        min: Option<String>,
        max: Option<String>,
    },
}

/// Entry point for `#[derive(Validate)]`, re-exported from `lib.rs`.
pub fn expand_derive(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input = syn::parse_macro_input!(input as DeriveInput);
    match expand(&input) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn expand(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let fields = match &input.data {
        Data::Struct(DataStruct {
            fields: Fields::Named(named),
            ..
        }) => &named.named,
        _ => {
            return Err(syn::Error::new_spanned(
                input,
                "`Validate` can only be derived for structs with named fields",
            ));
        }
    };

    let mut checks: Vec<proc_macro2::TokenStream> = Vec::new();
    for field in fields {
        let field_name = field.ident.as_ref().expect("named field has an identifier");
        for rule in parse_rules(field)? {
            checks.push(render_rule(field_name, rule));
        }
    }

    Ok(quote! {
        impl ::uad::validation::Validate for #name {
            fn validate(&self) -> ::core::result::Result<(), ::uad::validation::ValidationErrors> {
                let mut errors = ::uad::validation::ValidationErrors::default();
                #(#checks)*
                if errors.is_empty() {
                    ::core::result::Result::Ok(())
                } else {
                    ::core::result::Result::Err(errors)
                }
            }
        }
    })
}

fn parse_rules(field: &Field) -> syn::Result<Vec<Rule>> {
    let mut rules = Vec::new();
    for attr in &field.attrs {
        if !attr.path().is_ident("validate") {
            continue;
        }
        let Meta::List(list) = &attr.meta else {
            return Err(syn::Error::new_spanned(
                attr,
                "`#[validate(...)]` takes a rule list",
            ));
        };
        let items = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
        for item in items {
            rules.push(parse_rule(item)?);
        }
    }
    Ok(rules)
}

fn parse_rule(meta: Meta) -> syn::Result<Rule> {
    match meta {
        Meta::Path(p) if p.is_ident("required") => Ok(Rule::Required),
        Meta::NameValue(nv) if nv.path.is_ident("max_length") => {
            Ok(Rule::MaxLength(integer(&nv.value)?))
        }
        Meta::List(list) if list.path.is_ident("range") => parse_range(&list),
        other => Err(syn::Error::new_spanned(
            other,
            "unknown validate rule; supported: `required`, `max_length = N`, \
             `range(min = N, max = N)`",
        )),
    }
}

fn parse_range(list: &syn::MetaList) -> syn::Result<Rule> {
    let mut min = None;
    let mut max = None;
    let items = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
    for item in items {
        match item {
            Meta::NameValue(nv) => {
                let value = integer(&nv.value)?;
                if nv.path.is_ident("min") {
                    min = Some(value);
                } else if nv.path.is_ident("max") {
                    max = Some(value);
                } else {
                    return Err(syn::Error::new_spanned(
                        nv.path,
                        "`range` accepts only `min` and `max`",
                    ));
                }
            }
            other => {
                return Err(syn::Error::new_spanned(
                    other,
                    "`range` expects `min = N` / `max = N`",
                ));
            }
        }
    }
    if min.is_none() && max.is_none() {
        return Err(syn::Error::new_spanned(
            list,
            "`range` needs `min = N` and/or `max = N`",
        ));
    }
    Ok(Rule::Range { min, max })
}

/// Unsuffixed base-10 digits of an integer literal expression (`100`).
fn integer(expr: &syn::Expr) -> syn::Result<String> {
    match expr {
        syn::Expr::Lit(expr_lit) => match &expr_lit.lit {
            syn::Lit::Int(i) => Ok(i.base10_digits().to_string()),
            _ => Err(syn::Error::new_spanned(expr, "expected an integer literal")),
        },
        _ => Err(syn::Error::new_spanned(expr, "expected an integer literal")),
    }
}

fn lit(s: &str) -> LitStr {
    LitStr::new(s, Span::call_site())
}

fn int(s: &str) -> syn::LitInt {
    syn::LitInt::new(s, Span::call_site())
}

fn render_rule(field: &Ident, rule: Rule) -> proc_macro2::TokenStream {
    match rule {
        Rule::Required => {
            let msg = lit(&format!("{field} is required"));
            quote! {
                if ::uad::validation::Required::is_missing(&self.#field) {
                    errors.push(stringify!(#field), #msg);
                }
            }
        }
        Rule::MaxLength(digits) => {
            let n = int(&digits);
            let msg = lit(&format!("{field} must be at most {digits} characters"));
            quote! {
                if ::uad::validation::HasLen::len(&self.#field) > #n {
                    errors.push(stringify!(#field), #msg);
                }
            }
        }
        Rule::Range { min, max } => match (&min, &max) {
            (Some(lo), Some(hi)) => {
                let lo = int(lo);
                let hi = int(hi);
                let msg = lit(&format!("{field} must be between {lo} and {hi}"));
                quote! {
                    if !(#lo <= self.#field && self.#field <= #hi) {
                        errors.push(stringify!(#field), #msg);
                    }
                }
            }
            (Some(lo), None) => {
                let lo = int(lo);
                let msg = lit(&format!("{field} must be at least {lo}"));
                quote! {
                    if !(#lo <= self.#field) {
                        errors.push(stringify!(#field), #msg);
                    }
                }
            }
            (None, Some(hi)) => {
                let hi = int(hi);
                let msg = lit(&format!("{field} must be at most {hi}"));
                quote! {
                    if !(self.#field <= #hi) {
                        errors.push(stringify!(#field), #msg);
                    }
                }
            }
            (None, None) => unreachable!("range validated to have min and/or max"),
        },
    }
}

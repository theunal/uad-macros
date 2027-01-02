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

    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    Ok(quote! {
        impl #impl_generics ::uad::validation::Validate for #name #ty_generics #where_clause {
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
    if let (Some(lo), Some(hi)) = (&min, &max)
        && let (Ok(lo_value), Ok(hi_value)) = (lo.parse::<i128>(), hi.parse::<i128>())
        && lo_value > hi_value
    {
        return Err(syn::Error::new_spanned(
            list,
            "`range` min must be less than or equal to max",
        ));
    }
    Ok(Rule::Range { min, max })
}

/// Base-10 integer literal expression (`100` or `-5`), without suffix.
fn integer(expr: &syn::Expr) -> syn::Result<String> {
    match expr {
        syn::Expr::Lit(expr_lit) => match &expr_lit.lit {
            syn::Lit::Int(i) => Ok(i.base10_digits().to_string()),
            _ => Err(syn::Error::new_spanned(expr, "expected an integer literal")),
        },
        syn::Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => match &*unary.expr {
            syn::Expr::Lit(expr_lit) => match &expr_lit.lit {
                syn::Lit::Int(i) => Ok(format!("-{}", i.base10_digits())),
                _ => Err(syn::Error::new_spanned(expr, "expected an integer literal")),
            },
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

#[cfg(test)]
mod tests {
    use super::*;
    use quote::{ToTokens, quote};

    fn expand_struct(tokens: proc_macro2::TokenStream) -> syn::Result<proc_macro2::TokenStream> {
        let input: DeriveInput = syn::parse2(tokens).unwrap();
        expand(&input)
    }

    fn compact(tokens: &proc_macro2::TokenStream) -> String {
        tokens
            .to_string()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    }

    #[test]
    fn renders_all_supported_rules() {
        let ts = expand_struct(quote! {
            struct CreateUser {
                #[validate(required, max_length = 10)]
                name: String,
                #[validate(range(min = 1, max = 150))]
                age: i32,
            }
        })
        .unwrap();
        let rendered = compact(&ts);
        assert!(rendered.contains("Required::is_missing"), "{rendered}");
        assert!(rendered.contains("HasLen::len"), "{rendered}");
        assert!(rendered.contains("nameisrequired"), "{rendered}");
        assert!(rendered.contains("mustbeatmost10characters"), "{rendered}");
        assert!(rendered.contains("between1and150"), "{rendered}");
    }

    #[test]
    fn negative_range_bounds_are_supported() {
        let ts = expand_struct(quote! {
            struct Temp {
                #[validate(range(min = -40, max = 50))]
                celsius: i32,
            }
        })
        .unwrap();
        let rendered = compact(&ts);
        assert!(rendered.contains("between-40and50"), "{rendered}");
        assert!(rendered.contains("-40<=self.celsius"), "{rendered}");
    }

    #[test]
    fn single_sided_ranges_render_the_matching_bound() {
        let ts = expand_struct(quote! {
            struct Score {
                #[validate(range(min = 0))]
                low: i32,
                #[validate(range(max = 100))]
                high: i32,
            }
        })
        .unwrap();
        let rendered = compact(&ts);
        assert!(rendered.contains("lowmustbeatleast0"), "{rendered}");
        assert!(rendered.contains("highmustbeatmost100"), "{rendered}");
    }

    #[test]
    fn range_with_min_above_max_is_rejected() {
        let err = expand_struct(quote! {
            struct Bad {
                #[validate(range(min = 10, max = 1))]
                n: i32,
            }
        })
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("`range` min must be less than or equal to max"),
            "{err}"
        );
    }

    #[test]
    fn empty_range_is_rejected() {
        let err = expand_struct(quote! {
            struct Bad {
                #[validate(range())]
                n: i32,
            }
        })
        .unwrap_err();
        assert!(err.to_string().contains("`range` needs"), "{err}");
    }

    #[test]
    fn non_integer_range_bound_is_rejected() {
        let err = expand_struct(quote! {
            struct Bad {
                #[validate(range(min = "zero"))]
                n: i32,
            }
        })
        .unwrap_err();
        assert!(
            err.to_string().contains("expected an integer literal"),
            "{err}"
        );
    }

    #[test]
    fn unknown_rule_is_rejected() {
        let err = expand_struct(quote! {
            struct Bad {
                #[validate(email)]
                email: String,
            }
        })
        .unwrap_err();
        assert!(err.to_string().contains("unknown validate rule"), "{err}");
    }

    #[test]
    fn bare_validate_attribute_on_field_is_rejected() {
        let err = expand_struct(quote! {
            struct Bad {
                #[validate]
                name: String,
            }
        })
        .unwrap_err();
        assert!(err.to_string().contains("takes a rule list"), "{err}");
    }

    #[test]
    fn tuple_structs_and_enums_are_rejected() {
        for tokens in [
            quote!(
                struct Point(i32);
            ),
            quote!(
                enum E {
                    A,
                }
            ),
            quote!(
                struct Unit;
            ),
        ] {
            let err = expand_struct(tokens).unwrap_err();
            assert!(
                err.to_string()
                    .contains("only be derived for structs with named fields"),
                "{err}"
            );
        }
    }

    #[test]
    fn generic_structs_keep_their_generics_and_where_clause() {
        let ts = expand_struct(quote! {
            struct Wrapper<T>
            where
                T: Clone,
            {
                #[validate(required)]
                value: Option<T>,
            }
        })
        .unwrap();
        let item: syn::ItemImpl = syn::parse2(ts).unwrap();
        assert_eq!(item.generics.params.len(), 1);
        assert!(item.generics.where_clause.is_some());
        let rendered = compact(&item.to_token_stream());
        assert!(rendered.contains("forWrapper<T>"), "{rendered}");
        assert!(rendered.contains("whereT:Clone"), "{rendered}");
    }
}

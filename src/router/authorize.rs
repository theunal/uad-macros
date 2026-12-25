use proc_macro::TokenStream;
use syn::parse::{Parse, ParseStream};
use syn::{Attribute, Ident, LitStr, Meta, Path, Token};

use super::common::relocate_below_owner;

/// Parsed arguments of one `#[authorize(...)]` attribute:
///
/// - `#[authorize]` -> `policy: None`, `permissions: []` (authentication only)
/// - `#[authorize("policy")]` -> named policy, no permissions
/// - `#[authorize(Permission::X, ...)]` -> default policy, with permissions
/// - `#[authorize("policy", Permission::X, ...)]` -> named policy + permissions
pub struct AuthorizeArgs {
    pub policy: Option<LitStr>,
    pub permissions: Vec<Path>,
}

/// A permission path must be either `Permission::Variant` or the canonical
/// `crate::domain::permission::Permission::Variant`. Any other module prefix
/// (`other::Permission::X`, `domain::permission::Permission::X`, ...) is
/// rejected so the generated registration always resolves to the server's
/// `Permission` enum.
fn is_permission_path(path: &Path) -> bool {
    if path.leading_colon.is_some() {
        return false;
    }
    if !path
        .segments
        .iter()
        .all(|s| matches!(s.arguments, syn::PathArguments::None))
    {
        return false;
    }
    match path.segments.len() {
        2 => path.segments[0].ident == "Permission",
        5 => {
            path.segments[0].ident == "crate"
                && path.segments[1].ident == "domain"
                && path.segments[2].ident == "permission"
                && path.segments[3].ident == "Permission"
        }
        _ => false,
    }
}

/// Variant segment of a path already validated by [`is_permission_path`].
pub fn permission_variant(path: &Path) -> &Ident {
    &path
        .segments
        .last()
        .expect("validated permission path has at least two segments")
        .ident
}

fn invalid_permission_path(path: &Path) -> syn::Error {
    syn::Error::new_spanned(
        path,
        "authorize expects Permission::Variant or \
         crate::domain::permission::Permission::Variant, e.g. \
         #[authorize(Permission::ServerRead)] or \
         #[authorize(crate::domain::permission::Permission::ServerRead)]",
    )
}

impl Parse for AuthorizeArgs {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut policy: Option<LitStr> = None;
        let mut permissions: Vec<Path> = Vec::new();

        if input.is_empty() {
            return Ok(Self {
                policy,
                permissions,
            });
        }

        // The only string literal allowed is the leading policy name.
        if input.peek(LitStr) {
            let lit: LitStr = input.parse()?;
            if lit.value().is_empty() {
                return Err(syn::Error::new_spanned(
                    &lit,
                    "authorize policy name cannot be empty",
                ));
            }
            policy = Some(lit);
            if input.is_empty() {
                return Ok(Self {
                    policy,
                    permissions,
                });
            }
            if !input.peek(Token![,]) {
                return Err(input.error("expected `,` after authorize policy name"));
            }
            let _: Token![,] = input.parse()?;
            if input.is_empty() {
                // Trailing comma after the policy name.
                return Ok(Self {
                    policy,
                    permissions,
                });
            }
        }

        loop {
            if input.peek(LitStr) {
                let lit: LitStr = input.parse()?;
                return Err(syn::Error::new_spanned(
                    lit,
                    "authorize accepts at most one policy name, and it must be the first argument",
                ));
            }
            let path: Path = input.parse().map_err(|e| {
                if e.to_string().contains("expected identifier")
                    || e.to_string().contains("expected `::`")
                {
                    syn::Error::new(
                        e.span(),
                        "authorize expects a Permission variant, e.g. #[authorize(Permission::ServerRead)]",
                    )
                } else {
                    e
                }
            })?;
            if !is_permission_path(&path) {
                return Err(invalid_permission_path(&path));
            }
            permissions.push(path);
            if input.is_empty() {
                break;
            }
            if !input.peek(Token![,]) {
                return Err(input.error("expected `,` between authorize permissions"));
            }
            let _: Token![,] = input.parse()?;
            if input.is_empty() {
                // Trailing comma.
                break;
            }
        }

        Ok(Self {
            policy,
            permissions,
        })
    }
}

/// Parses the argument tokens of `#[authorize(...)]` (empty input is valid).
pub fn parse_authorize_args(tokens: proc_macro2::TokenStream) -> syn::Result<AuthorizeArgs> {
    syn::parse2(tokens)
}

/// Parses a `#[authorize]` / `#[authorize(...)]` attribute as written on a
/// route or controller.
pub fn parse_authorize_attr(attr: &Attribute) -> syn::Result<AuthorizeArgs> {
    match &attr.meta {
        Meta::Path(_) => Ok(AuthorizeArgs {
            policy: None,
            permissions: Vec::new(),
        }),
        Meta::List(list) => parse_authorize_args(list.tokens.clone()).map_err(|e| {
            if list.tokens.is_empty() {
                syn::Error::new_spanned(attr, e.to_string())
            } else {
                e
            }
        }),
        Meta::NameValue(nv) => Err(syn::Error::new(
            nv.eq_token.span,
            "authorize expects `#[authorize]`, `#[authorize(\"policy\")]`, or \
             `#[authorize(Permission::Variant, ...)]`, not `= value`",
        )),
    }
}

/// `#[authorize]` — read by the route/controller macro. Only expands on its
/// own when written ABOVE the route/controller macro; it validates the input
/// and moves itself below the owner.
pub fn authorize_impl(attr: TokenStream, item: TokenStream) -> TokenStream {
    let args = proc_macro2::TokenStream::from(attr);
    if let Err(e) = parse_authorize_args(args.clone()) {
        return e.to_compile_error().into();
    }
    relocate_below_owner("authorize", args, item)
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::{AuthorizeArgs, parse_authorize_args, permission_variant};

    fn parse_err(tokens: proc_macro2::TokenStream) -> String {
        match parse_authorize_args(tokens) {
            Ok(_) => panic!("expected parse to fail"),
            Err(e) => e.to_string(),
        }
    }

    fn path_strings(args: &AuthorizeArgs) -> Vec<String> {
        args.permissions
            .iter()
            .map(|p| quote!(#p).to_string())
            .collect()
    }

    #[test]
    fn parses_empty_input_as_authentication_only() {
        let args = parse_authorize_args(quote!()).unwrap();
        assert!(args.policy.is_none());
        assert!(args.permissions.is_empty());
    }

    #[test]
    fn parses_policy_name_alone() {
        let args = parse_authorize_args(quote!("my_policy")).unwrap();
        assert_eq!(
            args.policy.as_ref().map(|l| l.value()),
            Some("my_policy".into())
        );
        assert!(args.permissions.is_empty());
    }

    #[test]
    fn parses_permissions_with_trailing_comma_and_preserves_order() {
        let args =
            parse_authorize_args(quote!(Permission::UserRead, Permission::UserWrite,)).unwrap();
        assert!(args.policy.is_none());
        assert_eq!(
            path_strings(&args),
            vec![
                quote!(Permission::UserRead).to_string(),
                quote!(Permission::UserWrite).to_string(),
            ]
        );
    }

    #[test]
    fn parses_policy_and_permissions_together() {
        let args = parse_authorize_args(quote!(
            "my_policy",
            Permission::UserRead,
            crate::domain::permission::Permission::UserWrite,
        ))
        .unwrap();
        assert_eq!(
            args.policy.as_ref().map(|l| l.value()),
            Some("my_policy".into())
        );
        assert_eq!(
            path_strings(&args),
            vec![
                quote!(Permission::UserRead).to_string(),
                quote!(crate::domain::permission::Permission::UserWrite).to_string(),
            ]
        );
    }

    #[test]
    fn parses_trailing_comma_after_policy() {
        let args = parse_authorize_args(quote!("my_policy",)).unwrap();
        assert_eq!(
            args.policy.as_ref().map(|l| l.value()),
            Some("my_policy".into())
        );
        assert!(args.permissions.is_empty());
    }

    #[test]
    fn keeps_duplicate_permission_paths_for_caller_to_deduplicate() {
        let args =
            parse_authorize_args(quote!(Permission::UserRead, Permission::UserRead)).unwrap();
        assert_eq!(path_strings(&args).len(), 2);
    }

    #[test]
    fn accepts_canonical_fully_qualified_paths_and_extracts_variants() {
        let args = parse_authorize_args(quote!(
            "policy",
            crate::domain::permission::Permission::UserRead,
            crate::domain::permission::Permission::UserWrite,
            Permission::AdminAccess,
        ))
        .unwrap();
        let variants: Vec<String> = args
            .permissions
            .iter()
            .map(|p| permission_variant(p).to_string())
            .collect();
        assert_eq!(variants, ["UserRead", "UserWrite", "AdminAccess"]);
    }

    #[test]
    fn rejects_empty_policy_name() {
        let err = parse_err(quote!(""));
        assert!(err.contains("policy name cannot be empty"), "{err}");
    }

    #[test]
    fn rejects_second_or_late_policy_name() {
        for tokens in [
            quote!("a", "b"),
            quote!("a", Permission::UserRead, "b"),
            quote!(Permission::UserRead, "b"),
        ] {
            let err = parse_err(tokens.clone());
            assert!(
                err.contains("policy name, and it must be the first argument")
                    || err.contains("at most one policy name"),
                "{tokens}: {err}"
            );
        }
    }

    #[test]
    fn rejects_paths_that_are_not_canonical_permission_variants() {
        for tokens in [
            quote!(Permission),
            quote!(Role::Admin),
            quote!(Role::Permission),
            quote!(not::Permission::Variant::Extra),
            quote!(Permission::UserRead::Extra),
            quote!(domain::permission::Permission::UserWrite),
            quote!(other::Permission::UserRead),
            quote!(crate::other::Permission::UserRead),
            quote!(::crate::domain::permission::Permission::UserRead),
            quote!(Permission::<T>),
        ] {
            let err = parse_err(tokens.clone());
            assert!(
                err.contains("authorize expects")
                    || err.contains("unexpected")
                    || err.contains("expected"),
                "{tokens}: {err}"
            );
        }

        // Empty generic arguments are rejected too (parsed from source so
        // rustfmt does not rewrite `<>`).
        let empty_generics: proc_macro2::TokenStream = "Permission::<>::UserRead".parse().unwrap();
        assert!(parse_authorize_args(empty_generics).is_err());

        // A trailing `::` is rejected by the path parser itself.
        assert!(parse_authorize_args(quote!(Permission::)).is_err());
    }

    #[test]
    fn rejects_malformed_permission_lists() {
        for tokens in [
            quote!(,),
            quote!("p", ,),
            quote!(Permission::UserRead Permission::UserWrite),
            quote!(42),
        ] {
            assert!(
                parse_authorize_args(tokens.clone()).is_err(),
                "{tokens} should fail"
            );
        }
    }
}

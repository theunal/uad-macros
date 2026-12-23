use proc_macro::TokenStream;
use syn::Ident;
use syn::{Path, punctuated::Punctuated};

use super::common::relocate_below_owner;

/// A permission path must end with `Permission::Variant`; any module prefix is
/// accepted (`Permission::UserRead`, `crate::domain::permission::Permission::UserRead`, ...).
fn is_permission_path(path: &Path) -> bool {
    let segments = &path.segments;
    segments.len() >= 2 && segments[segments.len() - 2].ident == "Permission"
}

/// Variant segment of a path already validated by `parse_permission_paths`.
pub fn permission_variant(path: &Path) -> &Ident {
    &path
        .segments
        .last()
        .expect("validated permission path has at least two segments")
        .ident
}

pub fn parse_permission_paths(tokens: proc_macro2::TokenStream) -> syn::Result<Vec<Path>> {
    let span_source = tokens.clone();
    let parsed =
        syn::parse::Parser::parse2(Punctuated::<Path, syn::Token![,]>::parse_terminated, tokens)?;
    let paths: Vec<Path> = parsed.into_iter().collect();
    if paths.is_empty() {
        return Err(syn::Error::new_spanned(
            span_source,
            "authorize expects one or more Permission variants: \
             #[authorize(Permission::ServerRead)]",
        ));
    }
    for p in &paths {
        if !is_permission_path(p) {
            return Err(syn::Error::new_spanned(
                p,
                "authorize expects paths ending in Permission::Variant, e.g. \
                 #[authorize(Permission::ServerRead)] or \
                 #[authorize(crate::domain::permission::Permission::ServerRead)]",
            ));
        }
    }
    Ok(paths)
}

/// `#[authorize(Permission::UserRead, ...)]` — read by the route macro. Only
/// expands on its own when written ABOVE the route macro; it validates the
/// input and moves itself below the route macro.
pub fn authorize_impl(attr: TokenStream, item: TokenStream) -> TokenStream {
    let args = proc_macro2::TokenStream::from(attr);
    if let Err(e) = parse_permission_paths(args.clone()) {
        return e.to_compile_error().into();
    }
    relocate_below_owner("authorize", args, item)
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::{parse_permission_paths, permission_variant};

    fn path_strings(paths: &[syn::Path]) -> Vec<String> {
        paths.iter().map(|p| quote!(#p).to_string()).collect()
    }

    fn parse_err(result: syn::Result<Vec<syn::Path>>) -> String {
        match result {
            Ok(_) => panic!("expected parse to fail"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn parses_paths_with_trailing_comma_and_preserves_order() {
        let paths =
            parse_permission_paths(quote!(Permission::UserRead, Permission::UserWrite,)).unwrap();
        assert_eq!(
            path_strings(&paths),
            vec![
                quote!(Permission::UserRead).to_string(),
                quote!(Permission::UserWrite).to_string(),
            ]
        );
    }

    #[test]
    fn keeps_duplicate_variants_for_caller_to_deduplicate() {
        let paths =
            parse_permission_paths(quote!(Permission::UserRead, Permission::UserRead)).unwrap();
        assert_eq!(
            path_strings(&paths),
            vec![
                quote!(Permission::UserRead).to_string(),
                quote!(Permission::UserRead).to_string(),
            ]
        );
    }

    #[test]
    fn rejects_empty_list() {
        let err = parse_err(parse_permission_paths(quote!()));
        assert!(
            err.contains("expects one or more Permission variants"),
            "{err}"
        );
    }

    #[test]
    fn accepts_fully_qualified_paths_and_extracts_variants() {
        let paths = parse_permission_paths(quote!(
            crate::domain::permission::Permission::UserRead,
            domain::permission::Permission::UserWrite,
            Permission::AdminAccess,
        ))
        .unwrap();
        let variants: Vec<String> = paths
            .iter()
            .map(|p| permission_variant(p).to_string())
            .collect();
        assert_eq!(variants, ["UserRead", "UserWrite", "AdminAccess"]);
        assert_eq!(
            path_strings(&paths),
            vec![
                quote!(crate::domain::permission::Permission::UserRead).to_string(),
                quote!(domain::permission::Permission::UserWrite).to_string(),
                quote!(Permission::AdminAccess).to_string(),
            ]
        );
    }

    #[test]
    fn rejects_paths_that_are_not_permission_variants() {
        for tokens in [
            quote!(Permission),
            quote!(Role::Admin),
            quote!(Role::Permission),
            quote!(not::Permission::Variant::Extra),
            quote!(Permission::UserRead::Extra),
        ] {
            let err = parse_err(parse_permission_paths(tokens.clone()));
            assert!(
                err.contains("expects paths ending in Permission::Variant"),
                "{tokens}: {err}"
            );
        }

        // A trailing `::` is rejected by the path parser itself.
        assert!(parse_permission_paths(quote!(Permission::)).is_err());
    }
}

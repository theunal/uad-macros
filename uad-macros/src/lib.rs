mod router;
mod validate;
mod validator;

use proc_macro::TokenStream;

#[proc_macro_attribute]
pub fn validator(attr: TokenStream, item: TokenStream) -> TokenStream {
    validator::validator_impl(attr, item)
}

/// Derives `uad::validation::Validate` from `#[validate(...)]` field attributes
/// (for example `#[validate(required, max_length = 100)]`).
#[proc_macro_derive(Validate, attributes(validate))]
pub fn validate_derive(input: TokenStream) -> TokenStream {
    validate::expand_derive(input)
}

#[proc_macro_attribute]
pub fn get(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::route::generate_route_impl(attr, item, "GET")
}

#[proc_macro_attribute]
pub fn post(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::route::generate_route_impl(attr, item, "POST")
}

#[proc_macro_attribute]
pub fn put(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::route::generate_route_impl(attr, item, "PUT")
}

#[proc_macro_attribute]
pub fn delete(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::route::generate_route_impl(attr, item, "DELETE")
}

#[proc_macro_attribute]
pub fn patch(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::route::generate_route_impl(attr, item, "PATCH")
}

#[proc_macro_attribute]
pub fn head(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::route::generate_route_impl(attr, item, "HEAD")
}

#[proc_macro_attribute]
pub fn options(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::route::generate_route_impl(attr, item, "OPTIONS")
}

#[proc_macro_attribute]
pub fn controller(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::controller::controller_impl(attr, item)
}

#[proc_macro_attribute]
pub fn middleware(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::middleware::middleware_impl(attr, item)
}

#[proc_macro_attribute]
pub fn authorize(attr: TokenStream, item: TokenStream) -> TokenStream {
    router::authorize::authorize_impl(attr, item)
}

/// Marks a route as reachable without authentication or authorization (also
/// opts the route out of controller-level `#[middleware(...)]` and
/// `#[authorize(...)]`). Bare marker read by the route macro; when written
/// above the route macro it moves itself below. Cannot be combined with
/// `#[authorize]` on the same route.
#[proc_macro_attribute]
pub fn public(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return syn::Error::new(
            proc_macro2::Span::call_site(),
            "#[public] takes no arguments",
        )
        .to_compile_error()
        .into();
    }
    router::common::relocate_below_owner("public", proc_macro2::TokenStream::new(), item)
}

/// Opts a route out of controller-level `#[authorize(...)]` policies and
/// permissions while keeping authentication: the route behaves like a bare
/// `#[authorize]` (authenticated only). Controller-level `#[middleware(...)]`
/// is still applied. Bare marker read by `#[controller]`; when written above
/// the route macro it moves itself below.
#[proc_macro_attribute]
pub fn skip_authorize(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return syn::Error::new(
            proc_macro2::Span::call_site(),
            "#[skip_authorize] takes no arguments",
        )
        .to_compile_error()
        .into();
    }
    router::common::relocate_below_owner("skip_authorize", proc_macro2::TokenStream::new(), item)
}

/// Marks `async fn main` as the entry point and starts a Tokio runtime, like
/// `#[tokio::main]` but without the application needing its own `tokio`
/// dependency (`uad` re-exports `tokio`). `main` may return `()` or
/// `Result<(), E>`.
#[proc_macro_attribute]
pub fn main(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return syn::Error::new(
            proc_macro2::Span::call_site(),
            "#[uad::main] takes no arguments",
        )
        .to_compile_error()
        .into();
    }
    let item = proc_macro2::TokenStream::from(item);
    quote::quote! {
        #[::uad::tokio::main]
        #item
    }
    .into()
}

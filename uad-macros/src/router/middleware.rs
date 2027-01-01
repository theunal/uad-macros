use proc_macro::TokenStream;

use super::common::{parse_middleware_list, relocate_below_owner};

/// Only expands when `#[middleware(...)]` is written ABOVE its owner (route
/// macro or `#[controller]`); below the owner it is consumed as an inert
/// attribute. The argument list is validated here so typos fail early, then
/// the attribute is moved below the owner.
pub fn middleware_impl(attr: TokenStream, item: TokenStream) -> TokenStream {
    let args = proc_macro2::TokenStream::from(attr);
    if let Err(e) = parse_middleware_list(args.clone()) {
        return e.to_compile_error().into();
    }
    relocate_below_owner("middleware", args, item)
}

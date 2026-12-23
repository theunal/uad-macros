#![allow(unused)]
include!("../support/app.rs");

// The outer controller leaves a malformed nested prefix alone; the inner
// controller reports the error.
#[uad_macros::controller("/api")]
mod api {
    use uad_macros::*;

    #[controller(42)]
    mod posts {
        use uad_macros::*;

        #[get]
        async fn list() {}
    }
}

fn main() {}

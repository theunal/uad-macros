#![allow(unused)]
include!("../support/app.rs");

// Markers on a plain nested inline module are not supported: only the
// controller can carry middleware/authorize rules.
#[uad_macros::controller("/api")]
mod api {
    use uad_macros::*;

    #[middleware(auth)]
    mod users {
        use uad_macros::*;

        #[get]
        async fn list() {}
    }

    #[public]
    mod guests {
        use uad_macros::*;

        #[get]
        async fn list() {}
    }
}

fn main() {}

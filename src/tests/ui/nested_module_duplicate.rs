#![allow(unused)]
include!("../support/app.rs");

// Duplicate bare routes are detected inside a nested plain module; the shared
// conflict map covers every nesting level of one controller.
#[uad_macros::controller("/api")]
mod api {
    use uad_macros::*;

    mod users {
        use uad_macros::*;

        #[get]
        async fn list() {}

        #[get]
        async fn list_again() {}
    }
}

// Same for an explicit path inside a nested module.
#[uad_macros::controller("/v1")]
mod v1 {
    use uad_macros::*;

    mod items {
        use uad_macros::*;

        #[get("/{id}")]
        async fn show() {}

        #[get("/{user_id}")]
        async fn detail() {}
    }
}

fn main() {}

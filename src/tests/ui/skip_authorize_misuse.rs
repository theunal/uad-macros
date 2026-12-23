#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::get("/health")]
#[uad_macros::skip_authorize]
async fn standalone() {}

#[uad_macros::controller("/api")]
mod api {
    use uad_macros::*;

    #[get("/list")]
    #[skip_authorize(extra)]
    async fn list() {}
}

#[uad_macros::skip_authorize]
#[uad_macros::controller("/other")]
mod other {}

#[uad_macros::controller("/api")]
mod api {
    use uad_macros::*;

    // Same argument error inside a nested plain module.
    mod inner {
        use uad_macros::*;

        #[get("/x")]
        #[skip_authorize(extra)]
        async fn x() {}
    }
}

fn main() {}

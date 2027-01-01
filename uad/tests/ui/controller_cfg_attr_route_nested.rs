#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::controller("/api")]
mod api {
    use uad_macros::*;

    #[cfg_attr(all(), cfg_attr(all(), get("/nested")))]
    async fn nested() {}
}

fn main() {}

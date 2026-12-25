#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::controller("/api")]
mod api {
    use uad_macros::*;

    #[cfg_attr(test, get("/hidden"))]
    async fn hidden() {}
}

fn main() {}

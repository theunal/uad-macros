#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::controller("/items")]
mod items {
    use uad_macros::*;

    #[get("/a")]
    #[post("/b")]
    async fn both() {}
}

fn main() {}

#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::get("/items")]
async fn items(#[query] #[validate] #[validate] q: String) {}

fn main() {}

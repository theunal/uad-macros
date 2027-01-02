#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::get("/items")]
async fn items(#[query] #[validate(foo)] q: String) {}

fn main() {}

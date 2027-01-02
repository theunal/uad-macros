#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::get("/items")]
async fn items(#[validate] q: String) {}

fn main() {}

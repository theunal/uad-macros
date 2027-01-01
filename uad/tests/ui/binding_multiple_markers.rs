#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::get("/items")]
async fn items(#[query] #[path] value: String) {}

fn main() {}

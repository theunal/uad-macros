#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::post("/items")]
async fn items(#[body] first: String, #[body] second: String) {}

fn main() {}

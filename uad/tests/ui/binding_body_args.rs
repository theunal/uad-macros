#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::post("/items")]
async fn items(#[body(x)] body: String) {}

fn main() {}

#![allow(unused)]
include!("../support/app.rs");

struct NewUser {
    name: String,
}

#[uad_macros::post("/items")]
async fn items(#[body] NewUser { name }: NewUser) {}

fn main() {}

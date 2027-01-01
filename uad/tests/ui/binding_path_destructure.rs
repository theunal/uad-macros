#![allow(unused)]
include!("../support/app.rs");

struct Item {
    id: i32,
}

#[uad_macros::get("/items/{id}")]
async fn item(#[path] Item { id }: Item) {}

fn main() {}

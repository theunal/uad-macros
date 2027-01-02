#![allow(unused)]
include!("../support/app.rs");

#[derive(uad::Validate)]
struct Body {
    #[validate(required)]
    name: String,
}

#[uad_macros::post("/items")]
async fn create(#[body] #[validate] body: Body) -> &'static str {
    "ok"
}

fn main() {}

#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::get("/me")]
async fn me(#[auth] user: CurrentUser) {}

fn main() {}

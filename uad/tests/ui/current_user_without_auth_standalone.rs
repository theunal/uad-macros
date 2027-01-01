#![allow(unused)]
include!("../support/app.rs");

use axum::Extension;

#[uad_macros::get("/me")]
async fn me(Extension(_user): Extension<CurrentUser>) {}

fn main() {}

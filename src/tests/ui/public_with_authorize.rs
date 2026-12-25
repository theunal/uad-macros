#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::get("/health")]
#[uad_macros::public]
#[uad_macros::authorize]
async fn health() {}

#[uad_macros::authorize(Permission::UserRead)]
#[uad_macros::get("/secret")]
#[uad_macros::public]
async fn secret() {}

fn main() {}

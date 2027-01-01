#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::middleware]
#[uad_macros::get("/a")]
async fn bare() {}

#[uad_macros::middleware(auth auth)]
#[uad_macros::get("/b")]
async fn missing_comma() {}

fn main() {}

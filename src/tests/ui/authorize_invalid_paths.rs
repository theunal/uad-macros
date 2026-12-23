#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::authorize(Permission)]
#[uad_macros::get("/a")]
async fn one_segment() {}

#[uad_macros::authorize(crate::domain::permission::Permission)]
#[uad_macros::get("/b")]
async fn qualified_without_variant() {}

#[uad_macros::authorize(Permission::UserRead::Extra)]
#[uad_macros::get("/c")]
async fn too_many_segments() {}

#[uad_macros::authorize(Permission::)]
#[uad_macros::get("/d")]
async fn trailing_separator() {}

fn main() {}

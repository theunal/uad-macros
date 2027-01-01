#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::middleware(rate_limit)]
#[uad_macros::get("/a")]
async fn missing_limit() {}

#[uad_macros::middleware(rate_limit("100"))]
#[uad_macros::get("/b")]
async fn string_limit() {}

#[uad_macros::middleware(rate_limit(100, 200))]
#[uad_macros::get("/c")]
async fn extra_limits() {}

#[uad_macros::middleware(auth(1))]
#[uad_macros::get("/d")]
async fn arguments_on_no_arg_kind() {}

fn main() {}

#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::middleware(auth, telemetry)]
#[uad_macros::get("/a")]
async fn unknown_in_list() {}

fn main() {}

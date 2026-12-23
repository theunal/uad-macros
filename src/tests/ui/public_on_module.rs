#![allow(unused)]

#[uad_macros::public]
mod site {}

#[uad_macros::controller("/api")]
#[uad_macros::public]
mod api {}

fn main() {}

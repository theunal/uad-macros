#![allow(unused)]
include!("../support/app.rs");

struct SomeValidator;

// A typo in a later check of a multi-check attribute must name the parameter
// and list the available ones.
#[uad_macros::validator((SomeValidator, first), (SomeValidator, typo))]
fn handler(first: u8, second: u8) {}

fn main() {}

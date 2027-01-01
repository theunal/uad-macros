#![allow(unused)]

struct SomeValidator;

#[uad_macros::validator(42, body)]
fn invalid_validator_path(body: u8) {}

#[uad_macros::validator(SomeValidator, 42)]
fn invalid_param_name(body: u8) {}

#[uad_macros::validator]
fn empty_arguments(body: u8) {}

fn main() {}

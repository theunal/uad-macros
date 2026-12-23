#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::controller("/users")]
mod users {
    use uad_macros::*;

    #[get(42)]
    async fn numeric() {}
}

fn main() {}

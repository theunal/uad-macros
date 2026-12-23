#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::controller("/empty")]
#[uad_macros::authorize(Permission::AdminAccess)]
mod empty {}

#[uad_macros::controller("/public-only")]
#[uad_macros::authorize(Permission::AdminAccess)]
mod public_only {
    use uad_macros::*;

    #[public]
    #[get]
    async fn status() {}
}

fn main() {}

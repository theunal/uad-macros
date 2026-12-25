#![allow(unused)]
include!("../support/app.rs");

#[uad_macros::controller("/bad")]
#[uad_macros::authorize(Role::Admin)]
mod not_a_permission {
    use uad_macros::*;

    #[get]
    async fn index() {}
}

#[uad_macros::controller("/empty-policy")]
#[uad_macros::authorize("")]
mod empty_policy_name {
    use uad_macros::*;

    #[get]
    async fn index() {}
}

#[uad_macros::controller("/two-policies")]
#[uad_macros::authorize("a", "b")]
mod two_policy_names {
    use uad_macros::*;

    #[get]
    async fn index() {}
}

#[uad_macros::authorize(Permission::AdminAccess)]
mod not_a_controller {}

fn main() {}

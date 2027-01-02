#![allow(unused)]

#[derive(uad::Validate)]
struct CreateUser {
    #[validate(email)]
    email: String,
}

fn main() {}

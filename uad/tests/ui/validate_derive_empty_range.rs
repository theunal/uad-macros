#![allow(unused)]

#[derive(uad::Validate)]
struct CreateUser {
    #[validate(range())]
    age: i32,
}

fn main() {}

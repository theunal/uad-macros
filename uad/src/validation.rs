//! Validation runtime used by the `#[validator(...)]` macro.

#[derive(Debug, PartialEq)]
pub struct ValidationError(pub String);

pub trait Validator<T> {
    fn check(&self, value: &T) -> Result<(), String>;
}

pub fn validate_entity<V: Validator<T>, T>(
    validator: &V,
    value: &T,
) -> Result<(), ValidationError> {
    validator.check(value).map_err(ValidationError)
}

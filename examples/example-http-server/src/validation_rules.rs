/// `#[validator]` macro'sunun çağırdığı senkron doğrulama katmanı.
///
/// Macro şu kodu üretir:
/// `if let Err(e) = crate::validation_rules::validate_entity(&Validator, &param) { return Into::into(e); }`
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

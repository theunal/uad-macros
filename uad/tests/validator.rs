#![allow(dead_code)]

include!("support/app.rs");

use axum::Extension;
use axum::response::IntoResponse;
use validation_rules::{ValidationError, Validator};

#[derive(Clone)]
struct NewUser {
    name: String,
}

struct NewUserValidator;

impl Validator<NewUser> for NewUserValidator {
    fn check(&self, value: &NewUser) -> Result<(), String> {
        if value.name.trim().is_empty() {
            Err("name is required".into())
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Created(String),
    Invalid(String),
}

impl From<ValidationError> for Outcome {
    fn from(e: ValidationError) -> Self {
        Outcome::Invalid(e.0)
    }
}

impl IntoResponse for Outcome {
    fn into_response(self) -> axum::response::Response {
        match self {
            Outcome::Created(name) => name.into_response(),
            Outcome::Invalid(err) => (axum::http::StatusCode::BAD_REQUEST, err).into_response(),
        }
    }
}

struct NoBlockedNameValidator;

impl Validator<NewUser> for NoBlockedNameValidator {
    fn check(&self, value: &NewUser) -> Result<(), String> {
        if value.name == "blocked" {
            Err("name is blocked".into())
        } else {
            Ok(())
        }
    }
}

impl Validator<NewUser> for std::marker::PhantomData<NewUser> {
    fn check(&self, value: &NewUser) -> Result<(), String> {
        if value.name.trim().is_empty() {
            Err("name is required".into())
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy)]
struct Score(u8);

struct MaxScoreValidator;

impl Validator<Score> for MaxScoreValidator {
    fn check(&self, value: &Score) -> Result<(), String> {
        if value.0 <= 100 {
            Ok(())
        } else {
            Err("score out of range".into())
        }
    }
}

#[uad_macros::validator(NewUserValidator, payload)]
fn create_user(payload: NewUser) -> Outcome {
    Outcome::Created(payload.name)
}

#[rustfmt::skip]
#[uad_macros::validator(NewUserValidator, payload,)]
async fn create_user_async(payload: NewUser) -> Outcome {
    Outcome::Created(payload.name)
}

struct Json<T>(T);

// The parameter name is bound inside a destructuring pattern, like axum's
// `Json(body)` extractor.
#[uad_macros::validator(NewUserValidator, body)]
fn create_user_destructured(Json(body): Json<NewUser>, _tag: u8) -> Outcome {
    Outcome::Created(body.name)
}

#[test]
fn param_bound_by_destructuring_pattern_is_found() {
    assert_eq!(
        create_user_destructured(Json(NewUser { name: "".into() }), 0),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        create_user_destructured(Json(NewUser { name: "eve".into() }), 0),
        Outcome::Created("eve".into())
    );
}

#[test]
fn valid_input_runs_the_original_body() {
    let out = create_user(NewUser { name: "ada".into() });
    assert_eq!(out, Outcome::Created("ada".into()));
}

#[test]
fn invalid_input_returns_early_with_converted_error() {
    let out = create_user(NewUser { name: "  ".into() });
    assert_eq!(out, Outcome::Invalid("name is required".into()));
}

#[tokio::test]
async fn works_on_async_functions_and_accepts_trailing_comma() {
    assert_eq!(
        create_user_async(NewUser { name: "".into() }).await,
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        create_user_async(NewUser { name: "bob".into() }).await,
        Outcome::Created("bob".into())
    );
}

struct State<T>(T);

struct AppState {
    db: NewUser,
    retries: u8,
}

#[uad_macros::validator(NewUserValidator, db)]
fn create_user_struct_pattern(State(AppState { db, .. }): State<AppState>) -> Outcome {
    Outcome::Created(db.name)
}

#[test]
fn struct_pattern_validates_bound_field() {
    assert_eq!(
        create_user_struct_pattern(State(AppState {
            db: NewUser { name: "".into() },
            retries: 3,
        })),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        create_user_struct_pattern(State(AppState {
            db: NewUser { name: "ada".into() },
            retries: 3,
        })),
        Outcome::Created("ada".into())
    );
}

#[uad_macros::validator(NewUserValidator, first)]
fn create_user_tuple_pattern((first, second): (NewUser, NewUser)) -> Outcome {
    Outcome::Created(format!("{}+{}", first.name, second.name))
}

#[test]
fn tuple_pattern_validates_bound_element() {
    assert_eq!(
        create_user_tuple_pattern((NewUser { name: "".into() }, NewUser { name: "bob".into() })),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        create_user_tuple_pattern((
            NewUser { name: "ada".into() },
            NewUser { name: "bob".into() }
        )),
        Outcome::Created("ada+bob".into())
    );
}

#[uad_macros::validator(NewUserValidator, first)]
fn create_user_slice_pattern([first, _]: [NewUser; 2]) -> Outcome {
    Outcome::Created(first.name)
}

#[test]
fn slice_pattern_validates_bound_element() {
    assert_eq!(
        create_user_slice_pattern([NewUser { name: "".into() }, NewUser { name: "bob".into() }]),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        create_user_slice_pattern([
            NewUser { name: "ada".into() },
            NewUser { name: "bob".into() }
        ]),
        Outcome::Created("ada".into())
    );
}

#[allow(unused_parens)]
#[uad_macros::validator(NewUserValidator, value)]
fn create_user_paren_pattern((value): NewUser) -> Outcome {
    Outcome::Created(value.name)
}

#[test]
fn paren_pattern_validates_bound_value() {
    assert_eq!(
        create_user_paren_pattern(NewUser { name: "".into() }),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        create_user_paren_pattern(NewUser { name: "ada".into() }),
        Outcome::Created("ada".into())
    );
}

#[uad_macros::validator(NewUserValidator, whole)]
fn create_user_subpattern(whole @ NewUser { .. }: NewUser) -> Outcome {
    Outcome::Created(whole.name)
}

#[test]
fn subpattern_validates_whole_binding() {
    assert_eq!(
        create_user_subpattern(NewUser { name: "".into() }),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        create_user_subpattern(NewUser { name: "ada".into() }),
        Outcome::Created("ada".into())
    );
}

#[uad_macros::validator(MaxScoreValidator, score)]
fn create_score_reference(&score: &Score) -> Outcome {
    Outcome::Created(score.0.to_string())
}

#[test]
fn reference_pattern_validates_copied_value() {
    assert_eq!(
        create_score_reference(&Score(101)),
        Outcome::Invalid("score out of range".into())
    );
    assert_eq!(
        create_score_reference(&Score(50)),
        Outcome::Created("50".into())
    );
}

#[uad_macros::validator(NewUserValidator, payload)]
#[uad_macros::validator(NoBlockedNameValidator, payload)]
fn create_user_with_multiple_validators(payload: NewUser) -> Outcome {
    Outcome::Created(payload.name)
}

#[test]
fn multiple_validator_attributes_all_run() {
    assert_eq!(
        create_user_with_multiple_validators(NewUser { name: "".into() }),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        create_user_with_multiple_validators(NewUser {
            name: "blocked".into()
        }),
        Outcome::Invalid("name is blocked".into())
    );
    assert_eq!(
        create_user_with_multiple_validators(NewUser { name: "ada".into() }),
        Outcome::Created("ada".into())
    );
}

// The parameter name is bound by an or-pattern.
#[uad_macros::validator(NewUserValidator, user)]
fn validate_or_pattern((Ok(user) | Err(user)): Result<NewUser, NewUser>) -> Outcome {
    Outcome::Created(user.name)
}

#[test]
fn or_pattern_parameter_is_found_and_validated() {
    assert_eq!(
        validate_or_pattern(Ok(NewUser { name: "".into() })),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        validate_or_pattern(Err(NewUser { name: "  ".into() })),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        validate_or_pattern(Err(NewUser { name: "ada".into() })),
        Outcome::Created("ada".into())
    );
}

// One validator applied to several parameters, in order.
#[uad_macros::validator(NewUserValidator, first, second)]
fn validate_two_params(first: NewUser, second: NewUser) -> Outcome {
    Outcome::Created(format!("{}+{}", first.name, second.name))
}

#[test]
fn one_validator_checks_every_listed_parameter() {
    assert_eq!(
        validate_two_params(NewUser { name: "".into() }, NewUser { name: "bob".into() }),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        validate_two_params(
            NewUser { name: "ada".into() },
            NewUser { name: "  ".into() }
        ),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        validate_two_params(
            NewUser { name: "ada".into() },
            NewUser { name: "bob".into() }
        ),
        Outcome::Created("ada+bob".into())
    );
}

// Several validators in one attribute, applied in the order written and each
// returning its own error through `From<ValidationError>`.
#[uad_macros::validator((NewUserValidator, first), (NoBlockedNameValidator, second))]
fn validate_two_validators(first: NewUser, second: NewUser) -> Outcome {
    Outcome::Created(format!("{}+{}", first.name, second.name))
}

#[test]
fn multiple_validators_in_one_attribute_run_in_order() {
    assert_eq!(
        validate_two_validators(
            NewUser { name: "  ".into() },
            NewUser {
                name: "blocked".into()
            }
        ),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        validate_two_validators(
            NewUser { name: "ada".into() },
            NewUser {
                name: "blocked".into()
            }
        ),
        Outcome::Invalid("name is blocked".into())
    );
    assert_eq!(
        validate_two_validators(
            NewUser { name: "ada".into() },
            NewUser { name: "bob".into() }
        ),
        Outcome::Created("ada+bob".into())
    );
}

// Parenthesized form for the first check, same as the bare form.
#[uad_macros::validator((NewUserValidator, payload), (NoBlockedNameValidator, payload))]
fn validate_grouped_syntax(payload: NewUser) -> Outcome {
    Outcome::Created(payload.name)
}

#[test]
fn parenthesized_first_check_is_accepted() {
    assert_eq!(
        validate_grouped_syntax(NewUser {
            name: "blocked".into()
        }),
        Outcome::Invalid("name is blocked".into())
    );
    assert_eq!(
        validate_grouped_syntax(NewUser { name: "ada".into() }),
        Outcome::Created("ada".into())
    );
}

#[uad_macros::get("/validated-route")]
#[uad_macros::validator(NewUserValidator, payload)]
async fn validated_route(Extension(payload): Extension<NewUser>) -> Outcome {
    Outcome::Created(payload.name)
}

#[tokio::test]
async fn validator_works_with_route_macro() {
    assert!(
        inventory::iter::<crate::routing::RouteRegistrar>()
            .into_iter()
            .any(|reg| reg.path == "/validated-route")
    );
    assert_eq!(
        validated_route(Extension(NewUser { name: "".into() })).await,
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        validated_route(Extension(NewUser { name: "ada".into() })).await,
        Outcome::Created("ada".into())
    );
}

#[uad_macros::validator(std::marker::PhantomData<NewUser>, payload)]
fn create_user_generic_validator(payload: NewUser) -> Outcome {
    Outcome::Created(payload.name)
}

#[test]
fn generic_validator_path_is_supported() {
    assert_eq!(
        create_user_generic_validator(NewUser { name: "  ".into() }),
        Outcome::Invalid("name is required".into())
    );
    assert_eq!(
        create_user_generic_validator(NewUser { name: "ada".into() }),
        Outcome::Created("ada".into())
    );
}

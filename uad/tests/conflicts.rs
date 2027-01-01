// Cross-module duplicate routes compile (the macros see one module at a time)
// and are rejected when the router functions are built at startup.
#![allow(dead_code)]

include!("support/app.rs");

mod first {
    use uad_macros::*;

    #[get("/api/items/{id}")]
    pub async fn show() -> &'static str {
        "first"
    }
}

mod second {
    use uad_macros::*;

    #[get("/api/items/{user_id}")]
    pub async fn get_item() -> &'static str {
        "second"
    }
}

mod controller_one {
    use uad_macros::*;

    #[controller("/api/users")]
    pub mod users {
        use uad_macros::*;

        #[get("/{id}")]
        pub async fn detail() -> &'static str {
            "controller_one:detail"
        }
    }
}

mod controller_two {
    use uad_macros::*;

    #[controller("/api/users")]
    pub mod users {
        use uad_macros::*;

        #[get("/{user_id}")]
        pub async fn detail() -> &'static str {
            "controller_two:detail"
        }
    }
}

/// Builds the method router of one registration and returns the panic message.
fn startup_panic_for(path: &str) -> String {
    let reg = inventory::iter::<routing::RouteRegistrar>()
        .into_iter()
        .find(|reg| reg.path == path)
        .unwrap_or_else(|| panic!("{path} is not registered"));
    let method_router_fn = reg
        .payload::<crate::state::AppState, crate::domain::permission::Permission>()
        .method_router_fn;
    let result = std::panic::catch_unwind(move || {
        let _ = method_router_fn();
    });
    let payload = result.expect_err("duplicate routes were accepted at startup");
    if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_string()
    } else {
        panic!("unexpected panic payload");
    }
}

#[test]
fn cross_module_duplicate_routes_panic_with_both_paths() {
    let msg = startup_panic_for("/api/items/{id}");
    assert!(
        msg.starts_with("duplicate route GET /api/items/{id}"),
        "unexpected message: {msg}"
    );
    assert!(
        msg.contains("/api/items/{id}") && msg.contains("/api/items/{user_id}"),
        "both conflicting paths must be named: {msg}"
    );
    assert!(
        msg.contains("2 registrations"),
        "conflict count must be reported: {msg}"
    );
    assert!(
        msg.contains("handler `show`"),
        "the current handler must be named: {msg}"
    );

    // The other side of the conflict reports the same pair.
    let msg = startup_panic_for("/api/items/{user_id}");
    assert!(msg.contains("handler `get_item`"), "{msg}");
    assert!(
        msg.contains("/api/items/{id}") && msg.contains("/api/items/{user_id}"),
        "{msg}"
    );
}

#[test]
fn duplicate_routes_across_two_controllers_are_detected_too() {
    let msg = startup_panic_for("/api/users/{id}");
    assert!(
        msg.contains("duplicate route GET /api/users/{id}"),
        "unexpected message: {msg}"
    );
    assert!(
        msg.contains("/api/users/{id}") && msg.contains("/api/users/{user_id}"),
        "nested controller routes must be checked: {msg}"
    );
}

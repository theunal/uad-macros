#![allow(dead_code)]

include!("support/app.rs");

use uad::openapi::OpenApi;

#[uad_macros::get("/list")]
async fn list() -> &'static str {
    "list"
}

#[uad_macros::post("/list")]
async fn create() -> &'static str {
    "create"
}

#[uad_macros::controller("/api/v1")]
mod v1 {
    use uad_macros::*;

    #[get("/items")]
    async fn items() -> &'static str {
        "items"
    }
}

#[test]
fn openapi_is_generated_from_registrations() {
    let json = OpenApi::from_inventory("Test API", "1.0").to_json();
    assert!(json.contains("\"openapi\":\"3.1.0\""), "{json}");
    assert!(json.contains("\"/list\""), "{json}");
    assert!(json.contains("\"get\""), "{json}");
    assert!(json.contains("\"post\""), "{json}");
    assert!(json.contains("\"/api/v1/items\""), "{json}");
}

#[test]
fn controller_prefix_is_included_in_the_path() {
    let json = OpenApi::from_inventory("Test API", "1.0").to_json();
    // The controller prefix is already part of the registered path.
    assert!(json.contains("\"/api/v1/items\""), "{json}");
}

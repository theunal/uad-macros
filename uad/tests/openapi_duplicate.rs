#![cfg(feature = "openapi")]
#![allow(dead_code)]

include!("support/app.rs");

mod first {
    #[uad_macros::get("/duplicate-runtime-route")]
    pub async fn handler() -> &'static str {
        "first"
    }
}

mod second {
    #[uad_macros::get("/duplicate-runtime-route")]
    pub async fn handler() -> &'static str {
        "second"
    }
}

#[test]
fn from_bundle_rejects_duplicate_runtime_registrations() {
    let routes: Vec<serde_json::Value> = uad::inventory::iter::<uad::routing::RouteRegistrar>()
        .map(|reg| {
            let meta = reg.openapi_meta().expect("metadata compiled in");
            serde_json::json!({
                "method": reg.method,
                "path": reg.path,
                "handler": meta.handler,
                "modulePath": meta.module_path,
                "meta": {
                    "public": meta.public,
                    "validate": meta.validate,
                    "hasAuth": meta.has_auth,
                    "hasAuthorize": meta.has_authorize,
                    "hasPolicyOrPermission": meta.has_policy_or_permission,
                },
                "operation": {
                    "operationId": format!("{}::{}", meta.module_path, meta.handler),
                    "responses": {"200": {"description": "OK"}},
                },
            })
        })
        .collect();
    let bundle = serde_json::json!({
        "info": {"title": "Test", "version": "1"},
        "components": {"schemas": {}},
        "routes": routes,
    });
    let error = uad::openapi::OpenApi::from_bundle(&bundle.to_string())
        .expect_err("duplicate runtime route must fail")
        .to_string();
    assert!(
        error.contains("duplicate runtime route registration"),
        "{error}"
    );
    assert!(error.contains("/duplicate-runtime-route"), "{error}");
}

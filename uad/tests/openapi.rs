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

#[cfg(feature = "openapi")]
mod bundle_routes {
    #[derive(uad::serde::Serialize, uad::serde::Deserialize, uad::Validate)]
    pub struct ValidatedBody {
        #[validate(required, max_length = 40)]
        pub name: String,
    }

    #[uad_macros::get("/openapi/public")]
    #[uad_macros::public]
    pub async fn public_handler() -> &'static str {
        "public"
    }

    #[uad_macros::get("/openapi/protected")]
    #[uad_macros::authorize]
    pub async fn protected_handler() -> uad::ApiResult<String> {
        Ok("protected".to_string())
    }

    #[uad_macros::post("/openapi/validated")]
    #[uad_macros::authorize(crate::domain::permission::Permission::UserRead)]
    pub async fn validated_handler(
        #[body]
        #[validate]
        body: ValidatedBody,
    ) -> uad::ApiResult<ValidatedBody> {
        Ok(body)
    }
}

#[cfg(feature = "openapi")]
mod bundle_tests {
    use serde_json::{Map, Value, json};
    use uad::openapi::OpenApi;
    use uad::routing::RouteRegistrar;

    fn problem_response() -> Value {
        json!({
            "description": "Error",
            "content": {
                "application/problem+json": {
                    "schema": { "$ref": "#/components/schemas/ProblemDetails" }
                }
            }
        })
    }

    fn runtime_bundle() -> Value {
        let mut routes = Vec::new();
        for reg in uad::inventory::iter::<RouteRegistrar>() {
            let meta = reg.openapi_meta().expect("route metadata compiled in");
            let mut responses = Map::new();
            responses.insert("200".into(), json!({"description": "OK"}));
            if meta.validate {
                responses.insert("400".into(), problem_response());
            }
            if meta.has_auth {
                responses.insert("401".into(), problem_response());
            }
            if meta.has_policy_or_permission {
                responses.insert("403".into(), problem_response());
            }
            let mut operation = Map::new();
            operation.insert(
                "operationId".into(),
                json!(format!("{}::{}", meta.module_path, meta.handler)),
            );
            operation.insert("responses".into(), Value::Object(responses));
            if meta.has_auth && !meta.public {
                operation.insert("security".into(), json!([{"bearerAuth": []}]));
            }
            routes.push(json!({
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
                "operation": operation,
            }));
        }
        json!({
            "info": {"title": "Test API", "version": "1.0.0"},
            "servers": [{"url": "https://api.example.test"}],
            "tags": [{"name": "test"}],
            "components": {
                "schemas": {"Example": {"type": "string"}},
                "securitySchemes": {
                    "bearerAuth": {"type": "http", "scheme": "bearer"}
                }
            },
            "routes": routes,
        })
    }

    fn route_mut<'a>(bundle: &'a mut Value, path: &str) -> &'a mut Value {
        bundle["routes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|route| route["path"] == path)
            .unwrap_or_else(|| panic!("bundle has no route {path}"))
    }

    fn error_of(bundle: &Value) -> String {
        OpenApi::from_bundle(&bundle.to_string())
            .expect_err("bundle should be rejected")
            .to_string()
    }

    #[test]
    fn from_bundle_merges_runtime_routes_and_generated_components() {
        let api = OpenApi::from_bundle(&runtime_bundle().to_string()).unwrap();
        let document: Value = serde_json::from_str(&api.to_json()).unwrap();
        assert_eq!(document["openapi"], "3.1.0");
        assert_eq!(document["info"]["title"], "Test API");
        assert_eq!(document["servers"][0]["url"], "https://api.example.test");
        assert_eq!(document["tags"][0]["name"], "test");
        assert_eq!(
            document["components"]["schemas"]["Example"]["type"],
            "string"
        );
        assert_eq!(
            document["components"]["securitySchemes"]["bearerAuth"]["scheme"],
            "bearer"
        );
        assert!(document["paths"].get("/list").is_some(), "{document}");
        assert!(
            document["paths"].get("/api/v1/items").is_some(),
            "{document}"
        );

        let public = &document["paths"]["/openapi/public"]["get"];
        assert!(
            public["operationId"]
                .as_str()
                .unwrap()
                .ends_with("::public_handler")
        );
        assert!(public.get("security").is_none());

        let protected = &document["paths"]["/openapi/protected"]["get"];
        assert_eq!(protected["security"], json!([{"bearerAuth": []}]));
        assert!(protected["responses"].get("401").is_some());
        assert!(protected["responses"].get("403").is_none());

        let validated = &document["paths"]["/openapi/validated"]["post"];
        assert_eq!(validated["security"], json!([{"bearerAuth": []}]));
        assert!(validated["responses"].get("400").is_some());
        assert!(validated["responses"].get("401").is_some());
        assert!(validated["responses"].get("403").is_some());
    }

    #[test]
    fn from_bundle_ignores_scanned_routes_not_compiled_into_the_binary() {
        let mut bundle = runtime_bundle();
        let mut disabled = route_mut(&mut bundle, "/openapi/public").clone();
        disabled["path"] = json!("/openapi/cfg-disabled");
        disabled["handler"] = json!("cfg_disabled");
        disabled["operation"]["operationId"] = json!("uad_tests::bundle_routes::cfg_disabled");
        bundle["routes"].as_array_mut().unwrap().push(disabled);

        let api = OpenApi::from_bundle(&bundle.to_string()).unwrap();
        let document: Value = serde_json::from_str(&api.to_json()).unwrap();
        assert!(
            document["paths"].get("/openapi/cfg-disabled").is_none(),
            "{document}"
        );
        assert!(
            document["paths"].get("/openapi/public").is_some(),
            "{document}"
        );
        assert_eq!(document["paths"].as_object().unwrap().len(), 5);
    }

    #[test]
    fn from_bundle_rejects_missing_route() {
        let mut bundle = runtime_bundle();
        let routes = bundle["routes"].as_array_mut().unwrap();
        routes.retain(|route| route["path"] != "/openapi/protected");
        let error = error_of(&bundle);
        assert!(error.contains("/openapi/protected"), "{error}");
        assert!(error.contains("missing from schemas.json"), "{error}");
    }

    #[test]
    fn from_bundle_rejects_out_of_date_metadata() {
        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/protected")["meta"]["hasAuth"] = json!(false);
        let error = error_of(&bundle);
        assert!(error.contains("out-of-date OpenAPI metadata"), "{error}");
        assert!(error.contains("hasAuth"), "{error}");
    }

    #[test]
    fn from_bundle_rejects_operation_id_mismatch() {
        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/protected")["operation"]["operationId"] =
            json!("other_module::some_handler");
        let error = error_of(&bundle);
        assert!(error.contains("does not match runtime handler"), "{error}");
    }

    #[test]
    fn from_bundle_rejects_missing_status_responses() {
        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/protected")["operation"]["responses"]
            .as_object_mut()
            .unwrap()
            .remove("401");
        let error = error_of(&bundle);
        assert!(error.contains("has no 401 response"), "{error}");

        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/validated")["operation"]["responses"]
            .as_object_mut()
            .unwrap()
            .remove("403");
        let error = error_of(&bundle);
        assert!(error.contains("has no 403 response"), "{error}");

        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/validated")["operation"]["responses"]
            .as_object_mut()
            .unwrap()
            .remove("400");
        let error = error_of(&bundle);
        assert!(error.contains("no 400 response"), "{error}");
    }

    #[test]
    fn from_bundle_enforces_security_semantics() {
        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/protected")["operation"]
            .as_object_mut()
            .unwrap()
            .remove("security");
        let error = error_of(&bundle);
        assert!(
            error.contains("protected route /openapi/protected"),
            "{error}"
        );
        assert!(error.contains("no security requirement"), "{error}");

        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/public")["operation"]["security"] =
            json!([{"bearerAuth": []}]);
        let error = error_of(&bundle);
        assert!(error.contains("public"), "{error}");
        assert!(error.contains("security requirement"), "{error}");

        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/list")["operation"]["security"] = json!([{"bearerAuth": []}]);
        let error = error_of(&bundle);
        assert!(error.contains("unauthenticated route /list"), "{error}");
        assert!(error.contains("security requirement"), "{error}");
    }

    #[test]
    fn from_bundle_rejects_malformed_bundles() {
        assert!(
            OpenApi::from_bundle("{")
                .unwrap_err()
                .to_string()
                .contains("invalid schemas.json")
        );
        assert!(
            OpenApi::from_bundle("[]")
                .unwrap_err()
                .to_string()
                .contains("root must be an object")
        );
        assert!(
            OpenApi::from_bundle("{}")
                .unwrap_err()
                .to_string()
                .contains("no [info] section")
        );

        let mut bundle = runtime_bundle();
        bundle.as_object_mut().unwrap().remove("info");
        assert!(error_of(&bundle).contains("no [info] section"));

        let mut bundle = runtime_bundle();
        bundle.as_object_mut().unwrap().remove("routes");
        assert!(error_of(&bundle).contains("no `routes` array"));

        let mut bundle = runtime_bundle();
        bundle["servers"] = json!("not-an-array");
        assert!(error_of(&bundle).contains("`servers` must be an array"));

        let mut bundle = runtime_bundle();
        let first_route = bundle["routes"].as_array().unwrap()[0].clone();
        bundle["routes"].as_array_mut().unwrap().push(first_route);
        assert!(error_of(&bundle).contains("duplicate route"));

        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/protected")
            .as_object_mut()
            .unwrap()
            .remove("meta");
        assert!(error_of(&bundle).contains("has no runtime metadata"));

        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/protected")
            .as_object_mut()
            .unwrap()
            .remove("operation");
        assert!(error_of(&bundle).contains("has no operation"));

        let mut bundle = runtime_bundle();
        route_mut(&mut bundle, "/openapi/protected")
            .as_object_mut()
            .unwrap()
            .remove("handler");
        assert!(error_of(&bundle).contains("missing string field `handler`"));
    }
}

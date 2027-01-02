use std::fs;
use std::path::Path;
use std::process::Command;

use restaurant_menu::restaurants::get_menu;
use serde_json::{Value, json};
use uad::openapi::OpenApi;

#[test]
fn generated_document_is_valid_openapi_3_1() {
    let schema_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("uad-openapi")
        .join("tests")
        .join("schemas")
        .join("openapi-3.1-schema.json");
    let schema: Value = serde_json::from_str(&fs::read_to_string(schema_path).unwrap()).unwrap();
    let validator = jsonschema::options()
        .offline()
        .build(&schema)
        .expect("OpenAPI 3.1 schema should compile");

    // Ensure the library object containing the route registration is linked
    // into this integration test binary.
    let _ = get_menu;

    let api = OpenApi::from_bundle(uad::openapi::schemas!())
        .expect("runtime registrations should merge with build-time schemas");
    let document: Value = serde_json::from_str(&api.to_json()).unwrap();

    let errors: Vec<String> = validator
        .iter_errors(&document)
        .map(|e| format!("{}: {e}", e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "generated document is not valid OpenAPI 3.1:\n{}\n{}",
        errors.join("\n"),
        serde_json::to_string_pretty(&document).unwrap()
    );

    assert_eq!(document["openapi"], "3.1.0");
    assert_eq!(document["info"]["title"], "Restaurant Menu API");
    assert_eq!(document["servers"][0]["url"], "https://api.example.test");
    assert_eq!(
        document["components"]["securitySchemes"]["bearerAuth"]["scheme"],
        "bearer"
    );

    let operation = &document["paths"]["/restaurants/{restaurant_id}/menu"]["get"];
    assert_eq!(
        operation["operationId"],
        "restaurant_menu::restaurants::get_menu"
    );
    assert_eq!(operation["summary"], "Get a restaurant's full menu.");
    assert_eq!(
        operation["description"],
        "Returns every section and item for the restaurant identified by the path parameter."
    );
    assert_eq!(operation["security"], json!([{"bearerAuth": []}]));
    assert_eq!(operation["tags"], json!(["restaurants"]));
    assert_eq!(document["tags"][0]["name"], "restaurants");

    let parameters = operation["parameters"].as_array().unwrap();
    assert_eq!(parameters.len(), 1);
    assert_eq!(parameters[0]["name"], "restaurant_id");
    assert_eq!(parameters[0]["in"], "path");
    assert_eq!(parameters[0]["required"], true);
    assert_eq!(parameters[0]["schema"], json!({"type": "string"}));

    let success = &operation["responses"]["200"]["content"]["application/json"]["schema"];
    assert_eq!(
        success["$ref"],
        "#/components/schemas/restaurant_menu.models.FullMenuResponse"
    );
    let unauthorized = &operation["responses"]["401"]["content"]["application/problem+json"];
    assert_eq!(
        unauthorized["schema"]["$ref"],
        "#/components/schemas/ProblemDetails"
    );
    assert!(operation["responses"].get("403").is_none());

    let schemas = &document["components"]["schemas"];
    assert!(
        schemas.get("restaurant_menu.models.ProtectedId").is_none(),
        "{document:#}"
    );
    let response = &schemas["restaurant_menu.models.FullMenuResponse"];
    assert_eq!(response["properties"]["restaurantName"]["type"], "string");
    assert_eq!(
        response["properties"]["sections"]["items"]["$ref"],
        "#/components/schemas/restaurant_menu.models.MenuSection"
    );
}

#[test]
fn binary_exports_the_openapi_document_to_a_json_file() {
    let dir = std::env::temp_dir().join(format!(
        "uad-restaurant-menu-openapi-{}",
        std::process::id()
    ));
    let path = dir.join("nested/openapi.json");
    let output = Command::new(env!("CARGO_BIN_EXE_restaurant-menu"))
        .arg(&path)
        .output()
        .expect("restaurant-menu binary should run");
    assert!(
        output.status.success(),
        "binary failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let exported_text = fs::read_to_string(&path).expect("binary should write openapi.json");
    assert!(exported_text.ends_with('\n'));
    let exported: Value = serde_json::from_str(&exported_text).unwrap();
    let expected = OpenApi::from_bundle(uad::openapi::schemas!()).unwrap();
    let expected: Value = serde_json::from_str(&expected.to_json()).unwrap();

    assert_eq!(exported, expected);
    assert_eq!(exported["openapi"], "3.1.0");
    assert_eq!(exported["info"]["title"], "Restaurant Menu API");
    assert!(
        exported["paths"]
            .get("/restaurants/{restaurant_id}/menu")
            .is_some(),
        "{exported}"
    );

    let _ = fs::remove_dir_all(&dir);
}

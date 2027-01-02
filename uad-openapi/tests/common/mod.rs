#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use serde_json::{Map, Value, json};

fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("schemas")
            .join("openapi-3.1-schema.json");
        let schema: Value =
            serde_json::from_str(&fs::read_to_string(&schema_path).unwrap()).unwrap();
        jsonschema::options()
            .offline()
            .build(&schema)
            .unwrap_or_else(|e| panic!("could not load OpenAPI 3.1 schema: {e}"))
    })
}

pub fn openapi_document(bundle: &Value) -> Value {
    let mut doc = Map::new();
    doc.insert("openapi".into(), json!("3.1.0"));
    for key in ["info", "servers", "tags", "components"] {
        if let Some(value) = bundle.get(key) {
            doc.insert(key.into(), value.clone());
        }
    }
    let mut paths: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    for route in bundle["routes"].as_array().unwrap() {
        let path = route["path"].as_str().unwrap().to_string();
        let method = route["method"].as_str().unwrap().to_ascii_lowercase();
        let operation = route["operation"].clone();
        paths.entry(path).or_default().insert(method, operation);
    }
    doc.insert(
        "paths".into(),
        Value::Object(
            paths
                .into_iter()
                .map(|(path, ops)| (path, Value::Object(ops)))
                .collect(),
        ),
    );
    Value::Object(doc)
}

pub fn assert_valid_openapi(document: &Value) {
    let errors: Vec<String> = validator()
        .iter_errors(document)
        .map(|e| {
            let location = e.instance_path().to_string();
            format!("{location}: {e}")
        })
        .collect();
    assert!(
        errors.is_empty(),
        "generated document is not valid OpenAPI 3.1:\n{}\n{}",
        errors.join("\n"),
        serde_json::to_string_pretty(document).unwrap()
    );
}

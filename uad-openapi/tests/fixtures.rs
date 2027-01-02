use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use uad_openapi::{Config, Workspace, build_bundle};

fn fixture_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn fixture_bundle(name: &str) -> Value {
    let dir = fixture_dir(name);
    let config = Config::load(&dir.join("openapi.toml")).unwrap();
    let ws = Workspace::load(&dir, &dir.join("src"), &[]).unwrap();
    build_bundle(&ws, &config).unwrap()
}

fn assert_snapshot(name: &str, value: &Value) {
    let snapshots = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots");
    fs::create_dir_all(&snapshots).unwrap();
    let path = snapshots.join(format!("{name}.json"));
    let mut actual = serde_json::to_string_pretty(value).unwrap();
    actual.push('\n');
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        fs::write(&path, actual).unwrap();
    }
    let expected = fs::read_to_string(&path).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&expected).unwrap(),
        *value,
        "snapshot `{}` differs; rerun with UPDATE_SNAPSHOTS=1 after reviewing",
        path.display()
    );
}

#[test]
fn serde_fixture_matches_snapshot() {
    let bundle = fixture_bundle("serde");
    assert_snapshot("serde", &bundle);
}

#[test]
fn fixture_covers_plain_types_without_derives() {
    let bundle = fixture_bundle("serde");
    let schemas = &bundle["components"]["schemas"];

    let plain = &schemas["serde_demo.hidden_types.PlainResponse"];
    assert_eq!(plain["properties"]["result_code"]["type"], "integer");
    assert_eq!(plain["properties"]["status_text"]["type"], "string");
    assert_eq!(
        plain["properties"]["state"]["$ref"],
        "#/components/schemas/serde_demo.hidden_types.PlainState"
    );
    assert_eq!(
        schemas["serde_demo.hidden_types.PlainState"]["enum"],
        serde_json::json!(["Ready", "Busy"])
    );

    let attributed = &schemas["serde_demo.hidden_types.PlainAttributed"];
    assert_eq!(attributed["properties"]["itemCode"]["type"], "string");
    assert_eq!(attributed["properties"]["label"]["type"], "string");
    assert!(attributed["properties"].get("item_code").is_none());
    assert!(attributed["properties"].get("display_label").is_none());
    assert!(attributed["properties"].get("hidden").is_none());
}

#[test]
fn fixture_covers_rc_unit_result_and_directional_rename_all_fields() {
    let bundle = fixture_bundle("serde");
    let schemas = &bundle["components"]["schemas"];

    let user = &schemas["serde_demo.models.User"];
    assert_eq!(user["properties"]["rc_shared"]["type"], "string");
    assert!(
        user["required"]
            .as_array()
            .unwrap()
            .contains(&Value::String("rc_shared".into())),
        "{user}"
    );

    let response = &schemas["serde_demo.enums.DirectionalFields"];
    let request = &schemas["serde_demo.enums.DirectionalFields.Input"];
    assert_ne!(response, request);
    let changed = |schema: &Value| {
        schema["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|variant| variant["properties"]["kind"]["const"] == "changed")
            .unwrap()
            .clone()
    };
    let response_changed = changed(response);
    assert_eq!(
        response_changed["properties"]["fieldName"]["type"],
        "string"
    );
    assert_eq!(
        response_changed["properties"]["otherField"]["type"],
        "integer"
    );
    assert!(response_changed["properties"].get("field_name").is_none());
    let request_changed = changed(request);
    assert_eq!(
        request_changed["properties"]["field_name"]["type"],
        "string"
    );
    assert_eq!(
        request_changed["properties"]["other_field"]["type"],
        "integer"
    );
    assert!(request_changed["properties"].get("fieldName").is_none());

    let route = |method: &str, path: &str| {
        bundle["routes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|route| route["method"] == method && route["path"] == path)
            .unwrap_or_else(|| panic!("missing route {method} {path}"))
            .clone()
    };

    let directional = route("POST", "/api/v1/directional-fields");
    assert_eq!(
        directional["operation"]["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/serde_demo.enums.DirectionalFields.Input"
    );
    assert_eq!(
        directional["operation"]["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/serde_demo.enums.DirectionalFields"
    );

    let empty = route("DELETE", "/api/v1/empty");
    let success = &empty["operation"]["responses"]["200"];
    assert_eq!(success["description"], "OK");
    assert!(success.get("content").is_none(), "{empty:#}");
}

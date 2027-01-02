mod common;

use std::fs;
use std::path::Path;

use common::{assert_valid_openapi, openapi_document};
use serde_json::Value;
use uad_openapi::{Config, Workspace, build_bundle};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn bundle(src: &str, config: &str) -> Value {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(dir.path(), "src/lib.rs", src);
    let ws = Workspace::load(dir.path(), &dir.path().join("src"), &[]).unwrap();
    let cfg = Config::parse(config).unwrap();
    let out = build_bundle(&ws, &cfg).unwrap();
    assert_valid_openapi(&openapi_document(&out));
    out
}

const SECURITY: &str = r#"
[security_schemes.bearerAuth]
type = "http"
scheme = "bearer"

[[security]]
bearerAuth = []
"#;

#[test]
fn generates_struct_query_path_body_and_validation() {
    let src = r#"
use std::collections::HashMap;

pub struct ProtectedId(pub String);

#[derive(serde::Serialize, serde::Deserialize, uad::Validate)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    #[serde(rename = "displayName")]
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    pub tags: Vec<String>,
    #[serde(skip)]
    pub internal: bool,
    pub scores: HashMap<String, i32>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(serde::Deserialize, uad::Validate)]
pub struct Search {
    #[validate(required, max_length = 20)]
    pub q: String,
    #[serde(default)]
    #[validate(range(min = 1, max = 50))]
    pub limit: u32,
    pub offset: Option<u32>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct CreateUser {
    #[validate(required, max_length = 30)]
    pub name: String,
}

#[get("/users/{id}")]
#[authorize]
pub async fn get_user(
    #[path] id: ProtectedId,
    #[query] search: Search,
) -> ApiResult<User> {
    todo!()
}

#[post("/users")]
#[authorize(Permission::UserWrite)]
pub async fn create_user(#[body] #[validate] body: CreateUser) -> ApiResult<Json<User>> {
    todo!()
}
"#;
    let cfg = format!(
        r#"
[info]
title = "Demo"
version = "1.0.0"

{}

[types."crate::ProtectedId"]
type = "string"
format = "uuid"
"#,
        SECURITY
    );
    let out = bundle(src, &cfg);
    let schemas = &out["components"]["schemas"];
    assert!(schemas.get("demo.ProtectedId").is_none(), "{out:#}");
    let user = &schemas["demo.User"];
    assert_eq!(user["properties"]["displayName"]["type"], "string");
    assert!(user["properties"].get("internal").is_none());
    let required = user["required"].as_array().unwrap();
    assert!(required.contains(&Value::String("id".into())));
    assert!(!required.contains(&Value::String("nickname".into())));
    assert!(user["properties"].get("scores").is_some());

    let routes = out["routes"].as_array().unwrap();
    assert_eq!(routes.len(), 2, "{out:#}");
    let get = &routes.iter().find(|r| r["method"] == "GET").unwrap()["operation"].clone();
    assert_eq!(
        routes.iter().find(|r| r["method"] == "GET").unwrap()["path"],
        "/users/{id}"
    );
    assert_eq!(get["parameters"][0]["name"], "id");
    assert_eq!(
        get["parameters"][0]["schema"],
        serde_json::json!({"type": "string", "format": "uuid"})
    );
    let q = get["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "q")
        .unwrap();
    assert_eq!(q["required"], true);
    assert_eq!(q["schema"]["maxLength"], 20);
    assert_eq!(q["schema"]["minLength"], 1);
    let limit = get["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "limit")
        .unwrap();
    assert_eq!(limit["required"], false);
    assert_eq!(limit["schema"]["minimum"], 1);
    assert_eq!(limit["schema"]["maximum"], 50);
    assert!(get["responses"]["401"].is_object());
    assert!(get["responses"].get("403").is_none());
    assert_eq!(get["security"][0]["bearerAuth"], serde_json::json!([]));

    let post = &routes.iter().find(|r| r["method"] == "POST").unwrap()["operation"].clone();
    assert_eq!(post["requestBody"]["required"], true);
    assert!(post["responses"]["400"].is_object());
    assert!(post["responses"]["401"].is_object());
    assert!(post["responses"]["403"].is_object());
    assert_eq!(
        post["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/demo.User"
    );
}

#[test]
fn rejects_unresolved_types_with_file_and_line() {
    let src = r#"
use uad::ApiResult;

#[get("/x")]
#[public]
async fn x(#[body] body: MissingThing) -> ApiResult<u32> {
    todo!()
}
"#;
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(dir.path(), "src/lib.rs", src);
    let ws = Workspace::load(dir.path(), &dir.path().join("src"), &[]).unwrap();
    let cfg = Config::parse("[info]\ntitle = \"Demo\"\nversion = \"1\"\n").unwrap();
    let err = build_bundle(&ws, &cfg).unwrap_err().to_string();
    assert!(err.contains("lib.rs:6"), "{err}");
    assert!(err.contains("MissingThing"), "{err}");
}

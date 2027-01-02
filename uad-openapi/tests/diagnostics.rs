mod common;

use std::fs;
use std::path::Path;

use common::{assert_valid_openapi, openapi_document};
use serde_json::Value;
use uad_openapi::{Config, Workspace, build_bundle};

const INFO: &str = "[info]\ntitle = \"Demo\"\nversion = \"1.0.0\"\n";

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        );
        for (rel, text) in files {
            write(dir.path(), rel, text);
        }
        Self { dir }
    }

    fn build(&self, config: &str) -> Result<Value, String> {
        let ws = Workspace::load(self.dir.path(), &self.dir.path().join("src"), &[])
            .map_err(|e| e.to_string())?;
        let cfg = Config::parse(config).map_err(|e| e.to_string())?;
        let bundle = build_bundle(&ws, &cfg).map_err(|e| e.to_string())?;
        assert_valid_openapi(&openapi_document(&bundle));
        Ok(bundle)
    }

    fn ok(&self, config: &str) -> Value {
        self.build(config)
            .unwrap_or_else(|e| panic!("expected bundle to build, got: {e}"))
    }
}

fn simple_error(src: &str, config: &str) -> String {
    Project::new(&[("src/lib.rs", src)])
        .build(config)
        .expect_err("expected bundle generation to fail")
}

fn assert_located(err: &str, needle: &str) {
    assert!(
        err.contains("lib.rs:"),
        "error should include file:line: {err}"
    );
    assert!(
        err.contains(needle),
        "error should contain `{needle}`: {err}"
    );
}

#[test]
fn scans_external_modules_imports_reexports_aliases_and_extra_crates() {
    let extra = tempfile::tempdir().unwrap();
    write(
        extra.path(),
        "Cargo.toml",
        "[package]\nname = \"shared-types\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(
        extra.path(),
        "src/lib.rs",
        r#"
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct SharedThing {
    pub value: String,
}
"#,
    );
    let app = Project::new(&[
        (
            "src/lib.rs",
            r#"
pub mod api;
#[path = "custom.rs"]
pub mod custom;
pub mod models;

pub use models::User as PublicUser;
"#,
        ),
        (
            "src/models.rs",
            r#"
use serde::{Deserialize, Serialize};

pub type UserId = uuid::Uuid;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: UserId,
    pub display_name: String,
}

#[derive(Deserialize)]
pub struct Filter {
    pub q: Option<String>,
}
"#,
        ),
        (
            "src/custom.rs",
            r#"
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct CustomThing {
    pub flag: bool,
}
"#,
        ),
        (
            "src/api.rs",
            r#"
use serde::{Deserialize, Serialize};
use shared_types::SharedThing;
use uad::{ApiResult, Json};

use crate::custom::CustomThing;
use crate::models::*;
use crate::PublicUser;

#[derive(Serialize, Deserialize)]
pub struct Wrapper {
    pub user: PublicUser,
    pub custom: CustomThing,
    pub shared: SharedThing,
}

#[get("/users/{id}")]
#[authorize]
pub async fn get_user(
    #[path] id: UserId,
    #[query] filter: Filter,
) -> ApiResult<PublicUser> {
    todo!()
}

#[post("/wrap")]
#[public]
pub async fn wrap(#[body] body: Wrapper) -> ApiResult<Json<Wrapper>> {
    todo!()
}
"#,
        ),
    ]);
    let ws = Workspace::load(
        app.dir.path(),
        &app.dir.path().join("src"),
        &[extra.path().to_path_buf()],
    )
    .unwrap();
    let cfg = Config::parse(&format!(
        r#"{INFO}
[security_schemes.bearerAuth]
type = "http"
scheme = "bearer"

[[security]]
bearerAuth = []
"#
    ))
    .unwrap();
    let out = build_bundle(&ws, &cfg).unwrap();
    assert_valid_openapi(&openapi_document(&out));

    let schemas = &out["components"]["schemas"];
    assert!(schemas.get("demo.models.User").is_some(), "{out:#}");
    assert!(schemas.get("demo.api.Wrapper").is_some(), "{out:#}");
    assert!(schemas.get("demo.custom.CustomThing").is_some(), "{out:#}");
    assert!(schemas.get("shared_types.SharedThing").is_some(), "{out:#}");
    assert_eq!(
        schemas["demo.models.User"]["properties"]["id"]["format"],
        "uuid"
    );

    let routes = out["routes"].as_array().unwrap();
    assert_eq!(routes.len(), 2, "{out:#}");
    let get = routes
        .iter()
        .find(|r| r["method"] == "GET")
        .expect("GET route");
    assert_eq!(get["modulePath"], "demo::api");
    let operation = &get["operation"];
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/demo.models.User"
    );
    let params = operation["parameters"].as_array().unwrap();
    let id = params.iter().find(|p| p["name"] == "id").unwrap();
    assert_eq!(id["schema"]["format"], "uuid");
    let q = params.iter().find(|p| p["name"] == "q").unwrap();
    assert_eq!(q["required"], false);
    assert_eq!(q["schema"]["type"], "string");

    let post = routes
        .iter()
        .find(|r| r["method"] == "POST")
        .expect("POST route");
    assert_eq!(
        post["operation"]["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/demo.api.Wrapper"
    );
    assert_eq!(
        schemas["demo.api.Wrapper"]["properties"]["user"]["$ref"],
        "#/components/schemas/demo.models.User"
    );
}

#[test]
fn type_alias_expands_inline_without_a_component() {
    let project = Project::new(&[(
        "src/lib.rs",
        r#"
pub type UserId = uuid::Uuid;

#[get("/users/{id}")]
#[public]
async fn get_user(#[path] id: UserId) -> &'static str {
    "ok"
}
"#,
    )]);
    let out = project.ok(INFO);
    let route = &out["routes"][0]["operation"];
    assert_eq!(route["parameters"][0]["schema"]["format"], "uuid");
    assert!(
        out["components"]["schemas"].get("demo.UserId").is_none(),
        "{out:#}"
    );
}

#[test]
fn qualified_route_and_controller_attributes_are_scanned() {
    let project = Project::new(&[(
        "src/lib.rs",
        r#"
use uad::{ApiResult, Json};

#[uad::controller("/api/v1")]
#[uad::authorize]
pub mod items {
    use super::*;

    /// List items.
    ///
    /// Returns all visible items.
    #[uad::get("/items")]
    pub async fn list() -> ApiResult<Json<String>> {
        todo!()
    }

    #[uad::get("/public")]
    #[uad::public]
    #[uad::middleware(logging)]
    pub async fn public_item() -> &'static str {
        "public"
    }
}
"#,
    )]);
    let out = project.ok(&format!(
        r#"{INFO}
[security_schemes.bearerAuth]
type = "http"
scheme = "bearer"

[[security]]
bearerAuth = []
"#
    ));
    let routes = out["routes"].as_array().unwrap();
    assert_eq!(routes.len(), 2, "{out:#}");
    let list = routes
        .iter()
        .find(|r| r["path"] == "/api/v1/items")
        .unwrap();
    assert_eq!(list["operation"]["summary"], "List items.");
    assert_eq!(
        list["operation"]["description"],
        "Returns all visible items."
    );
    assert_eq!(
        list["operation"]["security"][0]["bearerAuth"],
        serde_json::json!([])
    );
    assert!(list["operation"]["responses"].get("401").is_some());
    assert!(list["operation"]["responses"].get("403").is_none());

    let public = routes
        .iter()
        .find(|r| r["path"] == "/api/v1/public")
        .unwrap();
    assert!(public["operation"].get("security").is_none());
}

#[test]
fn cfg_gated_handlers_are_allowed_when_cfg_differs_and_rejected_when_they_conflict() {
    let src = r#"
#[cfg(unix)]
#[get("/x")]
#[public]
async fn first() -> &'static str { "first" }

#[cfg(windows)]
#[get("/x")]
#[public]
async fn second() -> &'static str { "second" }
"#;
    let out = Project::new(&[("src/lib.rs", src)]).ok(INFO);
    assert_eq!(out["routes"].as_array().unwrap().len(), 2);

    let same_cfg = r#"
#[cfg(unix)]
#[get("/x")]
#[public]
async fn first() -> &'static str { "first" }

#[cfg(unix)]
#[get("/x")]
#[public]
async fn second() -> &'static str { "second" }
"#;
    let err = simple_error(same_cfg, INFO);
    assert_located(&err, "duplicate scanned route `GET /x`");

    let unconditional = r#"
#[get("/x")]
#[public]
async fn first() -> &'static str { "first" }

#[cfg(unix)]
#[get("/x")]
#[public]
async fn second() -> &'static str { "second" }
"#;
    let err = simple_error(unconditional, INFO);
    assert_located(&err, "duplicate scanned route `GET /x`");

    let placeholder_conflict = r#"
#[get("/x/{id}")]
#[public]
async fn first(#[path] id: uuid::Uuid) -> &'static str { "first" }

#[get("/x/{name}")]
#[public]
async fn second(#[path] name: uuid::Uuid) -> &'static str { "second" }
"#;
    let err = simple_error(placeholder_conflict, INFO);
    assert_located(&err, "duplicate scanned route `GET /x/{name}`");
}

#[test]
fn rejects_cfg_attr_routes() {
    let err = simple_error(
        r#"
#[cfg_attr(unix, get("/x"))]
#[public]
async fn handler() -> &'static str { "x" }
"#,
        INFO,
    );
    assert_located(&err, "#[cfg_attr] carrying a route macro is unsupported");

    let err = simple_error(
        r#"
#[cfg_attr(all(), cfg_attr(all(), post("/x")))]
#[public]
async fn handler() -> &'static str { "x" }
"#,
        INFO,
    );
    assert_located(&err, "#[cfg_attr] carrying a route macro is unsupported");
}

#[test]
fn rejects_invalid_route_macro_combinations() {
    let cases: &[(&str, &str)] = &[
        (
            r#"
#[get("/a")]
#[post("/b")]
#[public]
async fn handler() -> &'static str { "x" }
"#,
            "has more than one route macro",
        ),
        (
            r#"
#[get(123)]
#[public]
async fn handler() -> &'static str { "x" }
"#,
            "route macro expects a string literal path",
        ),
        (
            r#"
#[get("/a")]
#[public]
async fn handler(&self) -> &'static str { "x" }
"#,
            "a route handler cannot have a receiver",
        ),
        (
            r#"
#[get("/a")]
#[public]
async fn handler(#[query] #[path] value: uuid::Uuid) -> &'static str { "x" }
"#,
            "a parameter can carry at most one of",
        ),
        (
            r#"
#[get("/a")]
#[public]
async fn handler(#[query(foo)] value: uuid::Uuid) -> &'static str { "x" }
"#,
            "#[query] takes no arguments",
        ),
        (
            r#"
#[get("/a")]
#[public]
async fn handler(#[validate] value: String) -> &'static str { "x" }
"#,
            "#[validate] requires a binding marker",
        ),
        (
            r#"
#[get("/a")]
#[public]
async fn handler(#[path] (a, b): (uuid::Uuid, uuid::Uuid)) -> &'static str { "x" }
"#,
            "#[path] requires a simple binding",
        ),
        (
            r#"
#[get("/a")]
#[authorize]
#[public]
async fn handler() -> &'static str { "x" }
"#,
            "#[public] routes cannot use #[authorize]",
        ),
        (
            r#"
#[get("/a")]
#[middleware(auth)]
#[public]
async fn handler() -> &'static str { "x" }
"#,
            "#[public] routes cannot use #[middleware(auth)]",
        ),
        (
            r#"
#[get("/a")]
#[skip_authorize]
async fn handler() -> &'static str { "x" }
"#,
            "#[skip_authorize] only opts out of controller-level permissions",
        ),
        (
            r#"
use axum::Extension;

#[get("/a")]
async fn handler(Extension(user): Extension<CurrentUser>) -> &'static str { "x" }
"#,
            "handler extracts CurrentUser (or uses #[auth]) but has no",
        ),
        (
            r#"
#[get("/a")]
#[public]
async fn handler(#[body] a: String, #[body] b: String) -> &'static str { "x" }
"#,
            "a handler can have at most one #[body] parameter",
        ),
        (
            r#"
#[get("/a")]
#[public(foo)]
async fn handler() -> &'static str { "x" }
"#,
            "#[public] takes no arguments",
        ),
        (
            r#"
#[get("/a")]
#[public]
async fn handler(#[validate] #[validate] body: String) -> &'static str { "x" }
"#,
            "a parameter can carry at most one #[validate]",
        ),
    ];
    for (src, expected) in cases {
        let err = simple_error(src, INFO);
        assert_located(&err, expected);
    }
}

#[test]
fn rejects_unsupported_serde_forms() {
    let cases: &[(&str, &str)] = &[
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
pub struct S {
    #[serde(with = "custom")]
    pub value: String,
}

#[get("/s")]
#[public]
async fn s() -> uad::ApiResult<S> { todo!() }
"#,
            "unsupported serde field attribute `with`",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
#[serde(from = "Raw")]
pub struct S {
    pub value: String,
}

#[get("/s")]
#[public]
async fn s() -> uad::ApiResult<S> { todo!() }
"#,
            "unsupported serde container attribute `from`",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
pub struct S {
    #[serde(untagged)]
    pub value: String,
}

#[get("/s")]
#[public]
async fn s() -> uad::ApiResult<S> { todo!() }
"#,
            "unsupported serde field attribute",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
pub struct S {
    #[serde::rename = "value"]
    pub value: String,
}

#[get("/s")]
#[public]
async fn s() -> uad::ApiResult<S> { todo!() }
"#,
            "unsupported qualified serde attribute",
        ),
    ];
    for (src, expected) in cases {
        let err = simple_error(src, INFO);
        assert_located(&err, expected);
    }

    let marker_err = simple_error(cases[0].0, INFO);
    assert!(marker_err.contains("lib.rs:6"), "{marker_err}");
    assert!(marker_err.contains("[types.\"crate::S\"]"), "{marker_err}");
    let container_err = simple_error(cases[1].0, INFO);
    assert!(container_err.contains("lib.rs:5"), "{container_err}");
    assert!(
        container_err.contains("[types.\"crate::S\"]"),
        "{container_err}"
    );

    let marked = Project::new(&[("src/lib.rs", cases[1].0)]);
    let out = marked.ok(&format!(
        r#"{INFO}
[types."crate::S"]
type = "string"
"#
    ));
    assert_eq!(out["components"]["schemas"]["demo.S"]["type"], "string");
    assert!(
        out["components"]["schemas"].get("demo.S.Input").is_none(),
        "{out:#}"
    );

    let err = simple_error(
        r#"
use serde::Serialize;

#[derive(Serialize)]
#[serde(tag = "kind")]
pub struct S {
    pub value: String,
}

#[get("/s")]
#[public]
async fn s() -> uad::ApiResult<S> { todo!() }
"#,
        INFO,
    );
    assert_located(&err, "serde `tag`, `content` and `untagged` are enum-only");
}

#[test]
fn plain_types_without_derives_use_rust_names_and_apply_serde_attributes() {
    let project = Project::new(&[
        (
            "src/lib.rs",
            r#"
mod nested;

use crate::nested::{PlainRequest, PlainResponse};

#[post("/plain")]
#[public]
async fn plain(#[body] body: PlainRequest) -> uad::ApiResult<PlainResponse> {
    todo!()
}
"#,
        ),
        (
            "src/nested.rs",
            r#"
pub struct PlainRequest {
    pub item_count: u32,
    pub display_name: String,
}

pub struct PlainResponse {
    pub response_id: uuid::Uuid,
    pub state: PlainState,
}

pub enum PlainState {
    Ready,
    Busy,
}

#[serde(rename_all = "camelCase")]
pub struct AttributedWithoutDerive {
    pub item_code: String,
    #[serde(rename = "label")]
    pub display_label: String,
    #[serde(skip)]
    pub hidden: bool,
}

#[get("/attributed")]
#[public]
async fn attributed() -> uad::ApiResult<AttributedWithoutDerive> {
    todo!()
}
"#,
        ),
    ]);
    let out = project.ok(INFO);
    let schemas = &out["components"]["schemas"];

    let request = &schemas["demo.nested.PlainRequest"];
    assert_eq!(request["properties"]["item_count"]["type"], "integer");
    assert_eq!(request["properties"]["display_name"]["type"], "string");
    assert!(request["properties"].get("itemCount").is_none());

    let response = &schemas["demo.nested.PlainResponse"];
    assert_eq!(response["properties"]["response_id"]["type"], "string");
    assert_eq!(
        response["properties"]["state"]["$ref"],
        "#/components/schemas/demo.nested.PlainState"
    );
    assert_eq!(
        schemas["demo.nested.PlainState"]["enum"],
        serde_json::json!(["Ready", "Busy"])
    );

    let attributed = &schemas["demo.nested.AttributedWithoutDerive"];
    assert_eq!(attributed["properties"]["itemCode"]["type"], "string");
    assert_eq!(attributed["properties"]["label"]["type"], "string");
    assert!(attributed["properties"].get("display_label").is_none());
    assert!(attributed["properties"].get("hidden").is_none());

    let routes = out["routes"].as_array().unwrap();
    let plain = &routes.iter().find(|r| r["path"] == "/plain").unwrap()["operation"];
    assert_eq!(
        plain["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/demo.nested.PlainRequest"
    );
    assert_eq!(
        plain["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/demo.nested.PlainResponse"
    );
    let attributed_route =
        &routes.iter().find(|r| r["path"] == "/attributed").unwrap()["operation"];
    assert_eq!(
        attributed_route["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/demo.nested.AttributedWithoutDerive"
    );
}

#[test]
fn rejects_invalid_validate_rules() {
    let cases: &[(&str, &str)] = &[
        (
            r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct S {
    #[validate(max_length = 5)]
    pub value: u32,
}

#[post("/s")]
#[public]
async fn s(#[body] body: S) -> &'static str { "x" }
"#,
            "validate `max_length` requires String or Vec",
        ),
        (
            r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct S {
    #[validate(range(min = 1, max = 5))]
    pub value: String,
}

#[post("/s")]
#[public]
async fn s(#[body] body: S) -> &'static str { "x" }
"#,
            "validate `range` is only representable in OpenAPI for numeric types",
        ),
        (
            r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct S {
    #[validate(max_length = 5)]
    pub value: Option<String>,
}

#[post("/s")]
#[public]
async fn s(#[body] body: S) -> &'static str { "x" }
"#,
            "validate `max_length`/`range` are not supported on `Option<String>`",
        ),
        (
            r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct S {
    #[validate(required)]
    pub value: u32,
}

#[post("/s")]
#[public]
async fn s(#[body] body: S) -> &'static str { "x" }
"#,
            "validate `required` is only supported on String, Vec, or Option<T>",
        ),
        (
            r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct S {
    #[validate(range(min = 10, max = 1))]
    pub value: u32,
}

#[post("/s")]
#[public]
async fn s(#[body] body: S) -> &'static str { "x" }
"#,
            "`range` min must be less than or equal to max",
        ),
        (
            r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct S {
    #[validate(unknown_rule)]
    pub value: String,
}

#[post("/s")]
#[public]
async fn s(#[body] body: S) -> &'static str { "x" }
"#,
            "unknown validate rule",
        ),
    ];
    for (src, expected) in cases {
        let err = simple_error(src, INFO);
        assert_located(&err, expected);
    }
}

#[test]
fn manual_serde_newtypes_require_overrides() {
    let src = r#"
pub struct ProtectedId(pub String);

impl<'de> serde::Deserialize<'de> for ProtectedId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        String::deserialize(deserializer).map(ProtectedId)
    }
}

#[get("/items/{id}")]
#[public]
async fn get_item(#[path] id: ProtectedId) -> &'static str {
    "ok"
}
"#;
    let project = Project::new(&[("src/lib.rs", src)]);
    let err = project.build(INFO).unwrap_err();
    assert_located(&err, "hand-written `Deserialize` implementation");
    assert!(err.contains("lib.rs:4"), "{err}");
    assert!(err.contains("[types.\"crate::ProtectedId\"]"), "{err}");

    let out = project.ok(&format!(
        r#"{INFO}
[types."crate::ProtectedId"]
type = "string"
format = "uuid"
"#
    ));
    let route = &out["routes"][0]["operation"];
    assert_eq!(
        route["parameters"][0]["schema"],
        serde_json::json!({"type": "string", "format": "uuid"})
    );
    assert!(
        out["components"]["schemas"]
            .get("demo.ProtectedId")
            .is_none(),
        "{out:#}"
    );

    let serialize_src = r#"
use serde::Serialize;

pub struct Token(pub String);

impl Serialize for Token {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

#[get("/tokens/{id}")]
#[public]
async fn get_token(#[path] id: Token) -> &'static str {
    "ok"
}
"#;
    let serialize_project = Project::new(&[("src/lib.rs", serialize_src)]);
    let err = serialize_project.build(INFO).unwrap_err();
    assert_located(&err, "hand-written `Serialize` implementation");
    assert!(err.contains("lib.rs:6"), "{err}");
    assert!(err.contains("[types.\"crate::Token\"]"), "{err}");
    let out = serialize_project.ok(&format!(
        r#"{INFO}
[types."crate::Token"]
type = "string"
"#
    ));
    assert_eq!(
        out["routes"][0]["operation"]["parameters"][0]["schema"],
        serde_json::json!({"type": "string"})
    );

    let extra = tempfile::tempdir().unwrap();
    write(
        extra.path(),
        "Cargo.toml",
        "[package]\nname = \"shared-types\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(
        extra.path(),
        "src/lib.rs",
        r#"
pub struct SharedId(pub String);

impl serde::Deserialize<'_> for SharedId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'_>,
    {
        String::deserialize(deserializer).map(SharedId)
    }
}
"#,
    );
    let external_newtype = Project::new(&[(
        "src/lib.rs",
        r#"
#[get("/shared/{id}")]
#[public]
async fn shared(#[path] id: shared_types::SharedId) -> &'static str {
    "ok"
}
"#,
    )]);
    let ws = Workspace::load(
        external_newtype.dir.path(),
        &external_newtype.dir.path().join("src"),
        &[extra.path().to_path_buf()],
    )
    .unwrap();
    let cfg = Config::parse(INFO).unwrap();
    let err = build_bundle(&ws, &cfg).unwrap_err().to_string();
    assert!(
        err.contains("src/lib.rs:4") || err.contains("src\\lib.rs:4"),
        "{err}"
    );
    assert!(
        err.contains("hand-written `Deserialize` implementation"),
        "{err}"
    );
    assert!(err.contains("[types.\"shared_types::SharedId\"]"), "{err}");
    let cfg = Config::parse(&format!(
        r#"{INFO}
[types."shared_types::SharedId"]
type = "string"
format = "uuid"
"#
    ))
    .unwrap();
    let out = build_bundle(&ws, &cfg).unwrap();
    assert_valid_openapi(&openapi_document(&out));
    assert_eq!(
        out["routes"][0]["operation"]["parameters"][0]["schema"],
        serde_json::json!({"type": "string", "format": "uuid"})
    );

    let external = Project::new(&[(
        "src/lib.rs",
        r#"
#[get("/x/{id}")]
#[public]
async fn x(#[path] id: external_crate::Id) -> &'static str {
    "ok"
}
"#,
    )]);
    let err = external.build(INFO).unwrap_err();
    assert_located(&err, "unresolved type `external_crate :: Id`");
    let out = external.ok(&format!(
        r#"{INFO}
[types."external_crate::Id"]
type = "string"
"#
    ));
    assert_eq!(
        out["components"]["schemas"]["external_crate.Id"]["type"],
        "string"
    );
}

#[test]
fn newtype_manual_conversion_markers_require_overrides() {
    for attribute in ["from", "try_from", "into"] {
        let src = format!(
            r#"
#[serde({attribute} = "Raw")]
pub struct Id(pub String);

#[get("/x/{{id}}")]
#[public]
async fn x(#[path] id: Id) -> &'static str {{
    "ok"
}}
"#
        );
        let project = Project::new(&[("src/lib.rs", &src)]);
        let err = project.build(INFO).unwrap_err();
        assert_located(
            &err,
            &format!("manual serde `{attribute}` conversion attribute"),
        );
        assert!(err.contains("lib.rs:2"), "{err}");
        assert!(err.contains("[types.\"crate::Id\"]"), "{err}");

        let out = project.ok(&format!(
            r#"{INFO}
[types."crate::Id"]
type = "string"
format = "uuid"
"#
        ));
        assert_eq!(
            out["routes"][0]["operation"]["parameters"][0]["schema"],
            serde_json::json!({"type": "string", "format": "uuid"})
        );
    }

    for attribute in ["with", "serialize_with", "deserialize_with"] {
        let src = format!(
            r#"
pub struct Id(#[serde({attribute} = "wire")] pub String);

#[get("/x/{{id}}")]
#[public]
async fn x(#[path] id: Id) -> &'static str {{
    "ok"
}}
"#
        );
        let project = Project::new(&[("src/lib.rs", &src)]);
        let err = project.build(INFO).unwrap_err();
        assert_located(&err, &format!("manual serde field attribute `{attribute}`"));
        assert!(err.contains("lib.rs:2"), "{err}");
        assert!(err.contains("[types.\"crate::Id\"]"), "{err}");

        let out = project.ok(&format!(
            r#"{INFO}
[types."crate::Id"]
type = "string"
format = "uuid"
"#
        ));
        assert_eq!(
            out["routes"][0]["operation"]["parameters"][0]["schema"],
            serde_json::json!({"type": "string", "format": "uuid"})
        );
    }
}

#[test]
fn newtype_flatten_and_transparent_markers_are_resolved_consistently() {
    let flattened = Project::new(&[(
        "src/lib.rs",
        r#"
pub struct Inner {
    pub a: String,
}

pub struct Wrapped(pub Inner);

pub struct Outer {
    #[serde(flatten)]
    pub inner: Wrapped,
}

#[post("/outer")]
#[public]
async fn outer(#[body] body: Outer) -> uad::ApiResult<Outer> {
    todo!()
}
"#,
    )]);
    let out = flattened.ok(INFO);
    assert_valid_openapi(&openapi_document(&out));
    let schemas = &out["components"]["schemas"];
    assert_eq!(
        schemas["demo.Outer"]["properties"]["a"],
        serde_json::json!({"type": "string"})
    );
    assert!(schemas.get("demo.Wrapped").is_none(), "{out:#}");
    assert!(schemas.get("demo.Inner").is_none(), "{out:#}");

    let manually_deserialized = Project::new(&[(
        "src/lib.rs",
        r#"
pub struct Inner {
    pub a: String,
}

pub struct Wrapped(pub Inner);

impl<'de> serde::Deserialize<'de> for Wrapped {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Inner::deserialize(deserializer).map(Wrapped)
    }
}

pub struct Outer {
    #[serde(flatten)]
    pub inner: Wrapped,
}

#[post("/outer")]
#[public]
async fn outer(#[body] body: Outer) -> uad::ApiResult<Outer> {
    todo!()
}
"#,
    )]);
    let err = manually_deserialized.build(INFO).unwrap_err();
    assert_located(&err, "hand-written `Deserialize` implementation");
    assert!(err.contains("lib.rs:8"), "{err}");
    assert!(err.contains("[types.\"crate::Wrapped\"]"), "{err}");

    let transparent_marker = Project::new(&[(
        "src/lib.rs",
        r#"
#[serde(transparent)]
pub struct Id {
    pub value: String,
    #[serde(skip, with = "wire")]
    pub hidden: String,
}

#[get("/ids/{id}")]
#[public]
async fn get_id(#[path] id: Id) -> &'static str {
    "ok"
}
"#,
    )]);
    let err = transparent_marker.build(INFO).unwrap_err();
    assert_located(&err, "manual serde field attribute `with`");
    assert!(err.contains("lib.rs:5"), "{err}");
    assert!(err.contains("[types.\"crate::Id\"]"), "{err}");
    let out = transparent_marker.ok(&format!(
        r#"{INFO}
[types."crate::Id"]
type = "string"
format = "uuid"
"#
    ));
    assert_eq!(
        out["routes"][0]["operation"]["parameters"][0]["schema"],
        serde_json::json!({"type": "string", "format": "uuid"})
    );
}

#[test]
fn newtypes_unwrap_in_path_query_body_and_response_positions() {
    let project = Project::new(&[(
        "src/lib.rs",
        r#"
pub struct PrivateId(String);

pub struct ProtectedId(pub PrivateId);

#[serde(transparent)]
pub struct TransparentId {
    pub value: ProtectedId,
}

pub type AliasId = ProtectedId;

pub struct Wrapper<T>(pub T);

#[derive(serde::Serialize, serde::Deserialize)]
pub struct DerivedId(pub String);

pub struct NamedBox {
    pub value: String,
}

pub struct Search {
    pub id: PrivateId,
    pub boxed: NamedBox,
}

pub struct Payload {
    pub id: AliasId,
    pub wrapped: TransparentId,
    pub boxed: NamedBox,
}

#[get("/items/{id}")]
#[public]
async fn get_item(
    #[path] id: Wrapper<Wrapper<ProtectedId>>,
    #[query] search: Search,
) -> uad::ApiResult<NamedBox> {
    todo!()
}

#[post("/items/{id}")]
#[public]
async fn create_item(
    #[path] id: TransparentId,
    #[body] body: Payload,
) -> uad::ApiResult<Payload> {
    todo!()
}

#[post("/raw/{id}")]
#[public]
async fn raw(
    #[path] id: ProtectedId,
    #[body] body: AliasId,
) -> uad::ApiResult<ProtectedId> {
    todo!()
}

#[get("/derived/{id}")]
#[public]
async fn derived(#[path] id: DerivedId) -> uad::ApiResult<DerivedId> {
    todo!()
}
"#,
    )]);
    let out = project.ok(INFO);
    let schemas = &out["components"]["schemas"];
    for name in [
        "demo.PrivateId",
        "demo.ProtectedId",
        "demo.TransparentId",
        "demo.AliasId",
        "demo.DerivedId",
    ] {
        assert!(
            schemas.get(name).is_none(),
            "unexpected component {name}: {out:#}"
        );
    }
    assert_eq!(schemas["demo.NamedBox"]["type"], "object", "{out:#}");

    let route = |method: &str, path: &str| {
        out["routes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|route| route["method"] == method && route["path"] == path)
            .unwrap_or_else(|| panic!("missing route {method} {path}"))
            .clone()
    };
    let parameter = |operation: &Value, name: &str| {
        operation["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|parameter| parameter["name"] == name)
            .unwrap_or_else(|| panic!("missing parameter {name}: {operation:#}"))
            .clone()
    };

    let get = route("GET", "/items/{id}");
    let path_id = parameter(&get["operation"], "id");
    assert_eq!(path_id["in"], "path");
    assert_eq!(path_id["schema"], serde_json::json!({"type": "string"}));
    // Query parameters are named separately from the path parameter.
    let query_id = get["operation"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "id" && p["in"] == "query")
        .unwrap();
    assert_eq!(query_id["schema"], serde_json::json!({"type": "string"}));
    let boxed = parameter(&get["operation"], "boxed");
    assert_eq!(boxed["in"], "query");
    assert_eq!(
        boxed["schema"]["$ref"],
        "#/components/schemas/demo.NamedBox"
    );

    let create = route("POST", "/items/{id}");
    assert_eq!(
        parameter(&create["operation"], "id")["schema"],
        serde_json::json!({"type": "string"})
    );
    assert_eq!(
        create["operation"]["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/demo.Payload"
    );
    assert_eq!(
        create["operation"]["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/demo.Payload"
    );
    let payload = &schemas["demo.Payload"]["properties"];
    assert_eq!(payload["id"], serde_json::json!({"type": "string"}));
    assert_eq!(payload["wrapped"], serde_json::json!({"type": "string"}));
    assert_eq!(
        payload["boxed"]["$ref"],
        "#/components/schemas/demo.NamedBox"
    );

    let raw = route("POST", "/raw/{id}");
    assert_eq!(
        parameter(&raw["operation"], "id")["schema"],
        serde_json::json!({"type": "string"})
    );
    assert_eq!(
        raw["operation"]["requestBody"]["content"]["application/json"]["schema"],
        serde_json::json!({"type": "string"})
    );
    assert_eq!(
        raw["operation"]["responses"]["200"]["content"]["application/json"]["schema"],
        serde_json::json!({"type": "string"})
    );

    let derived = route("GET", "/derived/{id}");
    assert_eq!(
        parameter(&derived["operation"], "id")["schema"],
        serde_json::json!({"type": "string"})
    );
    assert_eq!(
        derived["operation"]["responses"]["200"]["content"]["application/json"]["schema"],
        serde_json::json!({"type": "string"})
    );

    // Generic newtypes unwrap recursively to the inner schema.
    let nested_generic =
        route("GET", "/items/{id}")["operation"]["parameters"][0]["schema"].clone();
    assert_eq!(nested_generic, serde_json::json!({"type": "string"}));
}

#[test]
fn rejects_recursive_newtype_cycles() {
    let project = Project::new(&[(
        "src/lib.rs",
        r#"
pub struct A(pub B);
pub struct B(pub A);

#[get("/cycle/{id}")]
#[public]
async fn cycle(#[path] id: A) -> &'static str {
    "ok"
}
"#,
    )]);
    let err = project.build(INFO).unwrap_err();
    assert_located(&err, "recursive newtype cycle detected");
    assert!(err.contains("demo::A -> demo::B -> demo::A"), "{err}");
    assert!(err.contains("lib.rs:3"), "{err}");

    let out = project.ok(&format!(
        r#"{INFO}
[types."crate::A"]
type = "string"
"#
    ));
    assert_eq!(
        out["routes"][0]["operation"]["parameters"][0]["schema"],
        serde_json::json!({"type": "string"})
    );
}

#[test]
fn rejects_unresolved_imports_and_alias_targets_with_file_and_line() {
    let err = simple_error(
        r#"
use uad::ApiResult;
use crate::models::Missing;

#[get("/x")]
#[public]
async fn x() -> ApiResult<Missing> {
    todo!()
}
"#,
        INFO,
    );
    assert_located(&err, "Missing");

    let err = simple_error(
        r#"
pub type Broken = Missing;

#[get("/x/{id}")]
#[public]
async fn x(#[path] id: Broken) -> &'static str {
    "ok"
}
"#,
        INFO,
    );
    assert_located(&err, "Missing");

    let err = simple_error(
        r#"
#[get("/x")]
#[public]
async fn x() -> ApiResult<DoesNotExist> {
    todo!()
}
"#,
        INFO,
    );
    assert_located(&err, "DoesNotExist");
}

#[test]
fn rejects_invalid_security_and_route_configuration() {
    let secure = r#"
#[get("/secure")]
#[authorize]
async fn secure() -> &'static str { "ok" }
"#;
    let err = simple_error(secure, INFO);
    assert_located(
        &err,
        "protected route GET `/secure` has no OpenAPI security requirement",
    );

    let err = simple_error(
        secure,
        &format!(
            r#"{INFO}
[security_schemes.bearerAuth]
type = "http"
scheme = "bearer"

[[security]]
missing = []
"#
        ),
    );
    assert!(
        err.contains("security scheme `missing` is not defined"),
        "{err}"
    );

    let err = simple_error(
        secure,
        &format!(
            r#"{INFO}
[security_schemes.bearerAuth]
type = "http"
scheme = "bearer"

[[security]]
bearerAuth = []

[routes."GET /secure"]
security = []
"#
        ),
    );
    assert!(
        err.contains("security cannot be an empty array for a protected route"),
        "{err}"
    );

    let public = r#"
#[get("/pub")]
#[public]
async fn public() -> &'static str { "ok" }
"#;
    let err = simple_error(
        public,
        &format!(
            r#"{INFO}
[security_schemes.bearerAuth]
type = "http"
scheme = "bearer"

[routes."GET /pub"]
security = [{{ bearerAuth = [] }}]
"#
        ),
    );
    assert_located(&err, "sets route security on a #[public] route");

    let open = r#"
#[get("/open")]
async fn open() -> &'static str { "ok" }
"#;
    let err = simple_error(
        open,
        &format!(
            r#"{INFO}
[security_schemes.bearerAuth]
type = "http"
scheme = "bearer"

[routes."GET /open"]
security = [{{ bearerAuth = [] }}]
"#
        ),
    );
    assert_located(&err, "the route has no #[authorize] or #[middleware(auth)]");

    let err = simple_error(
        secure,
        &format!(
            r#"{INFO}
[security_schemes.bearerAuth]
type = "http"
scheme = "bearer"

[[security]]
bearerAuth = []

[routes."GET /secure"]
security = [{{ apiKey = [] }}]
"#
        ),
    );
    assert!(
        err.contains("security scheme `apiKey` is not defined"),
        "{err}"
    );

    let err = simple_error(
        public,
        &format!(
            r#"{INFO}
[routes."GET /does-not-exist"]
summary = "Missing"
"#
        ),
    );
    assert!(err.contains("does not match any scanned route"), "{err}");

    let err = simple_error(
        public,
        &format!(
            r#"{INFO}
[routes."GET/without-space"]
summary = "Bad"
"#
        ),
    );
    assert!(err.contains("must have the form `METHOD /path`"), "{err}");

    let err = simple_error(
        public,
        &format!(
            r#"{INFO}
[routes."TRACE /pub"]
summary = "ok"
[routes."CONNECT /pub"]
summary = "bad"
"#
        ),
    );
    assert!(err.contains("unknown HTTP method `CONNECT`"), "{err}");

    let err = simple_error(
        public,
        &format!(
            r#"{INFO}
[routes."GET /pub"]
success_status = "999"
"#
        ),
    );
    assert!(err.contains("invalid success_status `999`"), "{err}");

    let err = simple_error(
        public,
        &format!(
            r#"{INFO}
[routes."GET /pub".responses."20"]
description = "Bad"
"#
        ),
    );
    assert!(err.contains("invalid response status `20`"), "{err}");
}

#[test]
fn rejects_invalid_configuration_files() {
    let project = Project::new(&[(
        "src/lib.rs",
        "#[get(\"/x\")]\n#[public]\nasync fn x() -> &'static str { \"x\" }\n",
    )]);
    let err = project.build("").unwrap_err();
    assert!(err.contains("[info]"), "{err}");

    let err = project
        .build("[info]\ntitle = 1\nversion = \"1\"\n")
        .unwrap_err();
    assert!(err.contains("string `title`"), "{err}");

    let err = Config::parse("unknown = 1").unwrap_err().to_string();
    assert!(err.contains("unknown top-level key `unknown`"), "{err}");

    let err = simple_error(
        "#[get(\"/x\")]\n#[public]\nasync fn x() -> &'static str { \"x\" }\n",
        "[info]\ntitle=\"Demo\"\nversion=\"1\"\n[routes.\"GET /x\"]\nunknown = 1\n",
    );
    assert!(
        err.contains("unknown route override key `unknown`"),
        "{err}"
    );
}

#[test]
fn rejects_invalid_path_query_and_body_extractor_shapes() {
    let cases: &[(&str, &str)] = &[
        (
            r#"
#[get("/x/{id}")]
#[public]
async fn x() -> &'static str { "x" }
"#,
            "declares path parameter(s) id but the handler has no #[path]/Path extractor",
        ),
        (
            r#"
#[get("/x")]
#[public]
async fn x(#[path] id: uuid::Uuid) -> &'static str { "x" }
"#,
            "handler extracts Path parameters but the route path has no `{parameter}` placeholders",
        ),
        (
            r#"
#[get("/x/{a}/{b}")]
#[public]
async fn x(#[path] p: (uuid::Uuid,)) -> &'static str { "x" }
"#,
            "has 2 path parameters",
        ),
        (
            r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct P {
    pub a: uuid::Uuid,
}

#[get("/x/{a}/{b}")]
#[public]
async fn x(#[path] p: P) -> &'static str { "x" }
"#,
            "has no deserializable field named `b`",
        ),
        (
            r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct P {
    pub a: uuid::Uuid,
}

#[get("/x/{a}/{b}")]
#[public]
async fn x(#[path] p: P) -> &'static str { "x" }
"#,
            "has no deserializable field named `b`",
        ),
        (
            r#"
#[get("/x/{a}/{b}")]
#[public]
async fn x(
    #[path] a: uuid::Uuid,
    #[path] b: uuid::Uuid,
) -> &'static str { "x" }
"#,
            "multiple Path extractors on one handler are unsupported",
        ),
        (
            r#"
use std::collections::HashMap;

#[get("/x")]
#[public]
async fn x(#[query] q: HashMap<String, String>) -> &'static str { "x" }
"#,
            "Query<HashMap/BTreeMap> is unsupported",
        ),
        (
            r#"
#[get("/x")]
#[public]
async fn x(#[query] q: u32) -> &'static str { "x" }
"#,
            "must resolve to a struct with named fields",
        ),
        (
            r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Q {
    pub q: Option<String>,
}

#[get("/x")]
#[public]
async fn x(#[query] a: Q, #[query] b: Q) -> &'static str { "x" }
"#,
            "duplicate query parameter `q` across Query extractors",
        ),
    ];
    for (src, expected) in cases {
        let err = simple_error(src, INFO);
        assert_located(&err, expected);
    }

    let override_project = Project::new(&[(
        "src/lib.rs",
        r#"
use serde::Deserialize;

#[derive(Deserialize)]
pub struct P {
    pub a: uuid::Uuid,
    pub b: uuid::Uuid,
}

#[get("/x/{a}/{b}")]
#[public]
async fn x(#[path] p: P) -> &'static str { "x" }
"#,
    )]);
    let err = override_project
        .build(&format!(
            r#"{INFO}
[types."crate::P"]
type = "string"
"#
        ))
        .unwrap_err();
    assert_located(&err, "maps path parameters by struct field names");
}

#[test]
fn rejects_unsupported_return_types_and_map_keys() {
    let both = Project::new(&[(
        "src/lib.rs",
        r#"
#[get("/x")]
#[public]
async fn x() -> u32 { 1 }

#[get("/y")]
#[public]
async fn y() -> Result<uad::axum::Json<String>, uad::ApiError> {
    todo!()
}
"#,
    )]);
    let err = both.build(INFO).unwrap_err().to_string();
    assert_located(&err, "unsupported handler return type `u32`");

    let project = Project::new(&[(
        "src/lib.rs",
        r#"
#[get("/y")]
#[public]
async fn y() -> Result<u32, uad::ApiError> {
    todo!()
}
"#,
    )]);
    let err = project.build(INFO).unwrap_err();
    assert_located(&err, "success type must be `Json<T>`");

    let project = Project::new(&[(
        "src/lib.rs",
        r#"
use std::collections::HashMap;
use serde::Serialize;

#[derive(Serialize)]
pub struct S {
    pub map: HashMap<bool, String>,
}

#[get("/s")]
#[public]
async fn s() -> uad::ApiResult<S> { todo!() }
"#,
    )]);
    let err = project.build(INFO).unwrap_err();
    assert_located(
        &err,
        "map key type `bool` cannot be represented as a JSON object key",
    );
}

#[test]
fn rejects_unsupported_flatten_and_enum_forms() {
    let cases: &[(&str, &str)] = &[
        (
            r#"
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Deserialize, Serialize)]
pub struct S {
    #[serde(flatten)]
    pub extra: Option<HashMap<String, String>>,
}

#[get("/s")]
#[public]
async fn s() -> uad::ApiResult<S> { todo!() }
"#,
            "#[serde(flatten)] on Option<HashMap/BTreeMap> is unsupported",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
pub struct S {
    #[serde(flatten)]
    pub value: String,
}

#[get("/s")]
#[public]
async fn s() -> uad::ApiResult<S> { todo!() }
"#,
            "#[serde(flatten)] requires a struct or HashMap/BTreeMap",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
#[serde(tag = "t", content = "c")]
pub enum E {
    #[serde(other)]
    Unit,
}

#[get("/e")]
#[public]
async fn e() -> uad::ApiResult<E> { todo!() }
"#,
            "unsupported serde variant attribute `other`",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
#[serde(tag = "t", content = "t")]
pub enum E {
    Unit,
}

#[get("/e")]
#[public]
async fn e() -> uad::ApiResult<E> { todo!() }
"#,
            "serde `tag` and `content` cannot use the same field name",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
#[serde(content = "c")]
pub enum E {
    Unit,
}

#[get("/e")]
#[public]
async fn e() -> uad::ApiResult<E> { todo!() }
"#,
            "serde `content` requires `tag`",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
#[serde(untagged, tag = "t")]
pub enum E {
    Unit,
}

#[get("/e")]
#[public]
async fn e() -> uad::ApiResult<E> { todo!() }
"#,
            "serde `untagged` cannot be combined with `tag`",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
pub enum E {
    #[serde(skip_serializing)]
    Unit,
}

#[get("/e")]
#[public]
async fn e() -> uad::ApiResult<E> { todo!() }
"#,
            "enum has no serializable variants in this direction",
        ),
        (
            r#"
use serde::Serialize;

#[derive(Serialize)]
#[serde(transparent)]
pub struct S {
    pub a: String,
    pub b: String,
}

#[get("/s")]
#[public]
async fn s() -> uad::ApiResult<S> { todo!() }
"#,
            "serde `transparent` requires exactly one non-skipped field",
        ),
    ];
    for (src, expected) in cases {
        let err = simple_error(src, INFO);
        assert_located(&err, expected);
    }
}

#[test]
fn builder_writes_schemas_json_and_reports_unresolved_types() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(dir.path(), "openapi.toml", INFO);
    write(
        dir.path(),
        "src/lib.rs",
        r#"
use serde::Serialize;

#[derive(Serialize)]
pub struct Thing {
    pub value: String,
}

#[get("/thing")]
#[public]
async fn thing() -> uad::ApiResult<Thing> { todo!() }
"#,
    );
    let out = dir.path().join("out");
    uad_openapi::Builder::new()
        .manifest_dir(dir.path())
        .generate_to(&out)
        .unwrap();
    let written = fs::read_to_string(out.join("schemas.json")).unwrap();
    let parsed: Value = serde_json::from_str(&written).unwrap();
    assert_valid_openapi(&openapi_document(&parsed));
    assert_eq!(parsed["info"]["title"], "Demo");
    assert_eq!(
        parsed["components"]["schemas"]["demo.Thing"]["type"],
        "object"
    );

    write(
        dir.path(),
        "src/lib.rs",
        r#"
#[get("/thing")]
#[public]
async fn thing() -> uad::ApiResult<Missing> { todo!() }
"#,
    );
    let err = uad_openapi::Builder::new()
        .manifest_dir(dir.path())
        .generate_to(&out)
        .unwrap_err()
        .to_string();
    assert!(err.contains("lib.rs:"), "{err}");
    assert!(err.contains("Missing"), "{err}");
}

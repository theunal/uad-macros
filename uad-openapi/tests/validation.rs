mod common;

use std::path::Path;

use common::{assert_valid_openapi, openapi_document};
use uad_openapi::{Config, Workspace, build_bundle};

#[test]
fn serde_fixture_bundle_is_valid_openapi_3_1() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("serde");
    let config = Config::load(&dir.join("openapi.toml")).unwrap();
    let ws = Workspace::load(&dir, &dir.join("src"), &[]).unwrap();
    let bundle = build_bundle(&ws, &config).unwrap();
    let document = openapi_document(&bundle);
    assert_valid_openapi(&document);
}

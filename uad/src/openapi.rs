//! Minimal OpenAPI 3.1 document auto-generated from route registrations.
//!
//! Every route/controller macro records the HTTP method and full path in its
//! `inventory` registration, so an OpenAPI `paths` document can be produced
//! with no extra annotations on the handlers. Serve it with a plain route:
//!
//! ```ignore
//! #[get("/openapi.json")]
//! pub async fn openapi() -> uad::axum::Json<OpenApi> {
//!     uad::axum::Json(OpenApi::from_inventory("My API", "1.0"))
//! }
//! ```

use std::collections::BTreeMap;

use serde::Serialize;

use crate::routing::RouteRegistrar;

/// Auto-generated OpenAPI 3.1 document.
#[derive(Debug, Serialize)]
pub struct OpenApi {
    pub openapi: &'static str,
    pub info: Info,
    pub paths: BTreeMap<String, PathItem>,
}

#[derive(Debug, Serialize)]
pub struct Info {
    pub title: String,
    pub version: String,
}

/// One path in the document. Each HTTP method is a key; unused methods are
/// omitted on serialization.
#[derive(Debug, Default, Serialize)]
pub struct PathItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub get: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub put: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<Operation>,
}

#[derive(Debug, Serialize)]
pub struct Operation {
    pub responses: BTreeMap<&'static str, Response>,
}

#[derive(Debug, Serialize)]
pub struct Response {
    pub description: &'static str,
}

impl Operation {
    fn ok() -> Self {
        let mut responses = BTreeMap::new();
        responses.insert("200", Response { description: "OK" });
        Operation { responses }
    }
}

impl PathItem {
    fn insert(&mut self, method: &str) {
        let operation = Operation::ok();
        match method {
            "GET" => self.get = Some(operation),
            "POST" => self.post = Some(operation),
            "PUT" => self.put = Some(operation),
            "DELETE" => self.delete = Some(operation),
            "PATCH" => self.patch = Some(operation),
            "HEAD" => self.head = Some(operation),
            "OPTIONS" => self.options = Some(operation),
            "TRACE" => self.trace = Some(operation),
            _ => {}
        }
    }
}

impl OpenApi {
    /// Builds the document from every `inventory` registration compiled into
    /// the binary. Methods and paths come from the route/controller macros, so
    /// no handler annotation is required.
    pub fn from_inventory(title: impl Into<String>, version: impl Into<String>) -> Self {
        let mut paths: BTreeMap<String, PathItem> = BTreeMap::new();
        for reg in inventory::iter::<RouteRegistrar>() {
            paths
                .entry(reg.path.to_string())
                .or_default()
                .insert(reg.method);
        }
        Self {
            openapi: "3.1.0",
            info: Info {
                title: title.into(),
                version: version.into(),
            },
            paths,
        }
    }

    /// Serializes the document to OpenAPI JSON.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("OpenApi serialization cannot fail")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_item_inserts_methods_into_the_right_slots() {
        let mut item = PathItem::default();
        item.insert("GET");
        item.insert("POST");
        assert!(item.get.is_some());
        assert!(item.post.is_some());
        assert!(item.delete.is_none());
    }
}

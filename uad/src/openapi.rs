//! OpenAPI 3.1 document generation.
//!
//! Without the `openapi` feature, [`OpenApi::from_inventory`] produces a
//! minimal document listing every registered path and method. With the
//! `openapi` feature enabled, route macros also register typed metadata and
//! [`OpenApi::from_bundle`] merges those runtime registrations with the
//! schemas generated at build time by `uad-openapi`.

#[cfg(not(feature = "openapi"))]
mod minimal {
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
}

#[cfg(not(feature = "openapi"))]
pub use minimal::*;

#[cfg(feature = "openapi")]
mod rich {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fmt;

    use serde::Serialize;
    use serde_json::{Map, Value, json};

    use crate::routing::RouteRegistrar;

    /// Metadata recorded by a route macro for its handler parameters.
    #[derive(Debug, Clone, Copy)]
    pub struct RouteParamMeta {
        pub binding: &'static str,
        pub ty: &'static str,
    }

    /// Metadata recorded by a route macro for OpenAPI generation.
    #[derive(Debug)]
    pub struct RouteMeta {
        pub handler: &'static str,
        pub module_path: &'static str,
        pub file: &'static str,
        pub line: u32,
        pub public: bool,
        pub path_params: &'static [RouteParamMeta],
        pub query_params: &'static [RouteParamMeta],
        pub body: Option<RouteParamMeta>,
        pub return_type: Option<&'static str>,
        pub validate: bool,
        pub has_auth: bool,
        pub has_authorize: bool,
        pub has_policy_or_permission: bool,
        pub summary: Option<&'static str>,
        pub description: Option<&'static str>,
    }

    /// Error returned when the build-time bundle and runtime registrations do
    /// not match.
    #[derive(Debug, Clone)]
    pub struct OpenApiError {
        message: String,
    }

    impl OpenApiError {
        fn new(message: impl Into<String>) -> Self {
            Self {
                message: message.into(),
            }
        }
    }

    impl fmt::Display for OpenApiError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.message)
        }
    }

    impl std::error::Error for OpenApiError {}

    /// Complete OpenAPI 3.1 document.
    #[derive(Debug, Serialize)]
    pub struct OpenApi {
        pub openapi: &'static str,
        pub info: Info,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub servers: Vec<Value>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub tags: Vec<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub security: Option<Value>,
        pub paths: BTreeMap<String, PathItem>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub components: Option<Value>,
    }

    #[derive(Debug, Serialize)]
    pub struct Info {
        pub title: String,
        pub version: String,
        #[serde(flatten)]
        pub extra: Map<String, Value>,
    }

    /// One path in the document. Each HTTP method is a key; unused methods are
    /// omitted on serialization.
    #[derive(Debug, Default, Serialize)]
    pub struct PathItem {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub get: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub post: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub put: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub delete: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub patch: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub head: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub options: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub trace: Option<Value>,
    }

    impl PathItem {
        fn slot_mut(&mut self, method: &str) -> Option<&mut Option<Value>> {
            Some(match method {
                "GET" => &mut self.get,
                "POST" => &mut self.post,
                "PUT" => &mut self.put,
                "DELETE" => &mut self.delete,
                "PATCH" => &mut self.patch,
                "HEAD" => &mut self.head,
                "OPTIONS" => &mut self.options,
                "TRACE" => &mut self.trace,
                _ => return None,
            })
        }

        fn insert(&mut self, method: &str) {
            self.set(method, json!({"responses": {"200": {"description": "OK"}}}));
        }

        fn set(&mut self, method: &str, operation: Value) {
            if let Some(slot) = self.slot_mut(method) {
                *slot = Some(operation);
            }
        }
    }

    impl OpenApi {
        /// Builds the minimal document from every `inventory` registration
        /// compiled into the binary (without build-time schemas).
        pub fn from_inventory(title: impl Into<String>, version: impl Into<String>) -> Self {
            let mut paths: BTreeMap<String, PathItem> = BTreeMap::new();
            for reg in inventory::iter::<RouteRegistrar>() {
                paths
                    .entry(runtime_openapi_path(reg.path))
                    .or_default()
                    .insert(reg.method);
            }
            Self {
                openapi: "3.1.0",
                info: Info {
                    title: title.into(),
                    version: version.into(),
                    extra: Map::new(),
                },
                servers: Vec::new(),
                tags: Vec::new(),
                security: None,
                paths,
                components: None,
            }
        }

        /// Merges the `schemas.json` bundle generated by `uad-openapi` in the
        /// application's `build.rs` with the route registrations in this
        /// binary.
        ///
        /// Every compiled route must have matching metadata in the bundle;
        /// missing or stale generated data is reported as an error rather than
        /// silently emitting a guessed schema.
        pub fn from_bundle(schemas_json: &str) -> Result<Self, OpenApiError> {
            let root: Value = serde_json::from_str(schemas_json)
                .map_err(|e| OpenApiError::new(format!("invalid schemas.json: {e}")))?;
            let Value::Object(root) = root else {
                return Err(OpenApiError::new("schemas.json root must be an object"));
            };

            let info_value = root
                .get("info")
                .ok_or_else(|| OpenApiError::new("schemas.json has no [info] section"))?;
            let info = parse_info(info_value)?;
            let servers = array_or_empty(root.get("servers"), "servers")?;
            let tags = array_or_empty(root.get("tags"), "tags")?;
            let security = root.get("security").cloned();
            let components = root.get("components").cloned();

            let routes_value = root
                .get("routes")
                .and_then(Value::as_array)
                .ok_or_else(|| OpenApiError::new("schemas.json has no `routes` array"))?;

            #[derive(Clone)]
            struct BundleRoute {
                operation: Value,
                meta: Value,
            }

            let mut bundle_routes: BTreeMap<(String, String, String, String), BundleRoute> =
                BTreeMap::new();
            for route in routes_value {
                let get_str = |key: &str| -> Result<String, OpenApiError> {
                    route
                        .get(key)
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .ok_or_else(|| {
                            OpenApiError::new(format!(
                                "schemas.json route is missing string field `{key}`"
                            ))
                        })
                };
                let method = get_str("method")?;
                let path = get_str("path")?;
                let handler = get_str("handler")?;
                let module_path = get_str("modulePath")?;
                let operation = route
                    .get("operation")
                    .cloned()
                    .ok_or_else(|| OpenApiError::new("schemas.json route has no operation"))?;
                let meta = route.get("meta").cloned().ok_or_else(|| {
                    OpenApiError::new(format!(
                        "schemas.json route `{method} {path}` has no runtime metadata; rebuild \
                         the bundle with the current uad-openapi"
                    ))
                })?;
                let key = (method, path, module_path, handler);
                if bundle_routes
                    .insert(key.clone(), BundleRoute { operation, meta })
                    .is_some()
                {
                    return Err(OpenApiError::new(format!(
                        "schemas.json contains duplicate route {} {} in {}::{}",
                        key.0, key.1, key.2, key.3
                    )));
                }
            }

            let mut registrations: Vec<&'static RouteRegistrar> =
                inventory::iter::<RouteRegistrar>().collect();
            registrations.sort_by(|a, b| {
                (
                    runtime_openapi_path(a.path),
                    a.method,
                    a.openapi_meta().map(|m| m.module_path).unwrap_or(""),
                    a.openapi_meta().map(|m| m.handler).unwrap_or(""),
                )
                    .cmp(&(
                        runtime_openapi_path(b.path),
                        b.method,
                        b.openapi_meta().map(|m| m.module_path).unwrap_or(""),
                        b.openapi_meta().map(|m| m.handler).unwrap_or(""),
                    ))
            });

            let mut paths: BTreeMap<String, PathItem> = BTreeMap::new();
            let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
            for reg in registrations {
                let path = runtime_openapi_path(reg.path);
                if !seen.insert((reg.method.to_string(), path.clone())) {
                    return Err(OpenApiError::new(format!(
                        "duplicate runtime route registration {} {path}",
                        reg.method
                    )));
                }
                let meta = reg.openapi_meta().ok_or_else(|| {
                    OpenApiError::new(format!(
                        "route {} {} was registered without OpenAPI metadata; enable the \
                         `openapi` feature on `uad` and rebuild",
                        reg.method, path
                    ))
                })?;
                let key = (
                    reg.method.to_string(),
                    path.clone(),
                    meta.module_path.to_string(),
                    meta.handler.to_string(),
                );
                let bundled = bundle_routes.get(&key).ok_or_else(|| {
                    OpenApiError::new(format!(
                        "{}:{}: route {} {} (`{}` in `{}`) is missing from schemas.json; \
                         rerun the build so uad-openapi rescans the application sources",
                        meta.file, meta.line, reg.method, path, meta.handler, meta.module_path
                    ))
                })?;
                verify_meta(meta, &bundled.meta, &path)?;
                verify_operation(meta, &bundled.operation, &path)?;
                let item = paths.entry(path).or_default();
                if item.slot_mut(reg.method).is_some_and(|slot| slot.is_some()) {
                    return Err(OpenApiError::new(format!(
                        "duplicate operation {} {}",
                        reg.method,
                        runtime_openapi_path(reg.path)
                    )));
                }
                item.set(reg.method, bundled.operation.clone());
            }

            Ok(Self {
                openapi: "3.1.0",
                info,
                servers,
                tags,
                security,
                paths,
                components,
            })
        }

        /// Serializes the document to OpenAPI JSON.
        pub fn to_json(&self) -> String {
            serde_json::to_string(self).expect("OpenApi serialization cannot fail")
        }
    }

    fn parse_info(value: &Value) -> Result<Info, OpenApiError> {
        let Value::Object(map) = value else {
            return Err(OpenApiError::new("schemas.json `info` must be an object"));
        };
        let title = map
            .get("title")
            .and_then(Value::as_str)
            .ok_or_else(|| OpenApiError::new("openapi.toml [info] requires a string `title`"))?
            .to_string();
        let version = map
            .get("version")
            .and_then(Value::as_str)
            .ok_or_else(|| OpenApiError::new("openapi.toml [info] requires a string `version`"))?
            .to_string();
        let mut extra = map.clone();
        extra.remove("title");
        extra.remove("version");
        Ok(Info {
            title,
            version,
            extra,
        })
    }

    fn array_or_empty(value: Option<&Value>, name: &str) -> Result<Vec<Value>, OpenApiError> {
        match value {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) => Ok(items.clone()),
            Some(_) => Err(OpenApiError::new(format!(
                "schemas.json `{name}` must be an array"
            ))),
        }
    }

    fn verify_meta(meta: &RouteMeta, bundled: &Value, path: &str) -> Result<(), OpenApiError> {
        let expected = [
            ("public", meta.public),
            ("validate", meta.validate),
            ("hasAuth", meta.has_auth),
            ("hasAuthorize", meta.has_authorize),
            ("hasPolicyOrPermission", meta.has_policy_or_permission),
        ];
        for (key, expected_value) in expected {
            let actual = bundled.get(key).and_then(Value::as_bool);
            if actual != Some(expected_value) {
                return Err(OpenApiError::new(format!(
                    "{}:{}: route {path} has out-of-date OpenAPI metadata (`{key}` is {:?} in \
                     schemas.json, {:?} at runtime); rebuild the generated bundle",
                    meta.file, meta.line, actual, expected_value
                )));
            }
        }
        Ok(())
    }

    fn verify_operation(
        meta: &RouteMeta,
        operation: &Value,
        path: &str,
    ) -> Result<(), OpenApiError> {
        let responses = operation
            .get("responses")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                OpenApiError::new(format!(
                    "{}:{}: operation for {path} has no responses in schemas.json",
                    meta.file, meta.line
                ))
            })?;
        let expected_operation_id = format!("{}::{}", meta.module_path, meta.handler);
        if operation.get("operationId").and_then(Value::as_str)
            != Some(expected_operation_id.as_str())
        {
            return Err(OpenApiError::new(format!(
                "{}:{}: operation for {path} does not match runtime handler `{}::{}` in \
                 schemas.json; rebuild the generated bundle",
                meta.file, meta.line, meta.module_path, meta.handler
            )));
        }
        let has_security = operation.get("security").is_some();
        if meta.public && has_security {
            return Err(OpenApiError::new(format!(
                "{}:{}: #[public] route {path} has a security requirement in schemas.json; \
                 rebuild the generated bundle",
                meta.file, meta.line
            )));
        }
        if !meta.public && meta.has_auth && !has_security {
            return Err(OpenApiError::new(format!(
                "{}:{}: protected route {path} has no security requirement in schemas.json; \
                 rebuild the generated bundle or define [security] in openapi.toml",
                meta.file, meta.line
            )));
        }
        if !meta.has_auth && has_security {
            return Err(OpenApiError::new(format!(
                "{}:{}: unauthenticated route {path} has a security requirement in schemas.json; \
                 rebuild the generated bundle or add #[authorize]/#[middleware(auth)]",
                meta.file, meta.line
            )));
        }
        if meta.validate && !responses.contains_key("400") {
            return Err(OpenApiError::new(format!(
                "{}:{}: route {path} uses #[validate] but schemas.json has no 400 response; \
                 rebuild the generated bundle",
                meta.file, meta.line
            )));
        }
        if meta.has_auth && !responses.contains_key("401") {
            return Err(OpenApiError::new(format!(
                "{}:{}: authenticated route {path} has no 401 response in schemas.json; \
                 rebuild the generated bundle",
                meta.file, meta.line
            )));
        }
        if meta.has_policy_or_permission && !responses.contains_key("403") {
            return Err(OpenApiError::new(format!(
                "{}:{}: authorized route {path} has no 403 response in schemas.json; \
                 rebuild the generated bundle",
                meta.file, meta.line
            )));
        }
        Ok(())
    }

    fn normalize_runtime_path(path: &str) -> String {
        let trimmed = path.trim();
        let mut out = String::with_capacity(trimmed.len() + 1);
        out.push('/');
        for segment in trimmed.split('/').filter(|s| !s.is_empty()) {
            if !out.ends_with('/') {
                out.push('/');
            }
            out.push_str(segment);
        }
        if trimmed.len() > 1 && trimmed.ends_with('/') && !out.ends_with('/') {
            out.push('/');
        }
        out
    }

    fn runtime_openapi_path(path: &str) -> String {
        let normalized = normalize_runtime_path(path);
        let trailing = normalized.ends_with('/') && normalized.len() > 1;
        let mut segments = Vec::new();
        for segment in normalized.split('/').filter(|s| !s.is_empty()) {
            if let Some(rest) = segment.strip_prefix(':') {
                segments.push(format!("{{{rest}}}"));
            } else if segment.starts_with("{*") && segment.ends_with('}') {
                let name = &segment[2..segment.len() - 1];
                segments.push(format!("{{{name}}}"));
            } else if let Some(rest) = segment.strip_prefix('*') {
                segments.push(format!("{{{rest}}}"));
            } else {
                segments.push(segment.to_string());
            }
        }
        let mut out = format!("/{}", segments.join("/"));
        if trailing && out != "/" {
            out.push('/');
        }
        out
    }

    /// Expands to the generated `schemas.json` embedded from the calling
    /// application's `OUT_DIR`.
    #[macro_export]
    macro_rules! openapi_schemas {
        () => {
            include_str!(concat!(env!("OUT_DIR"), "/schemas.json"))
        };
    }

    pub use crate::openapi_schemas as schemas;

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
}

#[cfg(feature = "openapi")]
pub use rich::*;

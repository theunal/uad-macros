use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value};

use crate::{Error, Result};

/// Parsed `openapi.toml`.
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub info: Option<Value>,
    pub servers: Vec<Value>,
    pub tags: Vec<Value>,
    pub security_schemes: Map<String, Value>,
    /// Global security requirements applied to protected routes unless a route
    /// overrides them.
    pub security: Option<Value>,
    /// Manual schema overrides keyed by canonical type path.
    pub types: BTreeMap<String, Value>,
    /// Per-route overrides keyed by `"METHOD /full/path"`.
    pub routes: BTreeMap<String, RouteOverride>,
}

#[derive(Debug, Clone, Default)]
pub struct RouteOverride {
    pub success_status: Option<String>,
    pub responses: BTreeMap<String, ResponseOverride>,
    pub security: Option<Value>,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ResponseOverride {
    pub description: Option<String>,
    pub content_type: Option<String>,
    pub schema: Option<Value>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path).map_err(|e| {
            Error::new(format!(
                "cannot read OpenAPI config `{}`: {e}",
                path.display()
            ))
        })?;
        Self::parse(&text).map_err(|e| {
            Error::new(format!(
                "invalid OpenAPI config `{}`: {}",
                path.display(),
                e.message
            ))
        })
    }

    pub fn parse(text: &str) -> Result<Self> {
        let raw: toml::Value =
            toml::from_str(text).map_err(|e| Error::new(format!("TOML parse error: {e}")))?;
        let root = toml_to_json(raw);
        let Value::Object(root) = root else {
            return Err(Error::new("openapi.toml root must be a table"));
        };

        let mut cfg = Config::default();
        for (key, value) in root {
            match key.as_str() {
                "info" => {
                    require_object(&value, "info")?;
                    cfg.info = Some(value);
                }
                "servers" => cfg.servers = require_array(value, "servers")?,
                "tags" => cfg.tags = require_array(value, "tags")?,
                "security_schemes" => {
                    let Value::Object(map) = value else {
                        return Err(Error::new("`security_schemes` must be a table"));
                    };
                    cfg.security_schemes = map;
                }
                "security" => {
                    if !value.is_array() {
                        return Err(Error::new("`security` must be an array of objects"));
                    }
                    cfg.security = Some(value);
                }
                "types" => {
                    let Value::Object(map) = value else {
                        return Err(Error::new("`types` must be a table of type overrides"));
                    };
                    for (ty, value) in map {
                        let schema = match value {
                            Value::Object(ref obj)
                                if obj.len() == 1 && obj.contains_key("schema") =>
                            {
                                obj["schema"].clone()
                            }
                            other => other,
                        };
                        cfg.types.insert(ty, schema);
                    }
                }
                "routes" => {
                    let Value::Object(map) = value else {
                        return Err(Error::new(
                            "`routes` must be a table keyed by `METHOD /path`",
                        ));
                    };
                    for (route, value) in map {
                        cfg.routes.insert(route, parse_route_override(value)?);
                    }
                }
                other => {
                    return Err(Error::new(format!(
                        "unknown top-level key `{other}` in openapi.toml"
                    )));
                }
            }
        }
        Ok(cfg)
    }
}

fn parse_route_override(value: Value) -> Result<RouteOverride> {
    let Value::Object(map) = value else {
        return Err(Error::new("route override must be a table"));
    };
    let mut out = RouteOverride::default();
    for (key, value) in map {
        match key.as_str() {
            "success_status" => out.success_status = Some(status_string(value)?),
            "security" => {
                if !value.is_array() {
                    return Err(Error::new("route `security` must be an array of objects"));
                }
                out.security = Some(value);
            }
            "summary" => out.summary = Some(string(value, "summary")?),
            "description" => out.description = Some(string(value, "description")?),
            "tags" => {
                out.tags = require_array(value, "tags")?
                    .into_iter()
                    .map(|v| string(v, "tags entry"))
                    .collect::<Result<Vec<_>>>()?;
            }
            "responses" | "extra_responses" => {
                let Value::Object(responses) = value else {
                    return Err(Error::new(format!("route `{key}` must be a table")));
                };
                for (status, response) in responses {
                    out.responses.insert(status, parse_response(response)?);
                }
            }
            other => {
                return Err(Error::new(format!("unknown route override key `{other}`")));
            }
        }
    }
    Ok(out)
}

fn parse_response(value: Value) -> Result<ResponseOverride> {
    let Value::Object(mut map) = value else {
        return Err(Error::new("response override must be a table"));
    };
    let mut response = ResponseOverride::default();
    if let Some(v) = map.remove("description") {
        response.description = Some(string(v, "response description")?);
    }
    if let Some(v) = map.remove("content_type") {
        response.content_type = Some(string(v, "response content_type")?);
    }
    if let Some(v) = map.remove("schema") {
        response.schema = Some(v);
    }
    if !map.is_empty() {
        let keys = map.keys().cloned().collect::<Vec<_>>().join(", ");
        return Err(Error::new(format!(
            "unknown response override key(s): {keys}"
        )));
    }
    Ok(response)
}

fn require_object(value: &Value, name: &str) -> Result<()> {
    if value.is_object() {
        Ok(())
    } else {
        Err(Error::new(format!("`{name}` must be a table")))
    }
}

fn require_array(value: Value, name: &str) -> Result<Vec<Value>> {
    match value {
        Value::Array(items) => Ok(items),
        _ => Err(Error::new(format!("`{name}` must be an array"))),
    }
}

fn string(value: Value, name: &str) -> Result<String> {
    match value {
        Value::String(s) => Ok(s),
        _ => Err(Error::new(format!("`{name}` must be a string"))),
    }
}

fn status_string(value: Value) -> Result<String> {
    match value {
        Value::String(s) => Ok(s),
        Value::Number(n) if n.is_u64() => Ok(n.to_string()),
        _ => Err(Error::new("status code must be a string or integer")),
    }
}

fn toml_to_json(value: toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => Value::Number(i.into()),
        toml::Value::Float(f) => serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(dt) => Value::String(dt.to_string()),
        toml::Value::Array(items) => Value::Array(items.into_iter().map(toml_to_json).collect()),
        toml::Value::Table(table) => Value::Object(
            table
                .into_iter()
                .map(|(k, v)| (k, toml_to_json(v)))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_info_security_schemes_overrides_and_routes() {
        let cfg = Config::parse(
            r##"
            [info]
            title = "Restaurants"
            version = "1.0.0"

            [security_schemes.bearerAuth]
            type = "http"
            scheme = "bearer"

            [[security]]
            bearerAuth = []

            [types."crate::models::ProtectedId"]
            type = "string"
            format = "uuid"

            [routes."GET /restaurants/{restaurant_id}/menu"]
            success_status = 200
            summary = "Menu"

            [routes."GET /restaurants/{restaurant_id}/menu".responses.404]
            description = "Restaurant not found"
            schema = { "$ref" = "#/components/schemas/ProblemDetails" }
            "##,
        )
        .unwrap();
        assert_eq!(cfg.info.as_ref().unwrap()["title"], "Restaurants");
        assert!(cfg.security_schemes.contains_key("bearerAuth"));
        assert!(cfg.security.is_some());
        assert_eq!(cfg.types["crate::models::ProtectedId"]["format"], "uuid");
        let route = &cfg.routes["GET /restaurants/{restaurant_id}/menu"];
        assert_eq!(route.success_status.as_deref(), Some("200"));
        assert_eq!(
            route.responses["404"].description.as_deref(),
            Some("Restaurant not found")
        );
    }

    #[test]
    fn rejects_unknown_route_keys() {
        let err = Config::parse("[routes.\"GET /\"]\nunknown = 1").unwrap_err();
        assert!(
            err.to_string().contains("unknown route override key"),
            "{err}"
        );
    }
}

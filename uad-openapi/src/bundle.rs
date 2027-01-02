use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::attrs::{
    RenameRule, field_name_with_rule, parse_container_serde, parse_field_serde, parse_validation,
};
use crate::config::{Config, ResponseOverride, RouteOverride};
use crate::generator::Generator;
use crate::rtype::{RType, Subst};
use crate::scan::{
    Direction, FieldsShape, Loc, ScannedRoute, StructDef, Workspace, normalize_route_path,
};
use crate::{Error, Result};

/// Build the complete `schemas.json` bundle from scanned sources and
/// `openapi.toml`.
pub fn build_bundle(ws: &Workspace, config: &Config) -> Result<Value> {
    let info = config.info.as_ref().ok_or_else(|| {
        Error::new("openapi.toml requires an [info] table with string `title` and `version`")
    })?;
    for field in ["title", "version"] {
        if !info.get(field).is_some_and(Value::is_string) {
            return Err(Error::new(format!(
                "openapi.toml [info] requires a string `{field}`"
            )));
        }
    }
    let scheme_keys = config
        .security_schemes
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>();
    if let Some(global) = &config.security {
        validate_security(global, &scheme_keys, None, "global [security]")?;
    }
    for (key, route) in &config.routes {
        validate_route_override_key(key, route)?;
        if let Some(security) = &route.security {
            validate_security(
                security,
                &scheme_keys,
                None,
                &format!("route override `{key}` security"),
            )?;
        }
    }

    let mut scanned = Vec::new();
    for route in &ws.routes {
        let openapi_path = openapi_path(&route.path);
        if openapi_path.contains("{{") || openapi_path.contains("}}") {
            return Err(route.loc.error(format!(
                "axum escaped literal braces in `{}` cannot be represented as OpenAPI path \
                 templates; move the literal braces out of the route path",
                route.path
            )));
        }
        scanned.push((route, openapi_path));
    }
    scanned.sort_by(|a, b| {
        (
            a.1.as_str(),
            a.0.method.as_str(),
            a.0.module_path.as_str(),
            a.0.handler.as_str(),
        )
            .cmp(&(
                b.1.as_str(),
                b.0.method.as_str(),
                b.0.module_path.as_str(),
                b.0.handler.as_str(),
            ))
    });

    let mut seen_keys = BTreeSet::new();
    let mut seen_shapes: BTreeMap<(String, String), Vec<(String, Loc)>> = BTreeMap::new();
    for (route, path) in &scanned {
        let key = format!("{} {path}", route.method);
        seen_keys.insert(key.clone());
        let shape = route_shape(path);
        let entries = seen_shapes
            .entry((route.method.clone(), shape))
            .or_default();
        if let Some((_, other_loc)) = entries.iter().find(|(other_cfg, _)| {
            other_cfg.is_empty() || route.cfg_key.is_empty() || *other_cfg == route.cfg_key
        }) {
            return Err(route.loc.error(format!(
                "duplicate scanned route `{key}` (conflicts with handler at {}:{}; \
                 check cfg-gated handlers)",
                other_loc.file, other_loc.line
            )));
        }
        entries.push((route.cfg_key.clone(), route.loc.clone()));
    }
    for config_key in config.routes.keys() {
        let normalized = normalize_override_key(config_key)?;
        if !seen_keys.contains(&normalized) {
            return Err(Error::new(format!(
                "openapi.toml route override `{config_key}` does not match any scanned route \
                 (`METHOD /openapi/path` expected)"
            )));
        }
    }

    let mut generator = Generator::new(ws, config);
    let mut route_values = Vec::with_capacity(scanned.len());
    for (route, openapi_path) in &scanned {
        let override_ = route_override(config, route, openapi_path)?;
        let operation = build_operation(
            &mut generator,
            route,
            openapi_path,
            override_,
            config,
            &scheme_keys,
        )?;
        route_values.push(RouteValue {
            method: route.method.clone(),
            path: openapi_path.clone(),
            handler: route.handler.clone(),
            module_path: route.module_path.clone(),
            public: route.public,
            validate: route.validate,
            has_auth: route.has_auth,
            has_authorize: route.has_authorize,
            has_policy_or_permission: route.has_policy_or_permission,
            operation,
        });
    }

    // `finish` rewrites component placeholders in every operation.
    let mut operations: Vec<Value> = route_values
        .iter_mut()
        .map(|r| std::mem::replace(&mut r.operation, Value::Null))
        .collect();
    let mut components = generator.finish(&mut operations)?;
    components.insert("ProblemDetails".into(), problem_details_schema());
    for (route, operation) in route_values.iter_mut().zip(operations) {
        route.operation = operation;
    }

    let routes = route_values
        .into_iter()
        .map(|route| {
            json!({
                "method": route.method,
                "path": route.path,
                "handler": route.handler,
                "modulePath": route.module_path,
                "meta": {
                    "public": route.public,
                    "validate": route.validate,
                    "hasAuth": route.has_auth,
                    "hasAuthorize": route.has_authorize,
                    "hasPolicyOrPermission": route.has_policy_or_permission,
                },
                "operation": route.operation,
            })
        })
        .collect::<Vec<_>>();

    let mut bundle = Map::new();
    if let Some(info) = &config.info {
        bundle.insert("info".into(), info.clone());
    }
    if !config.servers.is_empty() {
        bundle.insert("servers".into(), Value::Array(config.servers.clone()));
    }
    if !config.tags.is_empty() {
        bundle.insert("tags".into(), Value::Array(config.tags.clone()));
    }
    // `[security]` is a default requirement applied per protected operation.
    // It is intentionally not emitted at the document root: a root-level
    // security requirement would also apply to `#[public]` and unauthenticated
    // operations, which must stay unsecured in the generated document.
    bundle.insert("routes".into(), Value::Array(routes));
    let mut components_object = Map::new();
    components_object.insert(
        "schemas".into(),
        Value::Object(components.into_iter().collect()),
    );
    if !config.security_schemes.is_empty() {
        components_object.insert(
            "securitySchemes".into(),
            Value::Object(config.security_schemes.clone()),
        );
    }
    bundle.insert("components".into(), Value::Object(components_object));
    Ok(Value::Object(bundle))
}

struct RouteValue {
    method: String,
    path: String,
    handler: String,
    module_path: String,
    public: bool,
    validate: bool,
    has_auth: bool,
    has_authorize: bool,
    has_policy_or_permission: bool,
    operation: Value,
}

fn build_operation(
    generator: &mut Generator<'_>,
    route: &ScannedRoute,
    openapi_path: &str,
    override_: Option<&RouteOverride>,
    config: &Config,
    scheme_keys: &BTreeSet<String>,
) -> Result<Value> {
    let mut operation = Map::new();
    operation.insert(
        "operationId".into(),
        json!(format!("{}::{}", route.module_path, route.handler)),
    );
    let summary = override_
        .and_then(|o| o.summary.clone())
        .or_else(|| route.summary.clone());
    if let Some(summary) = summary {
        operation.insert("summary".into(), json!(summary));
    }
    let description = override_
        .and_then(|o| o.description.clone())
        .or_else(|| route.description.clone());
    if let Some(description) = description {
        operation.insert("description".into(), json!(description));
    }
    if let Some(override_) = override_
        && !override_.tags.is_empty()
    {
        operation.insert("tags".into(), json!(override_.tags));
    }

    let route_security = override_.and_then(|o| o.security.as_ref());
    if route.public {
        if route_security.is_some() {
            return Err(route.loc.error(
                "openapi.toml sets route security on a #[public] route; public routes must not \
                 declare security",
            ));
        }
    } else if route.has_auth {
        let security = route_security
            .cloned()
            .or_else(|| config.security.clone())
            .ok_or_else(|| {
                route.loc.error(format!(
                    "protected route {} `{}` has no OpenAPI security requirement: define \
                     [security] in openapi.toml or a route-level security override (mark \
                     unauthenticated routes with #[public])",
                    route.method, openapi_path
                ))
            })?;
        validate_security(
            &security,
            scheme_keys,
            Some(&route.loc),
            &format!("route {} {}", route.method, openapi_path),
        )?;
        operation.insert("security".into(), security);
    } else if route_security.is_some() {
        return Err(route.loc.error(format!(
            "openapi.toml sets security on {} `{}`, but the route has no #[authorize] or \
             #[middleware(auth)] and is not protected at runtime; remove the override or \
             protect the route",
            route.method, openapi_path
        )));
    }

    let mut parameters = Vec::new();
    parameters.extend(path_parameters(generator, route, openapi_path)?);
    parameters.extend(query_parameters(generator, route)?);
    if !parameters.is_empty() {
        operation.insert("parameters".into(), Value::Array(parameters));
    }

    if let Some((body_ty, loc)) = &route.body_input {
        let ty = generator
            .resolver
            .resolve(&route.module, &Subst::new(), body_ty, loc)?;
        let schema = generator.schema_for(&ty, Direction::Request, loc)?;
        operation.insert(
            "requestBody".into(),
            json!({
                "required": true,
                "content": {
                    "application/json": { "schema": schema }
                }
            }),
        );
    }

    let (success_content_type, success_schema) = return_shape(generator, route)?;
    let success_status = override_
        .and_then(|o| o.success_status.clone())
        .unwrap_or_else(|| "200".to_string());
    validate_status(&success_status, &route.loc, "success_status")?;

    let success_override = override_.and_then(|o| o.responses.get(&success_status));
    let mut responses = Map::new();
    let mut success_body = Map::new();
    let description = success_override
        .and_then(|r| r.description.clone())
        .unwrap_or_else(|| status_reason(&success_status).to_string());
    success_body.insert("description".into(), json!(description));

    if success_status != "204" {
        if let Some(ov) = success_override
            && let Some(schema) = &ov.schema
        {
            let content_type = ov
                .content_type
                .clone()
                .unwrap_or_else(|| "application/json".to_string());
            success_body.insert(
                "content".into(),
                json!({ content_type: { "schema": schema } }),
            );
        } else if let Some(schema) = success_schema {
            let content_type = success_override
                .and_then(|r| r.content_type.clone())
                .or_else(|| success_content_type.map(str::to_string))
                .unwrap_or_else(|| "application/json".to_string());
            success_body.insert(
                "content".into(),
                json!({ content_type: { "schema": schema } }),
            );
        }
    }
    responses.insert(success_status.clone(), Value::Object(success_body));

    // Additional responses from openapi.toml.
    if let Some(override_) = override_ {
        for (status, response) in &override_.responses {
            if status == &success_status {
                continue;
            }
            validate_status(status, &route.loc, "response status")?;
            responses.insert(status.clone(), response_value(status, response));
        }
    }

    // Status codes that are guaranteed by the route macros; runtime merging
    // re-applies them from the actual registration (controller inheritance
    // included), but emitting them here makes schemas.json complete too.
    let mut auto = Vec::new();
    if route.validate {
        auto.push(("400", "Validation Failed"));
    }
    if route.has_auth {
        auto.push(("401", "Unauthorized"));
    }
    if route.has_policy_or_permission {
        auto.push(("403", "Forbidden"));
    }
    for (status, description) in auto {
        if !responses.contains_key(status) {
            responses.insert(status.to_string(), problem_response(description));
        }
    }

    operation.insert("responses".into(), Value::Object(responses));
    Ok(Value::Object(operation))
}

fn response_value(status: &str, response: &ResponseOverride) -> Value {
    let mut body = Map::new();
    body.insert(
        "description".into(),
        json!(
            response
                .description
                .clone()
                .unwrap_or_else(|| status_reason(status).to_string())
        ),
    );
    if let Some(schema) = &response.schema {
        let content_type = response
            .content_type
            .clone()
            .unwrap_or_else(|| "application/json".to_string());
        body.insert(
            "content".into(),
            json!({ content_type: { "schema": schema } }),
        );
    }
    Value::Object(body)
}

fn problem_response(description: &str) -> Value {
    json!({
        "description": description,
        "content": {
            "application/problem+json": {
                "schema": { "$ref": "#/components/schemas/ProblemDetails" }
            }
        }
    })
}

/// JSON Schema matching `uad::error::ProblemDetails` (the RFC 7807 body
/// serialized for `ApiResult` failures and validation rejections).
fn problem_details_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "type": { "type": "string" },
            "title": { "type": "string" },
            "status": {
                "type": "integer",
                "format": "int32",
                "minimum": 0,
                "maximum": 65535
            },
            "detail": { "type": "string" },
            "instance": { "type": "string" },
            "errors": {
                "type": "object",
                "additionalProperties": {
                    "type": "array",
                    "items": { "type": "string" }
                }
            }
        },
        "required": ["type", "title", "status"]
    })
}

fn return_shape(
    generator: &mut Generator<'_>,
    route: &ScannedRoute,
) -> Result<(Option<&'static str>, Option<Value>)> {
    let Some((ty, loc)) = &route.return_type else {
        return Ok((None, None));
    };
    let resolved = generator
        .resolver
        .resolve(&route.module, &Subst::new(), ty, loc)?;
    match resolved {
        RType::Unit => Ok((None, None)),
        RType::ApiResult(inner) => {
            let schema = generator.schema_for(&unwrap_json(&inner), Direction::Response, loc)?;
            Ok((Some("application/json"), Some(schema)))
        }
        RType::Json(inner) => {
            let schema = generator.schema_for(&inner, Direction::Response, loc)?;
            Ok((Some("application/json"), Some(schema)))
        }
        RType::Result(ok, _err) => match &*ok {
            RType::Json(inner) => {
                let schema = generator.schema_for(inner, Direction::Response, loc)?;
                Ok((Some("application/json"), Some(schema)))
            }
            RType::Unit => Ok((None, None)),
            other => Err(loc.error(format!(
                "unsupported handler return `Result<{}, E>`: the success type must be \
                 `Json<T>` (or use `ApiResult<T>`) so its response schema can be derived",
                other.display_name()
            ))),
        },
        RType::Str | RType::String => Ok((Some("text/plain"), Some(json!({"type": "string"})))),
        other => Err(loc.error(format!(
            "unsupported handler return type `{}`: expected ApiResult<T>, Result<Json<T>, E>, \
             Json<T> (or a type alias expanding to one), &str/String, or ()",
            other.display_name()
        ))),
    }
}

fn unwrap_json(ty: &RType) -> RType {
    match ty {
        RType::Json(inner) => unwrap_json(inner),
        other => other.clone(),
    }
}

fn path_parameters(
    generator: &mut Generator<'_>,
    route: &ScannedRoute,
    openapi_path: &str,
) -> Result<Vec<Value>> {
    let params = path_template_names(openapi_path);
    if params.is_empty() {
        if !route.path_inputs.is_empty() {
            return Err(route.loc.error(
                "handler extracts Path parameters but the route path has no `{parameter}` \
                 placeholders",
            ));
        }
        return Ok(Vec::new());
    }
    match route.path_inputs.as_slice() {
        [] => Err(route.loc.error(format!(
            "route `{openapi_path}` declares path parameter(s) {} but the handler has no \
             #[path]/Path extractor; add one (types are never guessed)",
            params.join(", ")
        ))),
        [(_, ty, loc)] => {
            let resolved = generator
                .resolver
                .resolve(&route.module, &Subst::new(), ty, loc)?;
            let unwrapped = match &resolved {
                RType::Option(inner) => &**inner,
                other => other,
            };
            let named_struct = match unwrapped {
                RType::User { canonical, args }
                    if generator.resolver.override_for(canonical).is_none() =>
                {
                    match generator.ws.find_item(canonical) {
                        Some(crate::scan::ItemDef::Struct(def))
                            if matches!(def.fields, FieldsShape::Named(_)) =>
                        {
                            let container = parse_container_serde(&def.attrs, &def.loc)?;
                            (!container.transparent).then(|| (canonical.clone(), args.clone()))
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            let schemas: Vec<Value> = if let Some((canonical, args)) = named_struct {
                named_path_schemas(generator, &canonical, &args, &params, loc, &resolved)?
            } else if params.len() == 1 {
                vec![generator.field_schema(
                    unwrapped,
                    Direction::Request,
                    true,
                    &crate::attrs::ValidationRules::default(),
                    loc,
                )?]
            } else {
                match &resolved {
                    RType::Tuple(items) if items.len() == params.len() => {
                        let mut out = Vec::new();
                        for item in items {
                            let item = match item {
                                RType::Option(inner) => &**inner,
                                other => other,
                            };
                            out.push(generator.field_schema(
                                item,
                                Direction::Request,
                                true,
                                &crate::attrs::ValidationRules::default(),
                                loc,
                            )?);
                        }
                        out
                    }
                    RType::User { canonical, args } => {
                        named_path_schemas(generator, canonical, args, &params, loc, &resolved)?
                    }
                    _ => {
                        return Err(loc.error(format!(
                            "route `{openapi_path}` has {} path parameters but the handler extracts \
                             a single `{}`; use a tuple or named-field path struct matching {}",
                            params.len(),
                            resolved.display_name(),
                            params.join(", ")
                        )));
                    }
                }
            };
            if schemas.len() != params.len() {
                return Err(loc.error(format!(
                    "could not map {} path parameter(s) ({}) to the `{}` extractor",
                    params.len(),
                    params.join(", "),
                    resolved.display_name()
                )));
            }
            Ok(params
                .into_iter()
                .zip(schemas)
                .map(|(name, schema)| {
                    json!({
                        "name": name,
                        "in": "path",
                        "required": true,
                        "schema": schema
                    })
                })
                .collect())
        }
        _ => Err(route.loc.error(
            "multiple Path extractors on one handler are unsupported for OpenAPI generation; \
             use a single Path<T>",
        )),
    }
}

fn named_path_schemas(
    generator: &mut Generator<'_>,
    canonical: &str,
    args: &[RType],
    params: &[String],
    loc: &Loc,
    resolved: &RType,
) -> Result<Vec<Value>> {
    if generator.resolver.override_for(canonical).is_some() {
        return Err(loc.error(format!(
            "Path<{}> maps path parameters by struct field names, but `{canonical}` has an \
             openapi.toml schema override; use Path<(T1, T2)> or separate parameter types",
            resolved.display_name()
        )));
    }
    let struct_def = match generator.ws.find_item(canonical).cloned() {
        Some(crate::scan::ItemDef::Struct(def)) => def,
        Some(_) => {
            return Err(loc.error(format!(
                "Path<{}> must be a struct with named fields to map path parameters",
                resolved.display_name()
            )));
        }
        None => {
            return Err(loc.error(format!(
                "cannot resolve Path<{}> in the scanned workspace",
                resolved.display_name()
            )));
        }
    };
    if struct_def.generics.len() != args.len() {
        return Err(struct_def.loc.error(format!(
            "type `{}` expects {} generic argument(s), found {}",
            struct_def.canonical,
            struct_def.generics.len(),
            args.len()
        )));
    }
    let container = parse_container_serde(&struct_def.attrs, &struct_def.loc)?;
    let FieldsShape::Named(fields) = &struct_def.fields else {
        return Err(loc.error(format!(
            "Path<{}> must have named fields to map path parameters",
            resolved.display_name()
        )));
    };
    let subst: Subst = struct_def
        .generics
        .iter()
        .cloned()
        .zip(args.iter().cloned())
        .collect();
    let mut map: BTreeMap<String, Value> = BTreeMap::new();
    for field in fields {
        let serde = parse_field_serde(&field.attrs, &field.loc)?;
        generator.ensure_no_manual_conversion(&struct_def.canonical, &serde)?;
        if serde.skipped(Direction::Request) {
            continue;
        }
        if serde.flatten {
            return Err(field
                .loc
                .error("#[serde(flatten)] in a Path struct is unsupported"));
        }
        let rust_name = field.ident.clone().unwrap_or_default();
        let name = field_name_with_rule(
            &rust_name,
            &serde,
            Direction::Request,
            container.rename_all.get(Direction::Request).copied(),
        );
        let validation = parse_validation(&field.attrs, &field.loc)?;
        let ty = generator.resolve_field_type(&struct_def.module, &subst, &field.ty, &field.loc)?;
        let schema =
            generator.field_schema(&ty, Direction::Request, true, &validation, &field.loc)?;
        map.insert(name, schema);
    }
    let mut out = Vec::new();
    for param in params {
        let Some(schema) = map.get(param) else {
            return Err(loc.error(format!(
                "Path<{}> has no deserializable field named `{param}` for the route path",
                resolved.display_name()
            )));
        };
        out.push(schema.clone());
    }
    Ok(out)
}

struct QueryField {
    schema: Value,
    required: bool,
}

fn query_parameters(generator: &mut Generator<'_>, route: &ScannedRoute) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (ty, loc) in &route.query_inputs {
        let resolved = generator
            .resolver
            .resolve(&route.module, &Subst::new(), ty, loc)?;
        let fields = query_fields(generator, &resolved, loc)?;
        for (name, field) in fields {
            if !seen.insert(name.clone()) {
                return Err(loc.error(format!(
                    "duplicate query parameter `{name}` across Query extractors"
                )));
            }
            out.push(json!({
                "name": name,
                "in": "query",
                "required": field.required,
                "schema": field.schema
            }));
        }
    }
    Ok(out)
}

fn query_fields(
    generator: &mut Generator<'_>,
    ty: &RType,
    loc: &Loc,
) -> Result<Vec<(String, QueryField)>> {
    match ty {
        RType::User { canonical, args } => {
            if generator.resolver.override_for(canonical).is_some() {
                return Err(loc.error(format!(
                    "Query<{}> uses an openapi.toml schema override; query parameter names \
                     cannot be inferred from an override. Use a scanned struct with named fields",
                    ty.display_name()
                )));
            }
            let struct_def = match generator.ws.find_item(canonical).cloned() {
                Some(crate::scan::ItemDef::Struct(def)) => def,
                Some(_) => {
                    return Err(loc.error(format!(
                        "Query<{}> must be a struct with named fields",
                        ty.display_name()
                    )));
                }
                None => {
                    return Err(loc.error(format!(
                        "cannot resolve Query<{}> in the scanned workspace",
                        ty.display_name()
                    )));
                }
            };
            let container = parse_container_serde(&struct_def.attrs, &struct_def.loc)?;
            let fields = named_query_fields(
                generator,
                &struct_def,
                args,
                &container.default,
                container.rename_all.get(Direction::Request).copied(),
                loc,
            )?;
            Ok(fields)
        }
        RType::Map(_, _) => Err(loc.error(
            "Query<HashMap/BTreeMap> is unsupported because query parameter names are not \
             statically known; use a struct with named fields",
        )),
        other => Err(loc.error(format!(
            "Query<{}> must resolve to a struct with named fields",
            other.display_name()
        ))),
    }
}

fn named_query_fields(
    generator: &mut Generator<'_>,
    def: &StructDef,
    args: &[RType],
    container_default: &bool,
    container_rule: Option<RenameRule>,
    _loc: &Loc,
) -> Result<Vec<(String, QueryField)>> {
    if def.generics.len() != args.len() {
        return Err(def.loc.error(format!(
            "type `{}` expects {} generic argument(s), found {}",
            def.canonical,
            def.generics.len(),
            args.len()
        )));
    }
    let subst: Subst = def
        .generics
        .iter()
        .cloned()
        .zip(args.iter().cloned())
        .collect();
    let FieldsShape::Named(fields) = &def.fields else {
        return Err(def.loc.error(format!(
            "Query<{}> must be a struct with named fields",
            def.canonical
        )));
    };
    let mut out = Vec::new();
    for field in fields {
        let serde = parse_field_serde(&field.attrs, &field.loc)?;
        generator.ensure_no_manual_conversion(&def.canonical, &serde)?;
        if serde.skipped(Direction::Request) {
            continue;
        }
        if serde.flatten {
            let ty = generator.resolve_field_type(&def.module, &subst, &field.ty, &field.loc)?;
            match ty {
                RType::User { canonical, args } => {
                    let inner_def = match generator.ws.find_item(&canonical).cloned() {
                        Some(crate::scan::ItemDef::Struct(s)) => s,
                        _ => {
                            return Err(field.loc.error(
                                "Query #[serde(flatten)] requires a scanned struct with named \
                                 fields",
                            ));
                        }
                    };
                    let inner_container = parse_container_serde(&inner_def.attrs, &inner_def.loc)?;
                    let inner_fields = named_query_fields(
                        generator,
                        &inner_def,
                        &args,
                        &inner_container.default,
                        inner_container.rename_all.get(Direction::Request).copied(),
                        &field.loc,
                    )?;
                    out.extend(inner_fields);
                }
                RType::Map(_, _) => {
                    return Err(field
                        .loc
                        .error("Query #[serde(flatten)] on HashMap/BTreeMap is unsupported"));
                }
                other => {
                    return Err(field.loc.error(format!(
                        "Query #[serde(flatten)] requires a struct or map, found `{}`",
                        other.display_name()
                    )));
                }
            }
            continue;
        }
        let rust_name = field.ident.clone().unwrap_or_default();
        let name = field_name_with_rule(&rust_name, &serde, Direction::Request, container_rule);
        let validation = parse_validation(&field.attrs, &field.loc)?;
        let ty = generator.resolve_field_type(&def.module, &subst, &field.ty, &field.loc)?;
        let schema =
            generator.field_schema(&ty, Direction::Request, true, &validation, &field.loc)?;
        let required =
            validation.required || (!ty.is_option() && !serde.default && !*container_default);
        out.push((name, QueryField { schema, required }));
    }
    Ok(out)
}

fn validate_security(
    security: &Value,
    schemes: &BTreeSet<String>,
    loc: Option<&Loc>,
    context: &str,
) -> Result<()> {
    let fail = |msg: String| -> Error {
        match loc {
            Some(loc) => loc.error(format!("{context}: {msg}")),
            None => Error::new(format!("{context}: {msg}")),
        }
    };
    let Value::Array(requirements) = security else {
        return Err(fail(
            "security must be an array of requirement objects".into(),
        ));
    };
    if requirements.is_empty() {
        return Err(fail(
            "security cannot be an empty array for a protected route; mark the route #[public] \
             instead"
                .into(),
        ));
    }
    for requirement in requirements {
        let Value::Object(map) = requirement else {
            return Err(fail("each security requirement must be an object".into()));
        };
        for (name, scopes) in map {
            if !schemes.contains(name) {
                return Err(fail(format!(
                    "security scheme `{name}` is not defined under [security_schemes.{name}] in \
                     openapi.toml"
                )));
            }
            if !scopes.is_array() {
                return Err(fail(format!(
                    "security requirement `{name}` must map to an array of scope strings"
                )));
            }
        }
    }
    Ok(())
}

fn validate_route_override_key(key: &str, route: &RouteOverride) -> Result<()> {
    let _ = normalize_override_key(key)?;
    if let Some(status) = &route.success_status {
        validate_status(
            status,
            &Loc {
                file: "openapi.toml".into(),
                line: 1,
            },
            "success_status",
        )?;
    }
    for status in route.responses.keys() {
        validate_status(
            status,
            &Loc {
                file: "openapi.toml".into(),
                line: 1,
            },
            "response status",
        )?;
    }
    Ok(())
}

fn normalize_override_key(key: &str) -> Result<String> {
    let Some((method, path)) = key.split_once(char::is_whitespace) else {
        return Err(Error::new(format!(
            "route override key `{key}` must have the form `METHOD /path`"
        )));
    };
    let method = method.trim().to_ascii_uppercase();
    if !matches!(
        method.as_str(),
        "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS" | "TRACE"
    ) {
        return Err(Error::new(format!(
            "route override key `{key}` has unknown HTTP method `{method}`"
        )));
    }
    let path = openapi_path(&normalize_route_path(path.trim()));
    Ok(format!("{method} {path}"))
}

fn route_override<'a>(
    config: &'a Config,
    route: &ScannedRoute,
    openapi_path: &str,
) -> Result<Option<&'a RouteOverride>> {
    let wanted = format!("{} {openapi_path}", route.method);
    for (key, value) in &config.routes {
        if normalize_override_key(key)? == wanted {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

fn validate_status(status: &str, loc: &Loc, what: &str) -> Result<()> {
    if status == "default" {
        return Ok(());
    }
    let valid = status.len() == 3
        && status.chars().all(|c| c.is_ascii_digit())
        && status
            .parse::<u16>()
            .is_ok_and(|code| (100..=599).contains(&code));
    if valid {
        Ok(())
    } else {
        Err(loc.error(format!(
            "invalid {what} `{status}`: expected a three-digit HTTP status code or `default`"
        )))
    }
}

fn status_reason(status: &str) -> &'static str {
    match status {
        "200" => "OK",
        "201" => "Created",
        "202" => "Accepted",
        "204" => "No Content",
        "400" => "Bad Request",
        "401" => "Unauthorized",
        "403" => "Forbidden",
        "404" => "Not Found",
        "409" => "Conflict",
        "422" => "Unprocessable Entity",
        "429" => "Too Many Requests",
        "500" => "Internal Server Error",
        "default" => "Error",
        _ => "Response",
    }
}

/// Converts an axum route template (`/users/:id`, `/files/{*rest}`) to an
/// OpenAPI template (`/users/{id}`, `/files/{rest}`).
pub fn openapi_path(path: &str) -> String {
    let normalized = normalize_route_path(path);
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

/// Axum matches `/users/{id}` and `/users/{name}` as the same route shape;
/// conflict detection between cfg-gated handlers compares this shape.
fn route_shape(openapi_path: &str) -> String {
    openapi_path
        .split('/')
        .map(|segment| {
            if segment.starts_with('{') && segment.ends_with('}') && segment.len() > 2 {
                "{}"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn path_template_names(openapi_path: &str) -> Vec<String> {
    let mut out = Vec::new();
    for segment in openapi_path.split('/') {
        if segment.starts_with('{') && segment.ends_with('}') && segment.len() > 2 {
            let name = &segment[1..segment.len() - 1];
            if !name.starts_with('*') && !out.contains(&name.to_string()) {
                out.push(name.to_string());
            }
        }
    }
    out
}

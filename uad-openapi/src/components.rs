use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use crate::Result;
use crate::attrs::{
    ContainerSerde, RenameRule, ValidationRules, field_name_with_rule, parse_container_serde,
    parse_field_serde, parse_validation, parse_variant_serde, variant_name,
};
use crate::generator::{Generator, placeholder_slot_id};
use crate::rtype::{RType, Subst};
use crate::scan::{Direction, EnumDef, FieldDef, FieldsShape, ItemDef, Loc, StructDef, VariantDef};

impl<'a> Generator<'a> {
    pub(super) fn generate_slot_schema(
        &mut self,
        canonical: &str,
        args: &[RType],
        dir: Direction,
        loc: &Loc,
    ) -> Result<Value> {
        if let Some(override_schema) = self.resolver.override_for(canonical) {
            return Ok(override_schema.clone());
        }
        let Some(item) = self.ws.find_item(canonical).cloned() else {
            return Err(loc.error(format!(
                "cannot resolve type `{canonical}`; add a [types.\"{canonical}\"] override in \
                 openapi.toml for external or manually serialized types"
            )));
        };
        match item {
            ItemDef::Struct(def) => self.struct_slot_schema(&def, args, dir, loc),
            ItemDef::Enum(def) => self.enum_slot_schema(&def, args, dir, loc),
            ItemDef::Alias(alias) => Err(alias.loc.error(format!(
                "internal error: alias `{}` reached component generation unresolved",
                alias.canonical
            ))),
        }
    }

    pub(super) fn substitution(
        generics: &[String],
        args: &[RType],
        loc: &Loc,
        canonical: &str,
    ) -> Result<Subst> {
        if generics.len() != args.len() {
            return Err(loc.error(format!(
                "type `{canonical}` expects {} generic argument(s), found {}",
                generics.len(),
                args.len()
            )));
        }
        Ok(generics.iter().cloned().zip(args.iter().cloned()).collect())
    }

    fn struct_slot_schema(
        &mut self,
        def: &StructDef,
        args: &[RType],
        dir: Direction,
        loc: &Loc,
    ) -> Result<Value> {
        let container = parse_container_serde(&def.attrs, &def.loc)?;
        if let Some(marker) = container.manual_conversions.first() {
            return Err(self.container_manual_conversion_error(&def.canonical, marker));
        }
        let subst = Self::substitution(&def.generics, args, loc, &def.canonical)?;

        if container.tag.is_some() || container.untagged || container.content.is_some() {
            return Err(def.loc.error(
                "serde `tag`, `content` and `untagged` are enum-only attributes and cannot be \
                 used on a struct",
            ));
        }
        if container.transparent {
            return self.transparent_struct_schema(def, &subst, dir);
        }

        match &def.fields {
            FieldsShape::Named(fields) => self.named_object_schema(
                &def.canonical,
                fields,
                &def.module,
                &subst,
                dir,
                ObjectOptions {
                    container_default: container.default,
                    deny_unknown_fields: container.deny_unknown_fields,
                    variant_rule: container.rename_all.get(dir).copied(),
                },
            ),
            FieldsShape::Tuple(fields) => {
                self.tuple_payload_schema(&def.canonical, fields, &def.module, &subst, dir, true)
            }
            FieldsShape::Unit => Ok(json!({"type": "null"})),
        }
    }

    fn transparent_struct_schema(
        &mut self,
        def: &StructDef,
        subst: &Subst,
        dir: Direction,
    ) -> Result<Value> {
        let fields = match &def.fields {
            FieldsShape::Named(fields) | FieldsShape::Tuple(fields) => fields.as_slice(),
            FieldsShape::Unit => &[],
        };
        let mut active = Vec::new();
        for field in fields {
            let serde = parse_field_serde(&field.attrs, &field.loc)?;
            self.ensure_no_manual_conversion(&def.canonical, &serde)?;
            if serde.flatten {
                return Err(field
                    .loc
                    .error("#[serde(flatten)] is not valid with serde `transparent`"));
            }
            if !serde.skipped(dir) {
                active.push(field.clone());
            }
        }
        if active.len() != 1 {
            return Err(def
                .loc
                .error("serde `transparent` requires exactly one non-skipped field"));
        }
        let field = active.remove(0);
        let serde = parse_field_serde(&field.attrs, &field.loc)?;
        self.ensure_no_manual_conversion(&def.canonical, &serde)?;
        let validation = parse_validation(&field.attrs, &field.loc)?;
        let ty = self.resolve_field_type(&def.module, subst, &field.ty, &field.loc)?;
        self.field_schema(
            &ty,
            dir,
            dir == Direction::Response && serde.skip_serializing_if,
            &validation,
            &field.loc,
        )
    }

    fn named_object_schema(
        &mut self,
        canonical: &str,
        fields: &[FieldDef],
        module: &str,
        subst: &Subst,
        dir: Direction,
        options: ObjectOptions,
    ) -> Result<Value> {
        let ObjectOptions {
            container_default,
            deny_unknown_fields,
            variant_rule,
        } = options;
        let mut properties = Map::new();
        let mut required: BTreeSet<String> = BTreeSet::new();
        let mut additional: Option<Value> = None;
        let mut saw_flatten = false;

        for field in fields {
            let rust_name = field.ident.clone().ok_or_else(|| {
                field
                    .loc
                    .error("internal error: unnamed field in named object")
            })?;
            let serde = parse_field_serde(&field.attrs, &field.loc)?;
            self.ensure_no_manual_conversion(canonical, &serde)?;
            if serde.skipped(dir) {
                continue;
            }
            let validation = parse_validation(&field.attrs, &field.loc)?;
            let ty = self.resolve_field_type(module, subst, &field.ty, &field.loc)?;

            if serde.flatten {
                if !is_default_validation(&validation) {
                    return Err(field
                        .loc
                        .error("validate rules on #[serde(flatten)] fields are unsupported"));
                }
                let parts = self.flatten_parts(&ty, dir, &field.loc)?;
                saw_flatten = true;
                for (name, schema) in parts.properties {
                    if properties.contains_key(&name) {
                        return Err(field.loc.error(format!(
                            "duplicate JSON property `{name}` after #[serde(flatten)]"
                        )));
                    }
                    properties.insert(name, schema);
                }
                required.extend(parts.required);
                if let Some(extra) = parts.additional {
                    if let Some(previous) = &additional
                        && previous != &extra
                    {
                        return Err(field.loc.error(
                            "multiple #[serde(flatten)] maps with different value schemas \
                             are unsupported",
                        ));
                    }
                    additional = Some(extra);
                }
                continue;
            }

            let name = field_name_with_rule(&rust_name, &serde, dir, variant_rule);
            if properties.contains_key(&name) {
                return Err(field.loc.error(format!(
                    "duplicate serialized field name `{name}` in object schema"
                )));
            }
            let omit_option_null = dir == Direction::Response && serde.skip_serializing_if;
            let schema = self.field_schema(&ty, dir, omit_option_null, &validation, &field.loc)?;
            properties.insert(name.clone(), schema);

            let is_required = match dir {
                Direction::Request => {
                    validation.required || (!ty.is_option() && !serde.default && !container_default)
                }
                Direction::Response => !serde.skip_serializing_if,
            };
            if is_required {
                required.insert(name);
            }
        }

        let mut object = Map::new();
        object.insert("type".into(), json!("object"));
        if !properties.is_empty() {
            object.insert("properties".into(), Value::Object(properties));
        }
        if !required.is_empty() {
            object.insert(
                "required".into(),
                Value::Array(required.into_iter().map(Value::String).collect()),
            );
        }
        if let Some(additional) = additional {
            object.insert("additionalProperties".into(), additional);
        } else if deny_unknown_fields && !saw_flatten {
            object.insert("additionalProperties".into(), json!(false));
        }
        Ok(Value::Object(object))
    }

    fn flatten_parts(&mut self, ty: &RType, dir: Direction, loc: &Loc) -> Result<ObjectParts> {
        match ty {
            RType::Option(inner) => {
                if matches!(&**inner, RType::Map(_, _)) {
                    return Err(loc.error(
                        "#[serde(flatten)] on Option<HashMap/BTreeMap> is unsupported; use a \
                         non-optional map or a struct",
                    ));
                }
                let mut parts = self.flatten_parts(inner, dir, loc)?;
                parts.required.clear();
                Ok(parts)
            }
            RType::Map(key, value) => {
                if !self.is_json_map_key(key) {
                    return Err(loc.error(format!(
                        "#[serde(flatten)] map key type `{}` cannot be represented as a JSON \
                         object key",
                        key.display_name()
                    )));
                }
                let value = self.schema_for(value, dir, loc)?;
                Ok(ObjectParts {
                    properties: Map::new(),
                    required: BTreeSet::new(),
                    additional: Some(value),
                })
            }
            RType::User { .. } => {
                let value = self.schema_for(ty, dir, loc)?;
                let object = self.resolve_object_value(&value, loc, "flattened type")?;
                let mut properties = Map::new();
                if let Some(Value::Object(props)) = object.get("properties") {
                    properties = props.clone();
                }
                let mut required = BTreeSet::new();
                if let Some(Value::Array(items)) = object.get("required") {
                    for item in items {
                        if let Some(s) = item.as_str() {
                            required.insert(s.to_string());
                        }
                    }
                }
                let additional = object.get("additionalProperties").cloned();
                if additional
                    .as_ref()
                    .is_some_and(|v| v == &Value::Bool(false))
                {
                    // The outer object constrains unknown fields, not the
                    // flattened child's `deny_unknown_fields`.
                    Ok(ObjectParts {
                        properties,
                        required,
                        additional: None,
                    })
                } else {
                    Ok(ObjectParts {
                        properties,
                        required,
                        additional,
                    })
                }
            }
            other => Err(loc.error(format!(
                "#[serde(flatten)] requires a struct or HashMap/BTreeMap, found `{}`",
                other.display_name()
            ))),
        }
    }

    fn resolve_object_value(
        &self,
        value: &Value,
        loc: &Loc,
        what: &str,
    ) -> Result<Map<String, Value>> {
        if let Some(id) = placeholder_slot_id(value) {
            let resolved = self
                .slot_value(id)
                .cloned()
                .ok_or_else(|| loc.error("internal error: unresolved component reference"))?;
            if resolved.is_null() {
                return Err(loc.error(format!(
                    "recursive `{what}` cannot be inlined into an object schema"
                )));
            }
            return self.resolve_object_value(&resolved, loc, what);
        }
        let Value::Object(object) = value else {
            return Err(loc.error(format!("{what} must resolve to an object schema")));
        };
        let is_object = object
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t == "object")
            || object.contains_key("properties");
        if !is_object {
            return Err(loc.error(format!(
                "{what} must resolve to an object schema (set type = \"object\" in its \
                 openapi.toml override)"
            )));
        }
        Ok(object.clone())
    }

    fn tuple_payload_schema(
        &mut self,
        canonical: &str,
        fields: &[FieldDef],
        module: &str,
        subst: &Subst,
        dir: Direction,
        allow_newtype: bool,
    ) -> Result<Value> {
        let mut items = Vec::new();
        for field in fields {
            let serde = parse_field_serde(&field.attrs, &field.loc)?;
            self.ensure_no_manual_conversion(canonical, &serde)?;
            if serde.flatten {
                return Err(field
                    .loc
                    .error("#[serde(flatten)] is not valid on tuple/tuple-variant fields"));
            }
            if serde.skipped(dir) {
                continue;
            }
            let validation = parse_validation(&field.attrs, &field.loc)?;
            let ty = self.resolve_field_type(module, subst, &field.ty, &field.loc)?;
            items.push(self.field_schema(
                &ty,
                dir,
                dir == Direction::Response && serde.skip_serializing_if,
                &validation,
                &field.loc,
            )?);
        }
        if allow_newtype && fields.len() == 1 && items.len() == 1 {
            return Ok(items.remove(0));
        }
        let len = items.len();
        Ok(json!({
            "type": "array",
            "prefixItems": items,
            "minItems": len,
            "maxItems": len
        }))
    }

    fn enum_slot_schema(
        &mut self,
        def: &EnumDef,
        args: &[RType],
        dir: Direction,
        loc: &Loc,
    ) -> Result<Value> {
        let container = parse_container_serde(&def.attrs, &def.loc)?;
        if let Some(marker) = container.manual_conversions.first() {
            return Err(self.container_manual_conversion_error(&def.canonical, marker));
        }
        let subst = Self::substitution(&def.generics, args, loc, &def.canonical)?;
        let mut variants: Vec<PreparedVariant> = Vec::new();
        for variant in &def.variants {
            let prepared = self.prepare_variant(
                &def.canonical,
                variant,
                &def.module,
                &subst,
                dir,
                &container,
            )?;
            if let Some(prepared) = prepared {
                variants.push(prepared);
            }
        }
        if variants.is_empty() {
            return Err(def
                .loc
                .error("enum has no serializable variants in this direction"));
        }
        if container.transparent {
            return Err(def
                .loc
                .error("serde `transparent` is only supported on structs, not enums"));
        }
        if container.untagged {
            let schemas = variants
                .into_iter()
                .map(|v| {
                    if v.is_unit {
                        json!({"type": "null"})
                    } else {
                        v.payload
                    }
                })
                .collect::<Vec<_>>();
            return Ok(json!({"oneOf": schemas}));
        }
        if let Some(tag) = &container.tag {
            if let Some(content) = &container.content {
                return self.adjacent_enum_schema(&variants, tag, content, loc);
            }
            return self.internal_enum_schema(&variants, tag, &container, loc);
        }
        if container.content.is_some() {
            return Err(def.loc.error("serde `content` requires `tag`"));
        }
        self.external_enum_schema(&variants)
    }

    fn prepare_variant(
        &mut self,
        canonical: &str,
        variant: &VariantDef,
        module: &str,
        subst: &Subst,
        dir: Direction,
        container: &ContainerSerde,
    ) -> Result<Option<PreparedVariant>> {
        let serde = parse_variant_serde(&variant.attrs, &variant.loc)?;
        if serde.skipped(dir) {
            return Ok(None);
        }
        let name = variant_name(&variant.ident, &serde, container, dir);
        let rule = serde
            .rename_all
            .get(dir)
            .copied()
            .or_else(|| container.rename_all_fields.get(dir).copied());
        let is_unit = matches!(variant.fields, FieldsShape::Unit);
        let payload = match &variant.fields {
            FieldsShape::Unit => json!({"type": "null"}),
            FieldsShape::Named(fields) => self.named_object_schema(
                canonical,
                fields,
                module,
                subst,
                dir,
                ObjectOptions {
                    container_default: container.default,
                    deny_unknown_fields: container.deny_unknown_fields,
                    variant_rule: rule,
                },
            )?,
            FieldsShape::Tuple(fields) => {
                self.tuple_payload_schema(canonical, fields, module, subst, dir, true)?
            }
        };
        Ok(Some(PreparedVariant {
            name,
            is_unit,
            payload,
            loc: variant.loc.clone(),
        }))
    }

    fn external_enum_schema(&self, variants: &[PreparedVariant]) -> Result<Value> {
        if variants.iter().all(|v| v.is_unit) {
            let names = variants
                .iter()
                .map(|v| Value::String(v.name.clone()))
                .collect::<Vec<_>>();
            return Ok(json!({"type": "string", "enum": names}));
        }
        let mut one_of = Vec::with_capacity(variants.len());
        for variant in variants {
            if variant.is_unit {
                one_of.push(json!({"type": "string", "const": variant.name}));
            } else {
                let mut props = Map::new();
                props.insert(variant.name.clone(), variant.payload.clone());
                one_of.push(json!({
                    "type": "object",
                    "properties": props,
                    "required": [variant.name],
                    "additionalProperties": false
                }));
            }
        }
        Ok(json!({"oneOf": one_of}))
    }

    fn internal_enum_schema(
        &self,
        variants: &[PreparedVariant],
        tag: &str,
        container: &ContainerSerde,
        loc: &Loc,
    ) -> Result<Value> {
        let mut one_of = Vec::with_capacity(variants.len());
        for variant in variants {
            let mut object = if variant.is_unit {
                Map::new()
            } else {
                self.resolve_object_value(
                    &variant.payload,
                    &variant.loc,
                    "internally tagged variant",
                )?
            };
            let mut props = match object.remove("properties") {
                Some(Value::Object(map)) => map,
                _ => Map::new(),
            };
            if props.contains_key(tag) {
                return Err(variant.loc.error(format!(
                    "internally tagged field `{tag}` collides with a variant field"
                )));
            }
            props.insert(tag.to_string(), json!({"const": variant.name}));
            object.insert("type".into(), json!("object"));
            object.insert("properties".into(), Value::Object(props));
            let mut required = match object.remove("required") {
                Some(Value::Array(items)) => items
                    .into_iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            };
            if !required.iter().any(|r| r == tag) {
                required.push(tag.to_string());
            }
            required.sort();
            object.insert(
                "required".into(),
                Value::Array(required.into_iter().map(Value::String).collect()),
            );
            if container.deny_unknown_fields {
                object.insert("additionalProperties".into(), json!(false));
            }
            one_of.push(Value::Object(object));
        }
        let _ = loc;
        Ok(json!({"oneOf": one_of}))
    }

    fn adjacent_enum_schema(
        &self,
        variants: &[PreparedVariant],
        tag: &str,
        content: &str,
        loc: &Loc,
    ) -> Result<Value> {
        if tag == content {
            return Err(loc.error("serde `tag` and `content` cannot use the same field name"));
        }
        let mut one_of = Vec::with_capacity(variants.len());
        for variant in variants {
            let mut props = Map::new();
            props.insert(tag.to_string(), json!({"const": variant.name}));
            let required = if variant.is_unit {
                vec![Value::String(tag.to_string())]
            } else {
                props.insert(content.to_string(), variant.payload.clone());
                vec![
                    Value::String(tag.to_string()),
                    Value::String(content.to_string()),
                ]
            };
            one_of.push(json!({
                "type": "object",
                "properties": props,
                "required": required,
                "additionalProperties": false
            }));
        }
        Ok(json!({"oneOf": one_of}))
    }
}

struct PreparedVariant {
    name: String,
    is_unit: bool,
    payload: Value,
    loc: Loc,
}

struct ObjectParts {
    properties: Map<String, Value>,
    required: BTreeSet<String>,
    additional: Option<Value>,
}

struct ObjectOptions {
    container_default: bool,
    deny_unknown_fields: bool,
    variant_rule: Option<RenameRule>,
}

fn is_default_validation(v: &ValidationRules) -> bool {
    !v.required && v.max_length.is_none() && v.minimum.is_none() && v.maximum.is_none()
}

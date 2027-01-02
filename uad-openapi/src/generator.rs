use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::attrs::{
    FieldSerde, ManualMarker, ValidationRules, parse_container_serde, parse_field_serde,
    parse_validation,
};
use crate::config::Config;
use crate::rtype::{RType, Resolver, Subst};
use crate::scan::{Direction, FieldsShape, ItemDef, Loc, StructDef, Workspace};
use crate::{Error, Result};

const SLOT_PREFIX: &str = "__UAD_SLOT_";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SlotKey {
    pub canonical: String,
    pub args: Vec<RType>,
    pub dir: Direction,
}

struct Slot {
    key: SlotKey,
    schema: Value,
}

#[derive(Clone)]
struct UnwrapFrame {
    canonical: String,
    args: Vec<RType>,
}

pub struct Generator<'a> {
    pub ws: &'a Workspace,
    pub resolver: Resolver<'a>,
    slots: Vec<Slot>,
    slot_map: BTreeMap<SlotKey, usize>,
    unwrapping: Vec<UnwrapFrame>,
}

impl<'a> Generator<'a> {
    pub fn new(ws: &'a Workspace, config: &'a Config) -> Self {
        Self {
            ws,
            resolver: Resolver::new(ws, config),
            slots: Vec::new(),
            slot_map: BTreeMap::new(),
            unwrapping: Vec::new(),
        }
    }

    pub fn schema_for(&mut self, ty: &RType, dir: Direction, loc: &Loc) -> Result<Value> {
        Ok(match ty {
            RType::Bool => json!({"type": "boolean"}),
            RType::Char => json!({"type": "string", "minLength": 1, "maxLength": 1}),
            RType::Str | RType::String => json!({"type": "string"}),
            RType::Int { signed, bits } => {
                let mut map = Map::new();
                map.insert("type".into(), json!("integer"));
                if *bits <= 32 {
                    map.insert("format".into(), json!("int32"));
                } else if *bits <= 64 {
                    map.insert("format".into(), json!("int64"));
                }
                let bounds = match (*signed, *bits) {
                    (true, 8) => Some((i8::MIN as i128, i8::MAX as i128)),
                    (true, 16) => Some((i16::MIN as i128, i16::MAX as i128)),
                    (true, 32) => Some((i32::MIN as i128, i32::MAX as i128)),
                    (true, 64) => Some((i64::MIN as i128, i64::MAX as i128)),
                    (false, 8) => Some((0, u8::MAX as i128)),
                    (false, 16) => Some((0, u16::MAX as i128)),
                    (false, 32) => Some((0, u32::MAX as i128)),
                    (false, 64) => Some((0, u64::MAX as i128)),
                    _ => None,
                };
                if let Some((min, max)) = bounds {
                    if let Some(min) = serde_json::Number::from_i128(min) {
                        map.insert("minimum".into(), Value::Number(min));
                    }
                    if let Some(max) = serde_json::Number::from_i128(max) {
                        map.insert("maximum".into(), Value::Number(max));
                    }
                }
                Value::Object(map)
            }
            RType::Float { bits } => {
                if *bits <= 32 {
                    json!({"type": "number", "format": "float"})
                } else {
                    json!({"type": "number", "format": "double"})
                }
            }
            RType::Unit => json!({"type": "null"}),
            RType::Option(inner) => {
                let inner = self.schema_for(inner, dir, loc)?;
                nullable(inner)
            }
            RType::Vec(inner) => {
                let items = self.schema_for(inner, dir, loc)?;
                json!({"type": "array", "items": items})
            }
            RType::Array(inner, len) => {
                let items = self.schema_for(inner, dir, loc)?;
                json!({
                    "type": "array",
                    "items": items,
                    "minItems": len,
                    "maxItems": len
                })
            }
            RType::Map(key, value) => {
                if !self.is_json_map_key(key) {
                    return Err(loc.error(format!(
                        "map key type `{}` cannot be represented as a JSON object key; use a \
                         string/integer/UUID key (or provide a string-typed [types] override for \
                         a custom key type)",
                        key.display_name()
                    )));
                }
                let value = self.schema_for(value, dir, loc)?;
                json!({"type": "object", "additionalProperties": value})
            }
            RType::Tuple(items) => {
                let mut prefix = Vec::with_capacity(items.len());
                for item in items {
                    prefix.push(self.schema_for(item, dir, loc)?);
                }
                json!({
                    "type": "array",
                    "prefixItems": prefix,
                    "minItems": items.len(),
                    "maxItems": items.len()
                })
            }
            RType::Uuid => json!({"type": "string", "format": "uuid"}),
            RType::Date => json!({"type": "string", "format": "date"}),
            RType::DateTime => json!({"type": "string", "format": "date-time"}),
            RType::Time => json!({"type": "string", "format": "time"}),
            RType::AnyValue => json!({}),
            RType::User { canonical, args } => self.user_schema(canonical, args, dir, loc)?,
            RType::Json(_) | RType::ApiResult(_) | RType::Result(_, _) | RType::AnyError => {
                return Err(loc.error(format!(
                    "`{}` is only supported as a handler return/extractor wrapper, not as a field \
                     or parameter type",
                    ty.display_name()
                )));
            }
        })
    }

    fn user_schema(
        &mut self,
        canonical: &str,
        args: &[RType],
        dir: Direction,
        loc: &Loc,
    ) -> Result<Value> {
        let is_newtype = match self.ws.find_item(canonical) {
            Some(ItemDef::Struct(def)) => Self::struct_is_newtype_candidate(def),
            _ => false,
        };
        if is_newtype {
            if let Some(override_schema) = self.resolver.override_for(canonical) {
                return Ok(override_schema.clone());
            }
            return self.unwrap_newtype(canonical, args, dir, loc);
        }
        let id = self.ensure_slot(canonical, args, dir, loc)?;
        Ok(slot_ref(id))
    }

    fn struct_is_newtype_candidate(def: &StructDef) -> bool {
        match &def.fields {
            FieldsShape::Tuple(fields) if fields.len() == 1 => true,
            FieldsShape::Named(_) | FieldsShape::Tuple(_) => {
                parse_container_serde(&def.attrs, &def.loc)
                    .map(|container| container.transparent)
                    .unwrap_or(false)
            }
            FieldsShape::Unit => false,
        }
    }

    fn unwrap_newtype(
        &mut self,
        canonical: &str,
        args: &[RType],
        dir: Direction,
        loc: &Loc,
    ) -> Result<Value> {
        let def = match self.ws.find_item(canonical) {
            Some(ItemDef::Struct(def)) => def.clone(),
            Some(_) => {
                return Err(loc.error(format!(
                    "internal error: non-struct type `{canonical}` reached newtype resolution"
                )));
            }
            None => {
                return Err(loc.error(format!(
                    "cannot resolve type `{canonical}`; add a [types.\"{canonical}\"] override in \
                     openapi.toml"
                )));
            }
        };
        if let Some(pos) = self
            .unwrapping
            .iter()
            .position(|frame| frame.canonical == canonical && frame.args == args)
        {
            let mut chain = self.unwrapping[pos..]
                .iter()
                .map(|frame| {
                    RType::User {
                        canonical: frame.canonical.clone(),
                        args: frame.args.clone(),
                    }
                    .display_name()
                })
                .collect::<Vec<_>>();
            chain.push(
                RType::User {
                    canonical: canonical.to_string(),
                    args: args.to_vec(),
                }
                .display_name(),
            );
            let key = self.override_key_for(canonical);
            return Err(loc.error(format!(
                "recursive newtype cycle detected: `{}`; single-field newtypes cannot wrap each \
                 other cyclically - add a [types.\"{key}\"] override in openapi.toml or break the \
                 cycle",
                chain.join(" -> ")
            )));
        }
        self.unwrapping.push(UnwrapFrame {
            canonical: canonical.to_string(),
            args: args.to_vec(),
        });
        let result = self.unwrap_newtype_inner(&def, canonical, args, dir, loc);
        self.unwrapping.pop();
        result
    }

    fn unwrap_newtype_inner(
        &mut self,
        def: &StructDef,
        canonical: &str,
        args: &[RType],
        dir: Direction,
        loc: &Loc,
    ) -> Result<Value> {
        let container = parse_container_serde(&def.attrs, &def.loc)?;
        if container.tag.is_some() || container.untagged || container.content.is_some() {
            return Err(def.loc.error(
                "serde `tag`, `content` and `untagged` are enum-only attributes and cannot be \
                 used on a struct",
            ));
        }
        if let Some((kind, impl_loc)) = self.ws.manual_serde_marker(canonical, dir) {
            let reason = format!("a hand-written `{kind}` implementation");
            return Err(self.newtype_override_error(canonical, &reason, impl_loc));
        }
        if let Some(marker) = container.manual_conversions.first() {
            let reason = format!("a manual serde `{}` conversion attribute", marker.name);
            return Err(self.newtype_override_error(canonical, &reason, &marker.loc));
        }
        let subst = Self::substitution(&def.generics, args, loc, canonical)?;
        let (field, field_serde) = if container.transparent {
            let fields = match &def.fields {
                FieldsShape::Named(fields) | FieldsShape::Tuple(fields) => fields.as_slice(),
                FieldsShape::Unit => &[],
            };
            let mut active = Vec::new();
            for field in fields {
                let serde = parse_field_serde(&field.attrs, &field.loc)?;
                if let Some(marker) = serde.manual_conversions.first() {
                    let reason = format!("a manual serde field attribute `{}`", marker.name);
                    return Err(self.newtype_override_error(canonical, &reason, &marker.loc));
                }
                if serde.flatten {
                    return Err(field
                        .loc
                        .error("#[serde(flatten)] is not valid with serde `transparent`"));
                }
                if !serde.skipped(dir) {
                    active.push((field.clone(), serde));
                }
            }
            if active.len() != 1 {
                return Err(def
                    .loc
                    .error("serde `transparent` requires exactly one non-skipped field"));
            }
            active.remove(0)
        } else {
            match &def.fields {
                FieldsShape::Tuple(fields) if fields.len() == 1 => {
                    let field = fields[0].clone();
                    let serde = parse_field_serde(&field.attrs, &field.loc)?;
                    (field, serde)
                }
                _ => {
                    return Err(def
                        .loc
                        .error(format!("type `{canonical}` is not a single-field newtype")));
                }
            }
        };
        if let Some(marker) = field_serde.manual_conversions.first() {
            let reason = format!("a manual serde field attribute `{}`", marker.name);
            return Err(self.newtype_override_error(canonical, &reason, &marker.loc));
        }
        if field_serde.flatten {
            return Err(field
                .loc
                .error("#[serde(flatten)] is not valid on tuple/tuple-variant fields"));
        }
        if field_serde.skipped(dir) {
            return Ok(json!({
                "type": "array",
                "prefixItems": [],
                "minItems": 0,
                "maxItems": 0
            }));
        }
        let validation = parse_validation(&field.attrs, &field.loc)?;
        let ty = self.resolve_field_type(&def.module, &subst, &field.ty, &field.loc)?;
        self.field_schema(
            &ty,
            dir,
            dir == Direction::Response && field_serde.skip_serializing_if,
            &validation,
            &field.loc,
        )
    }

    pub(super) fn ensure_no_manual_conversion(
        &self,
        canonical: &str,
        serde: &FieldSerde,
    ) -> Result<()> {
        serde.ensure_no_manual_conversion(canonical, &self.override_key_for(canonical))
    }

    pub(super) fn container_manual_conversion_error(
        &self,
        canonical: &str,
        marker: &ManualMarker,
    ) -> Error {
        let key = self.override_key_for(canonical);
        marker.loc.error(format!(
            "unsupported serde container attribute `{}` on type `{canonical}`; manual \
             serialization must be described through a [types.\"{key}\"] override in \
             openapi.toml",
            marker.name
        ))
    }

    fn newtype_override_error(&self, canonical: &str, reason: &str, loc: &Loc) -> Error {
        let key = self.override_key_for(canonical);
        loc.error(format!(
            "type `{canonical}` has {reason}, so its newtype inner field cannot be used to \
             infer the JSON schema; add a [types.\"{key}\"] override in openapi.toml"
        ))
    }

    pub(super) fn override_key_for(&self, canonical: &str) -> String {
        for root in &self.ws.root_crates {
            if let Some(rest) = canonical
                .strip_prefix(root.as_str())
                .and_then(|rest| rest.strip_prefix("::"))
            {
                return format!("crate::{rest}");
            }
        }
        canonical.to_string()
    }

    pub fn ensure_slot(
        &mut self,
        canonical: &str,
        args: &[RType],
        dir: Direction,
        loc: &Loc,
    ) -> Result<usize> {
        let key = SlotKey {
            canonical: canonical.to_string(),
            args: args.to_vec(),
            dir,
        };
        if let Some(id) = self.slot_map.get(&key) {
            return Ok(*id);
        }
        let id = self.slots.len();
        self.slots.push(Slot {
            key: key.clone(),
            schema: Value::Null,
        });
        self.slot_map.insert(key, id);
        let schema = self.generate_slot_schema(canonical, args, dir, loc)?;
        self.slots[id].schema = schema;
        Ok(id)
    }

    /// Schema for one field/parameter, applying serde Option handling and
    /// `#[derive(Validate)]` constraints. `omit_option_null` is used for
    /// `skip_serializing_if` responses and query parameters where `None` is
    /// omitted rather than serialized as `null`.
    pub fn field_schema(
        &mut self,
        ty: &RType,
        dir: Direction,
        omit_option_null: bool,
        validation: &ValidationRules,
        loc: &Loc,
    ) -> Result<Value> {
        match ty {
            RType::Option(inner) => {
                if validation.max_length.is_some()
                    || validation.minimum.is_some()
                    || validation.maximum.is_some()
                {
                    return Err(loc.error(format!(
                        "validate `max_length`/`range` are not supported on `{}`: Option<T> \
                         only implements the `required` presence check",
                        ty.display_name()
                    )));
                }
                let schema = self.schema_for(inner, dir, loc)?;
                if omit_option_null || validation.required {
                    // `skip_serializing_if` omits None, and `required` rejects
                    // None; a present value is always the inner non-null type.
                    Ok(schema)
                } else {
                    Ok(nullable(schema))
                }
            }
            other => {
                let mut schema = self.schema_for(other, dir, loc)?;
                apply_validation_shape(&mut schema, other, validation, loc)?;
                Ok(schema)
            }
        }
    }

    pub(super) fn is_json_map_key(&self, ty: &RType) -> bool {
        match ty {
            RType::Str
            | RType::String
            | RType::Char
            | RType::Uuid
            | RType::Date
            | RType::DateTime
            | RType::Time
            | RType::Int { .. } => true,
            RType::User { canonical, .. } => {
                matches!(
                    self.resolver
                        .override_for(canonical)
                        .and_then(|schema| schema.get("type"))
                        .and_then(Value::as_str),
                    Some("string" | "integer")
                )
            }
            _ => false,
        }
    }

    pub fn resolve_field_type(
        &self,
        module: &str,
        subst: &Subst,
        ty: &syn::Type,
        loc: &Loc,
    ) -> Result<RType> {
        self.resolver.resolve(module, subst, ty, loc)
    }

    pub fn finish(self, roots: &mut [Value]) -> Result<BTreeMap<String, Value>> {
        // Group slots by type identity (without direction).
        type DirectionSlots = (Option<usize>, Option<usize>);
        let mut groups: BTreeMap<(String, Vec<RType>), DirectionSlots> = BTreeMap::new();
        for (id, slot) in self.slots.iter().enumerate() {
            let entry = groups
                .entry((slot.key.canonical.clone(), slot.key.args.clone()))
                .or_insert((None, None));
            match slot.key.dir {
                Direction::Request => entry.0 = Some(id),
                Direction::Response => entry.1 = Some(id),
            }
        }

        let mut id_to_name: BTreeMap<usize, String> = BTreeMap::new();
        let mut name_owner: BTreeMap<String, usize> = BTreeMap::new();
        for ((canonical, args), (request, response)) in &groups {
            let base = component_base_name(canonical, args);
            match (request, response) {
                (Some(req), Some(resp)) => {
                    if self.slots_equivalent(*req, *resp, &mut BTreeSet::new()) {
                        assign_name(&mut id_to_name, &mut name_owner, *req, base.clone())?;
                        id_to_name.insert(*resp, base);
                    } else {
                        assign_name(&mut id_to_name, &mut name_owner, *resp, base.clone())?;
                        let input_name = format!("{base}.Input");
                        assign_name(&mut id_to_name, &mut name_owner, *req, input_name)?;
                    }
                }
                (Some(only), None) | (None, Some(only)) => {
                    assign_name(&mut id_to_name, &mut name_owner, *only, base)?;
                }
                (None, None) => {}
            }
        }

        for root in roots.iter_mut() {
            rewrite_slots(root, &id_to_name);
        }
        let mut components = BTreeMap::new();
        for (id, slot) in self.slots.iter().enumerate() {
            let name = id_to_name
                .get(&id)
                .cloned()
                .ok_or_else(|| Error::new("internal error: component slot has no name"))?;
            // When request and response were deduplicated, keep the schema of
            // the id that owns the name.
            if name_owner.get(&name) == Some(&id) {
                let mut schema = slot.schema.clone();
                rewrite_slots(&mut schema, &id_to_name);
                components.insert(name, schema);
            }
        }

        // Drop components that are never referenced from an operation (for
        // example a struct that was only inlined through `#[serde(flatten)]`).
        let mut reachable = BTreeSet::new();
        let mut stack: Vec<String> = Vec::new();
        for root in roots.iter() {
            collect_component_refs(root, &mut stack);
        }
        while let Some(name) = stack.pop() {
            if !reachable.insert(name.clone()) {
                continue;
            }
            if let Some(schema) = components.get(&name) {
                collect_component_refs(schema, &mut stack);
            }
        }
        components.retain(|name, _| reachable.contains(name));
        Ok(components)
    }

    pub(super) fn slot_value(&self, id: usize) -> Option<&Value> {
        self.slots.get(id).map(|slot| &slot.schema)
    }

    fn slots_equivalent(&self, a: usize, b: usize, visited: &mut BTreeSet<(usize, usize)>) -> bool {
        if a == b {
            return true;
        }
        if !visited.insert((a, b)) {
            return true;
        }
        values_equivalent(&self.slots[a].schema, &self.slots[b].schema, self, visited)
    }
}

fn assign_name(
    id_to_name: &mut BTreeMap<usize, String>,
    name_owner: &mut BTreeMap<String, usize>,
    id: usize,
    name: String,
) -> Result<()> {
    if let Some(prev) = name_owner.get(&name)
        && *prev != id
    {
        return Err(Error::new(format!(
            "OpenAPI component name collision for `{name}`; rename the type or add a schema \
             override"
        )));
    }
    name_owner.insert(name.clone(), id);
    id_to_name.insert(id, name);
    Ok(())
}

fn values_equivalent(
    a: &Value,
    b: &Value,
    generator: &Generator<'_>,
    visited: &mut BTreeSet<(usize, usize)>,
) -> bool {
    if let (Value::Object(am), Value::Object(bm)) = (a, b) {
        match (slot_ref_id(a), slot_ref_id(b)) {
            (Some(ai), Some(bi)) => {
                if !generator.slots_equivalent(ai, bi, visited) {
                    return false;
                }
                let a_rest = am.iter().filter(|(k, _)| k.as_str() != "$ref");
                let b_rest = bm.iter().filter(|(k, _)| k.as_str() != "$ref");
                if am.len() != bm.len() {
                    return false;
                }
                return a_rest.zip(b_rest).all(|((ak, av), (bk, bv))| {
                    ak == bk && values_equivalent(av, bv, generator, visited)
                });
            }
            (Some(ai), None) if am.len() == 1 => {
                return values_equivalent(&generator.slots[ai].schema, b, generator, visited);
            }
            (None, Some(bi)) if bm.len() == 1 => {
                return values_equivalent(a, &generator.slots[bi].schema, generator, visited);
            }
            _ => {}
        }
    }
    match (a, b) {
        (Value::Object(am), Value::Object(bm)) => {
            am.len() == bm.len()
                && am.iter().all(|(key, av)| {
                    bm.get(key)
                        .is_some_and(|bv| values_equivalent(av, bv, generator, visited))
                })
        }
        (Value::Array(aa), Value::Array(ba)) => {
            aa.len() == ba.len()
                && aa
                    .iter()
                    .zip(ba)
                    .all(|(av, bv)| values_equivalent(av, bv, generator, visited))
        }
        _ => a == b,
    }
}

pub(super) fn placeholder_slot_id(value: &Value) -> Option<usize> {
    let obj = value.as_object()?;
    if obj.len() != 1 {
        return None;
    }
    slot_ref_id(value)
}

fn slot_ref_id(value: &Value) -> Option<usize> {
    let obj = value.as_object()?;
    let s = obj.get("$ref")?.as_str()?;
    let raw = s.strip_prefix(SLOT_PREFIX)?.strip_suffix("__")?;
    raw.parse().ok()
}

fn slot_ref(id: usize) -> Value {
    json!({"$ref": format!("{SLOT_PREFIX}{id}__")})
}

fn rewrite_slots(value: &mut Value, names: &BTreeMap<usize, String>) {
    let replacement = slot_ref_id(value)
        .and_then(|id| names.get(&id))
        .map(|name| format!("#/components/schemas/{name}"));
    match value {
        Value::Object(map) => {
            if let Some(replacement) = replacement {
                map.insert("$ref".into(), Value::String(replacement));
            }
            for child in map.values_mut() {
                rewrite_slots(child, names);
            }
        }
        Value::Array(items) => {
            for child in items {
                rewrite_slots(child, names);
            }
        }
        _ => {}
    }
}

const COMPONENT_REF_PREFIX: &str = "#/components/schemas/";

fn collect_component_refs(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(reference)) = map.get("$ref")
                && let Some(name) = reference.strip_prefix(COMPONENT_REF_PREFIX)
                && !name.contains('/')
            {
                out.push(name.to_string());
            }
            for child in map.values() {
                collect_component_refs(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_component_refs(child, out);
            }
        }
        _ => {}
    }
}

pub fn nullable(schema: Value) -> Value {
    json!({"anyOf": [schema, {"type": "null"}]})
}

fn apply_validation_shape(
    schema: &mut Value,
    ty: &RType,
    validation: &ValidationRules,
    loc: &Loc,
) -> Result<()> {
    let obj = schema
        .as_object_mut()
        .ok_or_else(|| loc.error("validation rule cannot be applied to a non-object schema"))?;
    let kind = type_kind(ty);
    if validation.required {
        if kind == TypeKind::String {
            obj.insert("minLength".into(), json!(1));
        } else if kind == TypeKind::Array {
            obj.insert("minItems".into(), json!(1));
        } else {
            return Err(loc.error(format!(
                "validate `required` is only supported on String, Vec, or Option<T>, found `{}`",
                ty.display_name()
            )));
        }
    }
    if let Some(max) = validation.max_length {
        match kind {
            TypeKind::String => {
                obj.insert("maxLength".into(), json!(max));
            }
            TypeKind::Array => {
                obj.insert("maxItems".into(), json!(max));
            }
            TypeKind::Number => {
                return Err(loc.error(format!(
                    "validate `max_length` requires String or Vec, found `{}`",
                    ty.display_name()
                )));
            }
            TypeKind::Other => {
                return Err(loc.error(format!(
                    "validate `max_length` requires String or Vec, found `{}` (use a \
                     [types] override for custom HasLen types)",
                    ty.display_name()
                )));
            }
        }
    }
    if validation.minimum.is_some() || validation.maximum.is_some() {
        if kind != TypeKind::Number {
            return Err(loc.error(format!(
                "validate `range` is only representable in OpenAPI for numeric types, found \
                 `{}` (lexicographic/string/custom ranges are unsupported)",
                ty.display_name()
            )));
        }
        if let Some(min) = validation.minimum {
            let min = serde_json::Number::from_i128(min)
                .ok_or_else(|| loc.error("range min does not fit a JSON number"))?;
            obj.insert("minimum".into(), Value::Number(min));
        }
        if let Some(max) = validation.maximum {
            let max = serde_json::Number::from_i128(max)
                .ok_or_else(|| loc.error("range max does not fit a JSON number"))?;
            obj.insert("maximum".into(), Value::Number(max));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TypeKind {
    String,
    Array,
    Number,
    Other,
}

fn type_kind(ty: &RType) -> TypeKind {
    match ty {
        RType::Str
        | RType::String
        | RType::Char
        | RType::Uuid
        | RType::Date
        | RType::DateTime
        | RType::Time => TypeKind::String,
        RType::Vec(_) | RType::Array(_, _) => TypeKind::Array,
        RType::Int { .. } | RType::Float { .. } => TypeKind::Number,
        RType::Option(inner) => type_kind(inner),
        _ => TypeKind::Other,
    }
}

fn component_base_name(canonical: &str, args: &[RType]) -> String {
    let mut name = canonical
        .split("::")
        .map(sanitize_component)
        .collect::<Vec<_>>()
        .join(".");
    for arg in args {
        name.push_str(".Of.");
        name.push_str(&rtype_component_name(arg));
    }
    name
}

fn rtype_component_name(ty: &RType) -> String {
    match ty {
        RType::Bool => "bool".into(),
        RType::Char => "char".into(),
        RType::Str => "str".into(),
        RType::String => "string".into(),
        RType::Int { signed, bits } => format!("{}{}", if *signed { 'i' } else { 'u' }, bits),
        RType::Float { bits } => format!("f{bits}"),
        RType::Unit => "unit".into(),
        RType::Option(inner) => format!("Option.{}", rtype_component_name(inner)),
        RType::Vec(inner) => format!("Vec.{}", rtype_component_name(inner)),
        RType::Array(inner, len) => format!("Array.{len}.{}", rtype_component_name(inner)),
        RType::Map(key, value) => format!(
            "Map.{}.{}",
            rtype_component_name(key),
            rtype_component_name(value)
        ),
        RType::Tuple(items) => format!(
            "Tuple.{}",
            items
                .iter()
                .map(rtype_component_name)
                .collect::<Vec<_>>()
                .join(".")
        ),
        RType::Uuid => "Uuid".into(),
        RType::Date => "NaiveDate".into(),
        RType::DateTime => "DateTime".into(),
        RType::Time => "NaiveTime".into(),
        RType::AnyValue => "Value".into(),
        RType::Json(inner) => format!("Json.{}", rtype_component_name(inner)),
        RType::ApiResult(inner) => format!("ApiResult.{}", rtype_component_name(inner)),
        RType::Result(ok, err) => format!(
            "Result.{}.{}",
            rtype_component_name(ok),
            rtype_component_name(err)
        ),
        RType::AnyError => "Error".into(),
        RType::User { canonical, args } => component_base_name(canonical, args),
    }
}

fn sanitize_component(segment: &str) -> String {
    segment
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

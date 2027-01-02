use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Meta, Token};

use crate::Result;
use crate::scan::{Direction, Loc, loc_of};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameRule {
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    ScreamingSnake,
    Kebab,
    ScreamingKebab,
}

impl RenameRule {
    fn parse(value: &str, loc: &Loc) -> Result<Self> {
        Ok(match value {
            "lowercase" => Self::Lower,
            "UPPERCASE" => Self::Upper,
            "PascalCase" => Self::Pascal,
            "camelCase" => Self::Camel,
            "snake_case" => Self::Snake,
            "SCREAMING_SNAKE_CASE" => Self::ScreamingSnake,
            "kebab-case" => Self::Kebab,
            "SCREAMING-KEBAB-CASE" => Self::ScreamingKebab,
            other => {
                return Err(loc.error(format!("unknown serde rename_all rule `{other}`")));
            }
        })
    }

    pub fn apply_field(self, name: &str) -> String {
        match self {
            Self::Lower => name.to_ascii_lowercase(),
            Self::Snake => name.to_string(),
            Self::Upper | Self::ScreamingSnake => name.to_ascii_uppercase(),
            Self::Pascal => {
                let mut out = String::new();
                let mut capitalize = true;
                for ch in name.chars() {
                    if ch == '_' {
                        capitalize = true;
                    } else if capitalize {
                        out.push(ch.to_ascii_uppercase());
                        capitalize = false;
                    } else {
                        out.push(ch);
                    }
                }
                out
            }
            Self::Camel => {
                let pascal = Self::Pascal.apply_field(name);
                let mut chars = pascal.chars();
                match chars.next() {
                    Some(first) => {
                        let mut out = first.to_ascii_lowercase().to_string();
                        out.push_str(chars.as_str());
                        out
                    }
                    None => String::new(),
                }
            }
            Self::Kebab => name.replace('_', "-"),
            Self::ScreamingKebab => name.replace('_', "-").to_ascii_uppercase(),
        }
    }

    pub fn apply_variant(self, name: &str) -> String {
        match self {
            Self::Pascal => name.to_string(),
            Self::Lower => name.to_ascii_lowercase(),
            Self::Upper => name.to_ascii_uppercase(),
            Self::Camel => {
                let mut chars = name.chars();
                match chars.next() {
                    Some(first) => {
                        let mut out = first.to_ascii_lowercase().to_string();
                        out.push_str(chars.as_str());
                        out
                    }
                    None => String::new(),
                }
            }
            Self::Snake => {
                let mut out = String::new();
                for (i, ch) in name.char_indices() {
                    if i > 0 && ch.is_uppercase() {
                        out.push('_');
                    }
                    out.push(ch.to_ascii_lowercase());
                }
                out
            }
            Self::ScreamingSnake => Self::Snake.apply_variant(name).to_ascii_uppercase(),
            Self::Kebab => Self::Snake.apply_variant(name).replace('_', "-"),
            Self::ScreamingKebab => Self::Snake
                .apply_variant(name)
                .replace('_', "-")
                .to_ascii_uppercase(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Directional<T> {
    pub serialize: Option<T>,
    pub deserialize: Option<T>,
}

impl<T> Default for Directional<T> {
    fn default() -> Self {
        Self {
            serialize: None,
            deserialize: None,
        }
    }
}

impl<T> Directional<T> {
    pub fn get(&self, dir: Direction) -> Option<&T> {
        match dir {
            Direction::Request => self.deserialize.as_ref(),
            Direction::Response => self.serialize.as_ref(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManualMarker {
    pub name: String,
    pub loc: Loc,
}

#[derive(Clone, Debug, Default)]
pub struct ContainerSerde {
    pub rename: Directional<String>,
    pub rename_all: Directional<RenameRule>,
    pub rename_all_fields: Directional<RenameRule>,
    pub tag: Option<String>,
    pub content: Option<String>,
    pub untagged: bool,
    pub transparent: bool,
    pub deny_unknown_fields: bool,
    pub default: bool,
    pub manual_conversions: Vec<ManualMarker>,
}

#[derive(Clone, Debug, Default)]
pub struct FieldSerde {
    pub rename: Directional<String>,
    pub rename_all: Directional<RenameRule>,
    pub skip: bool,
    pub skip_serializing: bool,
    pub skip_deserializing: bool,
    pub skip_serializing_if: bool,
    pub default: bool,
    pub flatten: bool,
    pub manual_conversions: Vec<ManualMarker>,
}

impl FieldSerde {
    pub fn skipped(&self, dir: Direction) -> bool {
        self.skip
            || match dir {
                Direction::Request => self.skip_deserializing,
                Direction::Response => self.skip_serializing,
            }
    }

    pub fn ensure_no_manual_conversion(&self, canonical: &str, override_key: &str) -> Result<()> {
        if let Some(marker) = self.manual_conversions.first() {
            return Err(marker.loc.error(format!(
                "unsupported serde field attribute `{}` on type `{canonical}`; manual \
                 serialization must be described through a [types.\"{override_key}\"] override \
                 in openapi.toml",
                marker.name
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ValidationRules {
    pub required: bool,
    pub max_length: Option<usize>,
    pub minimum: Option<i128>,
    pub maximum: Option<i128>,
}

fn attr_name(attr: &Attribute) -> Option<String> {
    attr.path().segments.last().map(|s| s.ident.to_string())
}

fn serde_metas(attrs: &[Attribute], loc: &Loc) -> Result<Vec<Meta>> {
    let mut out = Vec::new();
    for attr in attrs {
        let path = attr.path();
        if path.segments.len() > 1
            && path
                .segments
                .first()
                .is_some_and(|segment| segment.ident == "serde")
        {
            return Err(loc.error("unsupported qualified serde attribute"));
        }
        if attr_name(attr).as_deref() != Some("serde") {
            continue;
        }
        let Meta::List(list) = &attr.meta else {
            return Err(loc.error("`#[serde]` must be written as `#[serde(...)]`"));
        };
        let items = list
            .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            .map_err(|e| loc.error(format!("invalid serde attribute: {e}")))?;
        out.extend(items);
    }
    Ok(out)
}

fn string_value(meta: &Meta, loc: &Loc, name: &str) -> Result<String> {
    match meta {
        Meta::NameValue(nv) => match &nv.value {
            syn::Expr::Lit(expr) => match &expr.lit {
                syn::Lit::Str(s) => Ok(s.value()),
                _ => Err(loc.error(format!("serde `{name}` expects a string literal"))),
            },
            _ => Err(loc.error(format!("serde `{name}` expects a string literal"))),
        },
        _ => Err(loc.error(format!("serde `{name}` expects `= \"...\"`"))),
    }
}

fn directional_string(meta: &Meta, loc: &Loc, name: &str) -> Result<Directional<String>> {
    match meta {
        Meta::NameValue(_) => {
            let value = string_value(meta, loc, name)?;
            Ok(Directional {
                serialize: Some(value.clone()),
                deserialize: Some(value),
            })
        }
        Meta::List(list) => {
            let mut out = Directional::default();
            let items = list
                .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .map_err(|e| loc.error(format!("invalid serde `{name}(...)` arguments: {e}")))?;
            for item in items {
                match &item {
                    Meta::NameValue(nv) if nv.path.is_ident("serialize") => {
                        out.serialize = Some(string_value(&item, loc, "rename(serialize)")?);
                    }
                    Meta::NameValue(nv) if nv.path.is_ident("deserialize") => {
                        out.deserialize = Some(string_value(&item, loc, "rename(deserialize)")?);
                    }
                    other => {
                        return Err(loc.error(format!(
                            "serde `{name}(...)` accepts only `serialize = \"...\"` and \
                             `deserialize = \"...\"`, found `{}`",
                            quote::ToTokens::to_token_stream(other)
                        )));
                    }
                }
            }
            if out.serialize.is_none() && out.deserialize.is_none() {
                return Err(loc.error(format!(
                    "serde `{name}(...)` needs serialize and/or deserialize"
                )));
            }
            Ok(out)
        }
        _ => Err(loc.error(format!("invalid serde `{name}` attribute"))),
    }
}

fn directional_rule(meta: &Meta, loc: &Loc, name: &str) -> Result<Directional<RenameRule>> {
    let raw = directional_string(meta, loc, name)?;
    let serialize = raw
        .serialize
        .as_deref()
        .map(|s| RenameRule::parse(s, loc))
        .transpose()?;
    let deserialize = raw
        .deserialize
        .as_deref()
        .map(|s| RenameRule::parse(s, loc))
        .transpose()?;
    Ok(Directional {
        serialize,
        deserialize,
    })
}

fn ensure_flag(meta: &Meta, loc: &Loc, name: &str) -> Result<()> {
    if matches!(meta, Meta::Path(_)) {
        Ok(())
    } else {
        Err(loc.error(format!("serde `{name}` is a bare flag and takes no value")))
    }
}

pub fn parse_container_serde(attrs: &[Attribute], loc: &Loc) -> Result<ContainerSerde> {
    let mut out = ContainerSerde::default();
    for meta in serde_metas(attrs, loc)? {
        let Some(path) = meta.path().get_ident().map(|i| i.to_string()) else {
            return Err(loc.error("unsupported qualified serde attribute"));
        };
        match path.as_str() {
            "rename" => out.rename = directional_string(&meta, loc, "rename")?,
            "rename_all" => out.rename_all = directional_rule(&meta, loc, "rename_all")?,
            "rename_all_fields" => {
                out.rename_all_fields = directional_rule(&meta, loc, "rename_all_fields")?
            }
            "tag" => {
                let value = string_value(&meta, loc, "tag")?;
                if value.is_empty() {
                    return Err(loc.error("serde `tag` cannot be empty"));
                }
                out.tag = Some(value);
            }
            "content" => {
                let value = string_value(&meta, loc, "content")?;
                if value.is_empty() {
                    return Err(loc.error("serde `content` cannot be empty"));
                }
                out.content = Some(value);
            }
            "untagged" => {
                ensure_flag(&meta, loc, "untagged")?;
                out.untagged = true;
            }
            "transparent" => {
                ensure_flag(&meta, loc, "transparent")?;
                out.transparent = true;
            }
            "deny_unknown_fields" => {
                ensure_flag(&meta, loc, "deny_unknown_fields")?;
                out.deny_unknown_fields = true;
            }
            "default" => {
                if !matches!(meta, Meta::Path(_) | Meta::NameValue(_)) {
                    return Err(loc.error("serde `default` expects no value or `= \"path\"`"));
                }
                if matches!(meta, Meta::NameValue(_)) {
                    let _ = string_value(&meta, loc, "default")?;
                }
                out.default = true;
            }
            "from" | "try_from" | "into" => {
                let _ = string_value(&meta, loc, &path)?;
                out.manual_conversions.push(ManualMarker {
                    loc: loc_of(&loc.file, meta.span()),
                    name: path,
                });
            }
            other => {
                return Err(loc.error(format!(
                    "unsupported serde container attribute `{other}`; manual serialization must \
                     be described through a [types.\"...\"] override in openapi.toml"
                )));
            }
        }
    }
    if out.content.is_some() && out.tag.is_none() {
        return Err(loc.error("serde `content` requires `tag` (adjacent tagging)"));
    }
    if out.untagged && out.tag.is_some() {
        return Err(loc.error("serde `untagged` cannot be combined with `tag`"));
    }
    Ok(out)
}

pub fn parse_field_serde(attrs: &[Attribute], loc: &Loc) -> Result<FieldSerde> {
    let mut out = FieldSerde::default();
    for meta in serde_metas(attrs, loc)? {
        let Some(path) = meta.path().get_ident().map(|i| i.to_string()) else {
            return Err(loc.error("unsupported qualified serde attribute"));
        };
        match path.as_str() {
            "rename" => out.rename = directional_string(&meta, loc, "rename")?,
            "rename_all" => out.rename_all = directional_rule(&meta, loc, "rename_all")?,
            "skip" => {
                ensure_flag(&meta, loc, "skip")?;
                out.skip = true;
            }
            "skip_serializing" => {
                ensure_flag(&meta, loc, "skip_serializing")?;
                out.skip_serializing = true;
            }
            "skip_deserializing" => {
                ensure_flag(&meta, loc, "skip_deserializing")?;
                out.skip_deserializing = true;
            }
            "skip_serializing_if" => {
                let _ = string_value(&meta, loc, "skip_serializing_if")?;
                out.skip_serializing_if = true;
            }
            "default" => {
                if !matches!(meta, Meta::Path(_) | Meta::NameValue(_)) {
                    return Err(loc.error("serde `default` expects no value or `= \"path\"`"));
                }
                if matches!(meta, Meta::NameValue(_)) {
                    let _ = string_value(&meta, loc, "default")?;
                }
                out.default = true;
            }
            "flatten" => {
                ensure_flag(&meta, loc, "flatten")?;
                out.flatten = true;
            }
            "with" | "serialize_with" | "deserialize_with" => {
                let _ = string_value(&meta, loc, &path)?;
                out.manual_conversions.push(ManualMarker {
                    loc: loc_of(&loc.file, meta.span()),
                    name: path,
                });
            }
            other => {
                return Err(loc.error(format!(
                    "unsupported serde field attribute `{other}`; use a [types.\"...\"] override \
                     in openapi.toml for manual serialization"
                )));
            }
        }
    }
    Ok(out)
}

pub fn parse_variant_serde(attrs: &[Attribute], loc: &Loc) -> Result<FieldSerde> {
    let mut out = FieldSerde::default();
    for meta in serde_metas(attrs, loc)? {
        let Some(path) = meta.path().get_ident().map(|i| i.to_string()) else {
            return Err(loc.error("unsupported qualified serde attribute"));
        };
        match path.as_str() {
            "rename" => out.rename = directional_string(&meta, loc, "rename")?,
            "rename_all" => out.rename_all = directional_rule(&meta, loc, "rename_all")?,
            "skip" => {
                ensure_flag(&meta, loc, "skip")?;
                out.skip = true;
            }
            "skip_serializing" => {
                ensure_flag(&meta, loc, "skip_serializing")?;
                out.skip_serializing = true;
            }
            "skip_deserializing" => {
                ensure_flag(&meta, loc, "skip_deserializing")?;
                out.skip_deserializing = true;
            }
            other => {
                return Err(loc.error(format!("unsupported serde variant attribute `{other}`")));
            }
        }
    }
    Ok(out)
}

pub fn parse_validation(attrs: &[Attribute], loc: &Loc) -> Result<ValidationRules> {
    let mut out = ValidationRules::default();
    for attr in attrs {
        if attr_name(attr).as_deref() != Some("validate") {
            continue;
        }
        let Meta::List(list) = &attr.meta else {
            return Err(loc.error("`#[validate(...)]` takes a rule list"));
        };
        let items = list
            .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            .map_err(|e| loc.error(format!("invalid validate rule: {e}")))?;
        for item in items {
            match &item {
                Meta::Path(path) if path.is_ident("required") => out.required = true,
                Meta::NameValue(nv) if nv.path.is_ident("max_length") => {
                    let digits = integer_value(&nv.value, loc)?;
                    let value = digits.parse::<usize>().map_err(|_| {
                        loc.error("`max_length` must be a non-negative integer that fits usize")
                    })?;
                    out.max_length = Some(value);
                }
                Meta::List(range) if range.path.is_ident("range") => {
                    let items = range
                        .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                        .map_err(|e| loc.error(format!("invalid `range` rule: {e}")))?;
                    if items.is_empty() {
                        return Err(loc.error("`range` needs `min = N` and/or `max = N`"));
                    }
                    for item in items {
                        let Meta::NameValue(nv) = &item else {
                            return Err(loc.error("`range` expects `min = N` / `max = N`"));
                        };
                        let value = integer_value(&nv.value, loc)?
                            .parse::<i128>()
                            .map_err(|_| loc.error("range bound must be an integer"))?;
                        if nv.path.is_ident("min") {
                            out.minimum = Some(value);
                        } else if nv.path.is_ident("max") {
                            out.maximum = Some(value);
                        } else {
                            return Err(loc.error("`range` accepts only `min` and `max`"));
                        }
                    }
                }
                other => {
                    return Err(loc.error(format!(
                        "unknown validate rule `{}`; supported: required, max_length, range",
                        quote::ToTokens::to_token_stream(other)
                    )));
                }
            }
        }
    }
    if let (Some(lo), Some(hi)) = (out.minimum, out.maximum)
        && lo > hi
    {
        return Err(loc.error("`range` min must be less than or equal to max"));
    }
    Ok(out)
}

fn integer_value(expr: &syn::Expr, loc: &Loc) -> Result<String> {
    match expr {
        syn::Expr::Lit(expr_lit) => match &expr_lit.lit {
            syn::Lit::Int(i) => Ok(i.base10_digits().to_string()),
            _ => Err(loc.error("expected an integer literal")),
        },
        syn::Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => match &*unary.expr {
            syn::Expr::Lit(expr_lit) => match &expr_lit.lit {
                syn::Lit::Int(i) => Ok(format!("-{}", i.base10_digits())),
                _ => Err(loc.error("expected an integer literal")),
            },
            _ => Err(loc.error("expected an integer literal")),
        },
        _ => Err(loc.error("expected an integer literal")),
    }
}

pub fn variant_name(
    rust_name: &str,
    serde: &FieldSerde,
    container: &ContainerSerde,
    dir: Direction,
) -> String {
    if let Some(name) = serde.rename.get(dir) {
        return name.clone();
    }
    if let Some(rule) = serde.rename_all.get(dir) {
        return rule.apply_variant(rust_name);
    }
    if let Some(rule) = container.rename_all.get(dir) {
        return rule.apply_variant(rust_name);
    }
    rust_name.to_string()
}

pub fn field_name_with_rule(
    rust_name: &str,
    serde: &FieldSerde,
    dir: Direction,
    fallback: Option<RenameRule>,
) -> String {
    if let Some(name) = serde.rename.get(dir) {
        return name.clone();
    }
    if let Some(rule) = serde.rename_all.get(dir) {
        return rule.apply_field(rust_name);
    }
    if let Some(rule) = fallback {
        return rule.apply_field(rust_name);
    }
    rust_name.to_string()
}

#[cfg(test)]
mod tests {
    use super::RenameRule;
    use crate::scan::Loc;

    fn parse(value: &str) -> RenameRule {
        RenameRule::parse(
            value,
            &Loc {
                file: "test.rs".into(),
                line: 1,
            },
        )
        .unwrap()
    }

    #[test]
    fn all_rename_rules_match_serde_for_fields() {
        let cases = [
            ("lowercase", "UserName_Value", "username_value"),
            ("UPPERCASE", "UserName_Value", "USERNAME_VALUE"),
            ("PascalCase", "user_name_value", "UserNameValue"),
            ("camelCase", "user_name_value", "userNameValue"),
            ("snake_case", "user_name_value", "user_name_value"),
            ("snake_case", "UserName", "UserName"),
            ("SCREAMING_SNAKE_CASE", "user_name_value", "USER_NAME_VALUE"),
            ("kebab-case", "user_name_value", "user-name-value"),
            ("SCREAMING-KEBAB-CASE", "user_name_value", "USER-NAME-VALUE"),
        ];
        for (rule, input, expected) in cases {
            assert_eq!(
                parse(rule).apply_field(input),
                expected,
                "field rule {rule} on {input}"
            );
        }
        assert_eq!(parse("PascalCase").apply_field("http_url"), "HttpUrl");
        assert_eq!(
            parse("PascalCase").apply_field("_leading_name"),
            "LeadingName"
        );
    }

    #[test]
    fn all_rename_rules_match_serde_for_variants() {
        let cases = [
            ("lowercase", "ReadOnlyItem", "readonlyitem"),
            ("UPPERCASE", "ReadOnlyItem", "READONLYITEM"),
            ("PascalCase", "ReadOnlyItem", "ReadOnlyItem"),
            ("camelCase", "ReadOnlyItem", "readOnlyItem"),
            ("snake_case", "ReadOnlyItem", "read_only_item"),
            ("SCREAMING_SNAKE_CASE", "ReadOnlyItem", "READ_ONLY_ITEM"),
            ("kebab-case", "ReadOnlyItem", "read-only-item"),
            ("SCREAMING-KEBAB-CASE", "ReadOnlyItem", "READ-ONLY-ITEM"),
        ];
        for (rule, input, expected) in cases {
            assert_eq!(
                parse(rule).apply_variant(input),
                expected,
                "variant rule {rule} on {input}"
            );
        }
        assert_eq!(
            parse("snake_case").apply_variant("HTTPRequest"),
            "h_t_t_p_request"
        );
    }
}

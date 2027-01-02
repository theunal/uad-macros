use std::collections::BTreeMap;

use serde_json::Value;
use syn::{GenericArgument, PathArguments, Type};

use crate::Result;
use crate::config::Config;
use crate::scan::{ItemDef, Loc, ResolvedName, Workspace};

/// A Rust type after resolving imports, aliases and generics.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RType {
    Bool,
    Char,
    Str,
    String,
    Int {
        signed: bool,
        bits: u16,
    },
    Float {
        bits: u16,
    },
    Unit,
    Option(Box<RType>),
    Vec(Box<RType>),
    Array(Box<RType>, usize),
    Map(Box<RType>, Box<RType>),
    Tuple(Vec<RType>),
    Uuid,
    Date,
    DateTime,
    Time,
    AnyValue,
    Json(Box<RType>),
    ApiResult(Box<RType>),
    Result(Box<RType>, Box<RType>),
    /// Error type of `Result<Json<T>, E>`; it has no JSON schema.
    AnyError,
    User {
        canonical: String,
        args: Vec<RType>,
    },
}

impl RType {
    pub fn display_name(&self) -> String {
        match self {
            RType::Bool => "bool".into(),
            RType::Char => "char".into(),
            RType::Str => "str".into(),
            RType::String => "String".into(),
            RType::Int { signed, bits } => {
                format!("{}{}", if *signed { 'i' } else { 'u' }, bits)
            }
            RType::Float { bits } => format!("f{bits}"),
            RType::Unit => "()".into(),
            RType::Option(inner) => format!("Option<{}>", inner.display_name()),
            RType::Vec(inner) => format!("Vec<{}>", inner.display_name()),
            RType::Array(inner, len) => format!("[{}; {len}]", inner.display_name()),
            RType::Map(key, value) => {
                format!("HashMap<{}, {}>", key.display_name(), value.display_name())
            }
            RType::Tuple(items) => format!(
                "({})",
                items
                    .iter()
                    .map(RType::display_name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            RType::Uuid => "Uuid".into(),
            RType::Date => "NaiveDate".into(),
            RType::DateTime => "DateTime".into(),
            RType::Time => "NaiveTime".into(),
            RType::AnyValue => "serde_json::Value".into(),
            RType::Json(inner) => format!("Json<{}>", inner.display_name()),
            RType::ApiResult(inner) => format!("ApiResult<{}>", inner.display_name()),
            RType::Result(ok, err) => {
                format!("Result<{}, {}>", ok.display_name(), err.display_name())
            }
            RType::AnyError => "error".into(),
            RType::User { canonical, args } => {
                if args.is_empty() {
                    canonical.clone()
                } else {
                    format!(
                        "{}<{}>",
                        canonical,
                        args.iter()
                            .map(RType::display_name)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            }
        }
    }

    pub fn is_option(&self) -> bool {
        matches!(self, RType::Option(_))
    }
}

pub type Subst = BTreeMap<String, RType>;

pub struct Resolver<'a> {
    pub ws: &'a Workspace,
    pub config: &'a Config,
}

impl<'a> Resolver<'a> {
    pub fn new(ws: &'a Workspace, config: &'a Config) -> Self {
        Self { ws, config }
    }

    pub fn resolve(&self, module: &str, subst: &Subst, ty: &Type, loc: &Loc) -> Result<RType> {
        self.resolve_depth(module, subst, ty, loc, 0)
    }

    fn resolve_depth(
        &self,
        module: &str,
        subst: &Subst,
        ty: &Type,
        loc: &Loc,
        depth: usize,
    ) -> Result<RType> {
        if depth > 64 {
            return Err(loc.error("type alias expansion is too deep (possible cycle)"));
        }
        match ty {
            Type::Paren(inner) => self.resolve_depth(module, subst, &inner.elem, loc, depth),
            Type::Group(inner) => self.resolve_depth(module, subst, &inner.elem, loc, depth),
            Type::Reference(inner) => self.resolve_depth(module, subst, &inner.elem, loc, depth),
            Type::Slice(inner) => Ok(RType::Vec(Box::new(self.resolve_depth(
                module,
                subst,
                &inner.elem,
                loc,
                depth,
            )?))),
            Type::Array(array) => {
                let inner = self.resolve_depth(module, subst, &array.elem, loc, depth)?;
                let len = match &array.len {
                    syn::Expr::Lit(expr) => match &expr.lit {
                        syn::Lit::Int(int) => int.base10_parse::<usize>().map_err(|_| {
                            loc.error("array length must be a non-negative integer literal")
                        })?,
                        _ => return Err(loc.error("array length must be an integer literal")),
                    },
                    _ => return Err(loc.error("array length must be an integer literal")),
                };
                Ok(RType::Array(Box::new(inner), len))
            }
            Type::Tuple(tuple) => {
                if tuple.elems.is_empty() {
                    return Ok(RType::Unit);
                }
                let mut items = Vec::with_capacity(tuple.elems.len());
                for elem in &tuple.elems {
                    items.push(self.resolve_depth(module, subst, elem, loc, depth)?);
                }
                Ok(RType::Tuple(items))
            }
            Type::Path(type_path) => {
                if type_path.qself.is_some() {
                    return Err(loc.error(format!(
                        "associated type `{}` cannot be resolved; provide an openapi.toml [types] override",
                        quote::ToTokens::to_token_stream(ty)
                    )));
                }
                self.resolve_path(module, subst, type_path, loc, depth)
            }
            other => Err(loc.error(format!(
                "unsupported Rust type `{}`; only simple named types are supported (provide an \
                 openapi.toml [types] override for custom serialization)",
                quote::ToTokens::to_token_stream(other)
            ))),
        }
    }

    fn resolve_path(
        &self,
        module: &str,
        subst: &Subst,
        type_path: &syn::TypePath,
        loc: &Loc,
        depth: usize,
    ) -> Result<RType> {
        let segments: Vec<String> = type_path
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        if segments.is_empty() {
            return Err(loc.error("empty type path"));
        }
        let last_segment = type_path
            .path
            .segments
            .last()
            .expect("type path has at least one segment");
        // `chrono::DateTime<Tz>` is represented as a date-time string; the
        // timezone type argument does not affect the JSON shape and may be a
        // prelude type we do not need to resolve (e.g. `chrono::Utc`).
        // `Result<Ok, E>`: the error type `E` is not part of the response
        // schema and may be an arbitrary application/framework error type.
        // Resolve only the success type and keep the error opaque.
        if segments.last().map(String::as_str) == Some("Result") {
            let PathArguments::AngleBracketed(args) = &last_segment.arguments else {
                return Err(loc.error("`Result` expects exactly two generic type arguments"));
            };
            let type_args = args
                .args
                .iter()
                .filter_map(|arg| match arg {
                    GenericArgument::Type(ty) => Some(ty),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if type_args.len() != 2 || args.args.len() != 2 {
                return Err(loc.error("`Result` expects exactly two generic type arguments"));
            }
            let ok = self.resolve_depth(module, subst, type_args[0], loc, depth)?;
            return Ok(RType::Result(Box::new(ok), Box::new(RType::AnyError)));
        }
        let generic_args = if last_segment.ident == "DateTime"
            && matches!(segments.last().map(String::as_str), Some("DateTime"))
        {
            if let PathArguments::AngleBracketed(args) = &last_segment.arguments {
                let type_args = args
                    .args
                    .iter()
                    .filter(|a| matches!(a, GenericArgument::Type(_)))
                    .count();
                if type_args > 1 {
                    return Err(loc.error("`DateTime` expects at most one timezone argument"));
                }
            }
            Vec::new()
        } else {
            type_generic_args(
                last_segment.arguments.clone(),
                module,
                subst,
                self,
                loc,
                depth,
            )?
        };

        // Generic parameter in the current generic context.
        if segments.len() == 1
            && type_path.path.leading_colon.is_none()
            && generic_args.is_empty()
            && let Some(found) = subst.get(&segments[0])
        {
            return Ok(found.clone());
        }

        // Primitive keywords parse as single-segment paths.
        if segments.len() == 1
            && type_path.path.leading_colon.is_none()
            && let Some(prim) = primitive(&segments[0], &generic_args)
        {
            return Ok(prim);
        }

        match self.ws.resolve_segments(module, &segments) {
            ResolvedName::Item(canonical) => {
                self.resolve_item(&canonical, generic_args, loc, depth)
            }
            ResolvedName::Module(path) => {
                Err(loc.error(format!("`{path}` is a module, not a type")))
            }
            ResolvedName::External(path) => {
                if let Some(r) = builtin_external(&path, &segments, &generic_args, loc)? {
                    return Ok(r);
                }
                if self.override_for(&path).is_some() {
                    return Ok(RType::User {
                        canonical: path,
                        args: generic_args,
                    });
                }
                Err(loc.error(format!(
                    "cannot resolve type `{}` (resolved as `{path}`); import it or add a \
                     [types.\"{path}\"] override in openapi.toml if it is a manual/custom type",
                    quote::ToTokens::to_token_stream(type_path)
                )))
            }
            ResolvedName::Unresolved => {
                if let Some(r) = builtin_bare(&segments, &generic_args, loc)? {
                    return Ok(r);
                }
                let qualified = segments.join("::");
                if self.override_for(&qualified).is_some() {
                    return Ok(RType::User {
                        canonical: qualified,
                        args: generic_args,
                    });
                }
                Err(loc.error(format!(
                    "unresolved type `{}`: it is not defined in any scanned module, imported, or \
                     listed in openapi.toml [types]",
                    quote::ToTokens::to_token_stream(type_path)
                )))
            }
        }
    }

    fn resolve_item(
        &self,
        canonical: &str,
        args: Vec<RType>,
        loc: &Loc,
        depth: usize,
    ) -> Result<RType> {
        let Some(item) = self.ws.find_item(canonical) else {
            return Err(loc.error(format!(
                "cannot resolve type `{canonical}` in the scanned workspace"
            )));
        };
        match item {
            ItemDef::Alias(alias) => {
                let alias = alias.clone();
                if alias.generics.len() != args.len() {
                    return Err(loc.error(format!(
                        "type alias `{canonical}` expects {} generic argument(s), found {}",
                        alias.generics.len(),
                        args.len()
                    )));
                }
                let mut subst = Subst::new();
                for (name, arg) in alias.generics.iter().zip(args) {
                    subst.insert(name.clone(), arg);
                }
                self.resolve_depth(&alias.module, &subst, &alias.target, loc, depth + 1)
            }
            ItemDef::Struct(_) | ItemDef::Enum(_) => {
                let generics = match item {
                    ItemDef::Struct(s) => s.generics.len(),
                    ItemDef::Enum(e) => e.generics.len(),
                    _ => unreachable!(),
                };
                if generics != args.len() {
                    return Err(loc.error(format!(
                        "type `{canonical}` expects {generics} generic argument(s), found {}",
                        args.len()
                    )));
                }
                Ok(RType::User {
                    canonical: canonical.to_string(),
                    args,
                })
            }
        }
    }

    pub fn override_for(&self, canonical: &str) -> Option<&'a Value> {
        for (key, value) in &self.config.types {
            if self.key_matches(key, canonical) {
                return Some(value);
            }
        }
        None
    }

    fn key_matches(&self, key: &str, canonical: &str) -> bool {
        let key = key.trim().trim_start_matches("::");
        if key == canonical {
            return true;
        }
        if let Some(rest) = key.strip_prefix("crate::") {
            for root in &self.ws.root_crates {
                if canonical == format!("{root}::{rest}") {
                    return true;
                }
            }
        }
        canonical
            .split_once("::")
            .is_some_and(|(_, rest)| rest == key)
    }
}

fn type_generic_args(
    arguments: PathArguments,
    module: &str,
    subst: &Subst,
    resolver: &Resolver<'_>,
    loc: &Loc,
    depth: usize,
) -> Result<Vec<RType>> {
    let PathArguments::AngleBracketed(args) = arguments else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for arg in args.args {
        match arg {
            GenericArgument::Type(ty) => {
                out.push(resolver.resolve_depth(module, subst, &ty, loc, depth)?);
            }
            GenericArgument::Lifetime(_) => {}
            GenericArgument::Const(_) => {
                return Err(loc.error("const generic arguments are not supported"));
            }
            // `GenericArgument` is non_exhaustive in syn; assoc types/bindings
            // are not valid here.
            _ => return Err(loc.error("unsupported generic argument in type")),
        }
    }
    Ok(out)
}

fn primitive(name: &str, args: &[RType]) -> Option<RType> {
    if !args.is_empty() {
        return None;
    }
    Some(match name {
        "bool" => RType::Bool,
        "char" => RType::Char,
        "str" => RType::Str,
        "i8" => RType::Int {
            signed: true,
            bits: 8,
        },
        "i16" => RType::Int {
            signed: true,
            bits: 16,
        },
        "i32" => RType::Int {
            signed: true,
            bits: 32,
        },
        "i64" | "isize" => RType::Int {
            signed: true,
            bits: 64,
        },
        "i128" => RType::Int {
            signed: true,
            bits: 128,
        },
        "u8" => RType::Int {
            signed: false,
            bits: 8,
        },
        "u16" => RType::Int {
            signed: false,
            bits: 16,
        },
        "u32" => RType::Int {
            signed: false,
            bits: 32,
        },
        "u64" | "usize" => RType::Int {
            signed: false,
            bits: 64,
        },
        "u128" => RType::Int {
            signed: false,
            bits: 128,
        },
        "f32" => RType::Float { bits: 32 },
        "f64" => RType::Float { bits: 64 },
        _ => return None,
    })
}

fn container(name: &str, args: &[RType], loc: &Loc) -> Result<Option<RType>> {
    let one = |name: &str| -> Result<RType> {
        if args.len() == 1 {
            Ok(args[0].clone())
        } else {
            Err(loc.error(format!(
                "`{name}` expects exactly one generic type argument"
            )))
        }
    };
    let r = match name {
        "Option" => RType::Option(Box::new(one("Option")?)),
        "Vec" => RType::Vec(Box::new(one("Vec")?)),
        "Box" | "Arc" | "Rc" => one(name)?,
        "HashMap" | "BTreeMap" => {
            if args.len() != 2 {
                return Err(loc.error(format!(
                    "`{name}` expects exactly two generic type arguments (key and value)"
                )));
            }
            RType::Map(Box::new(args[0].clone()), Box::new(args[1].clone()))
        }
        "Json" => RType::Json(Box::new(one("Json")?)),
        "ApiResult" => RType::ApiResult(Box::new(one("ApiResult")?)),
        "Result" => {
            if args.len() != 2 {
                return Err(loc.error("`Result` expects exactly two generic type arguments"));
            }
            RType::Result(Box::new(args[0].clone()), Box::new(args[1].clone()))
        }
        _ => return Ok(None),
    };
    Ok(Some(r))
}

fn builtin_bare(segments: &[String], args: &[RType], loc: &Loc) -> Result<Option<RType>> {
    if segments.len() != 1 {
        return Ok(None);
    }
    let name = segments[0].as_str();
    match name {
        "String" => {
            if !args.is_empty() {
                return Err(loc.error("`String` takes no generic arguments"));
            }
            return Ok(Some(RType::String));
        }
        "Uuid" => {
            if !args.is_empty() {
                return Err(loc.error("`Uuid` takes no generic arguments"));
            }
            return Ok(Some(RType::Uuid));
        }
        "DateTime" => {
            if args.len() > 1 {
                return Err(loc.error("`DateTime` expects at most one timezone argument"));
            }
            return Ok(Some(RType::DateTime));
        }
        "NaiveDate" => return Ok(Some(RType::Date)),
        "NaiveDateTime" => return Ok(Some(RType::DateTime)),
        "NaiveTime" => return Ok(Some(RType::Time)),
        "Value" => return Ok(Some(RType::AnyValue)),
        _ => {}
    }
    container(name, args, loc)
}

fn builtin_external(
    path: &str,
    segments: &[String],
    args: &[RType],
    loc: &Loc,
) -> Result<Option<RType>> {
    let last = segments.last().map(String::as_str).unwrap_or("");
    match last {
        "String" | "str" => {
            if !args.is_empty() {
                return Err(loc.error(format!("`{path}` takes no generic arguments")));
            }
            return Ok(Some(if last == "str" {
                RType::Str
            } else {
                RType::String
            }));
        }
        "Uuid" if path == "uuid::Uuid" || path.ends_with("::Uuid") => {
            return Ok(Some(RType::Uuid));
        }
        "DateTime" if path.starts_with("chrono::") => {
            if args.len() > 1 {
                return Err(loc.error("`DateTime` expects at most one timezone argument"));
            }
            return Ok(Some(RType::DateTime));
        }
        "NaiveDate" if path.starts_with("chrono::") => return Ok(Some(RType::Date)),
        "NaiveDateTime" if path.starts_with("chrono::") => return Ok(Some(RType::DateTime)),
        "NaiveTime" if path.starts_with("chrono::") => return Ok(Some(RType::Time)),
        "Value" if path.starts_with("serde_json::") => return Ok(Some(RType::AnyValue)),
        "Vec" | "Option" | "Box" | "Arc" | "Rc" | "HashMap" | "BTreeMap" | "Json" | "ApiResult"
        | "Result" => {
            return container(last, args, loc);
        }
        _ => {}
    }
    let _ = path;
    Ok(None)
}

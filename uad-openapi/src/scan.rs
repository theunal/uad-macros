use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use proc_macro2::Span;
use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{
    Attribute, Fields, FnArg, GenericArgument, GenericParam, Generics, Item, ItemFn, ItemMod, Pat,
    PathArguments, ReturnType, Token, Type, TypePath,
};

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loc {
    pub file: String,
    pub line: usize,
}

pub fn loc_of(file: &str, span: Span) -> Loc {
    let start = span.start();
    Loc {
        file: file.to_string(),
        line: start.line.max(1),
    }
}

impl Loc {
    pub fn error(&self, message: impl Into<String>) -> Error {
        Error::at(self.file.clone(), self.line, message)
    }
}

#[derive(Clone)]
pub enum FieldsShape {
    Named(Vec<FieldDef>),
    Tuple(Vec<FieldDef>),
    Unit,
}

#[derive(Clone)]
pub struct FieldDef {
    pub ident: Option<String>,
    pub index: usize,
    pub ty: Type,
    pub attrs: Vec<Attribute>,
    pub loc: Loc,
}

#[derive(Clone)]
pub struct VariantDef {
    pub ident: String,
    pub fields: FieldsShape,
    pub attrs: Vec<Attribute>,
    pub loc: Loc,
}

#[derive(Clone)]
pub struct StructDef {
    pub canonical: String,
    pub module: String,
    pub loc: Loc,
    pub generics: Vec<String>,
    pub attrs: Vec<Attribute>,
    pub fields: FieldsShape,
}

#[derive(Clone)]
pub struct EnumDef {
    pub canonical: String,
    pub module: String,
    pub loc: Loc,
    pub generics: Vec<String>,
    pub attrs: Vec<Attribute>,
    pub variants: Vec<VariantDef>,
}

#[derive(Clone)]
pub struct AliasDef {
    pub canonical: String,
    pub module: String,
    pub loc: Loc,
    pub generics: Vec<String>,
    pub target: Type,
}

/// Hand-written `Serialize` or `Deserialize` implementation found in source.
#[derive(Clone, Default)]
pub struct ManualSerde {
    pub serialize: Option<Loc>,
    pub deserialize: Option<Loc>,
}

struct PendingSerdeImpl {
    module: String,
    type_segments: Vec<String>,
    trait_name: &'static str,
    loc: Loc,
}

#[derive(Clone)]
pub enum ItemDef {
    Struct(StructDef),
    Enum(EnumDef),
    Alias(Box<AliasDef>),
}

impl ItemDef {
    pub fn loc(&self) -> &Loc {
        match self {
            ItemDef::Struct(s) => &s.loc,
            ItemDef::Enum(e) => &e.loc,
            ItemDef::Alias(a) => &a.loc,
        }
    }

    pub fn module(&self) -> &str {
        match self {
            ItemDef::Struct(s) => &s.module,
            ItemDef::Enum(e) => &e.module,
            ItemDef::Alias(a) => &a.module,
        }
    }
}

#[derive(Clone)]
struct RawImport {
    local: String,
    path: Vec<String>,
    glob: bool,
    is_pub: bool,
}

#[derive(Clone)]
pub struct Module {
    pub path: String,
    pub segments: Vec<String>,
    pub file: String,
    pub parent: Option<String>,
    pub submodules: BTreeMap<String, String>,
    pub items: BTreeMap<String, ItemDef>,
    pub imports: BTreeMap<String, String>,
    pub reexports: BTreeMap<String, String>,
    pub glob_imports: Vec<String>,
    raw_imports: Vec<RawImport>,
}

impl Module {
    fn new(path: String, segments: Vec<String>, file: String, parent: Option<String>) -> Self {
        Self {
            path,
            segments,
            file,
            parent,
            submodules: BTreeMap::new(),
            items: BTreeMap::new(),
            imports: BTreeMap::new(),
            reexports: BTreeMap::new(),
            glob_imports: Vec::new(),
            raw_imports: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Direction {
    Request,
    Response,
}

#[derive(Clone)]
pub struct ScannedRoute {
    pub method: String,
    pub path: String,
    pub handler: String,
    pub module: String,
    pub module_path: String,
    pub loc: Loc,
    pub path_inputs: Vec<(String, Type, Loc)>,
    pub query_inputs: Vec<(Type, Loc)>,
    pub body_input: Option<(Type, Loc)>,
    pub return_type: Option<(Type, Loc)>,
    pub public: bool,
    pub validate: bool,
    pub has_policy_or_permission: bool,
    pub has_auth: bool,
    pub has_authorize: bool,
    /// Normalized `#[cfg(...)]` predicates on the handler, so mutually
    /// exclusive cfg-gated handlers for the same route can coexist in the
    /// bundle (the runtime merge picks the compiled variant).
    pub cfg_key: String,
    pub summary: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone)]
pub enum ResolvedName {
    Item(String),
    Module(String),
    External(String),
    Unresolved,
}

pub struct Workspace {
    pub crates: BTreeMap<String, String>,
    pub modules: Vec<Module>,
    pub module_by_path: HashMap<String, usize>,
    pub routes: Vec<ScannedRoute>,
    pub files: BTreeSet<PathBuf>,
    pub root_crates: Vec<String>,
    pub manual_serde: BTreeMap<String, ManualSerde>,
    pending_serde_impls: Vec<PendingSerdeImpl>,
}

const ROUTE_ATTRS: &[&str] = &["get", "post", "put", "delete", "patch", "head", "options"];

fn normalize_crate_name(name: &str) -> String {
    name.replace('-', "_")
}

fn attr_last_name(attr: &Attribute) -> Option<String> {
    attr.path().segments.last().map(|s| s.ident.to_string())
}

fn generic_type_params(generics: &Generics) -> Vec<String> {
    generics
        .params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Type(t) => Some(t.ident.to_string()),
            _ => None,
        })
        .collect()
}

fn shape_fields(fields: &Fields, file: &str) -> FieldsShape {
    match fields {
        Fields::Named(named) => FieldsShape::Named(
            named
                .named
                .iter()
                .enumerate()
                .map(|(index, f)| FieldDef {
                    ident: f.ident.as_ref().map(|i| i.to_string()),
                    index,
                    ty: f.ty.clone(),
                    attrs: f.attrs.clone(),
                    loc: loc_of(file, f.span()),
                })
                .collect(),
        ),
        Fields::Unnamed(unnamed) => FieldsShape::Tuple(
            unnamed
                .unnamed
                .iter()
                .enumerate()
                .map(|(index, f)| FieldDef {
                    ident: None,
                    index,
                    ty: f.ty.clone(),
                    attrs: f.attrs.clone(),
                    loc: loc_of(file, f.span()),
                })
                .collect(),
        ),
        Fields::Unit => FieldsShape::Unit,
    }
}

pub fn normalize_route_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 1);
    out.push('/');
    for segment in path.trim().split('/').filter(|s| !s.is_empty()) {
        if !out.ends_with('/') {
            out.push('/');
        }
        out.push_str(segment);
    }
    if path.trim().len() > 1 && path.trim().ends_with('/') && !out.ends_with('/') {
        out.push('/');
    }
    out
}

pub fn join_paths(prefix: &str, path: &str) -> String {
    let prefix = prefix.trim().trim_end_matches('/');
    let path = path.trim();
    if path.is_empty() || path == "/" {
        return normalize_route_path(prefix);
    }
    normalize_route_path(&format!("{prefix}/{path}"))
}

impl Workspace {
    pub fn load(manifest_dir: &Path, src: &Path, extra_crates: &[PathBuf]) -> Result<Self> {
        let mut workspace = Workspace {
            crates: BTreeMap::new(),
            modules: Vec::new(),
            module_by_path: HashMap::new(),
            routes: Vec::new(),
            files: BTreeSet::new(),
            root_crates: Vec::new(),
            manual_serde: BTreeMap::new(),
            pending_serde_impls: Vec::new(),
        };

        let (crate_name, root_file) = resolve_crate_root(manifest_dir, Some(src))?;
        workspace.add_crate(&crate_name, &root_file, true)?;
        for extra in extra_crates {
            let extra = if extra.is_absolute() {
                extra.clone()
            } else {
                manifest_dir.join(extra)
            };
            let (name, root) = resolve_extra_crate_root(&extra)?;
            workspace.add_crate(&name, &root, false)?;
        }
        workspace.resolve_imports();
        workspace.resolve_manual_serde();
        Ok(workspace)
    }

    fn add_crate(&mut self, crate_name: &str, root_file: &Path, is_root: bool) -> Result<()> {
        let name = normalize_crate_name(crate_name);
        if self.crates.contains_key(&name) {
            return Err(Error::new(format!("duplicate scanned crate name `{name}`")));
        }
        let root_file = root_file
            .canonicalize()
            .unwrap_or_else(|_| root_file.to_path_buf());
        self.crates
            .insert(name.clone(), root_file.display().to_string());
        if is_root {
            self.root_crates.push(name.clone());
        }
        let file = root_file
            .canonicalize()
            .unwrap_or_else(|_| root_file.clone())
            .display()
            .to_string();
        let items = self.parse_file(&root_file)?;
        let segments = vec![name.clone()];
        let module_dir = root_file
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        self.collect_module(
            segments,
            &file,
            &items.items,
            "",
            false,
            ControllerRules::default(),
            None,
            &module_dir,
        )?;
        Ok(())
    }

    fn parse_file(&mut self, path: &Path) -> Result<syn::File> {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.files.insert(canonical.clone());
        let text = std::fs::read_to_string(&canonical).map_err(|e| {
            Error::new(format!("cannot read source `{}`: {e}", canonical.display()))
        })?;
        syn::parse_file(&text).map_err(|e| {
            let line = e.span().start().line.max(1);
            Error::at(
                canonical.display().to_string(),
                line,
                format!("Rust parse error: {e}"),
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_module(
        &mut self,
        segments: Vec<String>,
        file: &str,
        items: &[Item],
        route_prefix: &str,
        in_controller: bool,
        controller_rules: ControllerRules,
        parent: Option<String>,
        module_dir: &Path,
    ) -> Result<()> {
        let module_path = segments.join("::");
        let idx = self.modules.len();
        self.modules.push(Module::new(
            module_path.clone(),
            segments.clone(),
            file.to_string(),
            parent,
        ));
        self.module_by_path.insert(module_path.clone(), idx);

        for item in items {
            match item {
                Item::Use(item_use) => {
                    let mut flattened = Vec::new();
                    flatten_use_tree(&item_use.tree, Vec::new(), &mut flattened);
                    let is_pub = matches!(item_use.vis, syn::Visibility::Public(_));
                    for (local, path, glob) in flattened {
                        self.modules[idx].raw_imports.push(RawImport {
                            local,
                            path,
                            glob,
                            is_pub,
                        });
                    }
                }
                Item::Struct(item_struct) => {
                    let name = item_struct.ident.to_string();
                    let canonical = format!("{module_path}::{name}");
                    let def = StructDef {
                        canonical: canonical.clone(),
                        module: module_path.clone(),
                        loc: loc_of(file, item_struct.span()),
                        generics: generic_type_params(&item_struct.generics),
                        attrs: item_struct.attrs.clone(),
                        fields: shape_fields(&item_struct.fields, file),
                    };
                    self.modules[idx].items.insert(name, ItemDef::Struct(def));
                }
                Item::Enum(item_enum) => {
                    let name = item_enum.ident.to_string();
                    let canonical = format!("{module_path}::{name}");
                    let variants = item_enum
                        .variants
                        .iter()
                        .map(|v| VariantDef {
                            ident: v.ident.to_string(),
                            fields: shape_fields(&v.fields, file),
                            attrs: v.attrs.clone(),
                            loc: loc_of(file, v.span()),
                        })
                        .collect();
                    let def = EnumDef {
                        canonical,
                        module: module_path.clone(),
                        loc: loc_of(file, item_enum.span()),
                        generics: generic_type_params(&item_enum.generics),
                        attrs: item_enum.attrs.clone(),
                        variants,
                    };
                    self.modules[idx].items.insert(name, ItemDef::Enum(def));
                }
                Item::Type(item_type) => {
                    let name = item_type.ident.to_string();
                    let canonical = format!("{module_path}::{name}");
                    let def = AliasDef {
                        canonical,
                        module: module_path.clone(),
                        loc: loc_of(file, item_type.span()),
                        generics: generic_type_params(&item_type.generics),
                        target: (*item_type.ty).clone(),
                    };
                    self.modules[idx]
                        .items
                        .insert(name, ItemDef::Alias(Box::new(def)));
                }
                Item::Fn(func) => {
                    self.collect_route(
                        idx,
                        func,
                        file,
                        route_prefix,
                        in_controller,
                        &controller_rules,
                    )?;
                }
                Item::Impl(item_impl) => {
                    self.collect_serde_impl(idx, item_impl, file);
                }
                Item::Mod(item_mod) => {
                    self.collect_submodule(
                        idx,
                        item_mod,
                        file,
                        route_prefix,
                        in_controller,
                        &controller_rules,
                        module_dir,
                    )?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn collect_serde_impl(&mut self, module_idx: usize, item_impl: &syn::ItemImpl, file: &str) {
        let Some((trait_path, _)) = &item_impl.trait_ else {
            return;
        };
        let Some(trait_ident) = trait_path.segments.last().map(|s| s.ident.to_string()) else {
            return;
        };
        let trait_name = match trait_ident.as_str() {
            "Serialize" => "Serialize",
            "Deserialize" => "Deserialize",
            _ => return,
        };
        let Some(type_segments) = self_type_segments(&item_impl.self_ty) else {
            return;
        };
        let module = self.modules[module_idx].path.clone();
        self.pending_serde_impls.push(PendingSerdeImpl {
            module,
            type_segments,
            trait_name,
            loc: loc_of(file, item_impl.span()),
        });
    }

    fn resolve_manual_serde(&mut self) {
        let pending = std::mem::take(&mut self.pending_serde_impls);
        for item in pending {
            let ResolvedName::Item(canonical) =
                self.resolve_segments(&item.module, &item.type_segments)
            else {
                continue;
            };
            let entry = self.manual_serde.entry(canonical).or_default();
            match item.trait_name {
                "Serialize" => {
                    entry.serialize.get_or_insert(item.loc);
                }
                "Deserialize" => {
                    entry.deserialize.get_or_insert(item.loc);
                }
                _ => {}
            }
        }
    }

    pub fn manual_serde_marker(
        &self,
        canonical: &str,
        dir: Direction,
    ) -> Option<(&'static str, &Loc)> {
        let manual = self.manual_serde.get(canonical)?;
        let ordered = match dir {
            Direction::Request => [
                ("Deserialize", manual.deserialize.as_ref()),
                ("Serialize", manual.serialize.as_ref()),
            ],
            Direction::Response => [
                ("Serialize", manual.serialize.as_ref()),
                ("Deserialize", manual.deserialize.as_ref()),
            ],
        };
        ordered
            .into_iter()
            .find_map(|(name, loc)| loc.map(|loc| (name, loc)))
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_submodule(
        &mut self,
        parent_idx: usize,
        item_mod: &ItemMod,
        parent_file: &str,
        route_prefix: &str,
        in_controller: bool,
        parent_rules: &ControllerRules,
        module_dir: &Path,
    ) -> Result<()> {
        let ident = item_mod.ident.to_string();
        let controller_path = controller_attr_path(item_mod, parent_file)?;
        let is_controller = controller_path.is_some();

        let mut rules = if is_controller {
            let mut own = parse_controller_rules(&item_mod.attrs);
            if in_controller {
                own.merge(parent_rules);
            }
            own
        } else if in_controller && item_mod.content.is_some() {
            parent_rules.clone()
        } else {
            ControllerRules::default()
        };

        let (child_prefix, child_in_controller) = if let Some(raw) = controller_path {
            let normalized = normalize_route_path(&raw).trim_end_matches('/').to_string();
            (join_paths(route_prefix, &normalized), true)
        } else if in_controller && item_mod.content.is_some() {
            (join_paths(route_prefix, &ident), true)
        } else {
            (route_prefix.to_string(), in_controller)
        };

        let mut segments = self.modules[parent_idx].segments.clone();
        segments.push(ident.clone());
        let child_path = segments.join("::");
        if self.module_by_path.contains_key(&child_path) {
            return Err(loc_of(parent_file, item_mod.span())
                .error(format!("duplicate module `{child_path}`")));
        }

        if let Some((_, content)) = &item_mod.content {
            let child_file = parent_file.to_string();
            self.modules[parent_idx]
                .submodules
                .insert(ident.clone(), child_path.clone());
            self.collect_module(
                segments,
                &child_file,
                content,
                &child_prefix,
                child_in_controller,
                rules,
                Some(self.modules[parent_idx].path.clone()),
                &module_dir.join(&ident),
            )?;
        } else {
            // External `mod name;`: plain external modules inside a controller
            // are not processed by the controller macro, so their routes are
            // unprefixed and inherit none of the controller rules.
            if is_controller {
                return Err(loc_of(parent_file, item_mod.span())
                    .error("#[controller] requires an inline module: `mod name { ... }`"));
            }
            let child_prefix = String::new();
            let child_in_controller = false;
            rules = ControllerRules::default();
            let child_file = resolve_mod_file(item_mod, parent_file, module_dir)?;
            let canonical_file = child_file
                .canonicalize()
                .unwrap_or_else(|_| child_file.clone());
            let items = self.parse_file(&canonical_file)?;
            self.modules[parent_idx]
                .submodules
                .insert(ident.clone(), child_path.clone());
            self.collect_module(
                segments,
                &canonical_file.display().to_string(),
                &items.items,
                &child_prefix,
                child_in_controller,
                rules,
                Some(self.modules[parent_idx].path.clone()),
                &module_dir.join(&ident),
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_route(
        &mut self,
        module_idx: usize,
        func: &ItemFn,
        file: &str,
        route_prefix: &str,
        in_controller: bool,
        controller_rules: &ControllerRules,
    ) -> Result<()> {
        if let Some(bad) = func.attrs.iter().find(|a| cfg_attr_contains_route(a)) {
            return Err(loc_of(file, bad.span()).error(
                "#[cfg_attr] carrying a route macro is unsupported for OpenAPI generation: \
                 write the route macro directly so its schema can be derived deterministically",
            ));
        }
        let route_attrs: Vec<(String, Option<String>, Span)> = func
            .attrs
            .iter()
            .filter_map(|a| {
                let name = attr_last_name(a)?;
                ROUTE_ATTRS.contains(&name.as_str()).then(|| {
                    let raw = match &a.meta {
                        syn::Meta::Path(_) => Some(String::new()),
                        syn::Meta::List(ml) if ml.tokens.is_empty() => Some(String::new()),
                        syn::Meta::List(ml) => syn::parse2::<syn::LitStr>(ml.tokens.clone())
                            .ok()
                            .map(|l| l.value()),
                        syn::Meta::NameValue(_) => None,
                    };
                    (name.to_uppercase(), raw, a.span())
                })
            })
            .collect();
        if route_attrs.is_empty() {
            return Ok(());
        }
        if let Some((second_method, _, second_span)) = route_attrs.get(1) {
            return Err(loc_of(file, *second_span).error(format!(
                "`{}` has more than one route macro (#[{}]); a handler can only have one",
                func.sig.ident,
                second_method.to_lowercase()
            )));
        }
        let (method, raw_path, attr_span) = route_attrs[0].clone();
        let raw_path = raw_path.ok_or_else(|| {
            loc_of(file, attr_span).error("route macro expects a string literal path")
        })?;
        let full_path = if raw_path.is_empty() {
            if in_controller {
                normalize_route_path(route_prefix)
            } else {
                "/".to_string()
            }
        } else if in_controller {
            join_paths(route_prefix, &raw_path)
        } else {
            join_paths("", &raw_path)
        };

        let mut path_inputs: Vec<(String, Type, Loc)> = Vec::new();
        let mut query_inputs: Vec<(Type, Loc)> = Vec::new();
        let mut body_input: Option<(Type, Loc)> = None;
        let mut validate = false;
        let mut has_auth_marker = false;

        for arg in &func.sig.inputs {
            let FnArg::Typed(pat_type) = arg else {
                return Err(
                    loc_of(file, arg.span()).error("a route handler cannot have a receiver")
                );
            };
            let binding = match &*pat_type.pat {
                Pat::Ident(p) => Some(p.ident.to_string()),
                _ => None,
            };
            let mut marker: Option<(&'static str, Span)> = None;
            let mut validate_span: Option<Span> = None;
            for attr in &pat_type.attrs {
                let Some(attr_name) = attr_last_name(attr) else {
                    continue;
                };
                let span = attr.span();
                match attr_name.as_str() {
                    "query" | "path" | "auth" | "body" | "state" | "service" => {
                        if marker.is_some() {
                            return Err(loc_of(file, span).error(
                                "a parameter can carry at most one of #[query], #[path], \
                                 #[auth], #[body], #[state], #[service]",
                            ));
                        }
                        if !matches!(attr.meta, syn::Meta::Path(_)) {
                            return Err(loc_of(file, span)
                                .error(format!("#[{attr_name}] takes no arguments")));
                        }
                        let kind = match attr_name.as_str() {
                            "query" => "query",
                            "path" => "path",
                            "auth" => "auth",
                            "body" => "body",
                            "state" => "state",
                            "service" => "service",
                            _ => unreachable!(),
                        };
                        marker = Some((kind, span));
                    }
                    "validate" => {
                        if validate_span.is_some() {
                            return Err(loc_of(file, span)
                                .error("a parameter can carry at most one #[validate]"));
                        }
                        if !matches!(attr.meta, syn::Meta::Path(_)) {
                            return Err(loc_of(file, span).error("#[validate] takes no arguments"));
                        }
                        validate_span = Some(span);
                    }
                    _ => {}
                }
            }
            let loc = loc_of(file, pat_type.span());
            let Some((marker_name, marker_span)) = marker else {
                if let Some(span) = validate_span {
                    return Err(loc_of(file, span).error(
                        "#[validate] requires a binding marker such as #[body], #[query], \
                         #[path], #[state], #[service]",
                    ));
                }
                // Explicit axum extractors are also understood by the
                // scanner, because handlers may use them directly.
                if let Some((extractor, inner)) = explicit_extractor(&pat_type.ty) {
                    match extractor.as_str() {
                        "Path" => path_inputs.push((binding.unwrap_or_default(), inner, loc)),
                        "Query" => query_inputs.push((inner, loc)),
                        "Json" => {
                            if body_input.is_some() {
                                return Err(loc.error("a handler can have at most one Json body"));
                            }
                            body_input = Some((inner, loc));
                        }
                        "Extension" if type_contains_ident(&inner, "CurrentUser") => {
                            has_auth_marker = true;
                        }
                        _ => {}
                    }
                }
                continue;
            };
            let Some(binding) = binding else {
                return Err(loc_of(file, marker_span).error(format!(
                    "#[{marker_name}] requires a simple binding, e.g. #[{marker_name}] value: Type"
                )));
            };
            if validate_span.is_some() {
                validate = true;
            }
            match marker_name {
                "path" => path_inputs.push((binding, (*pat_type.ty).clone(), loc)),
                "query" => query_inputs.push(((*pat_type.ty).clone(), loc)),
                "body" => {
                    if body_input.is_some() {
                        return Err(loc_of(file, marker_span)
                            .error("a handler can have at most one #[body] parameter"));
                    }
                    body_input = Some(((*pat_type.ty).clone(), loc));
                }
                "auth" => has_auth_marker = true,
                "state" | "service" => {}
                _ => unreachable!(),
            }
        }

        let mut public = false;
        let mut skip_authorize = false;
        let mut own_has_policy_or_permission = false;
        let mut own_has_authorize = false;
        let mut explicit_auth = false;
        let mut authorize_span: Option<Span> = None;
        let mut auth_middleware_span: Option<Span> = None;
        let mut skip_authorize_span: Option<Span> = None;
        for attr in &func.attrs {
            match attr_last_name(attr).as_deref() {
                Some("public") => {
                    if !matches!(attr.meta, syn::Meta::Path(_)) {
                        return Err(loc_of(file, attr.span()).error("#[public] takes no arguments"));
                    }
                    public = true;
                }
                Some("skip_authorize") => {
                    if !matches!(attr.meta, syn::Meta::Path(_)) {
                        return Err(
                            loc_of(file, attr.span()).error("#[skip_authorize] takes no arguments")
                        );
                    }
                    skip_authorize = true;
                    skip_authorize_span.get_or_insert(attr.span());
                }
                Some("authorize") => {
                    own_has_authorize = true;
                    authorize_span.get_or_insert(attr.span());
                    if authorize_attr_has_rules(attr) {
                        // A bare policy name still produces 403; bare
                        // `#[authorize]` is authentication only.
                        own_has_policy_or_permission = true;
                    }
                }
                Some("middleware") if middleware_attr_requests_auth(attr) => {
                    explicit_auth = true;
                    auth_middleware_span.get_or_insert(attr.span());
                }
                _ => {}
            }
        }
        if !in_controller && let Some(span) = skip_authorize_span {
            return Err(loc_of(file, span).error(
                "#[skip_authorize] only opts out of controller-level permissions inside a \
                 #[controller] module: remove it, or move the handler into a #[controller]",
            ));
        }
        if public {
            if let Some(span) = authorize_span {
                return Err(loc_of(file, span)
                    .error("#[public] routes cannot use #[authorize]: remove one of them"));
            }
            if let Some(span) = auth_middleware_span {
                return Err(loc_of(file, span)
                    .error("#[public] routes cannot use #[middleware(auth)]: remove one of them"));
            }
        }
        let mut has_policy_or_permission = own_has_policy_or_permission;
        let mut has_authorize = own_has_authorize;
        if in_controller && !public {
            explicit_auth |= controller_rules.auth_middleware;
            if controller_rules.has_authorize {
                // `#[skip_authorize]` replaces controller permissions/policies
                // with a bare `#[authorize]` (authentication only).
                has_authorize = true;
                if !skip_authorize {
                    has_policy_or_permission |= controller_rules.has_policy_or_permission;
                }
            }
        }
        let auth_enforced = has_authorize || explicit_auth;
        if has_auth_marker && !auth_enforced {
            return Err(loc_of(file, func.sig.ident.span()).error(
                "handler extracts CurrentUser (or uses #[auth]) but has no #[middleware(auth)] \
                 or #[authorize]: the extension is only inserted by the auth middleware, so \
                 every request would fail with a missing-extension error. Add #[authorize] or \
                 #[middleware(auth)] to the handler or its #[controller].",
            ));
        }
        let has_auth = auth_enforced || has_auth_marker;
        let cfg_key = func
            .attrs
            .iter()
            .filter(|a| a.path().is_ident("cfg"))
            .map(|a| a.to_token_stream().to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let summary_desc = doc_summary_description(&func.attrs);

        let module = self.modules[module_idx].clone();
        let return_type = match &func.sig.output {
            ReturnType::Default => None,
            ReturnType::Type(_, ty) => Some((*ty.clone(), loc_of(file, ty.span()))),
        };
        self.routes.push(ScannedRoute {
            method,
            path: full_path,
            handler: func.sig.ident.to_string(),
            module: module.path.clone(),
            module_path: module.path,
            loc: loc_of(file, func.sig.ident.span()),
            path_inputs,
            query_inputs,
            body_input,
            return_type,
            public,
            validate,
            has_policy_or_permission,
            has_auth,
            has_authorize,
            cfg_key,
            summary: summary_desc.0,
            description: summary_desc.1,
        });
        Ok(())
    }

    fn resolve_imports(&mut self) {
        if self.modules.is_empty() {
            return;
        }
        let max_rounds = self.modules.len() * 4 + 8;
        for _ in 0..max_rounds {
            let mut changed = false;
            let module_count = self.modules.len();
            for idx in 0..module_count {
                let raws = self.modules[idx].raw_imports.clone();
                for raw in raws {
                    let resolved = self.resolve_use_segments(idx, &raw.path);
                    if let Some(target) = resolved {
                        if raw.glob {
                            if self.is_module_path(&target)
                                && !self.modules[idx].glob_imports.contains(&target)
                            {
                                self.modules[idx].glob_imports.push(target);
                                changed = true;
                            }
                        } else {
                            let prev = self.modules[idx].imports.get(&raw.local).cloned();
                            if prev.as_deref() != Some(target.as_str()) {
                                self.modules[idx]
                                    .imports
                                    .insert(raw.local.clone(), target.clone());
                                changed = true;
                            }
                            if raw.is_pub {
                                let prev = self.modules[idx].reexports.get(&raw.local).cloned();
                                if prev.as_deref() != Some(target.as_str()) {
                                    self.modules[idx]
                                        .reexports
                                        .insert(raw.local.clone(), target.clone());
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn resolve_use_segments(&self, module_idx: usize, raw: &[String]) -> Option<String> {
        if raw.is_empty() {
            return None;
        }
        let module = &self.modules[module_idx];
        let joined_external = raw.join("::");
        let first = &raw[0];
        if first == "crate" {
            let root = module.segments.first()?.clone();
            return Some(self.walk_canonical(&[root], &raw[1..]));
        }
        if first == "self" {
            return Some(self.walk_canonical(&module.segments, &raw[1..]));
        }
        if first == "super" {
            let mut segments = module.segments.clone();
            let mut rest = raw;
            while rest.first().map(String::as_str) == Some("super") {
                if segments.len() <= 1 {
                    return None;
                }
                segments.pop();
                rest = &rest[1..];
            }
            return Some(self.walk_canonical(&segments, rest));
        }
        if let Some(target) = module.imports.get(first) {
            let mut segments = target.split("::").map(str::to_string).collect::<Vec<_>>();
            segments.extend(raw[1..].iter().cloned());
            return Some(segments.join("::"));
        }
        if module.submodules.contains_key(first) {
            return Some(self.walk_canonical(&module.segments, raw));
        }
        if raw.len() == 1
            && (module.items.contains_key(first) || module.reexports.contains_key(first))
        {
            return Some(self.walk_canonical(&module.segments, raw));
        }
        // A glob import can bring a module or item into scope.
        for glob in &module.glob_imports {
            if let Some(idx) = self.module_by_path.get(glob) {
                let glob_mod = &self.modules[*idx];
                if glob_mod.submodules.contains_key(first) {
                    let mut segments = glob.split("::").map(str::to_string).collect::<Vec<_>>();
                    segments.extend(raw.iter().cloned());
                    return Some(segments.join("::"));
                }
                if raw.len() == 1
                    && (glob_mod.items.contains_key(first)
                        || glob_mod.reexports.contains_key(first))
                {
                    return Some(self.walk_canonical(&glob_mod.segments, raw));
                }
            }
        }
        if self.crates.contains_key(first) || is_external_root(first) {
            return Some(joined_external);
        }
        // Unknown relative path: keep it so downstream resolution can report
        // a precise unresolved-type error.
        Some(joined_external)
    }

    fn walk_canonical(&self, start_segments: &[String], rest: &[String]) -> String {
        let mut current = start_segments.join("::");
        let mut remaining = rest;
        while let Some(seg) = remaining.first() {
            if let Some(idx) = self.module_by_path.get(&current) {
                let module = &self.modules[*idx];
                if let Some(sub) = module.submodules.get(seg) {
                    current = sub.clone();
                    remaining = &remaining[1..];
                    continue;
                }
                if let Some(target) = module.reexports.get(seg) {
                    current = target.clone();
                    remaining = &remaining[1..];
                    continue;
                }
                if module.items.contains_key(seg) {
                    current = format!("{current}::{seg}");
                    remaining = &remaining[1..];
                    continue;
                }
                // Imported/relative member in this module.
                if let Some(target) = module.imports.get(seg) {
                    current = target.clone();
                    remaining = &remaining[1..];
                    continue;
                }
            }
            current = format!("{current}::{seg}");
            remaining = &remaining[1..];
        }
        current
    }

    fn is_module_path(&self, path: &str) -> bool {
        self.module_by_path.contains_key(path)
    }

    pub fn module(&self, path: &str) -> Option<&Module> {
        self.module_by_path.get(path).map(|i| &self.modules[*i])
    }

    pub fn find_item(&self, canonical: &str) -> Option<&ItemDef> {
        let (module, name) = canonical.rsplit_once("::")?;
        let idx = *self.module_by_path.get(module)?;
        self.modules[idx].items.get(name)
    }

    pub fn resolve_segments(&self, module_path: &str, segments: &[String]) -> ResolvedName {
        if segments.is_empty() {
            return ResolvedName::Unresolved;
        }
        let Some(idx) = self.module_by_path.get(module_path) else {
            return ResolvedName::Unresolved;
        };
        let module = &self.modules[*idx];
        let joined = segments.join("::");
        let first = &segments[0];
        if first == "crate" {
            let Some(root) = module.segments.first() else {
                return ResolvedName::Unresolved;
            };
            return self.lookup_segments(std::slice::from_ref(root), &segments[1..]);
        }
        if first == "self" {
            return self.lookup_segments(&module.segments, &segments[1..]);
        }
        if first == "super" {
            let mut base = module.segments.clone();
            let mut rest = segments;
            while rest.first().map(String::as_str) == Some("super") {
                if base.len() <= 1 {
                    return ResolvedName::Unresolved;
                }
                base.pop();
                rest = &rest[1..];
            }
            return self.lookup_segments(&base, rest);
        }
        if let Some(target) = module.imports.get(first) {
            let mut prefix = target.split("::").map(str::to_string).collect::<Vec<_>>();
            prefix.extend(segments[1..].iter().cloned());
            return self.classify_canonical(&prefix);
        }
        if segment_locally_defined(module, first) {
            return self.lookup_segments(&module.segments, segments);
        }
        for glob in &module.glob_imports {
            if let Some(glob_idx) = self.module_by_path.get(glob) {
                let glob_mod = &self.modules[*glob_idx];
                if let Some(target) = glob_mod.imports.get(first) {
                    let mut prefix = target.split("::").map(str::to_string).collect::<Vec<_>>();
                    prefix.extend(segments[1..].iter().cloned());
                    return self.classify_canonical(&prefix);
                }
                if segment_locally_defined(glob_mod, first) {
                    return self.lookup_segments(&glob_mod.segments, segments);
                }
            }
        }
        if self.crates.contains_key(first) || is_external_root(first) {
            return self.classify_canonical(segments);
        }
        // A std/prelude type used without an import.
        if is_builtin_bare(first) {
            return ResolvedName::External(joined);
        }
        ResolvedName::Unresolved
    }

    fn lookup_segments(&self, base: &[String], rest: &[String]) -> ResolvedName {
        let mut segments = base.to_vec();
        segments.extend(rest.iter().cloned());
        self.classify_canonical(&segments)
    }

    fn classify_canonical(&self, segments: &[String]) -> ResolvedName {
        if segments.is_empty() {
            return ResolvedName::Unresolved;
        }
        let joined = segments.join("::");
        if self.module_by_path.contains_key(&joined) {
            return ResolvedName::Module(joined);
        }
        // If the first segment is a scanned crate, resolve through the module
        // tree including re-exports and aliases.
        if self.crates.contains_key(&segments[0]) {
            let target = self.walk_canonical(&segments[..1], &segments[1..]);
            if self.find_item(&target).is_some() {
                return ResolvedName::Item(target);
            }
            if self.is_module_path(&target) {
                return ResolvedName::Module(target);
            }
            return ResolvedName::Unresolved;
        }
        ResolvedName::External(joined)
    }

    pub fn resolve_type_name(&self, module_path: &str, segments: &[String]) -> ResolvedName {
        self.resolve_segments(module_path, segments)
    }
}

#[derive(Clone, Default)]
struct ControllerRules {
    auth_middleware: bool,
    has_authorize: bool,
    has_policy_or_permission: bool,
}

impl ControllerRules {
    fn merge(&mut self, other: &ControllerRules) {
        self.auth_middleware |= other.auth_middleware;
        self.has_authorize |= other.has_authorize;
        self.has_policy_or_permission |= other.has_policy_or_permission;
    }
}

fn middleware_attr_requests_auth(attr: &Attribute) -> bool {
    if let syn::Meta::List(list) = &attr.meta {
        let tokens = list.tokens.to_string();
        return tokens.split(',').any(|part| {
            let part = part.trim();
            part == "auth" || part == "auth_middleware"
        });
    }
    false
}

fn authorize_attr_has_rules(attr: &Attribute) -> bool {
    match &attr.meta {
        syn::Meta::Path(_) => false,
        syn::Meta::List(list) => !list.tokens.to_string().trim().is_empty(),
        syn::Meta::NameValue(_) => false,
    }
}

fn parse_controller_rules(attrs: &[Attribute]) -> ControllerRules {
    let mut rules = ControllerRules::default();
    for attr in attrs {
        match attr_last_name(attr).as_deref() {
            Some("middleware") if middleware_attr_requests_auth(attr) => {
                rules.auth_middleware = true;
            }
            Some("authorize") => {
                rules.has_authorize = true;
                if authorize_attr_has_rules(attr) {
                    rules.has_policy_or_permission = true;
                }
            }
            _ => {}
        }
    }
    rules
}

fn segment_locally_defined(module: &Module, name: &str) -> bool {
    module.submodules.contains_key(name)
        || module.items.contains_key(name)
        || module.imports.contains_key(name)
        || module.reexports.contains_key(name)
}

fn is_builtin_bare(name: &str) -> bool {
    matches!(
        name,
        "bool"
            | "char"
            | "str"
            | "String"
            | "Option"
            | "Vec"
            | "Box"
            | "HashMap"
            | "BTreeMap"
            | "Url"
            | "DateTime"
            | "NaiveDate"
            | "NaiveDateTime"
            | "NaiveTime"
            | "Uuid"
            | "Value"
    )
}

fn is_external_root(name: &str) -> bool {
    matches!(
        name,
        "std" | "core" | "alloc" | "serde" | "serde_json" | "uuid" | "chrono" | "uad" | "axum"
    )
}

fn self_type_segments(ty: &Type) -> Option<Vec<String>> {
    match ty {
        Type::Path(path) if path.qself.is_none() => Some(
            path.path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect(),
        ),
        Type::Group(group) => self_type_segments(&group.elem),
        Type::Paren(paren) => self_type_segments(&paren.elem),
        _ => None,
    }
}

fn explicit_extractor(ty: &Type) -> Option<(String, Type)> {
    let Type::Path(TypePath { path, .. }) = ty else {
        return None;
    };
    let last = path.segments.last()?;
    let name = last.ident.to_string();
    if !matches!(
        name.as_str(),
        "Path" | "Query" | "Json" | "State" | "Extension"
    ) {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    for arg in &args.args {
        if let GenericArgument::Type(inner) = arg {
            return Some((name, inner.clone()));
        }
    }
    None
}

fn type_contains_ident(ty: &Type, ident: &str) -> bool {
    use quote::ToTokens;
    fn walk(tokens: proc_macro2::TokenStream, ident: &str) -> bool {
        tokens.into_iter().any(|tt| match tt {
            proc_macro2::TokenTree::Ident(i) => i == ident,
            proc_macro2::TokenTree::Group(g) => walk(g.stream(), ident),
            _ => false,
        })
    }
    walk(ty.to_token_stream(), ident)
}

fn flatten_use_tree(
    tree: &syn::UseTree,
    prefix: Vec<String>,
    out: &mut Vec<(String, Vec<String>, bool)>,
) {
    match tree {
        syn::UseTree::Path(path) => {
            let mut next = prefix;
            next.push(path.ident.to_string());
            flatten_use_tree(&path.tree, next, out);
        }
        syn::UseTree::Name(name) => {
            let ident = name.ident.to_string();
            if ident == "self" {
                if let Some(local) = prefix.last().cloned() {
                    out.push((local, prefix, false));
                }
            } else {
                let mut path = prefix;
                path.push(ident.clone());
                out.push((ident, path, false));
            }
        }
        syn::UseTree::Rename(rename) => {
            let ident = rename.ident.to_string();
            let alias = rename.rename.to_string();
            if ident == "self" {
                if prefix.last().is_some() {
                    out.push((alias, prefix, false));
                }
            } else {
                let mut path = prefix;
                path.push(ident);
                out.push((alias, path, false));
            }
        }
        syn::UseTree::Glob(_) => {
            out.push((String::new(), prefix, true));
        }
        syn::UseTree::Group(group) => {
            for item in &group.items {
                flatten_use_tree(item, prefix.clone(), out);
            }
        }
    }
}

fn controller_attr_path(item_mod: &ItemMod, file: &str) -> Result<Option<String>> {
    for attr in &item_mod.attrs {
        if attr_last_name(attr).as_deref() != Some("controller") {
            continue;
        }
        let path = match &attr.meta {
            syn::Meta::Path(_) => String::new(),
            syn::Meta::List(list) if list.tokens.is_empty() => String::new(),
            syn::Meta::List(list) => syn::parse2::<syn::LitStr>(list.tokens.clone())
                .map_err(|_| {
                    loc_of(file, attr.span()).error(
                        "controller expects a string literal prefix, e.g. \
                         #[controller(\"/users\")]",
                    )
                })?
                .value(),
            syn::Meta::NameValue(_) => {
                return Err(loc_of(file, attr.span()).error(
                    "controller expects a string literal prefix, e.g. \
                     #[controller(\"/users\")]",
                ));
            }
        };
        return Ok(Some(path));
    }
    Ok(None)
}

fn cfg_attr_contains_route(attr: &Attribute) -> bool {
    attr.path().is_ident("cfg_attr") && meta_carries_route(&attr.meta)
}

fn meta_carries_route(meta: &syn::Meta) -> bool {
    if meta.path().is_ident("cfg_attr") {
        let syn::Meta::List(list) = meta else {
            return false;
        };
        return list
            .parse_args_with(Punctuated::<syn::Meta, Token![,]>::parse_terminated)
            .is_ok_and(|items| items.iter().skip(1).any(meta_carries_route));
    }
    meta.path()
        .segments
        .last()
        .is_some_and(|s| ROUTE_ATTRS.contains(&s.ident.to_string().as_str()))
}

pub fn doc_summary_description(attrs: &[Attribute]) -> (Option<String>, Option<String>) {
    let mut lines = Vec::new();
    for attr in attrs {
        if attr_last_name(attr).as_deref() != Some("doc") {
            continue;
        }
        if let syn::Meta::NameValue(nv) = &attr.meta
            && let syn::Expr::Lit(expr) = &nv.value
            && let syn::Lit::Str(s) = &expr.lit
        {
            let raw = s.value();
            let line = raw.strip_prefix(' ').unwrap_or(&raw).trim_end().to_string();
            lines.push(line);
        }
    }
    if lines.is_empty() {
        return (None, None);
    }
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in &lines {
        if line.trim().is_empty() {
            if !current.is_empty() {
                paragraphs.push(current.join(" "));
                current.clear();
            }
        } else {
            current.push(line.trim());
        }
    }
    if !current.is_empty() {
        paragraphs.push(current.join(" "));
    }
    let summary = paragraphs.first().cloned();
    let description = if paragraphs.len() > 1 {
        Some(paragraphs[1..].join("\n\n"))
    } else {
        None
    };
    (summary, description)
}

fn resolve_mod_file(item_mod: &ItemMod, parent_file: &str, module_dir: &Path) -> Result<PathBuf> {
    if let Some(attr) = item_mod
        .attrs
        .iter()
        .find(|a| attr_last_name(a).as_deref() == Some("path"))
        && let syn::Meta::NameValue(nv) = &attr.meta
        && let syn::Expr::Lit(expr) = &nv.value
        && let syn::Lit::Str(s) = &expr.lit
    {
        let p = module_dir.join(s.value());
        if p.exists() {
            return Ok(p);
        }
        return Err(loc_of(parent_file, attr.span())
            .error(format!("cannot find module file `{}`", p.display())));
    }
    let ident = item_mod.ident.to_string();
    let direct = module_dir.join(format!("{ident}.rs"));
    if direct.exists() {
        return Ok(direct);
    }
    let nested = module_dir.join(&ident).join("mod.rs");
    if nested.exists() {
        return Ok(nested);
    }
    Err(loc_of(parent_file, item_mod.span()).error(format!(
        "cannot resolve module `{ident}`: expected `{}` or `{}`",
        direct.display(),
        nested.display()
    )))
}

pub fn read_package_name(manifest_dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(manifest_dir.join("Cargo.toml")).ok()?;
    let value: toml::Value = toml::from_str(&raw).ok()?;
    if let Some(lib_name) = value
        .get("lib")
        .and_then(|l| l.get("name"))
        .and_then(|n| n.as_str())
    {
        return Some(normalize_crate_name(lib_name));
    }
    value
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .map(normalize_crate_name)
}

fn resolve_crate_root(manifest_dir: &Path, src: Option<&Path>) -> Result<(String, PathBuf)> {
    let crate_name = read_package_name(manifest_dir).unwrap_or_else(|| {
        manifest_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("app")
            .replace('-', "_")
    });
    let mut src_path = src
        .map(Path::to_path_buf)
        .unwrap_or_else(|| manifest_dir.join("src"));
    if src_path.is_dir()
        && !src_path.join("lib.rs").exists()
        && !src_path.join("main.rs").exists()
        && src_path.join("src").is_dir()
    {
        src_path = src_path.join("src");
    }
    let root = if src_path.is_file() {
        src_path
    } else {
        let lib = src_path.join("lib.rs");
        let main = src_path.join("main.rs");
        if lib.exists() {
            lib
        } else if main.exists() {
            main
        } else {
            return Err(Error::new(format!(
                "cannot find `lib.rs` or `main.rs` under `{}`",
                src_path.display()
            )));
        }
    };
    Ok((crate_name, root))
}

fn resolve_extra_crate_root(path: &Path) -> Result<(String, PathBuf)> {
    let crate_dir = if !path.join("Cargo.toml").exists()
        && !path.join("src").is_dir()
        && path.file_name().and_then(|s| s.to_str()) == Some("src")
    {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let name = read_package_name(&crate_dir).ok_or_else(|| {
        Error::new(format!(
            "cannot determine crate name for extra crate `{}`: missing Cargo.toml package.name",
            crate_dir.display()
        ))
    })?;
    let src = if path.join("src").is_dir() {
        path.join("src")
    } else if path.join("lib.rs").exists() || path.join("main.rs").exists() {
        path.to_path_buf()
    } else {
        crate_dir.join("src")
    };
    let root = if src.join("lib.rs").exists() {
        src.join("lib.rs")
    } else if src.join("main.rs").exists() {
        src.join("main.rs")
    } else if path.is_file() {
        path.to_path_buf()
    } else {
        return Err(Error::new(format!(
            "cannot find `lib.rs` or `main.rs` in extra crate `{}`",
            path.display()
        )));
    };
    Ok((name, root))
}

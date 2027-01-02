//! Build-time OpenAPI 3.1 metadata generator for `uad` applications.
//!
//! Call [`Builder::generate`] from an application's `build.rs`. The crate scans
//! Rust sources with `syn`, resolves modules/imports/type aliases, derives JSON
//! Schema components from structs/enums and writes `$OUT_DIR/schemas.json`.
//! `uad`'s runtime combines that bundle with the route registrations emitted by
//! the `uad-macros` route macros.

mod attrs;
mod bundle;
mod components;
mod config;
mod generator;
mod rtype;
mod scan;

pub use bundle::{build_bundle, openapi_path};
pub use config::{Config, ResponseOverride, RouteOverride};
pub use scan::{ScannedRoute, Workspace};

use std::fmt;

/// Error returned by the scanner or configuration parser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub message: String,
    pub file: Option<String>,
    pub line: Option<usize>,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            file: None,
            line: None,
        }
    }

    pub fn at(file: impl Into<String>, line: usize, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            file: Some(file.into()),
            line: Some(line),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.file, self.line) {
            (Some(file), Some(line)) => write!(f, "{file}:{line}: {}", self.message),
            (Some(file), None) => write!(f, "{file}: {}", self.message),
            _ => write!(f, "{}", self.message),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Entry point used from an application `build.rs`.
pub struct Builder {
    manifest_dir: Option<std::path::PathBuf>,
    src: Option<std::path::PathBuf>,
    extra_crates: Vec<std::path::PathBuf>,
    config: Option<std::path::PathBuf>,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    pub fn new() -> Self {
        Self {
            manifest_dir: std::env::var_os("CARGO_MANIFEST_DIR").map(Into::into),
            src: None,
            extra_crates: Vec::new(),
            config: None,
        }
    }

    /// Directory containing the application's `src/` (defaults to the
    /// `CARGO_MANIFEST_DIR` of the build script).
    pub fn manifest_dir(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.manifest_dir = Some(dir.into());
        self
    }

    /// Application source directory or crate root. Defaults to `<manifest>/src`.
    pub fn src(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.src = Some(dir.into());
        self
    }

    /// Additional workspace crate directory (or its `src/` directory) to scan.
    pub fn extra_crate(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.extra_crates.push(dir.into());
        self
    }

    /// Path to `openapi.toml`. Defaults to `<manifest>/openapi.toml`.
    pub fn config(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.config = Some(path.into());
        self
    }

    /// Runs the scan and writes `$OUT_DIR/schemas.json`.
    pub fn generate(self) -> Result<()> {
        let out_dir = std::env::var_os("OUT_DIR")
            .ok_or_else(|| Error::new("OUT_DIR is not set; call generate() from build.rs"))?;
        self.generate_to(std::path::Path::new(&out_dir))
    }

    /// Runs the scan and writes `schemas.json` into `out_dir`.
    pub fn generate_to(self, out_dir: &std::path::Path) -> Result<()> {
        let (manifest_dir, src, config_path) = self.resolved_paths()?;
        let config = Config::load(&config_path)?;
        let workspace = Workspace::load(&manifest_dir, &src, &self.extra_crates)?;
        let bundle = build_bundle(&workspace, &config)?;
        std::fs::create_dir_all(out_dir).map_err(|e| {
            Error::new(format!(
                "cannot create output directory `{}`: {e}",
                out_dir.display()
            ))
        })?;
        let output = out_dir.join("schemas.json");
        let mut text = serde_json::to_string_pretty(&bundle)
            .map_err(|e| Error::new(format!("cannot serialize schemas.json: {e}")))?;
        text.push('\n');
        std::fs::write(&output, text)
            .map_err(|e| Error::new(format!("cannot write `{}`: {e}", output.display())))?;

        for path in self.rerun_directives(&manifest_dir, &config_path, &workspace) {
            println!("cargo:rerun-if-changed={}", path.display());
        }
        Ok(())
    }

    fn resolved_paths(
        &self,
    ) -> Result<(std::path::PathBuf, std::path::PathBuf, std::path::PathBuf)> {
        let manifest_dir = self.manifest_dir.clone().ok_or_else(|| {
            Error::new("cannot determine manifest dir: CARGO_MANIFEST_DIR is not set")
        })?;
        let src = self.src.clone().unwrap_or_else(|| manifest_dir.join("src"));
        let config_path = self
            .config
            .clone()
            .unwrap_or_else(|| manifest_dir.join("openapi.toml"));
        Ok((manifest_dir, src, config_path))
    }

    // Cargo build-script directives: rerun when any scanned source, manifest,
    // or openapi.toml changes.
    fn rerun_directives(
        &self,
        manifest_dir: &std::path::Path,
        config_path: &std::path::Path,
        workspace: &Workspace,
    ) -> Vec<std::path::PathBuf> {
        let mut paths = vec![manifest_dir.join("Cargo.toml")];
        if config_path.exists() {
            paths.push(config_path.to_path_buf());
        }
        paths.extend(workspace.files.iter().cloned());
        for extra in &self.extra_crates {
            let dir = if extra.is_absolute() {
                extra.clone()
            } else {
                manifest_dir.join(extra)
            };
            paths.push(dir);
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::{Builder, Workspace};
    use std::fs;
    use std::path::{Path, PathBuf};

    const INFO: &str = "[info]\ntitle = \"Demo\"\nversion = \"1.0.0\"\n";

    fn write(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        );
        write(dir.path(), "openapi.toml", INFO);
        write(
            dir.path(),
            "src/lib.rs",
            r#"
pub struct Thing {
    pub value: String,
}

#[get("/thing")]
#[public]
async fn thing() -> uad::ApiResult<Thing> { todo!() }
"#,
        );
        dir
    }

    fn canonical(path: &Path) -> PathBuf {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
    }

    #[test]
    fn builder_uses_manifest_src_openapi_toml_and_out_dir_defaults() {
        let dir = project();
        let source_path = dir.path().join("src/lib.rs");
        let source_before = fs::read(&source_path).unwrap();
        let manifest_before = fs::read(dir.path().join("Cargo.toml")).unwrap();
        let config_before = fs::read(dir.path().join("openapi.toml")).unwrap();
        let out = dir.path().join("generated");
        Builder::new()
            .manifest_dir(dir.path())
            .generate_to(&out)
            .expect("default src and openapi.toml should be used");

        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(out.join("schemas.json")).unwrap()).unwrap();
        assert_eq!(written["info"]["title"], "Demo");
        assert_eq!(
            written["components"]["schemas"]["demo.Thing"]["type"],
            "object"
        );
        assert_eq!(written["routes"][0]["path"], "/thing");
        assert_eq!(fs::read(&source_path).unwrap(), source_before);
        assert_eq!(
            fs::read(dir.path().join("Cargo.toml")).unwrap(),
            manifest_before
        );
        assert_eq!(
            fs::read(dir.path().join("openapi.toml")).unwrap(),
            config_before
        );
    }

    #[test]
    fn rerun_directives_cover_manifest_config_sources_and_extra_crates() {
        let dir = project();
        write(
            dir.path(),
            "extra-crate/Cargo.toml",
            "[package]\nname = \"extra-types\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        );
        write(
            dir.path(),
            "extra-crate/src/lib.rs",
            "pub struct ExtraThing { pub value: String }\n",
        );
        let absolute_extra = tempfile::tempdir().unwrap();
        write(
            absolute_extra.path(),
            "Cargo.toml",
            "[package]\nname = \"absolute-types\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        );
        write(
            absolute_extra.path(),
            "src/lib.rs",
            "pub struct AbsoluteThing { pub value: String }\n",
        );

        let relative_extra = PathBuf::from("extra-crate");
        let extra_crates = vec![relative_extra.clone(), absolute_extra.path().to_path_buf()];
        let workspace =
            Workspace::load(dir.path(), &dir.path().join("src"), &extra_crates).unwrap();
        let builder = Builder::new()
            .manifest_dir(dir.path())
            .extra_crate(relative_extra)
            .extra_crate(absolute_extra.path());
        let config_path = dir.path().join("openapi.toml");
        let directives = builder.rerun_directives(dir.path(), &config_path, &workspace);

        let mut expected = vec![
            canonical(&dir.path().join("Cargo.toml")),
            canonical(&config_path),
            canonical(&dir.path().join("src/lib.rs")),
            canonical(&dir.path().join("extra-crate/src/lib.rs")),
            canonical(&absolute_extra.path().join("src/lib.rs")),
            canonical(&dir.path().join("extra-crate")),
            canonical(absolute_extra.path()),
        ];
        let mut actual: Vec<_> = directives.iter().map(|p| canonical(p)).collect();
        expected.sort();
        actual.sort();
        assert_eq!(actual, expected);
    }

    #[test]
    fn config_override_and_custom_src_are_used_and_watched() {
        let dir = project();
        write(dir.path(), "custom.toml", INFO);
        write(
            dir.path(),
            "elsewhere/main.rs",
            r#"
#[get("/elsewhere")]
#[public]
async fn elsewhere() -> &'static str { "ok" }
"#,
        );
        let out = dir.path().join("generated");
        let config_path = dir.path().join("custom.toml");
        let src_path = dir.path().join("elsewhere/main.rs");
        Builder::new()
            .manifest_dir(dir.path())
            .src(&src_path)
            .config(&config_path)
            .generate_to(&out)
            .unwrap();

        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(out.join("schemas.json")).unwrap()).unwrap();
        assert_eq!(written["routes"][0]["path"], "/elsewhere");

        let workspace = Workspace::load(dir.path(), &src_path, &[]).unwrap();
        let builder = Builder::new()
            .manifest_dir(dir.path())
            .src(&src_path)
            .config(&config_path);
        let directives = builder.rerun_directives(dir.path(), &config_path, &workspace);
        let actual: Vec<_> = directives.iter().map(|p| canonical(p)).collect();
        assert!(actual.contains(&canonical(&config_path)));
        assert!(actual.contains(&canonical(&src_path)));
        assert!(!actual.contains(&canonical(&dir.path().join("src/lib.rs"))));
    }
}

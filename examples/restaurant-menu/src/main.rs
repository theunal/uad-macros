use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use restaurant_menu::restaurants::get_menu;
use uad::openapi::OpenApi;

fn openapi_json() -> Result<String, Box<dyn Error>> {
    // Reference the route module so its inventory registration is linked into
    // the binary even though the exporter does not serve requests.
    let _ = get_menu;
    let api = OpenApi::from_bundle(uad::openapi::schemas!())?;
    let document: serde_json::Value = serde_json::from_str(&api.to_json())?;
    let mut text = serde_json::to_string_pretty(&document)?;
    text.push('\n');
    Ok(text)
}

fn export(path: &Path) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, openapi_json()?)?;
    Ok(())
}

fn main() -> ExitCode {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("openapi.json"));
    match export(&path) {
        Ok(()) => {
            println!("Exported OpenAPI 3.1 document to {}", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("failed to export OpenAPI document: {error}");
            ExitCode::FAILURE
        }
    }
}

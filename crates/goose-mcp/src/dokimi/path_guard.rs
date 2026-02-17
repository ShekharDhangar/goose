use std::fs;
use std::path::{Component, Path, PathBuf};

use rmcp::model::ErrorData;

use super::{error, internal_error};

const ALLOWED_WRITE_PREFIXES: &[&str] = &["tests/", "setup.md", "learnings.md"];

fn resolve_within_project(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    let requested = if Path::new(raw_path).is_absolute() {
        PathBuf::from(raw_path)
    } else {
        project_root.join(raw_path)
    };

    if !requested.exists() {
        return Err(error(format!("Path not found: {}", raw_path)));
    }

    let canonical = requested
        .canonicalize()
        .map_err(|e| error(format!("Cannot resolve '{}': {}", raw_path, e)))?;

    let canonical_root = project_root
        .canonicalize()
        .map_err(|e| internal_error(format!("Cannot resolve project root: {}", e)))?;

    if !canonical.starts_with(&canonical_root) {
        return Err(error(format!(
            "Access denied: '{}' resolves outside project root",
            raw_path
        )));
    }

    Ok(canonical)
}

pub fn validate_read_path(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    let canonical = resolve_within_project(project_root, raw_path)?;
    if !canonical.is_file() {
        return Err(error(format!("Not a regular file: {}", raw_path)));
    }
    Ok(canonical)
}

pub fn validate_analyze_path(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    resolve_within_project(project_root, raw_path)
}

fn parse_write_target(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    let rel = Path::new(raw_path);
    if rel.is_absolute() {
        return Err(error(format!(
            "Write path must be relative: '{}'",
            raw_path
        )));
    }

    // Filter CurDir (.) so "./.dokimi/tests/foo.yaml" normalizes to ".dokimi/tests/foo.yaml"
    let components: Vec<Component> = rel
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect();
    if components.len() < 2 {
        return Err(error(format!(
            "Write denied: '{}' is not a file path inside .dokimi/",
            raw_path
        )));
    }
    if components[0] != Component::Normal(".dokimi".as_ref()) {
        return Err(error(format!(
            "Write denied: '{}' is outside .dokimi/",
            raw_path
        )));
    }
    if components.iter().any(|c| matches!(c, Component::ParentDir)) {
        return Err(error(format!("Write denied: '{}' contains '..'", raw_path)));
    }

    // Component-based prefix matching (cross-platform, no separator assumptions)
    let after: Vec<&std::ffi::OsStr> = components[1..]
        .iter()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(*s),
            _ => None,
        })
        .collect();
    let allowed = ALLOWED_WRITE_PREFIXES.iter().any(|prefix| {
        match prefix.strip_suffix('/') {
            // Directory prefix: first component matches AND there's at least one more (the file)
            Some(dir) => after.len() >= 2 && after[0] == dir,
            // Exact file: single component matching the prefix
            None => after.len() == 1 && after[0] == *prefix,
        }
    });
    if !allowed {
        return Err(error(format!(
            "Write denied: '{}' not in allowed subdirectory",
            raw_path
        )));
    }

    Ok(project_root.join(raw_path))
}

pub fn validate_write_path(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    let target = parse_write_target(project_root, raw_path)?;

    let dokimi_dir = project_root.join(".dokimi");
    if dokimi_dir.exists() {
        let meta = dokimi_dir
            .symlink_metadata()
            .map_err(|e| internal_error(format!("Cannot stat .dokimi/: {}", e)))?;
        if meta.file_type().is_symlink() {
            return Err(error("Write denied: .dokimi/ is a symlink"));
        }
    }

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| internal_error(format!("Cannot create directory: {}", e)))?;
    }

    let canonical_root = project_root
        .canonicalize()
        .map_err(|e| internal_error(format!("Cannot resolve project root: {}", e)))?;
    let canonical_dokimi = canonical_root
        .join(".dokimi")
        .canonicalize()
        .map_err(|e| internal_error(format!("Cannot resolve .dokimi/: {}", e)))?;
    let file_name = target
        .file_name()
        .ok_or_else(|| error("Invalid path: no filename"))?;
    let canonical_parent = target
        .parent()
        .ok_or_else(|| error("Invalid path: no parent"))?
        .canonicalize()
        .map_err(|e| error(format!("Cannot resolve '{}': {}", raw_path, e)))?;

    if !canonical_parent
        .join(file_name)
        .starts_with(&canonical_dokimi)
    {
        return Err(error(format!(
            "Write denied: '{}' resolves outside .dokimi/",
            raw_path
        )));
    }

    Ok(canonical_parent.join(file_name))
}

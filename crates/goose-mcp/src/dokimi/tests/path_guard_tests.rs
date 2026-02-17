use crate::dokimi::path_guard::{validate_analyze_path, validate_read_path, validate_write_path};
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

// ── Read path tests ──

fn setup_project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    let root = dir.path().to_path_buf();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.go"), "package main").unwrap();
    fs::create_dir_all(root.join(".dokimi/tests")).unwrap();
    fs::write(root.join(".dokimi/setup.md"), "# Setup").unwrap();
    (dir, root)
}

#[test]
fn test_read_relative_inside_project() {
    let (_dir, root) = setup_project();
    let result = validate_read_path(&root, "src/main.go");
    assert!(result.is_ok());
}

#[test]
fn test_read_absolute_inside_project() {
    let (_dir, root) = setup_project();
    let abs = root.join("src/main.go");
    let result = validate_read_path(&root, abs.to_str().unwrap());
    assert!(result.is_ok());
}

#[test]
fn test_read_traversal_escape_rejected() {
    let (_dir, root) = setup_project();
    let result = validate_read_path(&root, "../../../etc/passwd");
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.message.contains("outside project root") || err.message.contains("not found"));
}

#[test]
fn test_read_absolute_outside_project_rejected() {
    let (_dir, root) = setup_project();
    let result = validate_read_path(&root, "/etc/hosts");
    assert!(result.is_err());
}

#[test]
fn test_read_nonexistent_file() {
    let (_dir, root) = setup_project();
    let result = validate_read_path(&root, "src/nonexistent.go");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("not found"));
}

#[test]
fn test_read_directory_rejected() {
    let (_dir, root) = setup_project();
    let result = validate_read_path(&root, "src");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("Not a regular file"));
}

#[cfg(unix)]
#[test]
fn test_read_symlink_escape_rejected() {
    let (_dir, root) = setup_project();
    let link_path = root.join("src/escape_link");
    std::os::unix::fs::symlink("/etc/hosts", &link_path).unwrap();
    let result = validate_read_path(&root, "src/escape_link");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("outside project root"));
}

// ── Analyze path tests ──

#[test]
fn test_analyze_accepts_directory() {
    let (_dir, root) = setup_project();
    let result = validate_analyze_path(&root, "src");
    assert!(result.is_ok());
}

#[test]
fn test_analyze_accepts_file() {
    let (_dir, root) = setup_project();
    let result = validate_analyze_path(&root, "src/main.go");
    assert!(result.is_ok());
}

#[test]
fn test_analyze_rejects_outside_project() {
    let (_dir, root) = setup_project();
    let result = validate_analyze_path(&root, "../../../etc");
    assert!(result.is_err());
}

// ── Write path tests ──

#[test]
fn test_write_dokimi_tests_allowed() {
    let (_dir, root) = setup_project();
    let result = validate_write_path(&root, ".dokimi/tests/foo.yaml");
    assert!(result.is_ok());
}

#[test]
fn test_write_dokimi_setup_md_allowed() {
    let (_dir, root) = setup_project();
    let result = validate_write_path(&root, ".dokimi/setup.md");
    assert!(result.is_ok());
}

#[test]
fn test_write_dokimi_learnings_md_allowed() {
    let (_dir, root) = setup_project();
    let result = validate_write_path(&root, ".dokimi/learnings.md");
    assert!(result.is_ok());
}

#[test]
fn test_write_outside_dokimi_rejected() {
    let (_dir, root) = setup_project();
    let result = validate_write_path(&root, "main.go");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("denied"));
}

#[test]
fn test_write_traversal_rejected() {
    let (_dir, root) = setup_project();
    let result = validate_write_path(&root, ".dokimi/../main.go");
    assert!(result.is_err());
}

#[test]
fn test_write_disallowed_dokimi_subdir_rejected() {
    let (_dir, root) = setup_project();
    let result = validate_write_path(&root, ".dokimi/cache/foo.json");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("not in allowed"));
}

#[cfg(unix)]
#[test]
fn test_write_symlink_escape_rejected() {
    let (_dir, root) = setup_project();
    let link_path = root.join(".dokimi/tests/link");
    std::os::unix::fs::symlink("/tmp", &link_path).unwrap();
    let result = validate_write_path(&root, ".dokimi/tests/link/evil.yaml");
    assert!(result.is_err());
}

#[test]
fn test_write_bare_tests_dir_rejected() {
    let (_dir, root) = setup_project();
    let result = validate_write_path(&root, ".dokimi/tests");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("not in allowed"));
}

#[test]
fn test_write_leading_dot_slash_accepted() {
    let (_dir, root) = setup_project();
    let result = validate_write_path(&root, "./.dokimi/tests/foo.yaml");
    assert!(result.is_ok());
}

#[test]
fn test_write_leading_dot_slash_setup_accepted() {
    let (_dir, root) = setup_project();
    let result = validate_write_path(&root, "./.dokimi/setup.md");
    assert!(result.is_ok());
}

#[test]
fn test_write_creates_parent_dirs() {
    let (_dir, root) = setup_project();
    let nested = ".dokimi/tests/sub/deep/test.yaml";
    let result = validate_write_path(&root, nested);
    assert!(result.is_ok());
    assert!(root.join(".dokimi/tests/sub/deep").exists());
}

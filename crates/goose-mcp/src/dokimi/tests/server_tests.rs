use std::collections::HashSet;
use std::sync::Arc;

use crate::dokimi::{validate_http_method, validate_project_root, validate_url, ALLOWED_HTTP_METHODS};

// ── URL validation tests ──

fn test_hosts() -> Arc<HashSet<String>> {
    Arc::new(
        ["localhost", "127.0.0.1", "::1"]
            .iter()
            .map(|s| s.to_string())
            .collect(),
    )
}

#[test]
fn test_validate_url_localhost_http() {
    let hosts = test_hosts();
    assert!(validate_url("http://localhost:8080/api/health", &hosts).is_ok());
}

#[test]
fn test_validate_url_localhost_https() {
    let hosts = test_hosts();
    assert!(validate_url("https://localhost:443/secure", &hosts).is_ok());
}

#[test]
fn test_validate_url_loopback_ip() {
    let hosts = test_hosts();
    assert!(validate_url("http://127.0.0.1:3000/", &hosts).is_ok());
}

#[test]
fn test_validate_url_disallowed_host() {
    let hosts = test_hosts();
    let result = validate_url("http://evil.com/steal", &hosts);
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("not in allowlist"));
}

#[test]
fn test_validate_url_aws_metadata_blocked() {
    let hosts = test_hosts();
    let result = validate_url("http://169.254.169.254/latest/meta-data/", &hosts);
    assert!(result.is_err());
}

#[test]
fn test_validate_url_ftp_scheme_rejected() {
    let hosts = test_hosts();
    let result = validate_url("ftp://localhost/file", &hosts);
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("scheme"));
}

#[test]
fn test_validate_url_file_scheme_rejected() {
    let hosts = test_hosts();
    let result = validate_url("file:///etc/passwd", &hosts);
    assert!(result.is_err());
}

#[test]
fn test_validate_url_invalid_url() {
    let hosts = test_hosts();
    let result = validate_url("not a url", &hosts);
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("Invalid URL"));
}

#[test]
fn test_validate_url_custom_hosts() {
    let hosts = Arc::new(["api.example.com"].iter().map(|s| s.to_string()).collect());
    assert!(validate_url("https://api.example.com/v1/test", &hosts).is_ok());
    assert!(validate_url("https://other.example.com/v1/test", &hosts).is_err());
}

// ── HTTP method validation tests ──

#[test]
fn test_allowed_methods_accepted() {
    for method in ALLOWED_HTTP_METHODS {
        assert!(
            validate_http_method(method).is_ok(),
            "{} should be allowed",
            method
        );
    }
}

#[test]
fn test_allowed_methods_case_insensitive() {
    assert!(validate_http_method("get").is_ok());
    assert!(validate_http_method("Post").is_ok());
    assert!(validate_http_method("dElEtE").is_ok());
}

#[test]
fn test_trace_rejected() {
    let result = validate_http_method("TRACE");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("not allowed"));
}

#[test]
fn test_options_rejected() {
    assert!(validate_http_method("OPTIONS").is_err());
}

#[test]
fn test_connect_rejected() {
    assert!(validate_http_method("CONNECT").is_err());
}

#[test]
fn test_custom_method_rejected() {
    assert!(validate_http_method("PURGE").is_err());
}

// ── Project root validation tests ──

#[test]
fn test_project_root_valid_directory() {
    let dir = tempfile::tempdir().unwrap();
    let result = validate_project_root(dir.path().to_str().unwrap());
    assert!(result.is_ok());
}

#[test]
fn test_project_root_relative_path_rejected() {
    let result = validate_project_root("relative/path");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("must be absolute"));
}

#[test]
fn test_project_root_nonexistent_rejected() {
    let result = validate_project_root("/nonexistent/path/that/does/not/exist");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("not a directory"));
}

#[test]
fn test_project_root_file_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file.txt");
    std::fs::write(&file, "test").unwrap();
    let result = validate_project_root(file.to_str().unwrap());
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("not a directory"));
}

#[test]
fn test_project_root_filesystem_root_rejected() {
    let result = validate_project_root("/");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("filesystem root"));
}

#[test]
fn test_project_root_empty_rejected() {
    let result = validate_project_root("");
    assert!(result.is_err());
}

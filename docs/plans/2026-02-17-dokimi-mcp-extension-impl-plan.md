# Dokimi MCP Extension — Implementation Plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Build a custom MCP extension at `crates/goose-mcp/src/dokimi/` with 5 scoped tools for Dokimi's code analysis and test generation/execution.

**Architecture:** Single `DokimiServer` struct registered as `"dokimi"` extension. Tools delegate to focused modules (`redact.rs`, `path_guard.rs`, `db.rs`). Shared helpers in `mod.rs` (`error()`, `internal_error()`, `sanitize_err()`, `text_success()`, `json_success()`) as `pub(super)` — DRY across all modules. `ValidatedProjectRoot` newtype canonicalizes once, write path split into pure validation + filesystem mutation. DB uses pool auto-rollback (no manual COMMIT). Security: path confinement, SSRF host allowlist (parsed once), streaming DB rows, secret redaction, error sanitization.

**Tech Stack:** Rust, rmcp (MCP SDK), tree-sitter (via existing CodeAnalyzer), reqwest, sqlx (Postgres + MySQL), regex, sha2.

**Design doc:** `docs/plans/2026-02-17-dokimi-mcp-extension-design.md` (rev 3)

---

## Timeline

| Task | File(s) | Estimate | Parallel? |
|------|---------|----------|-----------|
| 1. Dependencies + Registration | `Cargo.toml`, `lib.rs` | 30 min | — |
| 2. `redact.rs` + tests | `redact.rs`, `tests/redact_tests.rs` | 2 hr | Yes (with 3, 4) |
| 3. `path_guard.rs` + tests | `path_guard.rs`, `tests/path_guard_tests.rs` | 3 hr | Yes (with 2, 4) |
| 4. `db.rs` + tests | `db.rs`, `tests/db_tests.rs` | 4 hr | Yes (with 2, 3) |
| 5. `mod.rs` — DokimiServer + tools | `mod.rs`, `tests/mod.rs` | 5 hr | After 1-4 |
| 6. Build & Lint Verification | `tests/mod.rs` (registration test) | 1 hr | After 5 |
| 7. Recipe Smoke Tests (all 5 tools) | — | 1 hr | After 6 |

**Total: ~16.5 hours / 2 days solo engineer**

Tasks 2, 3, 4 are independent — can be parallelized across agents or worked in any order. Task 5 depends on all three. Task 6 depends on 5. Task 7 depends on 6. All tasks are required — Task 7 verifies the tools work end-to-end with a recipe (requires LLM API key).

**Critical path:** Task 1 → Task 4 (longest parallel) → Task 5 → Task 6 → Task 7 = ~11 hours

---

## Task 1: Add Dependencies + Register Dokimi Extension

**Files:**
- Modify: `crates/goose-mcp/Cargo.toml`
- Modify: `crates/goose-mcp/src/lib.rs`

**Step 1: Add new dependencies via `cargo add` (per AGENTS.md: never edit Cargo.toml directly)**

```bash
cd crates/goose-mcp
cargo add sqlx --features "runtime-tokio,any,postgres,mysql"
cargo add dashmap@6
cargo add sha2@0.10
cargo add futures@0.3  # for TryStreamExt (streaming DB rows)
```

**Step 2: Register dokimi via the `builtin!` macro (consistent with all other extensions)**

In `crates/goose-mcp/src/lib.rs`:

1. Add `pub use dokimi::DokimiServer;` alongside the other re-exports (after `pub use tutorial::TutorialServer;`).

2. Replace the `BUILTIN_EXTENSIONS` block — remove the `let mut` + `extensions.extend(dokimi::DOKIMI_EXTENSIONS...)` pattern and add `builtin!(dokimi, DokimiServer)` directly in the `HashMap::from([...])`:

```rust
pub static BUILTIN_EXTENSIONS: Lazy<HashMap<&'static str, SpawnServerFn>> = Lazy::new(|| {
    HashMap::from([
        builtin!(developer, DeveloperServer),
        builtin!(autovisualiser, AutoVisualiserRouter),
        builtin!(computercontroller, ComputerControllerServer),
        builtin!(memory, MemoryServer),
        builtin!(tutorial, TutorialServer),
        builtin!(dokimi, DokimiServer),
    ])
});
```

This is how every other extension registers — no visibility change to `spawn_and_serve` needed, no `DOKIMI_EXTENSIONS` static needed in the dokimi module.

**Step 3: Verify compilation**

Run: `cargo check -p goose-mcp`
Expected: Compiles with no errors (sqlx/dashmap/sha2 downloaded and resolved).

**Step 4: Commit**

```bash
git add crates/goose-mcp/Cargo.toml crates/goose-mcp/src/lib.rs
git commit -m "chore: add sqlx/dashmap/sha2 deps, register dokimi extension via builtin! macro"
```

---

## Task 2: `redact.rs` — Secret Redaction

**Files:**
- Create: `crates/goose-mcp/src/dokimi/redact.rs`
- Create: `crates/goose-mcp/src/dokimi/tests/redact_tests.rs`

**Step 1: Write the failing tests**

Create `crates/goose-mcp/src/dokimi/tests/redact_tests.rs`:

```rust
use crate::dokimi::redact::redact_secrets;

// ── Env-style (KEY=VALUE) ──

#[test]
fn test_redact_env_password() {
    assert_eq!(redact_secrets("POSTGRES_PASSWORD=hunter2"), "POSTGRES_PASSWORD=****");
}

#[test]
fn test_redact_env_api_key() {
    assert_eq!(redact_secrets("API_KEY=sk-ant-abc123"), "API_KEY=****");
}

#[test]
fn test_redact_env_secret() {
    assert_eq!(redact_secrets("CLIENT_SECRET=abc123def"), "CLIENT_SECRET=****");
}

#[test]
fn test_redact_env_quoted_with_spaces() {
    // P1 fix: quoted values with spaces must be fully redacted
    assert_eq!(redact_secrets(r#"PASSWORD="my secret pass""#), "PASSWORD=****");
}

#[test]
fn test_redact_env_single_quoted() {
    assert_eq!(redact_secrets("PASSWORD='hunter2'"), "PASSWORD=****");
}

// ── Colon-style (KEY: VALUE, "KEY": "VALUE") ──

#[test]
fn test_redact_yaml_password() {
    assert_eq!(redact_secrets("password: hunter2"), "password: ****");
}

#[test]
fn test_redact_json_api_key() {
    // JSON structure preserved: quotes around **** kept
    assert_eq!(
        redact_secrets(r#""api_key": "sk-abc123""#),
        r#""api_key": "****""#,
    );
}

#[test]
fn test_redact_yaml_token() {
    assert_eq!(redact_secrets("TOKEN: bearer-xyz-123"), "TOKEN: ****");
}

// ── URL credentials ──

#[test]
fn test_redact_postgres_url() {
    assert_eq!(
        redact_secrets("postgres://admin:s3cret@db:5432/mydb"),
        "postgres://admin:****@db:5432/mydb",
    );
}

#[test]
fn test_redact_mysql_url() {
    assert_eq!(
        redact_secrets("mysql://root:password123@localhost:3306/app"),
        "mysql://root:****@localhost:3306/app",
    );
}

// ── Authorization header ──

#[test]
fn test_redact_bearer_token() {
    assert_eq!(
        redact_secrets("Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig"),
        "Authorization: Bearer ****",
    );
}

#[test]
fn test_redact_basic_auth() {
    assert_eq!(
        redact_secrets("Authorization: Basic dXNlcjpwYXNz"),
        "Authorization: Basic ****",
    );
}

// ── Pass-through ──

#[test]
fn test_clean_string_unchanged() {
    let input = "SELECT * FROM users WHERE id = 1";
    assert_eq!(redact_secrets(input), input);
}

#[test]
fn test_redact_multiline() {
    assert_eq!(
        redact_secrets("DB_HOST=localhost\nDB_PASSWORD=hunter2\nDB_PORT=5432"),
        "DB_HOST=localhost\nDB_PASSWORD=****\nDB_PORT=5432",
    );
}
```

**Step 2: Implement `redact.rs`**

Create `crates/goose-mcp/src/dokimi/redact.rs`:

```rust
use once_cell::sync::Lazy;
use regex::Regex;

struct RedactRule {
    pattern: Regex,
    replacement: &'static str,
}

/// Build a key-value redaction rule from a format string containing `{}` for the key group.
fn kv_rule(pattern_fmt: &str, keys: &str, replacement: &'static str) -> RedactRule {
    RedactRule {
        pattern: Regex::new(&format!(pattern_fmt, keys)).expect("redact pattern"),
        replacement,
    }
}

/// Secret key groups for pattern generation.
const SECRET_KEYS: &str = "password|passwd|pwd|api[_-]?key|token|bearer|secret";

static REDACT_RULES: Lazy<Vec<RedactRule>> = Lazy::new(|| {
    let k = SECRET_KEYS;
    vec![
        // KEY=VALUE, KEY="QUOTED VALUE", KEY='QUOTED' (env files, properties)
        kv_rule(r#"(?i)((?:{})\s*=\s*)("[^"]*"|'[^']*'|\S+)"#, k, "${1}****"),
        // "KEY": "VALUE" or KEY: "VALUE" (JSON/YAML with quoted value)
        kv_rule(r#"(?i)("?(?:{})"?\s*:\s*)"([^"]*)""#, k, "${1}\"****\""),
        // KEY: VALUE (YAML/header with unquoted value)
        kv_rule(r#"(?i)("?(?:{})"?\s*:\s*)([^"'\s\n]+)"#, k, "${1}****"),
        // ://user:password@host (connection URLs)
        RedactRule {
            pattern: Regex::new(r"(://[^:]+:)([^@]+)(@)").expect("url pattern"),
            replacement: "${1}****${3}",
        },
        // Authorization: Bearer/Basic TOKEN
        RedactRule {
            pattern: Regex::new(r"(?i)(Authorization:\s*(?:Bearer|Basic)\s+)(\S+)")
                .expect("auth pattern"),
            replacement: "${1}****",
        },
    ]
});

/// Redact secrets from content before returning to the LLM.
pub fn redact_secrets(content: &str) -> String {
    let mut result = content.to_string();
    for rule in REDACT_RULES.iter() {
        result = rule.pattern.replace_all(&result, rule.replacement).into_owned();
    }
    result
}
```

**Step 3: Run tests**

Run: `cargo test -p goose-mcp dokimi::tests::redact_tests -- --nocapture`
Expected: All 14 tests pass.

**Step 4: Commit**

```bash
git add crates/goose-mcp/src/dokimi/redact.rs crates/goose-mcp/src/dokimi/tests/redact_tests.rs
git commit -m "feat(dokimi): add secret redaction module with tests"
```

---

## Task 3: `path_guard.rs` — Read and Write Path Enforcement

**Files:**
- Create: `crates/goose-mcp/src/dokimi/path_guard.rs`
- Create: `crates/goose-mcp/src/dokimi/tests/path_guard_tests.rs`

**Step 1: Write the failing tests**

Create `crates/goose-mcp/src/dokimi/tests/path_guard_tests.rs`:

```rust
use crate::dokimi::path_guard::{validate_read_path, validate_write_path};
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

// ── Read path tests ──

fn setup_project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    let root = dir.path().to_path_buf();
    // Create some project files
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
    // /etc/hosts exists on most systems but is outside project root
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
    assert!(result.unwrap_err().message.contains("not a regular file"));
}

#[cfg(unix)]
#[test]
fn test_read_symlink_escape_rejected() {
    let (_dir, root) = setup_project();
    // Create a symlink inside project pointing outside
    let link_path = root.join("src/escape_link");
    std::os::unix::fs::symlink("/etc/hosts", &link_path).unwrap();
    let result = validate_read_path(&root, "src/escape_link");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("outside project root"));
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
    // Create .dokimi/tests/link -> /tmp (outside .dokimi/)
    let link_path = root.join(".dokimi/tests/link");
    std::os::unix::fs::symlink("/tmp", &link_path).unwrap();
    let result = validate_write_path(&root, ".dokimi/tests/link/evil.yaml");
    assert!(result.is_err());
}

#[test]
fn test_write_creates_parent_dirs() {
    let (_dir, root) = setup_project();
    let nested = ".dokimi/tests/sub/deep/test.yaml";
    let result = validate_write_path(&root, nested);
    assert!(result.is_ok());
    // Parent dirs should have been created
    assert!(root.join(".dokimi/tests/sub/deep").exists());
}
```

**Step 2: Implement `path_guard.rs`**

Create `crates/goose-mcp/src/dokimi/path_guard.rs`:

```rust
use std::fs;
use std::path::{Path, PathBuf};

use super::{error, internal_error}; // shared error helpers from mod.rs (DRY)
use rmcp::model::ErrorData;

/// Allowed write destinations relative to `.dokimi/`.
const ALLOWED_WRITE_PREFIXES: &[&str] = &["tests/", "setup.md", "learnings.md"];

/// Canonicalize a path and verify it's inside the project root.
/// Shared core for all path validation — DRY extraction of read/analyze logic.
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

/// Validate a read path: must be inside project root and be a regular file.
pub fn validate_read_path(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    let canonical = resolve_within_project(project_root, raw_path)?;
    if !canonical.is_file() {
        return Err(error(format!("Not a regular file: {}", raw_path)));
    }
    Ok(canonical)
}

/// Validate an analyze path: must be inside project root (file or directory).
pub fn validate_analyze_path(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    resolve_within_project(project_root, raw_path)
}

/// Pure validation: check path components without filesystem access.
/// Uses `Path::components()` for platform-correct parsing (no string hacks).
fn parse_write_target(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    use std::path::Component;

    let rel = Path::new(raw_path);
    if rel.is_absolute() {
        return Err(error(format!("Write path must be relative: '{}'", raw_path)));
    }

    let components: Vec<Component> = rel.components().collect();
    if components.len() < 2 {
        return Err(error(format!(
            "Write denied: '{}' is not a file path inside .dokimi/", raw_path
        )));
    }
    if components[0] != Component::Normal(".dokimi".as_ref()) {
        return Err(error(format!("Write denied: '{}' is outside .dokimi/", raw_path)));
    }
    if components.iter().any(|c| matches!(c, Component::ParentDir)) {
        return Err(error(format!("Write denied: '{}' contains '..'", raw_path)));
    }

    let after_dokimi: PathBuf = components[1..].iter().collect();
    let after_str = after_dokimi.to_string_lossy();
    let allowed = ALLOWED_WRITE_PREFIXES.iter().any(|prefix| {
        match prefix.strip_suffix('/') {
            Some(dir) => after_str.starts_with(prefix) || *after_str == *dir,
            None => *after_str == **prefix,
        }
    });
    if !allowed {
        return Err(error(format!(
            "Write denied: '{}' not in allowed subdirectory", raw_path
        )));
    }

    Ok(project_root.join(raw_path))
}

/// Validate a write path: authorize first (pure), then mutate (filesystem).
/// Filesystem mutation (create_dir_all) happens only AFTER symlink checks.
pub fn validate_write_path(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    let target = parse_write_target(project_root, raw_path)?;

    // If .dokimi/ exists, reject if it's a symlink pointing outside project root
    let dokimi_dir = project_root.join(".dokimi");
    if dokimi_dir.exists() {
        let meta = dokimi_dir.symlink_metadata()
            .map_err(|e| internal_error(format!("Cannot stat .dokimi/: {}", e)))?;
        if meta.file_type().is_symlink() {
            return Err(error("Write denied: .dokimi/ is a symlink"));
        }
    }

    // All authorization passed — now safe to create directories
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| internal_error(format!("Cannot create directory: {}", e)))?;
    }

    // Post-creation canonical check catches intermediate symlinks
    let canonical_root = project_root.canonicalize()
        .map_err(|e| internal_error(format!("Cannot resolve project root: {}", e)))?;
    let canonical_dokimi = canonical_root.join(".dokimi").canonicalize()
        .map_err(|e| internal_error(format!("Cannot resolve .dokimi/: {}", e)))?;
    let file_name = target.file_name()
        .ok_or_else(|| error("Invalid path: no filename"))?;
    let canonical_parent = target.parent()
        .ok_or_else(|| error("Invalid path: no parent"))?
        .canonicalize()
        .map_err(|e| error(format!("Cannot resolve '{}': {}", raw_path, e)))?;

    if !canonical_parent.join(file_name).starts_with(&canonical_dokimi) {
        return Err(error(format!(
            "Write denied: '{}' resolves outside .dokimi/", raw_path
        )));
    }

    Ok(canonical_parent.join(file_name))
}
```

**Step 3: Run tests**

Run: `cargo test -p goose-mcp dokimi::tests::path_guard_tests -- --nocapture`
Expected: All tests pass (14 read + write tests).

**Step 4: Commit**

```bash
git add crates/goose-mcp/src/dokimi/path_guard.rs crates/goose-mcp/src/dokimi/tests/path_guard_tests.rs
git commit -m "feat(dokimi): add read/write path enforcement with tests"
```

---

## Task 4: `db.rs` — Read-Only DB Queries

**Files:**
- Create: `crates/goose-mcp/src/dokimi/db.rs`
- Create: `crates/goose-mcp/src/dokimi/tests/db_tests.rs`

**Step 1: Write the failing tests**

Create `crates/goose-mcp/src/dokimi/tests/db_tests.rs`:

```rust
use crate::dokimi::db::{dsn_pool_key, validate_query_keywords};

// ── Keyword validator tests ──

#[test]
fn test_select_passes() {
    assert!(validate_query_keywords("SELECT * FROM todos").is_ok());
}

#[test]
fn test_select_with_where_passes() {
    assert!(validate_query_keywords("SELECT id, name FROM users WHERE id = 1").is_ok());
}

#[test]
fn test_clean_cte_passes() {
    assert!(validate_query_keywords(
        "WITH active AS (SELECT * FROM users WHERE active = true) SELECT * FROM active"
    )
    .is_ok());
}

#[test]
fn test_select_from_updated_at_no_false_positive() {
    // "updated_at" contains "UPDATE" as substring but not as word boundary
    assert!(validate_query_keywords("SELECT * FROM updated_at_table").is_ok());
}

#[test]
fn test_select_created_at_no_false_positive() {
    assert!(validate_query_keywords(
        "SELECT created_at, deleted_at FROM todos WHERE id = 1"
    )
    .is_ok());
}

#[test]
fn test_insert_rejected() {
    let result = validate_query_keywords("INSERT INTO todos (title) VALUES ('test')");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("INSERT"));
}

#[test]
fn test_update_rejected() {
    let result = validate_query_keywords("UPDATE todos SET title = 'x' WHERE id = 1");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("UPDATE"));
}

#[test]
fn test_delete_rejected() {
    let result = validate_query_keywords("DELETE FROM todos WHERE id = 1");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("DELETE"));
}

#[test]
fn test_drop_rejected() {
    let result = validate_query_keywords("DROP TABLE todos");
    assert!(result.is_err());
}

#[test]
fn test_cte_dml_attack_rejected() {
    // PostgreSQL allows DML inside CTEs — this must be caught
    let result = validate_query_keywords(
        "WITH ins AS (INSERT INTO users(name) VALUES('pwned') RETURNING *) SELECT * FROM ins",
    );
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("INSERT"));
}

#[test]
fn test_cte_delete_attack_rejected() {
    let result = validate_query_keywords(
        "WITH del AS (DELETE FROM users RETURNING *) SELECT * FROM del",
    );
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("DELETE"));
}

#[test]
fn test_truncate_rejected() {
    let result = validate_query_keywords("TRUNCATE TABLE todos");
    assert!(result.is_err());
}

#[test]
fn test_grant_rejected() {
    let result = validate_query_keywords("GRANT ALL ON todos TO public");
    assert!(result.is_err());
}

#[test]
fn test_case_insensitive() {
    assert!(validate_query_keywords("select * from todos").is_ok());
    assert!(validate_query_keywords("Select id From users").is_ok());
}

#[test]
fn test_leading_whitespace() {
    assert!(validate_query_keywords("  SELECT * FROM todos  ").is_ok());
}

#[test]
fn test_random_string_rejected() {
    let result = validate_query_keywords("CALL dangerous_procedure()");
    assert!(result.is_err());
}

// ── Pool key hashing tests ──

#[test]
fn test_dsn_pool_key_is_hash_not_raw() {
    let dsn = "postgres://admin:s3cret@db:5432/myapp";
    let key = dsn_pool_key(dsn);
    // Key should be a hex SHA-256 hash (64 chars), never contain the DSN
    assert_eq!(key.len(), 64);
    assert!(!key.contains("admin"));
    assert!(!key.contains("s3cret"));
    assert!(!key.contains("postgres"));
}

#[test]
fn test_dsn_pool_key_deterministic() {
    let dsn = "postgres://user:pass@host:5432/db";
    assert_eq!(dsn_pool_key(dsn), dsn_pool_key(dsn));
}

#[test]
fn test_dsn_pool_key_different_for_different_dsns() {
    let key1 = dsn_pool_key("postgres://a:b@host/db1");
    let key2 = dsn_pool_key("postgres://a:b@host/db2");
    assert_ne!(key1, key2);
}

// ── Row truncation tests ──

#[test]
fn test_truncate_rows() {
    use crate::dokimi::db::truncate_rows;

    // Under limit
    let rows: Vec<serde_json::Value> = (0..10)
        .map(|i| serde_json::json!({"id": i}))
        .collect();
    let (result, truncated) = truncate_rows(rows, 1000);
    assert_eq!(result.len(), 10);
    assert!(!truncated);

    // Over limit
    let rows: Vec<serde_json::Value> = (0..1500)
        .map(|i| serde_json::json!({"id": i}))
        .collect();
    let (result, truncated) = truncate_rows(rows, 1000);
    assert_eq!(result.len(), 1000);
    assert!(truncated);
}
```

**Step 2: Implement `db.rs`**

Create `crates/goose-mcp/src/dokimi/db.rs`:

```rust
use dashmap::DashMap;
use futures::TryStreamExt;
use once_cell::sync::Lazy;
use regex::Regex;
use rmcp::model::ErrorData;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};
use sqlx::any::AnyPool;
use sqlx::{AnyConnection, Column, Row};
use std::sync::Arc;
use std::time::Duration;

use super::{error, internal_error, sanitize_err};

const QUERY_TIMEOUT_SECS: u64 = 10;
const CLIENT_TIMEOUT_SECS: u64 = 12;
const MAX_ROWS: usize = 1000;

/// Hash DSN for use as pool map key. Never store or log the raw DSN.
pub fn dsn_pool_key(dsn: &str) -> String {
    format!("{:x}", Sha256::digest(dsn.as_bytes()))
}

/// Truncate rows to limit. Returns (rows, was_truncated).
pub fn truncate_rows(mut rows: Vec<Value>, limit: usize) -> (Vec<Value>, bool) {
    let truncated = rows.len() > limit;
    if truncated {
        rows.truncate(limit);
    }
    (rows, truncated)
}

/// Pre-flight keyword validation. Secondary defense — primary is read-only transactions.
/// Known limitation: can false-positive on string literals containing keywords.
/// This is acceptable because the DB-level read-only transaction is the hard boundary.
pub fn validate_query_keywords(query: &str) -> Result<(), ErrorData> {
    let upper = query.trim().to_uppercase();

    if !upper.starts_with("SELECT") && !upper.starts_with("WITH") {
        return Err(error(format!(
            "Only SELECT queries allowed, got '{}'",
            &upper[..upper.len().min(30)]
        )));
    }

    static FORBIDDEN: Lazy<Vec<(Regex, &str)>> = Lazy::new(|| {
        ["INSERT", "UPDATE", "DELETE", "DROP", "ALTER", "CREATE",
         "TRUNCATE", "GRANT", "REVOKE", "EXEC"]
            .iter()
            .map(|kw| (Regex::new(&format!(r"\b{}\b", kw)).expect("keyword regex"), *kw))
            .collect()
    });

    for (pattern, keyword) in FORBIDDEN.iter() {
        if pattern.is_match(&upper) {
            return Err(error(format!("Forbidden keyword '{}' in query", keyword)));
        }
    }

    Ok(())
}

enum DbType { Postgres, Mysql }

fn detect_db_type(dsn: &str) -> Result<DbType, ErrorData> {
    if dsn.starts_with("postgres://") || dsn.starts_with("postgresql://") {
        Ok(DbType::Postgres)
    } else if dsn.starts_with("mysql://") {
        Ok(DbType::Mysql)
    } else {
        Err(error("Unsupported DSN scheme. Expected postgres:// or mysql://"))
    }
}

async fn get_or_create_pool(
    pools: &Arc<DashMap<String, AnyPool>>,
    dsn: &str,
) -> Result<AnyPool, ErrorData> {
    let key = dsn_pool_key(dsn);
    if let Some(existing) = pools.get(&key) {
        return Ok(existing.clone());
    }
    let pool = AnyPool::connect(dsn).await
        .map_err(|e| sanitize_err("Database connection failed", e))?;
    pools.insert(key, pool.clone());
    Ok(pool)
}

/// Set server-side statement timeout to ensure query cancellation on the server.
async fn set_statement_timeout(
    conn: &mut AnyConnection,
    db_type: &DbType,
) -> Result<(), ErrorData> {
    let sql = match db_type {
        DbType::Postgres => format!("SET statement_timeout = '{}'", QUERY_TIMEOUT_SECS * 1000),
        DbType::Mysql => format!("SET max_execution_time = {}", QUERY_TIMEOUT_SECS * 1000),
    };
    sqlx::query(&sql).execute(&mut *conn).await
        .map_err(|e| sanitize_err("Failed to configure query timeout", e))?;
    Ok(())
}

/// Run a single setup SQL statement with sanitized error handling.
async fn run_setup_sql(conn: &mut AnyConnection, sql: &str) -> Result<(), ErrorData> {
    sqlx::query(sql).execute(&mut *conn).await
        .map_err(|e| sanitize_err("Transaction setup failed", e))?;
    Ok(())
}

/// Begin a read-only transaction. DB-specific ordering:
/// - PostgreSQL: BEGIN then SET TRANSACTION READ ONLY (transaction-level)
/// - MySQL: SET SESSION TRANSACTION READ ONLY then BEGIN (session-level, affects next tx)
async fn begin_readonly(
    conn: &mut AnyConnection,
    db_type: &DbType,
) -> Result<(), ErrorData> {
    match db_type {
        DbType::Postgres => {
            run_setup_sql(conn, "BEGIN").await?;
            run_setup_sql(conn, "SET TRANSACTION READ ONLY").await?;
        }
        DbType::Mysql => {
            run_setup_sql(conn, "SET SESSION TRANSACTION READ ONLY").await?;
            run_setup_sql(conn, "BEGIN").await?;
        }
    }
    Ok(())
}

/// Execute a read-only query with defense-in-depth.
///
/// Layer 1 (primary): Read-only transaction — DB engine enforces, DB-specific ordering
/// Layer 2 (secondary): Keyword validation — fast pre-flight rejection
/// Layer 3: Server-side statement_timeout — query cancellation on server
///
/// Memory safety: streams rows up to MAX_ROWS+1 instead of fetch_all to prevent DoS.
///
/// Transaction lifecycle: no explicit COMMIT needed for read-only queries.
/// When `conn` drops, it returns to the pool which auto-rollbacks any open
/// transaction. For read-only queries, COMMIT and ROLLBACK have identical effects.
pub async fn execute_query(
    pools: &Arc<DashMap<String, AnyPool>>,
    dsn: &str,
    query: &str,
) -> Result<QueryResult, ErrorData> {
    validate_query_keywords(query)?;

    let pool = get_or_create_pool(pools, dsn).await?;
    let db_type = detect_db_type(dsn)?;
    let mut conn = pool.acquire().await
        .map_err(|e| sanitize_err("DB connection failed", e))?;

    setup_readonly_session(&mut conn, &db_type).await?;
    let rows = stream_query_rows(&mut conn, query).await?;
    // `conn` drops here → pool auto-rollbacks the read-only transaction

    let truncated = rows.len() > MAX_ROWS;
    let (rows, _) = truncate_rows(rows, MAX_ROWS);
    let row_count = rows.len();

    Ok(QueryResult { rows, row_count, truncated })
}

/// Configure timeout + begin read-only transaction in one call.
async fn setup_readonly_session(
    conn: &mut AnyConnection,
    db_type: &DbType,
) -> Result<(), ErrorData> {
    set_statement_timeout(conn, db_type).await?;
    begin_readonly(conn, db_type).await
}

/// Stream rows up to MAX_ROWS+1 with client-side timeout.
async fn stream_query_rows(
    conn: &mut AnyConnection,
    query: &str,
) -> Result<Vec<Value>, ErrorData> {
    let result = tokio::time::timeout(
        Duration::from_secs(CLIENT_TIMEOUT_SECS),
        async {
            let mut rows = Vec::with_capacity(MAX_ROWS.min(128));
            let mut stream = sqlx::query(query).fetch(&mut *conn);
            while let Some(row) = stream.try_next().await? {
                rows.push(row_to_json(&row));
                if rows.len() > MAX_ROWS {
                    break;
                }
            }
            Ok::<_, sqlx::Error>(rows)
        },
    ).await;

    match result {
        Ok(Ok(rows)) => Ok(rows),
        Ok(Err(e)) => Err(sanitize_err("Query execution failed", e)),
        Err(_) => Err(internal_error(format!(
            "Query timed out after {}s", CLIENT_TIMEOUT_SECS
        ))),
    }
}

// ── Row serialization ──

fn row_to_json(row: &sqlx::any::AnyRow) -> Value {
    let mut object = Map::with_capacity(row.columns().len());
    for col in row.columns() {
        object.insert(col.name().to_owned(), read_cell(row, col.ordinal()));
    }
    Value::Object(object)
}

/// Decode a single cell value. Tries types in order with early return.
/// Uses `Option<T>` so SQL NULL is handled explicitly (not confused with type mismatch).
///
/// Type probe order matters:
/// 1. i32/i64 — integer columns
/// 2. f64 — float/double columns
/// 3. bool — boolean columns
/// 4. String — catches timestamps, decimals, JSON, and other text-representable types
/// 5. Vec<u8> — binary/blob columns (hex-encoded in output)
fn read_cell(row: &sqlx::any::AnyRow, idx: usize) -> Value {
    if let Ok(v) = row.try_get::<Option<i32>, _>(idx) {
        return v.map(|n| Value::Number(n.into())).unwrap_or(Value::Null);
    }
    if let Ok(v) = row.try_get::<Option<i64>, _>(idx) {
        return v.map(Value::from).unwrap_or(Value::Null);
    }
    if let Ok(v) = row.try_get::<Option<f64>, _>(idx) {
        return v.and_then(Number::from_f64).map(Value::Number).unwrap_or(Value::Null);
    }
    if let Ok(v) = row.try_get::<Option<bool>, _>(idx) {
        return v.map(Value::from).unwrap_or(Value::Null);
    }
    // String catches timestamps, decimals, JSON, and other text-representable types
    if let Ok(v) = row.try_get::<Option<String>, _>(idx) {
        return v.map(Value::from).unwrap_or(Value::Null);
    }
    // Binary data → hex string (truncated for large blobs)
    if let Ok(v) = row.try_get::<Option<Vec<u8>>, _>(idx) {
        return v.map(|b| {
            let hex: String = b.iter().take(64).map(|byte| format!("{:02x}", byte)).collect();
            if b.len() > 64 {
                Value::String(format!("{}..({} bytes)", hex, b.len()))
            } else {
                Value::String(hex)
            }
        }).unwrap_or(Value::Null);
    }
    Value::Null
}

#[derive(Debug, serde::Serialize)]
pub struct QueryResult {
    pub rows: Vec<Value>,
    pub row_count: usize,
    pub truncated: bool,
}
```

**Step 3: Run tests**

Run: `cargo test -p goose-mcp dokimi::tests::db_tests -- --nocapture`
Expected: All 20 unit tests pass (16 keyword validation + 3 pool key hashing + 1 row truncation). Integration tests (actual DB) are separate and require a running Postgres.

**Step 4: Commit**

```bash
git add crates/goose-mcp/src/dokimi/db.rs crates/goose-mcp/src/dokimi/tests/db_tests.rs
git commit -m "feat(dokimi): add DB query module with read-only enforcement, keyword validation, pool hashing"
```

---

## Task 5: `mod.rs` — DokimiServer + All 5 Tools

**Files:**
- Rewrite: `crates/goose-mcp/src/dokimi/mod.rs`
- Create: `crates/goose-mcp/src/dokimi/tests/mod.rs`

**Step 1: Create test module file**

Create `crates/goose-mcp/src/dokimi/tests/mod.rs`:

```rust
pub mod db_tests;
pub mod path_guard_tests;
pub mod redact_tests;
```

**Step 2: Implement `mod.rs`**

Rewrite `crates/goose-mcp/src/dokimi/mod.rs`:

```rust
//! Dokimi custom MCP extension for Goose.
//!
//! Security boundaries enforced in Rust:
//! - Read confinement to project root (path_guard)
//! - Write confinement to .dokimi/ (path_guard)
//! - Secret redaction before content reaches LLM (redact)
//! - Read-only DB transactions (db)

pub mod db;
pub mod path_guard;
pub mod redact;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use dashmap::DashMap;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolResult, Content, ErrorCode, ErrorData, Implementation, ServerCapabilities,
        ServerInfo,
    },
    schemars::JsonSchema,
    service::RequestContext,
    tool, tool_handler, tool_router, RoleServer, ServerHandler,
};
use serde::{Deserialize, Serialize};
use sqlx::any::AnyPool;

use crate::developer::analyze::{types::AnalyzeParams, CodeAnalyzer};
// ── Shared error helpers (used by submodules via `super::`) ──

pub(super) fn error(msg: impl Into<String>) -> ErrorData {
    ErrorData::new(ErrorCode::INVALID_PARAMS, msg.into(), None)
}

pub(super) fn internal_error(msg: impl Into<String>) -> ErrorData {
    ErrorData::new(ErrorCode::INTERNAL_ERROR, msg.into(), None)
}

/// Log the full error for diagnostics, return a generic message to the client.
/// Prevents leaking internal details (connection strings, SQL errors, etc).
pub(super) fn sanitize_err(msg: &str, err: impl std::fmt::Display) -> ErrorData {
    tracing::error!("{}: {}", msg, err);
    internal_error(msg)
}

fn text_success(text: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![Content::text(text.into())])
}

fn json_success(value: &impl serde::Serialize) -> Result<CallToolResult, ErrorData> {
    let json = serde_json::to_string(value)
        .map_err(|e| sanitize_err("Serialization failed", e))?;
    Ok(text_success(json))
}

// ── Project root validation ──

/// Validated, canonical project root. Canonicalized once on construction;
/// callers use `.path()` without re-canonicalizing.
#[derive(Debug, Clone)]
pub(super) struct ValidatedProjectRoot(PathBuf);

impl ValidatedProjectRoot {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

const WORKING_DIR_HEADER: &str = "agent-working-dir";

/// Extract and validate the project root from the MCP request metadata.
/// Canonicalizes FIRST, then rejects root/malformed paths. This prevents
/// bypasses like `/tmp/..` which resolves to `/` after canonicalization.
fn project_root_from_context(
    context: &RequestContext<RoleServer>,
) -> Result<ValidatedProjectRoot, ErrorData> {
    let raw = context.meta.0
        .get(WORKING_DIR_HEADER)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| error("Missing agent-working-dir header"))?;

    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(error("agent-working-dir must be absolute"));
    }
    if !path.is_dir() {
        return Err(error("agent-working-dir does not exist or is not a directory"));
    }

    // Canonicalize to defeat tricks like `/tmp/..` → `/`
    let canonical = path.canonicalize()
        .map_err(|e| sanitize_err("Cannot resolve agent-working-dir", e))?;
    if canonical.parent().is_none() {
        return Err(error("agent-working-dir must not be filesystem root"));
    }

    Ok(ValidatedProjectRoot(canonical))
}

// ── Tool parameter structs ──

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReadFileParams {
    /// Path to the file to read (relative to project root, or absolute if under root)
    pub path: String,
    /// Optional line range: [start, end] (1-indexed, inclusive)
    #[serde(default)]
    pub view_range: Option<[usize; 2]>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct DokimiAnalyzeParams {
    /// Path to analyze (file or directory, relative to project root)
    pub path: String,
    /// Optional: symbol name to focus on (tracks callers/callees across files)
    #[serde(default)]
    pub focus: Option<String>,
    /// Call graph depth: 0=where defined, 1=direct, 2+=transitive (default: 2)
    #[serde(default)]
    pub follow_depth: Option<u32>,
    /// Directory recursion depth limit (default: 3)
    #[serde(default)]
    pub max_depth: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WriteFileParams {
    /// Path to write to (must be under .dokimi/)
    pub path: String,
    /// File content to write
    pub content: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct HttpRequestParams {
    /// HTTP method: GET, POST, PUT, DELETE, PATCH, HEAD
    pub method: String,
    /// Full URL to request (e.g., "http://localhost:8080/api/todos")
    pub url: String,
    /// Optional request headers
    #[serde(default)]
    pub headers: Option<HashMap<String, String>>,
    /// Optional request body (JSON string)
    #[serde(default)]
    pub body: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct DbQueryParams {
    /// SQL query to execute (must be SELECT). DSN is read from DOKIMI_DB_DSN env var.
    pub query: String,
}

// ── DokimiServer ──

#[derive(Clone)]
pub struct DokimiServer {
    tool_router: ToolRouter<Self>,
    code_analyzer: CodeAnalyzer,
    http_client: reqwest::Client,
    allowed_http_hosts: Arc<HashSet<String>>,
    db_pools: Arc<DashMap<String, AnyPool>>,
}

impl Default for DokimiServer {
    fn default() -> Self {
        Self::new()
    }
}

/// Build ignore patterns from the project root (not process CWD).
/// Called per-request so each analyze call uses the correct root.
fn build_ignore_patterns(project_root: &Path) -> Gitignore {
    let mut builder = GitignoreBuilder::new(project_root);
    let gooseignore = project_root.join(".gooseignore");
    if gooseignore.is_file() {
        let _ = builder.add(&gooseignore);
    }
    builder.build().unwrap_or_else(|_| {
        GitignoreBuilder::new(project_root)
            .build()
            .expect("empty gitignore should always build")
    })
}

/// Validate URL for SSRF protection: scheme whitelist + host allowlist.
/// Allowlist is parsed once at server construction, not per-request.
fn validate_url(url: &str, allowed_hosts: &Arc<HashSet<String>>) -> Result<reqwest::Url, ErrorData> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|_| error(format!("Invalid URL: {}", url)))?;

    match parsed.scheme() {
        "http" | "https" => {}
        scheme => return Err(error(format!(
            "Unsupported URL scheme: '{}'. Only http/https allowed.", scheme
        ))),
    }

    let host = parsed.host_str().unwrap_or("");
    if !allowed_hosts.contains(host) {
        return Err(error(format!(
            "Host '{}' not in allowlist. Set DOKIMI_ALLOWED_HTTP_HOSTS to allow it.", host
        )));
    }

    Ok(parsed)
}

#[tool_router(router = tool_router)]
impl DokimiServer {
    pub fn new() -> Self {
        let http_client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .expect("Failed to build HTTP client");

        let allowed_http_hosts = {
            let raw = std::env::var("DOKIMI_ALLOWED_HTTP_HOSTS")
                .unwrap_or_else(|_| "localhost,127.0.0.1,::1".to_string());
            Arc::new(raw.split(',').map(|s| s.trim().to_string()).collect::<HashSet<_>>())
        };

        Self {
            tool_router: Self::tool_router(),
            code_analyzer: CodeAnalyzer::new(),
            http_client,
            allowed_http_hosts,
            db_pools: Arc::new(DashMap::new()),
        }
    }

    #[tool(
        name = "dokimi_read_file",
        description = "Read file content with secret redaction. Path must be inside the project root. Secrets are automatically replaced with **** before returning."
    )]
    pub async fn dokimi_read_file(
        &self,
        params: Parameters<ReadFileParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let root = project_root_from_context(&context)?;
        let path = path_guard::validate_read_path(root.path(), &params.path)?;

        let content = std::fs::read_to_string(&path)
            .map_err(|e| sanitize_err("Failed to read file", e))?;

        let content = match params.view_range {
            Some([start, end]) => {
                if start == 0 || end == 0 {
                    return Err(error("view_range indices must be >= 1 (1-indexed)"));
                }
                if start > end {
                    return Err(error(format!(
                        "view_range start ({}) must be <= end ({})", start, end
                    )));
                }
                let lines: Vec<&str> = content.lines().collect();
                let start_idx = start - 1;
                if start_idx >= lines.len() {
                    return Err(error(format!(
                        "Start line {} exceeds file length {}", start, lines.len()
                    )));
                }
                lines[start_idx..end.min(lines.len())].join("\n")
            }
            None => content,
        };

        Ok(text_success(redact::redact_secrets(&content)))
    }

    #[tool(
        name = "dokimi_analyze",
        description = "Analyze code structure using tree-sitter AST. Supports Go, Python, JS/TS, Java, Ruby, Rust, Kotlin, Swift. Path must be inside project root."
    )]
    pub async fn dokimi_analyze(
        &self,
        params: Parameters<DokimiAnalyzeParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let root = project_root_from_context(&context)?;
        let path = path_guard::validate_analyze_path(root.path(), &params.path)?;
        let ignore = build_ignore_patterns(root.path());

        self.code_analyzer.analyze(
            AnalyzeParams {
                path: path.to_string_lossy().to_string(),
                focus: params.focus,
                follow_depth: params.follow_depth.unwrap_or(2),
                max_depth: params.max_depth.unwrap_or(3),
                ast_recursion_limit: None,
                force: false,
            },
            path,
            &ignore,
        )
    }

    #[tool(
        name = "dokimi_write_file",
        description = "Write file content. Only allows writes to .dokimi/tests/*, .dokimi/setup.md, and .dokimi/learnings.md."
    )]
    pub async fn dokimi_write_file(
        &self,
        params: Parameters<WriteFileParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let root = project_root_from_context(&context)?;
        let path = path_guard::validate_write_path(root.path(), &params.path)?;

        std::fs::write(&path, &params.content)
            .map_err(|e| sanitize_err("Failed to write file", e))?;

        Ok(text_success(format!(
            "Written {} bytes to {}", params.content.len(), params.path
        )))
    }

    #[tool(
        name = "dokimi_http_request",
        description = "Make an HTTP request to allowed hosts. Returns JSON with status, headers, body, duration_ms. Follows redirects. 30s timeout. Set DOKIMI_ALLOWED_HTTP_HOSTS to allow non-localhost hosts."
    )]
    pub async fn dokimi_http_request(
        &self,
        params: Parameters<HttpRequestParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let validated_url = validate_url(&params.url, &self.allowed_http_hosts)?;
        let start = Instant::now();

        let method = reqwest::Method::from_bytes(params.method.to_uppercase().as_bytes())
            .map_err(|_| error(format!("Invalid HTTP method: {}", params.method)))?;

        let mut req = self.http_client.request(method, validated_url);

        if let Some(headers) = &params.headers {
            for (k, v) in headers {
                req = req.header(k, v);
            }
        }

        if let Some(body) = &params.body {
            let has_content_type = params.headers.as_ref()
                .is_some_and(|h| h.keys().any(|k| k.eq_ignore_ascii_case("content-type")));
            if !has_content_type {
                req = req.header("Content-Type", "application/json");
            }
            req = req.body(body.clone());
        }

        let resp = req.send().await
            .map_err(|e| sanitize_err("HTTP request failed", e))?;

        let status = resp.status().as_u16();
        let headers: HashMap<String, String> = resp.headers().iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("<binary>").to_string()))
            .collect();
        let body = resp.text().await
            .map_err(|e| sanitize_err("Failed to read response body", e))?;

        json_success(&serde_json::json!({
            "status": status,
            "headers": headers,
            "body": body,
            "duration_ms": start.elapsed().as_millis() as u64,
        }))
    }

    #[tool(
        name = "dokimi_db_query",
        description = "Execute a read-only SQL query. Enforced by DB-level read-only transactions + keyword validation. DSN from DOKIMI_DB_DSN env var."
    )]
    pub async fn dokimi_db_query(
        &self,
        params: Parameters<DbQueryParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let dsn = std::env::var("DOKIMI_DB_DSN")
            .map_err(|_| error("DOKIMI_DB_DSN environment variable not set"))?;

        let result = db::execute_query(&self.db_pools, &dsn, &params.0.query).await?;

        json_success(&result)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for DokimiServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            server_info: Implementation {
                name: "dokimi".to_string(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
                title: None,
                description: None,
                icons: None,
                website_url: None,
            },
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            instructions: Some(
                "Dokimi: 5 scoped tools for code analysis and test execution. \
                 No shell access. Reads confined to project root. Writes confined to .dokimi/. \
                 DB queries are read-only.".to_string(),
            ),
            ..Default::default()
        }
    }
}

```

**Step 3: Verify compilation**

Run: `cargo check -p goose-mcp`
Expected: Compiles with no errors.

**Step 4: Run all unit tests**

Run: `cargo test -p goose-mcp dokimi -- --nocapture`
Expected: All tests from tasks 2, 3, 4 pass (redact + path_guard + db).

**Step 5: Commit**

```bash
git add crates/goose-mcp/src/dokimi/
git commit -m "feat(dokimi): implement DokimiServer with 5 MCP tools

- dokimi_read_file: project-root confinement, view_range validation, secret redaction
- dokimi_analyze: tree-sitter AST with per-request ignore patterns from project root
- dokimi_write_file: Path::components() validation, symlink check, canonical confinement
- dokimi_http_request: SSRF-protected (scheme + host allowlist), error sanitization
- dokimi_db_query: read-only transactions (DB-specific ordering), streaming rows, keyword validation

Security: path confinement, SSRF prevention, error sanitization, secret redaction — all in Rust."
```

---

## Task 6: Build & Lint Verification

**Files:**
- Modify: `crates/goose-mcp/src/dokimi/tests/mod.rs` (add registration test)

**Step 1: Add registration verification test**

Add to `crates/goose-mcp/src/dokimi/tests/mod.rs`:

```rust
pub mod db_tests;
pub mod path_guard_tests;
pub mod redact_tests;

#[cfg(test)]
mod registration_tests {
    use crate::BUILTIN_EXTENSIONS;

    #[test]
    fn dokimi_extension_is_registered() {
        assert!(
            BUILTIN_EXTENSIONS.contains_key("dokimi"),
            "dokimi must be registered in BUILTIN_EXTENSIONS"
        );
    }
}
```

**Step 2: Full cargo build**

Run: `cargo build --release -p goose-cli`
Expected: Compiles successfully. Binary at `target/release/goose`.

**Step 3: Verify goose --version**

Run: `./target/release/goose --version`
Expected: Prints version string (e.g., `goose 1.x.x`).

**Step 4: Run full test suite**

Run: `cargo test -p goose-mcp -- --nocapture`
Expected: All tests pass, including new dokimi tests and registration test.

**Step 5: Lint check (per AGENTS.md: must use --all-targets)**

Run: `cargo clippy --all-targets -- -D warnings`
Expected: No warnings.

**Step 6: Format check**

Run: `cargo fmt -p goose-mcp --check`
Expected: Already formatted.

**Step 7: Final commit (if any fixups needed)**

```bash
git add crates/goose-mcp/src/dokimi/tests/mod.rs
git commit -m "fix(dokimi): address clippy/fmt findings + add registration test"
```

---

## Task 7: Recipe Smoke Tests (all 5 tools)

All 5 tools are invoked exclusively by the LLM via Goose recipes. Unit tests (Tasks 2-4) verify tool logic; this task verifies the tools work end-to-end when called by an LLM through a recipe.

**Files:**
- Create: `/tmp/dokimi-smoke-generate.yaml` (temporary, not committed)
- Create: `/tmp/dokimi-smoke-execute.yaml` (temporary, not committed)

### Part A: Generation Recipe (analyze + read_file + write_file)

**Step 1: Create generation smoke recipe**

Write to `/tmp/dokimi-smoke-generate.yaml`:

```yaml
title: "Dokimi Generation Smoke Test"
extensions:
  - type: builtin
    name: dokimi

prompt: |
  Use dokimi_analyze to analyze the current directory (path=".").
  Then use dokimi_read_file to read "Cargo.toml".
  Then use dokimi_write_file to write "test passed" to ".dokimi/tests/smoke.yaml".
  Report what you found.
```

**Step 2: Run**

Run: `./target/release/goose run --recipe /tmp/dokimi-smoke-generate.yaml --no-session`
Expected: LLM invokes all 3 generation tools, writes `.dokimi/tests/smoke.yaml`.

**Step 3: Verify**

Check: `.dokimi/tests/smoke.yaml` exists with content "test passed". Verify no tool errors in Goose output.

### Part B: Execution Recipe (http_request + db_query)

**Prerequisites:** A local HTTP server on port 8080 and a PostgreSQL instance. Use `examples/sample-api/` from the Dokimi Go repo, or any local service.

```bash
# If using sample-api (from Go repo):
cd /path/to/dokimi && docker compose -f examples/sample-api/docker-compose.yaml up -d
# Set DB DSN for db_query tool:
export DOKIMI_DB_DSN="postgres://postgres:postgres@localhost:5432/sample_api?sslmode=disable"
```

**Step 4: Create execution smoke recipe**

Write to `/tmp/dokimi-smoke-execute.yaml`:

```yaml
title: "Dokimi Execution Smoke Test"
extensions:
  - type: builtin
    name: dokimi

prompt: |
  Use dokimi_http_request to send a GET request to "http://localhost:8080/health" (or "/" if no health endpoint).
  Report the status code and response body.
  Then use dokimi_db_query to run "SELECT 1 AS smoke_test".
  Report the query result.
```

**Step 5: Run**

Run: `./target/release/goose run --recipe /tmp/dokimi-smoke-execute.yaml --no-session`
Expected: LLM invokes `dokimi_http_request` (returns status + body) and `dokimi_db_query` (returns `[{"smoke_test": 1}]`).

**Step 6: Verify**

Check Goose output: HTTP response has a status code, DB result has `smoke_test: 1`. No tool errors.

### Clean up

```bash
rm /tmp/dokimi-smoke-generate.yaml /tmp/dokimi-smoke-execute.yaml
rm -rf .dokimi/tests/smoke.yaml
# If you started sample-api:
# docker compose -f examples/sample-api/docker-compose.yaml down
```

---

## Summary: File Inventory

| File | Action | Task |
|------|--------|------|
| `crates/goose-mcp/Cargo.toml` | Modify | 1 |
| `crates/goose-mcp/src/lib.rs` | Modify (re-export + registry) | 1 |
| `crates/goose-mcp/src/dokimi/mod.rs` | Rewrite | 5 |
| `crates/goose-mcp/src/dokimi/redact.rs` | Create | 2 |
| `crates/goose-mcp/src/dokimi/path_guard.rs` | Create | 3 |
| `crates/goose-mcp/src/dokimi/db.rs` | Create | 4 |
| `crates/goose-mcp/src/dokimi/tests/mod.rs` | Create | 5 |
| `crates/goose-mcp/src/dokimi/tests/redact_tests.rs` | Create | 2 |
| `crates/goose-mcp/src/dokimi/tests/path_guard_tests.rs` | Create | 3 |
| `crates/goose-mcp/src/dokimi/tests/db_tests.rs` | Create | 4 |

**Total: 10 files (2 modify, 8 create)**

## Dependency Graph

```
Task 1 (deps + registration)
  ├── Task 2 (redact.rs)      ─┐
  ├── Task 3 (path_guard.rs)   ├── Task 5 (mod.rs) ── Task 6 (build) ── Task 7 (smoke: all 5 tools)
  └── Task 4 (db.rs)          ─┘
```

## Done Criteria Checklist

**Build & Registration:**
- [ ] `cargo build --release` produces working binary
- [ ] `goose --version` runs
- [ ] `dokimi` extension registered in `BUILTIN_EXTENSIONS` (unit test)
- [ ] `cargo clippy --all-targets -- -D warnings` clean
- [ ] `cargo fmt` clean

**Path Security:**
- [ ] Read outside project root rejected
- [ ] Symlink escaping project root rejected
- [ ] Write outside `.dokimi/` rejected
- [ ] `.dokimi/learnings.md` write allowed
- [ ] Write-path: `parse_write_target` (pure) validates before any filesystem mutation
- [ ] Write-path: `.dokimi/` symlink check before `create_dir_all`
- [ ] `project_root_from_context` canonicalizes FIRST, then rejects root (defeats `/tmp/..` → `/`)
- [ ] `ValidatedProjectRoot` newtype prevents raw `PathBuf` usage in tool handlers

**DB Security:**
- [ ] Read-only transaction rejects writes at DB level
- [ ] MySQL ordering: `SET SESSION TRANSACTION READ ONLY` before `BEGIN`
- [ ] Keyword validator rejects DML including CTE attacks
- [ ] Server-side statement timeout configured
- [ ] Streaming rows — never loads full result set into memory
- [ ] Row count >1000 truncated with `truncated: true`
- [ ] DSN from env var only, never in LLM conversation
- [ ] DSN pool keyed by SHA-256 hash, never logged raw
- [ ] Error messages sanitized — `sanitize_err()` logs details, returns generic to client
- [ ] No explicit COMMIT — pool auto-rollbacks read-only transactions on drop
- [ ] `read_cell` handles i32, i64, f64, bool, String, Vec<u8> (no silent data loss)

**Redaction:**
- [ ] Secrets redacted in `KEY=VALUE`, `"key": "value"`, URL, and `Authorization:` formats
- [ ] Quoted values with spaces handled (`PASSWORD="my secret"` → `PASSWORD=****`)

**HTTP Security:**
- [ ] SSRF: only `http`/`https` schemes allowed
- [ ] SSRF: host allowlist parsed once in `new()`, stored as `HashSet<String>`
- [ ] Default Content-Type: application/json on HTTP body

**Read File:**
- [ ] `view_range` rejects 0-indexed, start > end, start > file length

**Integration (all tools used via LLM recipes):**
- [ ] Ignore patterns built from project root per-request, not process CWD
- [ ] Generation recipe: LLM invokes analyze + read_file + write_file end-to-end (Task 7A)
- [ ] Execution recipe: LLM invokes http_request + db_query end-to-end (Task 7B)

---

## Clean Code Review Changelog

Review applied against: Karpathy Guidelines, Rust Best Practices (Apollo), project CLAUDE.md.

### Round 1 — Clean Code Principles

| # | Principle | File | Change |
|---|-----------|------|--------|
| 1 | **DRY** | `path_guard.rs` | Extracted `resolve_within_project()` — `validate_read_path` and `validate_analyze_path` were 95% identical. Now: read = shared + `is_file()` check, analyze = shared only (one-liner) |
| 2 | **DRY** | `mod.rs`, `path_guard.rs`, `db.rs` | `error()` and `internal_error()` were defined identically in 3 files. Now defined once in `mod.rs` as `pub(super)`, imported by submodules via `use super::{error, internal_error}` |
| 3 | **DRY** | `redact.rs` | 4 key-value regex patterns shared identical structure, differing only in keyword group. Now generated from a `&[&str]` list via `.map()`, reducing 30 lines to 10 |
| 4 | **Simplicity** | `mod.rs` | Content-Type check simplified: `params.headers.as_ref().is_some_and()` + `eq_ignore_ascii_case()` replaces verbose `.map().unwrap_or(false)` + `to_lowercase()` allocation |
| 5 | **Simplicity** | `path_guard.rs` | Removed redundant `if !dokimi_dir.exists()` check — `create_dir_all` is idempotent |
| 6 | **Simplicity** | `path_guard.rs` | Write-path prefix matching uses `strip_suffix('/')` instead of `if prefix.ends_with('/')` |
| 7 | **Simplicity** | `db.rs` | Extracted `get_or_create_pool()` — reduces `execute_query` from 90 to ~60 lines |
| 8 | **Less code** | `mod.rs` | Removed redundant `// ── Tool N:` section comments — the `#[tool(name = ...)]` attribute is the documentation |
| 9 | **Less code** | `db.rs` | `dsn_pool_key` reduced to one-liner with direct format |
| 10 | **Flat control** | `mod.rs` | `view_range` handling uses `match` instead of `if let Some(...) { ... } else { content }` for clearer flow |

### Round 2 — P0/P1/P2 Security & Code Quality Review

| # | Severity | File | Change |
|---|----------|------|--------|
| 11 | **P0** | `path_guard.rs` | `validate_write_path` was mutating filesystem (`create_dir_all`) before authorization. Rewrote with 3-gate system: string prefix check → allowed subdirectory check → canonical check. Filesystem mutation only after all gates pass. |
| 12 | **P0** | `db.rs` | MySQL read-only ordering was wrong (`BEGIN` before `SET SESSION`). Extracted `begin_readonly()` helper with DB-specific ordering: Postgres = `BEGIN` → `SET TRANSACTION READ ONLY`; MySQL = `SET SESSION TRANSACTION READ ONLY` → `BEGIN`. |
| 13 | **P0** | `mod.rs` | `extract_working_dir` silently fell back to CWD on missing header. Now returns `Result<PathBuf, ErrorData>` — rejects missing, relative, filesystem-root, and non-directory paths. All tool methods use `?` to propagate. |
| 14 | **P0** | `mod.rs` | `view_range` could panic if `end < start` (empty slice) or `start == 0` (underflow). Added early-return validation: indices must be >= 1, start <= end. |
| 15 | **P0** | `db.rs` | `fetch_all` loaded entire result set into memory (DoS vector). Replaced with `futures::TryStreamExt` streaming — rows consumed one at a time, breaks at `MAX_ROWS`. Added `futures` dependency. |
| 16 | **P0** | `mod.rs` | HTTP tool had no SSRF controls. Added `validate_url()`: scheme whitelist (`http`/`https` only), host allowlist via `DOKIMI_ALLOWED_HTTP_HOSTS` env var (default: `localhost,127.0.0.1,::1`). |
| 17 | **P1** | `db.rs` | `serialize_any_row` was deeply nested and lossy. Rewrote as `read_cell()` helper with early returns and `Option<T>` types — SQL NULL handled explicitly, not confused with type mismatch. |
| 18 | **P1** | `redact.rs` | Regex failed on quoted values with spaces (`PASSWORD="my secret"`). Split into separate patterns: `=` separator (env files, handles quotes) vs `:` separator (JSON/YAML, preserves structure). |
| 19 | **P1** | `redact.rs` | Missing `Authorization: Bearer/Basic TOKEN` pattern. Added dedicated regex. |
| 20 | **P1** | `db.rs`, `mod.rs` | Error responses leaked internal details (connection strings, SQL errors). Added `tracing::error!` for full details, return generic messages to client. |
| 21 | **P1** | `mod.rs` | Ignore patterns were built from process CWD at `new()` time. Now `build_ignore_patterns()` takes `&Path`, called per-request in `dokimi_analyze` with the actual project root. |
| 22 | **P2** | `Cargo.toml` | Plan said "edit Cargo.toml" — violates AGENTS.md rule. Changed to `cargo add` commands. |
| 23 | **P2** | Task 6 | Clippy command was `-p goose-mcp -- -D warnings` — AGENTS.md requires `--all-targets`. Fixed to `cargo clippy --all-targets -- -D warnings`. |
| 24 | **P2** | Task 6 | Added registration verification unit test: asserts `BUILTIN_EXTENSIONS.contains_key("dokimi")`. |
| 25 | **P2** | Task 6 | Renamed from "Integration Test" to "Build & Lint Verification" to avoid confusion with actual integration tests. |

### Round 3 — Abstractions, RAII, Type Safety

| # | Severity | File | Change |
|---|----------|------|--------|
| 26 | **P0** | `mod.rs` | `extract_working_dir` checked `parent().is_none()` before canonicalization. Paths like `/tmp/..` bypass this check and resolve to `/`. Now canonicalizes FIRST, then rejects root. |
| 27 | **P0** | `mod.rs` | Introduced `ValidatedProjectRoot` newtype — canonicalized once on construction. Tool handlers use `.path()` without re-canonicalizing. Eliminates redundant canonicalization across `path_guard` calls. |
| 28 | **P0** | `path_guard.rs` | `validate_write_path` still created directories before final symlink check. Split into `parse_write_target()` (pure, uses `Path::components()`) and `validate_write_path()` (filesystem). Checks `.dokimi/` isn't a symlink BEFORE `create_dir_all`. |
| 29 | **P1** | `path_guard.rs` | String-based path normalization (`replace('\\', "/")` + prefix checks) replaced with `Path::components()` — platform-correct, no fragile string manipulation. |
| 30 | **P1** | `db.rs` | Manual `BEGIN`/`COMMIT` with best-effort commit replaced by structured flow: `setup_readonly_session()` + `stream_query_rows()`. No explicit `COMMIT` — pool auto-rollbacks read-only transactions on `conn` drop. |
| 31 | **P1** | `db.rs` | Commit was attempted even on timeout/error path. Removed — pool connection drop handles cleanup. Control flow is now: success → return rows, error → `conn` drops → auto-rollback. |
| 32 | **P1** | `db.rs` | `read_cell` expanded: added `i32` (32-bit integer columns), `Vec<u8>` (binary/blob → hex-encoded, truncated at 64 bytes). String probe catches timestamps/decimals/JSON. Type probe order documented. |
| 33 | **P1** | `mod.rs` | HTTP host allowlist was parsed from env var on every request. Now parsed once in `DokimiServer::new()` into `Arc<HashSet<String>>`. `validate_url()` takes `&HashSet<String>` instead of re-reading env. |
| 34 | **P1** | `mod.rs` | Repeated handler boilerplate extracted: `project_root_from_context()` replaces `extract_working_dir(&context.meta)`. Added `text_success()`, `json_success()`, `sanitize_err()` helpers — DRY across all 5 tools + submodules. |
| 35 | **P2** | `redact.rs` | Extracted `kv_rule()` builder helper — 3 key-value rules now one-liners. Easier to add new patterns without duplicating `RedactRule { pattern: Regex::new(...), replacement: ... }` boilerplate. |
| 36 | **P2** | Task 2 | Test expectation count was stale ("11 tests") — updated to 14 to match actual test definitions. |
| 37 | **P2** | `lib.rs`, `mod.rs` | Replaced `DOKIMI_EXTENSIONS` static + `pub(crate) spawn_and_serve` with `builtin!` macro approach — consistent with all other extensions. Removed `Lazy`, `SpawnServerFn` imports from `mod.rs`. |

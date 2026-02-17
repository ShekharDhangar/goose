# Dokimi MCP Extension — Design Document

> Date: 2026-02-17
> Status: Approved (rev 3 — security hardening)
> Scope: Week 2 tasks from implementation-tasks.md (tasks 2.1–2.7)
> Location: `crates/goose-mcp/src/dokimi/`

---

## Overview

A custom MCP extension registered as `dokimi` in Goose's `BUILTIN_EXTENSIONS`. Provides 5 scoped tools for Dokimi's code analysis and test generation/execution recipes. Goose has **zero shell access** — only these 5 tools are available.

**Architecture rules:**
- Extension registers under name `dokimi` (not `developer`)
- Read path enforcement confines reads to project root — this is a hard boundary in Rust
- Write path enforcement confines writes to `.dokimi/` — this is a hard boundary in Rust
- `dokimi_read_file` does secret redaction in Rust before content reaches LLM
- DB queries use read-only transactions as primary defense, keyword scanning as secondary
- Tools are invoked via `goose run --recipe <path> --output-format json --quiet --no-session`
- Generation recipe uses: `read_file`, `analyze`, `write_file`
- Execution recipe uses: `http_request`, `db_query`

---

## File Layout

```
crates/goose-mcp/src/dokimi/
├── mod.rs              # DokimiServer struct, #[tool] methods (registered via builtin! macro in lib.rs)
├── redact.rs           # redact_secrets(content) -> String
├── path_guard.rs       # validate_read_path(), validate_write_path()
├── db.rs               # validate_query(), execute_query(), read-only sessions, pooling
└── tests/
    ├── mod.rs
    ├── redact_tests.rs
    ├── path_guard_tests.rs
    └── db_tests.rs
```

The `#[tool]` methods live on `DokimiServer` in `mod.rs` (required by `#[tool_router]` macro) but delegate to module functions for testability.

---

## DokimiServer

```rust
#[derive(Clone)]
pub struct DokimiServer {
    tool_router: ToolRouter<Self>,
    code_analyzer: CodeAnalyzer,           // reused from developer/analyze
    http_client: reqwest::Client,          // for http_request (30s timeout, follows redirects)
    allowed_http_hosts: Arc<HashSet<String>>, // SSRF allowlist, parsed once from env
    db_pools: Arc<DashMap<String, AnyPool>>, // keyed by SHA-256(dsn), never raw DSN
}
```

### Registration

Registered via the `builtin!` macro in `lib.rs` — same pattern as all other extensions:

```rust
// In lib.rs
pub use dokimi::DokimiServer;

pub static BUILTIN_EXTENSIONS: Lazy<HashMap<&'static str, SpawnServerFn>> = Lazy::new(|| {
    HashMap::from([
        builtin!(developer, DeveloperServer),
        // ... other extensions ...
        builtin!(dokimi, DokimiServer),
    ])
});
```

No `DOKIMI_EXTENSIONS` static or `spawn_and_serve` visibility change needed — the macro handles spawning internally.

### Project Root Detection

All tools resolve the project root from the `agent-working-dir` Meta header in `RequestContext`, same pattern as `MemoryServer` and `DeveloperServer`.

---

## Tool 1: `dokimi_read_file`

### Purpose
Read file content with path confinement and secret redaction. Both enforced in Rust before content reaches the LLM.

### Parameters
```rust
pub struct ReadFileParams {
    /// Path to the file to read (relative to project root)
    pub path: String,
    /// Optional line range: [start, end] (1-indexed, inclusive)
    pub view_range: Option<[usize; 2]>,
}
```

### Returns
File content as text with secrets replaced by `****`.

### Path Confinement (`path_guard.rs`)

Reads are confined to the project root. This is a **hard boundary** — not `.gooseignore` (which is advisory).

```rust
pub fn validate_read_path(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    // 1. Reject absolute paths that don't start with project_root
    //    (forces all reads to be relative or under root)
    let requested = if Path::new(raw_path).is_absolute() {
        PathBuf::from(raw_path)
    } else {
        project_root.join(raw_path)
    };

    // 2. Path must exist (no speculative reads)
    if !requested.exists() {
        return Err(error(format!("File not found: {}", raw_path)));
    }

    // 3. Canonicalize to resolve symlinks and ..
    let canonical = requested.canonicalize()
        .map_err(|e| error(format!("Cannot resolve path: {}", e)))?;

    // 4. Canonical root for comparison
    let canonical_root = project_root.canonicalize()
        .map_err(|e| error(format!("Cannot resolve project root: {}", e)))?;

    // 5. HARD GATE: canonical path must be under canonical project root
    if !canonical.starts_with(&canonical_root) {
        return Err(error(format!(
            "Read denied: path '{}' resolves outside project root", raw_path
        )));
    }

    // 6. Must be a regular file (not directory, device, etc.)
    if !canonical.is_file() {
        return Err(error(format!("Not a regular file: {}", raw_path)));
    }

    Ok(canonical)
}
```

**Security properties:**
- Absolute paths are accepted only if they resolve under project root after canonicalization
- Symlinks that escape the project root are rejected (canonicalize resolves the real target)
- `..` traversal is defeated (canonicalize resolves before comparison)
- `.gooseignore` is still respected as an **additional** layer by the Goose runtime, but path_guard is the hard boundary

### Secret Redaction (`redact.rs`)

Regex-based replacement applied after path validation, before returning content:

| Pattern | Example Input | Example Output |
|---------|--------------|----------------|
| `password=xyz` | `POSTGRES_PASSWORD=hunter2` | `POSTGRES_PASSWORD=****` |
| `password: xyz` (YAML) | `password: hunter2` | `password: ****` |
| `api_key=xyz` | `API_KEY="sk-abc123"` | `API_KEY=****` |
| `"api_key": "xyz"` (JSON) | `"api_key": "sk-abc"` | `"api_key": "****"` |
| `token=xyz` | `TOKEN: bearer-xyz` | `TOKEN: ****` |
| `secret=xyz` | `CLIENT_SECRET=abc` | `CLIENT_SECRET=****` |
| `://user:pass@host` | `postgres://admin:s3cret@db:5432` | `postgres://admin:****@db:5432` |

Patterns are case-insensitive. Value capture stops at whitespace, quotes, or newlines. Both `=` and `:` separators are matched to cover .env, YAML, and JSON formats.

---

## Tool 2: `dokimi_analyze`

### Purpose
tree-sitter AST analysis: function list, call graph, file tree. Supports Go, Python, JS/TS, Java, Ruby, Rust, Kotlin, Swift.

### Parameters
```rust
pub struct DokimiAnalyzeParams {
    /// Path to analyze (file or directory, relative to project root)
    pub path: String,
    /// Optional: symbol name to focus on (tracks callers/callees across files)
    pub focus: Option<String>,
    /// Call graph depth: 0=where defined, 1=direct, 2+=transitive (default: 2)
    pub follow_depth: Option<u32>,
    /// Directory recursion depth limit (default: 3)
    pub max_depth: Option<u32>,
}
```

> **Note:** The implementation-tasks.md task 2.3 references an `analysis_type` parameter with values "functions", "callgraph", "tree". This is superseded — the `CodeAnalyzer` wrapper uses `focus`, `follow_depth`, `max_depth` instead (auto-selects mode based on path type and presence of `focus`). Task 2.3 should be updated to match.

### Path Confinement
Uses `validate_read_path()` from `path_guard.rs` — same project-root confinement as `read_file`. For directories, `canonical.is_file()` check is replaced with `canonical.is_dir()`.

### Implementation
Thin wrapper around existing `CodeAnalyzer` from `developer/analyze/`:

```rust
pub async fn dokimi_analyze(&self, params, context) -> Result<CallToolResult, ErrorData> {
    let working_dir = extract_working_dir(&context.meta);
    let path = validate_analyze_path(&working_dir, &params.path)?; // project-root confined
    let analyze_params = AnalyzeParams {
        path: path.to_string_lossy().to_string(),
        focus: params.focus,
        follow_depth: params.follow_depth.unwrap_or(2),
        max_depth: params.max_depth.unwrap_or(3),
        ast_recursion_limit: None,
        force: false,
    };
    self.code_analyzer.analyze(analyze_params, path, &self.ignore_patterns)
}
```

Reuses all existing tree-sitter parsing, caching, call graph building, and multi-language support. Output format stays as `CodeAnalyzer` returns it (formatted text).

---

## Tool 3: `dokimi_write_file`

### Purpose
Write file content. **Only allows writes under `.dokimi/`** — this is the Rust security boundary.

### Parameters
```rust
pub struct WriteFileParams {
    /// Path to write to (must be under .dokimi/)
    pub path: String,
    /// File content to write
    pub content: String,
}
```

### Path Enforcement (`path_guard.rs`)

Two-gate validation:

1. **Gate 1:** Canonicalized path must be under `<project_root>/.dokimi/`
2. **Gate 2:** Must match allowed prefixes: `.dokimi/tests/*`, `.dokimi/setup.md`, or `.dokimi/learnings.md`

```rust
const ALLOWED_WRITE_PREFIXES: &[&str] = &[
    ".dokimi/tests/",
    ".dokimi/setup.md",
    ".dokimi/learnings.md",
];

pub fn validate_write_path(project_root: &Path, raw_path: &str) -> Result<PathBuf, ErrorData> {
    let requested = project_root.join(raw_path);
    // Create parent dirs, canonicalize parent + filename
    // Gate 1: starts_with(project_root/.dokimi/)
    // Gate 2: relative path matches ALLOWED_WRITE_PREFIXES
    // Returns canonical path on success, ErrorData on rejection
}
```

**Security properties:**
- Canonicalization defeats symlink and `..` traversal attacks
- Two gates prevent writes to unexpected `.dokimi/` subdirectories
- Error messages don't leak filesystem structure beyond project root
- Creates parent directories automatically (`.dokimi/tests/` may not exist yet)

---

## Tool 4: `dokimi_http_request`

### Purpose
Make HTTP requests and return structured results. Used by the Goose runner for test execution.

### Parameters
```rust
pub struct HttpRequestParams {
    /// HTTP method: GET, POST, PUT, DELETE, PATCH, HEAD
    pub method: String,
    /// Full URL to request
    pub url: String,
    /// Optional request headers
    pub headers: Option<HashMap<String, String>>,
    /// Optional request body (JSON string)
    pub body: Option<String>,
}
```

### Returns
Structured JSON:
```json
{
  "status": 201,
  "headers": {"content-type": "application/json"},
  "body": "{\"id\": 1, \"title\": \"Buy groceries\"}",
  "duration_ms": 45
}
```

### Implementation
- Uses `reqwest::Client` created once in `DokimiServer::new()`
- 30-second timeout
- Follows redirects automatically
- **Default Content-Type:** When `body` is provided and no `Content-Type` header is set by the caller, defaults to `application/json`
- Returns full response including headers for assertion support

---

## Tool 5: `dokimi_db_query`

### Purpose
Execute read-only SQL queries against PostgreSQL or MySQL. Returns structured results.

### Parameters
```rust
pub struct DbQueryParams {
    /// SQL query to execute (must be SELECT)
    pub query: String,
}
```

> **DSN is NOT a tool parameter.** The database connection string is read from the `DOKIMI_DB_DSN` environment variable, set by Dokimi's Go code before spawning Goose. This prevents the DSN (which contains credentials) from appearing in the LLM conversation history. If `DOKIMI_DB_DSN` is not set, the tool returns an error: "No database configured (DOKIMI_DB_DSN not set)".

### Read-Only Enforcement — Defense in Depth (`db.rs`)

**Three layers**, not just keyword scanning:

#### Layer 1 (Primary): Read-Only Transaction

Every query executes inside a read-only transaction. This is the **hard security boundary** — enforced by the database engine, not string matching.

```rust
pub async fn execute_query(pool: &AnyPool, query: &str) -> Result<QueryResult, ErrorData> {
    // Layer 2 first (fail fast on obvious violations)
    validate_query_keywords(query)?;

    let mut conn = pool.acquire().await?;

    // Layer 1: Set session/transaction to read-only BEFORE executing
    // PostgreSQL:
    sqlx::query("SET TRANSACTION READ ONLY").execute(&mut *conn).await?;
    // MySQL:
    // sqlx::query("SET SESSION TRANSACTION READ ONLY").execute(&mut *conn).await?;
    // Detection: check DSN scheme prefix to pick the right statement

    // Layer 3: Server-side statement timeout (see below)

    let rows = sqlx::query(query).fetch_all(&mut *conn).await?;
    // ... serialize and return
}
```

If the LLM somehow crafts a query that bypasses keyword scanning (stored procedures, edge SQL constructs), the database engine rejects the write at the transaction level.

#### Layer 2 (Secondary): Keyword Validator

Fast pre-flight rejection — avoids round-trips for obviously invalid queries:

```rust
pub fn validate_query_keywords(query: &str) -> Result<(), ErrorData> {
    let trimmed = query.trim();
    let upper = trimmed.to_uppercase();

    // Must start with SELECT or WITH
    if !upper.starts_with("SELECT") && !upper.starts_with("WITH") {
        return Err(error("Only SELECT queries allowed"));
    }

    // Scan FULL body for DML/DDL keywords (catches CTE attacks)
    let forbidden = ["INSERT", "UPDATE", "DELETE", "DROP", "ALTER", "CREATE",
                     "TRUNCATE", "GRANT", "REVOKE", "EXEC"];
    for keyword in forbidden {
        let pattern = format!(r"\b{}\b", keyword);
        if Regex::new(&pattern).unwrap().is_match(&upper) {
            return Err(error(format!(
                "Forbidden keyword '{}' in query", keyword
            )));
        }
    }

    Ok(())
}
```

#### Layer 3: Server-Side Statement Timeout

Client-side `tokio::time::timeout` alone leaves the query running on the server. We set **server-side** timeouts:

```rust
// PostgreSQL: statement_timeout in milliseconds
sqlx::query("SET statement_timeout = '10000'").execute(&mut *conn).await?;

// MySQL: max_execution_time in milliseconds
// sqlx::query("SET max_execution_time = 10000").execute(&mut *conn).await?;
```

Combined with a client-side `tokio::time::timeout(Duration::from_secs(12), ...)` (slightly longer, as a fallback). If the server-side timeout fires first, sqlx gets an error back and the connection remains healthy. If both fire, the connection is dropped and the pool evicts it.

**After timeout:** Connection is returned to pool. If the server-side timeout cancelled the query cleanly, the connection is healthy and reusable. If a client timeout fires, the connection state is uncertain — drop it and let the pool create a new one.

### Connection Pooling

```rust
// Pool keyed by SHA-256(dsn) — never store or log the raw DSN
fn dsn_pool_key(dsn: &str) -> String {
    use sha2::{Sha256, Digest};
    let hash = Sha256::digest(dsn.as_bytes());
    format!("{:x}", hash)
}
```

- `DashMap<String, AnyPool>` keyed by `dsn_pool_key(dsn)`
- Raw DSN is used **only** for `AnyPool::connect()` — never logged, never stored as a key
- DSN read from `DOKIMI_DB_DSN` env var (set by Go before spawning Goose)
- Pool eviction: connections idle >5 minutes are dropped (sqlx `idle_timeout` config)
- If `acquire()` fails after timeout fired, pool creates a fresh connection

### Row Limit

**No query rewriting.** Appending `LIMIT 1001` is fragile (breaks subqueries, UNIONs, CTEs).

Instead:
1. **LLM responsibility:** The generation recipe skill (`core-db-verification.md`) instructs the LLM to always include `LIMIT 100` in generated queries. This is a soft limit — good enough for test verification.
2. **Rust-side safety net:** After `fetch_all()`, if `rows.len() > 1000`, truncate to 1000 and set `"truncated": true`. No query manipulation needed.

```rust
let mut rows = sqlx::query(query).fetch_all(&mut *conn).await?;
let truncated = rows.len() > 1000;
if truncated {
    rows.truncate(1000);
}
// return QueryResult { rows, row_count: rows.len(), truncated }
```

### Returns
```json
{
  "rows": [
    {"id": 1, "title": "Buy groceries", "completed": false}
  ],
  "row_count": 1,
  "truncated": false
}
```

### Dependencies
```toml
sqlx = { version = "0.8", features = ["runtime-tokio", "any", "postgres", "mysql"] }
dashmap = "6"
sha2 = "0.10"
```

---

## Dependencies to Add to `crates/goose-mcp/Cargo.toml`

```toml
sqlx = { version = "0.8", features = ["runtime-tokio", "any", "postgres", "mysql"] }
dashmap = "6"
sha2 = "0.10"
```

Existing deps already cover: `reqwest`, `regex`, `serde_json`, `tree-sitter-*`, `ignore`, `once_cell`, `tokio`.

---

## Done Criteria

- `cargo build --release` produces working binary
- `goose --version` runs
- Integration test: recipe using all 5 tools completes
- Read outside project root rejected (path_guard unit tests)
- Symlink escaping project root rejected (path_guard unit tests)
- Write outside `.dokimi/` rejected (path_guard unit tests)
- Read-only transaction rejects writes at DB level (db integration test)
- Keyword validator rejects DML including CTE attacks (db unit tests)
- Server-side statement timeout kills long queries (db integration test)
- Row count >1000 truncated with `truncated: true` (db unit tests)
- Secrets redacted from file content in `=`, `:`, and URL formats (redact unit tests)
- DSN never appears in LLM conversation — read from env var only
- DSN never logged or stored as raw string — pool keyed by hash

---

## Test Plan

| Module | Test | Type |
|--------|------|------|
| **redact.rs** | | |
| | `POSTGRES_PASSWORD=hunter2` -> `POSTGRES_PASSWORD=****` | Unit |
| | `postgres://user:pass@host` -> `postgres://user:****@host` | Unit |
| | `password: hunter2` (YAML colon format) -> `password: ****` | Unit |
| | `"api_key": "sk-abc"` (JSON format) -> `"api_key": "****"` | Unit |
| | Clean string passes through unchanged | Unit |
| **path_guard.rs — reads** | | |
| | Read `src/main.go` (relative, inside project) succeeds | Unit |
| | Read `../outside/file.txt` rejected (traversal escape) | Unit |
| | Read `/etc/passwd` rejected (absolute outside project root) | Unit |
| | Read `/project/root/src/file.go` succeeds (absolute inside root) | Unit |
| | Symlink inside project pointing outside root is rejected | Unit |
| | Read of directory (not file) rejected | Unit |
| **path_guard.rs — writes** | | |
| | Write to `.dokimi/tests/foo.yaml` succeeds | Unit |
| | Write to `.dokimi/setup.md` succeeds | Unit |
| | Write to `.dokimi/learnings.md` succeeds | Unit |
| | Write to `main.go` returns error | Unit |
| | Write to `.dokimi/../main.go` returns error (traversal) | Unit |
| | Write to `.dokimi/cache/foo` returns error (not in allowed prefix) | Unit |
| | Symlink from `.dokimi/tests/link` pointing outside `.dokimi/` is rejected | Unit |
| **db.rs — keyword validator** | | |
| | `SELECT * FROM todos` passes | Unit |
| | `WITH cte AS (SELECT ...) SELECT ...` passes (clean CTE) | Unit |
| | `WITH ins AS (INSERT INTO ...) SELECT ...` rejected (CTE DML attack) | Unit |
| | `INSERT INTO todos ...` rejected | Unit |
| | `DELETE FROM todos` rejected | Unit |
| | `SELECT * FROM updated_at_table` passes (no false positive) | Unit |
| **db.rs — read-only transaction** | | |
| | `INSERT` inside read-only transaction fails at DB level | Integration |
| | `SELECT` inside read-only transaction succeeds | Integration |
| **db.rs — timeout & limits** | | |
| | Server-side statement timeout kills `pg_sleep(60)` within ~10s | Integration |
| | Result with >1000 rows returns 1000 + `truncated: true` | Unit |
| **db.rs — pool safety** | | |
| | Pool key is SHA-256 hash, not raw DSN | Unit |
| | `DOKIMI_DB_DSN` not set returns clear error | Unit |
| **http_request** | | |
| | Default Content-Type: application/json when body present | Unit |
| | Explicit Content-Type overrides default | Unit |
| | Timeout after 30s | Unit |
| **Integration** | | |
| | Recipe with all 5 tools completes against sample project | Integration |

---

## Review Changelog

### Rev 3 (security hardening)

| # | Severity | Change |
|---|----------|--------|
| 1 | P0 | `dokimi_read_file` now enforces project-root confinement — `validate_read_path()` canonicalizes and rejects symlink escapes, `..` traversal, and absolute paths outside root. `.gooseignore` is advisory layer on top, not the boundary |
| 2 | P0 | DB read-only enforcement restructured as 3-layer defense: (1) read-only transaction (primary, DB-enforced), (2) keyword scan (secondary, fast pre-flight), (3) server-side statement timeout. Keyword scan alone was insufficient against stored procedures and edge SQL |
| 3 | P1 | Server-side `statement_timeout` (PostgreSQL) / `max_execution_time` (MySQL) replaces client-only `tokio::timeout`. Ensures query is actually cancelled on the server, connection stays healthy |
| 4 | P1 | Pool keyed by `SHA-256(dsn)` instead of raw DSN. Raw DSN never logged or stored as string. Added `sha2` dependency. Pool idle timeout for eviction |
| 5 | P1 | Row limit no longer rewrites SQL. LLM instructed to include LIMIT via skill file. Rust truncates to 1000 rows post-fetch as safety net |

### Rev 2

| # | Severity | Change |
|---|----------|--------|
| 1 | Critical | Added `.dokimi/learnings.md` to `ALLOWED_WRITE_PREFIXES` |
| 2 | Critical | `validate_query_keywords` scans full query body for DML keywords — defeats CTE DML attacks |
| 3 | Important | Added query timeout + row limit with `truncated` flag |
| 4 | Important | DSN removed from tool params — read from `DOKIMI_DB_DSN` env var |
| 5 | Minor | `analysis_type` param superseded by CodeAnalyzer's `focus`/`follow_depth`/`max_depth` |
| 6 | Minor | Default `Content-Type: application/json` when body present on `http_request` |
| 7 | Minor | Added test cases for CTE DML, timeouts, learnings.md, symlinks, YAML/JSON redaction |

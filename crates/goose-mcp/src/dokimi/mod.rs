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
use sqlx::AnyPool;

use crate::developer::analyze::{types::AnalyzeParams, CodeAnalyzer};

// ── Shared error helpers (used by submodules via `super::`) ──

pub(super) fn error(msg: impl Into<String>) -> ErrorData {
    ErrorData::new(ErrorCode::INVALID_PARAMS, msg.into(), None)
}

pub(super) fn internal_error(msg: impl Into<String>) -> ErrorData {
    ErrorData::new(ErrorCode::INTERNAL_ERROR, msg.into(), None)
}

/// Log the full error for diagnostics, return a generic message to the client.
/// The client (MCP wire) only sees `msg`; the full `err` goes to server-side
/// tracing only. DB driver errors may include host/user/db names — this is
/// acceptable for operator diagnostics but must never reach the MCP response.
pub(super) fn sanitize_err(msg: &str, err: impl std::fmt::Display) -> ErrorData {
    tracing::error!("{}: {}", msg, err);
    internal_error(msg)
}

fn text_success(text: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![Content::text(text.into())])
}

fn json_success(value: &impl serde::Serialize) -> Result<CallToolResult, ErrorData> {
    let json = serde_json::to_string(value).map_err(|e| sanitize_err("Serialization failed", e))?;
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

/// Validate a raw path string as a project root.
/// Canonicalizes FIRST, then rejects root/malformed paths. This prevents
/// bypasses like `/tmp/..` which resolves to `/` after canonicalization.
pub(super) fn validate_project_root(raw: &str) -> Result<ValidatedProjectRoot, ErrorData> {
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(error("agent-working-dir must be absolute"));
    }
    if !path.is_dir() {
        return Err(error(
            "agent-working-dir does not exist or is not a directory",
        ));
    }

    let canonical = path
        .canonicalize()
        .map_err(|e| sanitize_err("Cannot resolve agent-working-dir", e))?;
    if canonical.parent().is_none() {
        return Err(error("agent-working-dir must not be filesystem root"));
    }

    Ok(ValidatedProjectRoot(canonical))
}

/// Extract and validate the project root from the MCP request metadata.
fn project_root_from_context(
    context: &RequestContext<RoleServer>,
) -> Result<ValidatedProjectRoot, ErrorData> {
    let raw = context
        .meta
        .0
        .get(WORKING_DIR_HEADER)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| error("Missing agent-working-dir header"))?;

    validate_project_root(raw)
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
pub(super) fn validate_url(
    url: &str,
    allowed_hosts: &Arc<HashSet<String>>,
) -> Result<reqwest::Url, ErrorData> {
    let parsed = reqwest::Url::parse(url).map_err(|_| error(format!("Invalid URL: {}", url)))?;

    match parsed.scheme() {
        "http" | "https" => {}
        scheme => {
            return Err(error(format!(
                "Unsupported URL scheme: '{}'. Only http/https allowed.",
                scheme
            )))
        }
    }

    let host = parsed.host_str().unwrap_or("");
    if !allowed_hosts.contains(host) {
        return Err(error(format!(
            "Host '{}' not in allowlist. Set DOKIMI_ALLOWED_HTTP_HOSTS to allow it.",
            host
        )));
    }

    Ok(parsed)
}

pub(super) const ALLOWED_HTTP_METHODS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD"];

/// Validate and parse HTTP method against explicit allowlist.
/// Rejects TRACE (reflects auth headers), OPTIONS, CONNECT, and custom methods.
pub(super) fn validate_http_method(method: &str) -> Result<reqwest::Method, ErrorData> {
    let upper = method.to_uppercase();
    if !ALLOWED_HTTP_METHODS.contains(&upper.as_str()) {
        return Err(error(format!(
            "HTTP method '{}' not allowed. Supported: {}",
            method,
            ALLOWED_HTTP_METHODS.join(", ")
        )));
    }
    reqwest::Method::from_bytes(upper.as_bytes())
        .map_err(|_| error(format!("Invalid HTTP method: {}", method)))
}

#[tool_router(router = tool_router)]
impl DokimiServer {
    pub fn new() -> Self {
        let http_client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("Failed to build HTTP client");

        let allowed_http_hosts = {
            let raw = std::env::var("DOKIMI_ALLOWED_HTTP_HOSTS")
                .unwrap_or_else(|_| "localhost,127.0.0.1,::1".to_string());
            Arc::new(
                raw.split(',')
                    .map(|s| s.trim().to_string())
                    .collect::<HashSet<_>>(),
            )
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

        // Validate view_range structurally before reading the file
        if let Some([start, end]) = params.view_range {
            if start == 0 || end == 0 {
                return Err(error("view_range indices must be >= 1 (1-indexed)"));
            }
            if start > end {
                return Err(error(format!(
                    "view_range start ({}) must be <= end ({})",
                    start, end
                )));
            }
        }

        let path = path_guard::validate_read_path(root.path(), &params.path)?;

        let content =
            std::fs::read_to_string(&path).map_err(|e| sanitize_err("Failed to read file", e))?;

        let content = match params.view_range {
            Some([start, end]) => {
                let lines: Vec<&str> = content.lines().collect();
                let start_idx = start - 1;
                if start_idx >= lines.len() {
                    return Err(error(format!(
                        "Start line {} exceeds file length {}",
                        start,
                        lines.len()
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
            "Written {} bytes to {}",
            params.content.len(),
            params.path
        )))
    }

    #[tool(
        name = "dokimi_http_request",
        description = "Make an HTTP request to allowed hosts. Returns JSON with status, headers, body, duration_ms. Redirects are not followed (3xx returned as-is). 30s timeout. Methods: GET, POST, PUT, DELETE, PATCH, HEAD. Set DOKIMI_ALLOWED_HTTP_HOSTS to allow non-localhost hosts."
    )]
    pub async fn dokimi_http_request(
        &self,
        params: Parameters<HttpRequestParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let validated_url = validate_url(&params.url, &self.allowed_http_hosts)?;
        let start = Instant::now();

        let method = validate_http_method(&params.method)?;

        let mut req = self.http_client.request(method, validated_url);

        if let Some(headers) = &params.headers {
            for (k, v) in headers {
                req = req.header(k, v);
            }
        }

        if let Some(body) = &params.body {
            let has_content_type = params
                .headers
                .as_ref()
                .is_some_and(|h| h.keys().any(|k| k.eq_ignore_ascii_case("content-type")));
            if !has_content_type {
                req = req.header("Content-Type", "application/json");
            }
            req = req.body(body.clone());
        }

        let resp = req
            .send()
            .await
            .map_err(|e| sanitize_err("HTTP request failed", e))?;

        let status = resp.status().as_u16();
        let headers: HashMap<String, String> = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("<binary>").to_string()))
            .collect();
        let body = resp
            .text()
            .await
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
                 DB queries are read-only."
                    .to_string(),
            ),
            ..Default::default()
        }
    }
}

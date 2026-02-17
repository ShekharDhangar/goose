use dashmap::DashMap;
use futures::TryStreamExt;
use once_cell::sync::Lazy;
use regex::Regex;
use rmcp::model::ErrorData;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};
use sqlx::{AnyConnection, AnyPool, Column, Row};
use std::sync::{Arc, Once};
use std::time::Duration;

static INSTALL_DRIVERS: Once = Once::new();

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
        let preview: String = upper.chars().take(30).collect();
        return Err(error(format!(
            "Only SELECT queries allowed, got '{}'",
            preview
        )));
    }

    static FORBIDDEN: Lazy<Vec<(Regex, &str)>> = Lazy::new(|| {
        [
            "INSERT", "UPDATE", "DELETE", "DROP", "ALTER", "CREATE", "TRUNCATE", "GRANT", "REVOKE",
            "EXEC",
        ]
        .iter()
        .map(|kw| {
            (
                Regex::new(&format!(r"\b{}\b", kw)).expect("keyword regex"),
                *kw,
            )
        })
        .collect()
    });

    for (pattern, keyword) in FORBIDDEN.iter() {
        if pattern.is_match(&upper) {
            return Err(error(format!("Forbidden keyword '{}' in query", keyword)));
        }
    }

    Ok(())
}

enum DbType {
    Postgres,
    Mysql,
}

fn detect_db_type(dsn: &str) -> Result<DbType, ErrorData> {
    if dsn.starts_with("postgres://") || dsn.starts_with("postgresql://") {
        Ok(DbType::Postgres)
    } else if dsn.starts_with("mysql://") {
        Ok(DbType::Mysql)
    } else {
        Err(error(
            "Unsupported DSN scheme. Expected postgres:// or mysql://",
        ))
    }
}

/// Get or create a connection pool for the given DSN.
/// Note: check-then-create has a benign race window under concurrent misses for the
/// same DSN — two pools may be created briefly, with the second insert overwriting the
/// first. The orphaned pool's connections drain on idle timeout. This is acceptable
/// because DashMap's entry lock cannot be held across the async `.connect().await`.
async fn get_or_create_pool(
    pools: &Arc<DashMap<String, AnyPool>>,
    dsn: &str,
) -> Result<AnyPool, ErrorData> {
    let key = dsn_pool_key(dsn);
    if let Some(existing) = pools.get(&key) {
        return Ok(existing.clone());
    }
    INSTALL_DRIVERS.call_once(sqlx::any::install_default_drivers);
    let pool = AnyPool::connect(dsn)
        .await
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
    sqlx::query(&sql)
        .execute(&mut *conn)
        .await
        .map_err(|e| sanitize_err("Failed to configure query timeout", e))?;
    Ok(())
}

/// Run a single setup SQL statement with sanitized error handling.
async fn run_setup_sql(conn: &mut AnyConnection, sql: &str) -> Result<(), ErrorData> {
    sqlx::query(sql)
        .execute(&mut *conn)
        .await
        .map_err(|e| sanitize_err("Transaction setup failed", e))?;
    Ok(())
}

/// Begin a read-only transaction. DB-specific ordering:
/// - PostgreSQL: BEGIN then SET TRANSACTION READ ONLY (transaction-level)
/// - MySQL: SET SESSION TRANSACTION READ ONLY then BEGIN (session-level, affects next tx)
async fn begin_readonly(conn: &mut AnyConnection, db_type: &DbType) -> Result<(), ErrorData> {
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
/// Transaction lifecycle: explicit ROLLBACK is sent before returning `conn` to the pool.
/// Manual `BEGIN` on a pooled connection does NOT get Transaction RAII rollback-on-drop,
/// so we must clean up ourselves to prevent state leaking across connection reuse.
pub async fn execute_query(
    pools: &Arc<DashMap<String, AnyPool>>,
    dsn: &str,
    query: &str,
) -> Result<QueryResult, ErrorData> {
    validate_query_keywords(query)?;
    let db_type = detect_db_type(dsn)?;

    let pool = get_or_create_pool(pools, dsn).await?;
    let mut conn = pool
        .acquire()
        .await
        .map_err(|e| sanitize_err("DB connection failed", e))?;

    setup_readonly_session(&mut conn, &db_type).await?;
    let result = stream_query_rows(&mut conn, query).await;

    // Always ROLLBACK before returning connection to pool.
    // Manual BEGIN doesn't get Transaction RAII rollback-on-drop;
    // without this, open transactions and session settings (statement_timeout,
    // MySQL READ ONLY) leak into the next reuse of this pooled connection.
    let _ = sqlx::query("ROLLBACK")
        .execute(&mut *conn)
        .await
        .map_err(|e| tracing::warn!("ROLLBACK failed: {}", e));

    let rows = result?;
    let (rows, truncated) = truncate_rows(rows, MAX_ROWS);
    let row_count = rows.len();

    Ok(QueryResult {
        rows,
        row_count,
        truncated,
    })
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
async fn stream_query_rows(conn: &mut AnyConnection, query: &str) -> Result<Vec<Value>, ErrorData> {
    let result = tokio::time::timeout(Duration::from_secs(CLIENT_TIMEOUT_SECS), async {
        let mut rows = Vec::with_capacity(MAX_ROWS.min(128));
        let mut stream = sqlx::query(query).fetch(&mut *conn);
        while let Some(row) = stream.try_next().await? {
            rows.push(row_to_json(&row));
            if rows.len() > MAX_ROWS {
                break;
            }
        }
        Ok::<_, sqlx::Error>(rows)
    })
    .await;

    match result {
        Ok(Ok(rows)) => Ok(rows),
        Ok(Err(e)) => Err(sanitize_err("Query execution failed", e)),
        Err(_) => Err(internal_error(format!(
            "Query timed out after {}s",
            CLIENT_TIMEOUT_SECS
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
        return match v {
            None => Value::Null,
            Some(f) => Number::from_f64(f)
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(f.to_string())),
        };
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
        return v
            .map(|b| {
                let hex: String = b
                    .iter()
                    .take(64)
                    .map(|byte| format!("{:02x}", byte))
                    .collect();
                if b.len() > 64 {
                    Value::String(format!("{}..({} bytes)", hex, b.len()))
                } else {
                    Value::String(hex)
                }
            })
            .unwrap_or(Value::Null);
    }
    // No type probe matched — return marker distinct from SQL NULL
    // (covers UUID, native JSON, date/time variants not coercible through Any driver)
    Value::String("<unsupported type>".to_owned())
}

#[derive(Debug, serde::Serialize)]
pub struct QueryResult {
    pub rows: Vec<Value>,
    pub row_count: usize,
    pub truncated: bool,
}

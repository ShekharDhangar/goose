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
    assert!(
        validate_query_keywords("SELECT created_at, deleted_at FROM todos WHERE id = 1").is_ok()
    );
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
    let result =
        validate_query_keywords("WITH del AS (DELETE FROM users RETURNING *) SELECT * FROM del");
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

#[test]
fn test_alter_rejected() {
    assert!(validate_query_keywords("ALTER TABLE users ADD COLUMN x INT").is_err());
}

#[test]
fn test_create_rejected() {
    assert!(validate_query_keywords("CREATE TABLE evil (id INT)").is_err());
}

#[test]
fn test_revoke_rejected() {
    assert!(validate_query_keywords("REVOKE ALL ON users FROM public").is_err());
}

#[test]
fn test_exec_rejected() {
    assert!(validate_query_keywords("EXEC sp_dangerous").is_err());
}

#[test]
fn test_semicolon_stacking_rejected() {
    let result = validate_query_keywords("SELECT 1; DROP TABLE users");
    assert!(result.is_err());
    assert!(result.unwrap_err().message.contains("DROP"));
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
    let rows: Vec<serde_json::Value> = (0..10).map(|i| serde_json::json!({"id": i})).collect();
    let (result, truncated) = truncate_rows(rows, 1000);
    assert_eq!(result.len(), 10);
    assert!(!truncated);

    // Exact limit — not truncated
    let rows: Vec<serde_json::Value> = (0..1000).map(|i| serde_json::json!({"id": i})).collect();
    let (result, truncated) = truncate_rows(rows, 1000);
    assert_eq!(result.len(), 1000);
    assert!(!truncated);

    // Over limit
    let rows: Vec<serde_json::Value> = (0..1500).map(|i| serde_json::json!({"id": i})).collect();
    let (result, truncated) = truncate_rows(rows, 1000);
    assert_eq!(result.len(), 1000);
    assert!(truncated);
}

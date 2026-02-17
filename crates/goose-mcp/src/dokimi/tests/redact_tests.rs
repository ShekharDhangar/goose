use crate::dokimi::redact::redact_secrets;

// ── Env-style (KEY=VALUE) ──

#[test]
fn test_redact_env_password() {
    assert_eq!(
        redact_secrets("POSTGRES_PASSWORD=hunter2"),
        "POSTGRES_PASSWORD=****"
    );
}

#[test]
fn test_redact_env_api_key() {
    assert_eq!(redact_secrets("API_KEY=sk-ant-abc123"), "API_KEY=****");
}

#[test]
fn test_redact_env_secret() {
    assert_eq!(
        redact_secrets("CLIENT_SECRET=abc123def"),
        "CLIENT_SECRET=****"
    );
}

#[test]
fn test_redact_env_quoted_with_spaces() {
    assert_eq!(
        redact_secrets(r#"PASSWORD="my secret pass""#),
        "PASSWORD=****"
    );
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

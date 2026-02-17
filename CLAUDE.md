# Dokimi — Goose Fork

## Project

Dokimi is a CLI tool that generates and runs integration tests. This is a fork of Block's Goose (Rust AI agent runtime) with custom MCP extensions at `crates/goose-mcp/src/dokimi/`.

- Design doc: `docs/plans/2026-02-17-dokimi-mcp-extension-design.md`
- Implementation plan: `docs/plans/2026-02-17-dokimi-mcp-extension-impl-plan.md`
- Master tasks: `plans/implementation-tasks.md`

## Coding Guidelines

### Clean Code Principles

- **Early return**: Validate inputs at the top. Return errors immediately. No deep nesting.
- **Flat control flow**: Max 2 levels of nesting. Extract helpers or use `?` to flatten.
- **DRY**: If you see the same pattern 3 times, extract it. No copy-paste across files.
- **Less code**: Every line must trace to a requirement. If 200 lines can be 50, rewrite it.
- **Minimal abstractions**: No helpers for one-time operations. No speculative generalization.
- **Surgical changes**: Only touch what the task requires. Don't "improve" adjacent code.

### Rust Specifics

- **Borrow over clone**: Use `&str` over `String`, `&[T]` over `Vec<T>` in function params.
- **`?` operator**: Prefer `?` over `match` chains for error propagation.
- **No `unwrap()` in production**: Only in tests or `Lazy` init with `expect("reason")`.
- **Iterators over loops**: Prefer `.iter().map().filter()` over `for` + `push()`.
- **`Cow<str>`**: Use when ownership is conditional (e.g., regex replace that may not match).
- **`eq_ignore_ascii_case`**: Use instead of `to_lowercase() == "..."` to avoid allocation.

### Error Handling

- Define error helpers once per module tree, not duplicated across files.
- Use `thiserror` for library errors, `anyhow` for binary-only code.
- Return `Result<T, E>` — never `panic!` in production paths.
- Error messages: "what failed" + "why" (actionable, not generic).

### Testing

- Name tests: `test_<thing>_<condition>_<expected>`
- One assertion per test when practical.
- Use `tempdir()` for filesystem tests.
- Integration tests requiring external services (DB, HTTP) are separate from unit tests.

### Karpathy Guidelines

- State assumptions explicitly. If uncertain, ask.
- Simplicity first: minimum code that solves the problem.
- Define verifiable success criteria before starting.
- Don't add features, error handling, or abstractions beyond what was asked.

## Build Commands

```bash
cargo check -p goose-mcp          # type check
cargo test -p goose-mcp            # run tests
cargo clippy -p goose-mcp -- -D warnings  # lint
cargo fmt -p goose-mcp --check     # format check
cargo build --release -p goose-cli # full release build
```

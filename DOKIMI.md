# Dokimi Goose Fork

This is Dokimi's fork of [Block's Goose](https://github.com/block/goose) (Apache-2.0).

Dokimi uses Goose as its AI agent runtime, always invoked as a subprocess (`goose run --recipe`).
The fork lets us add custom MCP extensions, pin a stable version, and control the release cycle.

## Quick Start

```bash
git clone https://github.com/dokimi-ai/goose.git
cd goose
./scripts/dokimi-setup.sh     # installs all prerequisites
source ./bin/activate-hermit   # activates project tools (just, protoc, node)
cargo build --release -p goose-cli
```

## Prerequisites

| Tool | Version | Managed by |
|------|---------|------------|
| Rust | 1.92 | rustup or Hermit |
| Node.js | 22.9+ | Hermit |
| protoc | 31.1 | Hermit |
| just | 1.40+ | Hermit |

**Automated setup:** `./scripts/dokimi-setup.sh` handles all of the above for macOS and Linux.

**Manual setup (macOS):**
```bash
# 1. Xcode CLT (if not installed)
xcode-select --install

# 2. Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup toolchain install 1.92
rustup default 1.92

# 3. Activate Hermit (manages just, protoc, node)
source ./bin/activate-hermit
```

**Manual setup (Linux — Debian/Ubuntu):**
```bash
sudo apt install -y build-essential libxcb1-dev protobuf-compiler libdbus-1-dev pkg-config libssl-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source ./bin/activate-hermit
```

## What We Changed

- Added Dokimi MCP extension in `crates/goose-mcp/src/dokimi/` — 5 scoped tools for test generation and execution
- Added Dokimi CI workflow (`.github/workflows/dokimi-ci.yml`) targeting `dokimi-main`
- Pinned to upstream v1.24.0 as baseline

### Dokimi MCP Extension

5 tools, all registered as a single builtin MCP server:

| Tool | Purpose | Security |
|------|---------|----------|
| `dokimi_read_file` | Read project files with secret redaction | Path confined to project root |
| `dokimi_analyze` | Tree-sitter AST analysis (Go, Python, JS/TS, etc.) | Path confined to project root |
| `dokimi_write_file` | Write test files | Confined to `.dokimi/` directory |
| `dokimi_http_request` | HTTP requests to test endpoints | SSRF-protected via host allowlist |
| `dokimi_db_query` | Read-only SQL queries | DB-enforced read-only transactions |

**Source:** `crates/goose-mcp/src/dokimi/`

| File | Purpose |
|------|---------|
| `mod.rs` | DokimiServer + 5 tool handlers |
| `db.rs` | Read-only DB query execution (3-layer defense) |
| `path_guard.rs` | Path confinement (read/write/analyze) |
| `redact.rs` | Secret redaction (env vars, URLs, auth headers) |
| `tests/` | 60+ unit tests |

## Building

```bash
# Activate Hermit first (provides just, protoc, node)
source ./bin/activate-hermit

# Build the CLI
cargo build --release -p goose-cli

# Run Dokimi tests only
cargo test -p goose-mcp dokimi

# Run all tests
cargo test

# Lint (must pass before PR)
cargo clippy --all-targets -- -D warnings

# Format check
cargo fmt --check
```

## Environment Variables

| Variable | Required | Default | Purpose |
|----------|----------|---------|---------|
| `DOKIMI_ALLOWED_HTTP_HOSTS` | No | `localhost,127.0.0.1,::1` | Comma-separated hosts allowed for HTTP requests |
| `DOKIMI_DB_DSN` | For db_query | — | Database connection string (`postgres://` or `mysql://`) |

## Rust Workspace

Goose is a Rust Cargo workspace. Key crates:

| Crate | Purpose |
|-------|---------|
| `goose` | Core agent library |
| `goose-cli` | CLI binary (`goose run`, `goose session`) |
| `goose-mcp` | Builtin MCP server extensions |
| `goose-server` | HTTP server for desktop UI |

Custom Dokimi extensions live in `crates/goose-mcp/src/dokimi/` and are registered
as builtin MCP extensions via the `BUILTIN_EXTENSIONS` registry in `crates/goose-mcp/src/lib.rs`.

## Installing the Fork

```bash
# From source
cargo install --path crates/goose-cli

# Or via git
cargo install --git https://github.com/dokimi-ai/goose --branch dokimi-main goose-cli
```

## Merging Upstream

1. Add upstream remote: `git remote add upstream https://github.com/block/goose.git`
2. Fetch: `git fetch upstream`
3. Create sync branch: `git checkout -b upstream-sync dokimi-main`
4. Cherry-pick or merge: `git merge upstream/main --no-commit`
5. Resolve conflicts (especially in `crates/goose-mcp/src/lib.rs` extension registry)
6. Run full test suite: `cargo test`
7. Run Dokimi recipe tests: `cd ../dokimi && make test-recipes`
8. If green, commit and tag: `dokimi-vX.Y.Z`
9. PR into `dokimi-main`

## Branch Strategy

- `dokimi-main` — Dokimi's stable branch. All PRs target this.
- `upstream-sync` — Temporary branch for merging upstream changes.
- Tags: `dokimi-v0.1.0`, `dokimi-v0.2.0`, etc.

## Extension Architecture

Dokimi custom extensions are MCP (Model Context Protocol) servers registered as builtins.
Each extension:

1. Implements `rmcp::handler::server::ServerHandler` trait
2. Defines tools via `#[tool]` attribute macros
3. Is registered in `BUILTIN_EXTENSIONS` in `crates/goose-mcp/src/lib.rs`
4. Is activated in Dokimi recipes via extension config

See `crates/goose-mcp/src/dokimi/mod.rs` for the full implementation.

## Version Scheme

Fork versions use the `dokimi-vX.Y.Z` format. The version embedded in the binary
comes from `Cargo.toml` (`workspace.package.version`). Dokimi's Go CLI checks for
the fork via `goose --version` output.

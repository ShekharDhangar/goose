# Dokimi — Design Document

> Date: 2026-02-17
> Status: MVP Design — Final
> Version: 3.0

---

## 1. What We're Building

Dokimi (dokimi — Greek for "proof, test, trial") is a CLI tool that generates and executes real integration tests against a developer's running services. It reads the git diff, understands what changed, starts the project's services, generates targeted tests, makes real HTTP calls, checks real database state, and produces an HTML report — all from a single command.

```
dokimi test
```

No setup wizard. No config files to write. No accounts. No Docker requirement (for Dokimi itself). No separate AI tool to install.

The developer installs one binary, sets an LLM API key, and runs `dokimi test` in their project. Everything else is automatic.

---

## 2. The Problem

### What Exists Today

Developers write tests manually. Unit tests cover individual functions. Integration tests are expensive to write and maintain. Most teams have gaps at service boundaries — the HTTP endpoints, database interactions, and cross-service calls where real bugs live.

When a developer changes a payment retry function, they update the unit test for that function. But they don't test:
- The HTTP handler that calls it
- The background worker that also calls it
- The database state after a retry
- The error response format when it fails
- The interaction with the queue that triggers retries

These are the tests that catch production bugs. They're also the tests nobody writes because they're tedious, slow to set up, and hard to maintain.

### What We Solve

Dokimi eliminates the gap between "code changed" and "code tested at service boundaries." It:

1. **Finds the blast radius** — not just what changed, but what CALLS what changed
2. **Generates real tests** — HTTP calls, DB state checks, auth flows — not mocked stubs
3. **Executes against running services** — your actual app, your actual database
4. **Gets smarter over time** — learns your project's patterns, endpoints, auth, schema
5. **Builds a living project profile** — `.dokimi/setup.md` grows with every run
6. **Saves passing tests automatically** — regression suite builds itself

### The Value

| Without Dokimi | With Dokimi |
|----------------|-------------|
| Write integration tests manually | Generated from code changes |
| Maintain test fixtures and mocks | Tests run against real services |
| Miss blast radius of changes | Automatic call graph analysis |
| Tests rot as code changes | Tests regenerated per change |
| No DB state verification | Real SQL queries before/after |
| Setup docs get stale | Living profile updates itself |
| CI catches bugs late | Catch them before commit |

---

## 3. How Developers Use It

### Installation

```bash
# macOS
brew install dokimi/tap/dokimi

# Linux
curl -fsSL https://dokimi.dev/install.sh | sh

# From source
go install github.com/dokimi-ai/dokimi@latest
```

One binary. Dokimi itself has no dependencies beyond Git and an LLM API key. The developer's project needs its own build tools (Docker, language runtime, etc.) — see the support matrix in Section 10 for details. No database CLI tools are required — Dokimi uses Go database drivers directly.

### First Run

```bash
cd my-project
export ANTHROPIC_API_KEY=sk-ant-...    # or OPENAI_API_KEY, GEMINI_API_KEY, etc.

# Make a code change, then:
dokimi test
```

Output:

```
Dokimi v0.1.0

Analyzing changes...
  3 files changed: api/handlers/todo.go, models/todo.go, db/queries.go
  Changed: CreateTodo(), UpdateTodo(), todoStore.Insert()
  Type: API + Database logic

Detecting project...
  Found: docker-compose.yaml (PostgreSQL, Redis)
  Found: Go project (go.mod)
  Build: go build -o /tmp/app .

Starting services...
  + PostgreSQL on :5432 (healthy)
  + Redis on :6379 (healthy)
  + App on :8080 (healthy, 2.3s)

Generating tests...
  Blast radius: CreateTodo -> handler.HandleCreate -> router
  Blast radius: todoStore.Insert -> CreateTodo, UpdateTodo
  Generated 6 test cases (4 API, 2 DB verification)
  Cost: $0.02 (1,247 input + 892 output tokens)

Executing tests...
  + POST /api/todos creates a todo (312ms)
  + POST /api/todos persists to database (287ms)
  + POST /api/todos with missing title returns 400 (45ms)
  + PUT /api/todos/1 updates title (198ms)
  x PUT /api/todos/999 returns 404 (52ms) -- got 500
  + GET /api/todos returns updated list (89ms)

Results: 5 passed, 1 failed

Stopping services...
  + All services stopped

Report: .dokimi/reports/2026-02-16-143022.html
  -> Opening in browser...

5 passing tests saved to .dokimi/tests/
1 failing test saved as draft
Updated .dokimi/setup.md with discoveries

LLM cost: $0.02 | Cached: 0 hits
```

### Subsequent Runs

Every run makes Dokimi smarter. By run 3 it knows the auth flow. By run 10 it knows the full API surface, DB schema, and service dependencies. Tests get more targeted and valuable over time.

```bash
# After another code change
dokimi test
# Faster: reuses known services, endpoints, auth
# Smarter: uses project profile for targeted tests

# With explicit context (skips questions)
dokimi test --context "Changed retry logic, focus on error handling and timeouts"

# Generate tests only, don't execute
dokimi test --generate-only

# Run saved tests (regression)
dokimi regress

# Run specific saved tests
dokimi regress --filter "auth*"

# Format test spec files
dokimi fmt

# Clean old reports and cache
dokimi cleanup

# Check everything is ready
dokimi doctor
```

### Headless Mode

For CI/CD pipelines, automated workflows, or any non-interactive use:

```bash
# Headless: no browser, no questions, machine-readable output
dokimi test --headless

# With JSON output for CI parsing
dokimi test --headless --output json

# Exit codes: 0 = all pass, 1 = failures, 2 = infra error
dokimi test --headless && echo "Tests passed"

# In a CI pipeline
dokimi test --headless --output json > results.json

# JUnit XML for CI integration (GitHub Actions, Jenkins, etc.)
dokimi test --headless --junit results.xml
```

Headless mode differences:
- No browser opened for report (HTML still generated, path printed to stdout)
- No interactive questions — uses existing profile + `--context` flag only
- No color output when piped (detects TTY)
- JSON output mode returns structured results for machine consumption
- JUnit XML output for CI tool integration
- Non-zero exit code on test failures (CI-friendly)
- Services still started/stopped automatically
- Reports still saved to `.dokimi/reports/`

### What the Developer Sees

**HTML Report** — opened in browser after every run (unless headless):

```
Test Run: 2026-02-16 14:30:22 | 6 cases | 5 passed | 1 failed | 983ms

v POST /api/todos creates a todo                      [PASS 312ms]
  > Request: POST http://localhost:8080/api/todos
  > Body: {"title": "Buy groceries", "completed": false}
  > Response: 201 Created
  > Body: {"id": 1, "title": "Buy groceries", "completed": false}
  > DB Check: SELECT * FROM todos WHERE id = 1
  > DB Result: {title: "Buy groceries", completed: false}

v POST /api/todos with missing title returns 400      [PASS 45ms]
  > ...

x PUT /api/todos/999 returns 404                      [FAIL 52ms]
  > Request: PUT http://localhost:8080/api/todos/999
  > Expected: 404 Not Found
  > Actual: 500 Internal Server Error
  > Server Log: "panic: runtime error: index out of range [999]"
```

All sections collapsed by default. Failures auto-expanded. Pass = green, fail = red. Server logs correlated with each test case by timestamp.

**Blast Radius Graph** — embedded at the top of every report as an interactive Mermaid diagram:

```
┌──────────────────────────────────────────────────┐
│  Blast Radius                                     │
│                                                   │
│  todoStore.Insert ──→ CreateTodo ──→ HandleCreate │
│                  └──→ UpdateTodo ──→ HandleUpdate  │
│                                                   │
│  Changed (3 files)  →  Affected (2 handlers)      │
│  Tests: 6 generated   →  5 passed, 1 failed       │
└──────────────────────────────────────────────────┘
```

Generated from Goose's `dokimi_analyze` call graph data (tree-sitter AST + BFS traversal of caller/callee chains). The LLM traces each changed function through the call graph to find affected HTTP handlers and DB operations. The diagram is rendered as a Mermaid flowchart embedded inline in the self-contained HTML report.

**Cost Summary** — at the bottom of every report:

```
LLM Usage: $0.02 (1,247 input + 892 output tokens, claude-sonnet-4-5-20250929)
Cache: 0 hits, 1 new entry saved
```

Goose tracks token costs per model natively. Dokimi extracts this from the recipe output metadata and includes it in the report and terminal summary.

---

## 4. Architecture

### Two Repos, One Binary

| Repo | Language | Role |
|------|----------|------|
| `dokimi` | Go | CLI, orchestration, reporting, storage, profile |
| `goose` (fork of block/goose) | Rust | AI agent execution engine |

The Goose binary is embedded into the Dokimi binary at build time via `go:embed`. The developer installs one `dokimi` binary (~50MB). On first run, Goose is extracted to `~/.dokimi/bin/goose`. The developer never knows Goose exists.

### Why Two Languages

**Go** is right for the CLI and orchestration layer — fast compilation, single binary distribution, strong stdlib for HTTP/file/JSON, the language our target users (backend developers) already know.

**Goose** (Rust) is right for AI agent execution — it already has 27 built-in tools (shell, code analysis, file ops, memory), connects to 22+ LLM providers, has a recipe system with structured JSON output, retry logic, and permission controls. Building this from scratch would take months. Using Goose gives us all of it on day one.

### What Lives Where

```
DOKIMI (Go)                          GOOSE (Rust fork)
-----------                          -----------------
CLI commands + state machine         Code analysis (dokimi_analyze, tree-sitter AST)
Git diff parser                      File reading (dokimi_read_file, with redaction)
Service Manager (start/stop/health)  File writing (dokimi_write_file, .dokimi/ only)
Go Test Runner (net/http, db/sql)    Execution tools (http_request, db_query)
Goose Test Runner (LLM-driven)      LLM provider connections (22+)
Recipe templates (go:embed)          Recipe engine (Jinja2 templates)
Skill files (go:embed)               Structured JSON output
HTML report generator                Retry with schema validation
LLM response cache                   Custom Dokimi MCP extension
Goose process manager
Smart question generator
Secret sanitizer (.gooseignore + content redaction)
```

### The Responsibility Split

**Dokimi = The Brain + The Hands.** Orchestrates the full flow, manages services, generates reports, stores learnings. Dokimi always handles code analysis orchestration and test generation via Goose. For test execution, Dokimi supports **two configurable runners**:

- **Go runner (default):** Mechanical execution via Go's `net/http` and `database/sql`. Deterministic, zero LLM cost, precise timing. Best for CI and regression.
- **Goose runner:** LLM-driven execution via Goose recipe with `dokimi_http_request` and `dokimi_db_query` tools. The LLM reads each test spec and decides how to execute it, enabling adaptive behavior (e.g., retrying with different params, skipping tests that depend on failed prerequisites). Higher LLM cost, non-deterministic. Best for exploratory testing and complex auth flows.

**Goose = The Eyes + The Mouth.** Always used for code analysis (AST, file reading) and test generation. Optionally used for test execution when `--runner goose` is selected. The developer never interacts with Goose or the LLM directly.

### Command Safety Policy

Goose has **zero shell access**. Writes are restricted to `.dokimi/` only. In **generation mode** (always), Goose uses `dokimi_read_file`, `dokimi_analyze`, and `dokimi_write_file`. In **execution mode** (only when `--runner goose`), Goose additionally uses `dokimi_http_request` and `dokimi_db_query` — both are read-only operations against the developer's running services.

This requires a **custom Dokimi MCP extension** in the Goose fork (`crates/goose-mcp/src/dokimi/`) because Goose's built-in `developer` extension cannot be restricted at the operation level — its `text_editor` tool supports `view`, `write`, `str_replace`, `insert`, and `undo_edit` as a single tool, and `available_tools` filtering only works at the tool name level, not the operation level. So `available_tools: [analyze, text_editor]` would give unrestricted write access to the entire project.

**The solution: Custom Dokimi extension with scoped tools.**

```rust
// crates/goose-mcp/src/dokimi/tools.rs
// Custom MCP extension with scoped access

// --- Analysis & File Tools (used in generation recipe) ---
tools:
  dokimi_read_file(path, view_range?)     // Read file content with secret redaction
  dokimi_analyze(path, analysis_type?)    // tree-sitter AST analysis (inherently read-only)
  dokimi_write_file(path, content)        // Write ONLY to .dokimi/ directory (enforced in Rust)

// --- Execution Tools (used in execution recipe, goose runner only) ---
  dokimi_http_request(method, url, headers?, body?)  // Make HTTP request, return {status, headers, body, duration_ms}
  dokimi_db_query(dsn, query)                         // Read-only SELECT, return {rows, row_count}
```

Write path enforcement in Rust (not prompt instructions):

```rust
fn dokimi_write_file(path: &str, content: &str) -> Result<()> {
    let resolved = canonicalize(path)?;
    let dokimi_dir = project_root.join(".dokimi");

    // HARD GATE: only allow writes under .dokimi/
    if !resolved.starts_with(&dokimi_dir) {
        return Err(error!("Write denied: path '{}' is outside .dokimi/", path));
    }

    // Additional restriction: only allow known subdirectories
    let allowed_prefixes = [".dokimi/tests/", ".dokimi/setup.md"];
    if !allowed_prefixes.iter().any(|p| resolved.starts_with(project_root.join(p))) {
        return Err(error!("Write denied: path '{}' is not in allowed .dokimi/ subdirectory", path));
    }

    fs::write(resolved, content)?;
    Ok(())
}
```

Recipes use this extension instead of `developer`:

```yaml
# Generation recipe (always used)
extensions:
  - type: builtin
    name: dokimi                     # Custom extension — NOT developer
    # Available tools: dokimi_read_file, dokimi_analyze, dokimi_write_file

# Execution recipe (only used with --runner goose)
extensions:
  - type: builtin
    name: dokimi
    # Available tools: dokimi_http_request, dokimi_db_query, dokimi_read_file
```

**Runtime enforcement layers:**
1. **Extension-level:** Recipe uses `dokimi` extension, not `developer`. The `shell`, `text_editor` (unrestricted), `screen_capture`, etc. tools simply don't exist — the LLM cannot call them.
2. **Write-path enforcement:** `dokimi_write_file` rejects writes outside `.dokimi/tests/` and `.dokimi/setup.md` in Rust code, not prompt instructions.
3. **File-level:** Dokimi writes a `.gooseignore` before invoking Goose that blocks credential-bearing files (see Secret Handling).
4. **Content-level:** `dokimi_read_file` strips credential patterns from file content before returning it to the LLM (see Secret Handling).

**What Goose can do (generation recipe — always):** Read code via `dokimi_analyze`. Read sanitized file content via `dokimi_read_file`. Write test specs and profile updates to `.dokimi/` via `dokimi_write_file`.

**What Goose can do (execution recipe — `--runner goose` only):** Make HTTP requests via `dokimi_http_request`. Run read-only SQL queries via `dokimi_db_query`. Read test specs via `dokimi_read_file`.

**What Goose cannot do:** Run commands, write outside `.dokimi/`, edit existing project files, manage processes, capture screen, read raw secrets. These capabilities are not exposed — the LLM cannot invoke them.

### Secret Handling

Secrets can leak to the LLM through multiple paths — not just `.env` files. Docker-compose files, config YAML, and even source code can contain credentials. Goose's default `.gooseignore` only blocks `.env`, `.env.*`, and `secrets.*`. That's insufficient.

**Three-layer defense:**

**Layer 1: File blocking (.gooseignore)**

Dokimi writes a `.gooseignore` before invoking Goose that blocks all known credential-bearing file patterns:

```
# Written by Dokimi before each recipe invocation
**/.env
**/.env.*
**/secrets.*
**/*.key
**/*.pem
**/.ssh/**
**/credentials.*
**/*secret*
**/*password*
```

This prevents Goose from reading these files entirely.

**Layer 2: Content redaction (in custom extension)**

Files that Goose CAN read (docker-compose.yaml, config files, source code) may still contain inline credentials. The custom `dokimi_read_file` tool strips credential patterns before returning content to the LLM:

```go
// Go-side: Dokimi pre-processes files before Goose sees them
// (If using custom extension, redaction happens in Rust; same patterns)
patterns := []string{
    `password[=:]\s*["']?[^"'\s]+`,    // password=xyz
    `api[_-]?key[=:]\s*["']?[^"'\s]+`, // api_key=xyz
    `token[=:]\s*["']?[^"'\s]+`,       // token=xyz
    `secret[=:]\s*["']?[^"'\s]+`,      // secret=xyz
    `://\w+:[^@]+@`,                    // user:pass@host in URLs
}
// Result: "POSTGRES_PASSWORD=****"
// Result: "postgresql://user:****@localhost:5432/db"
```

**Layer 3: Sanitized metadata in recipe parameters**

For environment information the LLM needs (DB type, ports, service URLs), Dokimi extracts only non-secret metadata and passes it as recipe parameters:

```go
sanitized := SanitizeForLLM(envFile)
// Result: "DATABASE_URL=postgresql://<user>:****@localhost:5432/<db>"
// Result: "REDIS_URL=redis://localhost:6379"
recipe.SetParam("env_metadata", sanitized)
```

**Credential resolution for test execution (Go-side only):**

Credentials needed at runtime (DB connections for test assertions, auth tokens for HTTP calls) are resolved by Dokimi's Go code with explicit precedence:

```
1. Environment variables          ($DATABASE_URL)
2. .env file in project root      (.env → DATABASE_URL=...)
3. docker-compose.yaml            (services.db.environment)
4. docker-compose.override.yaml   (if exists, overrides compose)
5. Config files by convention     (config.yaml, config.json, settings.py)
```

On ambiguity (e.g., multiple DB URLs found), Dokimi asks the developer once and saves the answer to `.dokimi/config.yaml`. In headless mode, the first match wins.

These credentials are never passed to the LLM — they're used directly by Go's `database/sql` and `net/http`.

### Goose Output Parsing Contract

Goose recipes use the `response.json_schema` field to enforce structured output. Goose validates the output via its `recipe__final_output` tool (`goose/crates/goose/src/agents/final_output_tool.rs`) — the agent calls this tool as its last action, passing a JSON object validated against the schema.

**How Dokimi extracts the result:**

```
goose run --recipe recipe.yaml --output-format json --quiet --no-session
```

Goose writes to stdout. The JSON envelope contains:

```json
{
  "messages": [...],     // full conversation history (array of messages)
  "metadata": {...}      // token usage, timing
}
```

The structured result lives in the **last assistant message** that contains a tool call to `recipe__final_output`. The validated JSON is in the tool call's arguments. Dokimi extracts it by:

1. Parse stdout as JSON
2. Walk `messages` array in reverse
3. Find the message with a tool call named `recipe__final_output`
4. Extract the tool call arguments — this is the schema-validated JSON
5. Parse it into Dokimi's Go structs (`internal/goose/schema.go`)

If Goose exits non-zero, or stdout is not valid JSON, or no `recipe__final_output` call is found, Dokimi treats it as a Goose failure and retries (up to 2 retries with backoff).

**Schema definition** for the analysis recipe is maintained as a Go struct in `internal/goose/schema.go` and serialized to JSON schema at recipe build time. This ensures the Go parser and the Goose schema always agree.

### Service Manager

Service lifecycle is handled entirely by Go code — Goose never starts, stops, or manages processes. The Service Manager operates in 7 stages:

#### Stage 1: Discover

Build a service catalog from compose files + known manifests. On first run, Goose's analysis recipe detects the configuration and writes it to `setup.md`. On subsequent runs, the profile is loaded and Goose re-analyzes — fresh results naturally replace the profile content.

Each service in the catalog has an explicit contract:

```
Service {
    Name          string         // "api", "db", "redis"
    Type          string         // "app", "database", "cache", "queue"
    StartMethod   string         // "compose", "binary", "script"
    StartCmd      string         // "/tmp/dokimi-app" or ""
    BuildCmd      string         // "go build -o /tmp/dokimi-app ./cmd/server"
    ComposeFile   string         // "docker-compose.yaml"
    WorkDir       string         // project root
    DependsOn     []string       // ["db", "redis"]
    BootCritical  bool           // true = always start, even if no test needs it directly
    HealthProbe   HealthProbe    // how to check if healthy
    Ports         []int          // [8080]
    EnvFile       string         // ".env"
    RestartBudget int            // max 2 restarts per run
}

HealthProbe {
    Type     string         // "http", "tcp", "command"
    Target   string         // "http://localhost:8080/", "localhost:5432", "pg_isready"
    Interval time.Duration  // 1s
    Timeout  time.Duration  // 30s
    Retries  int            // 30
}
```

#### Stage 2: Plan

Build a dependency DAG from the service catalog. Determine which services are needed for this test scope (changed code → affected endpoints → required services).

```
Example DAG:
  db ──────┐
           ├──→ api
  redis ───┘

Start order: db, redis (parallel) → api (after both healthy)
Stop order:  api → db, redis (parallel)
```

Services are started based on two rules:
- **Boot-critical services** (`BootCritical: true`) are always started — the app won't boot without them. Databases and caches the app connects to on startup are boot-critical, even if no specific test targets them.
- **Test-scoped services** are started only if a test case needs them (e.g., a separate microservice called by one endpoint).

On first run, all compose services are assumed boot-critical. The profile refines this as Dokimi learns which services are actually needed for startup vs. specific endpoints.

#### Stage 3: Start

Start services in topological order. Each service follows its registered start method:

| StartMethod | What Go Code Does |
|-------------|-------------------|
| `compose` | `exec.Command("docker", "compose", "-f", file, "up", "-d", service)` + attach log stream (see below) |
| `binary` | Build with `BuildCmd`, then spawn `StartCmd` with stdout/stderr piped to log buffer |
| `script` | `exec.Command("sh", "-c", cmd)` with stdout/stderr piped to log buffer |

**Compose log collection:**

`docker compose up -d` runs containers detached — no stdout piping. Dokimi attaches a log stream after startup:

```go
// After compose up -d, attach log streaming per container
for _, svc := range composeServices {
    cmd := exec.Command("docker", "compose", "-f", file,
        "logs", "--follow", "--timestamps", "--no-color", svc.Name)
    cmd.Stdout = m.logBuffer.WriterFor(svc.Name) // tagged by service name
    cmd.Start()
    m.logProcesses = append(m.logProcesses, cmd)
}
```

The `logBuffer` stores lines tagged with `(service_name, timestamp, line)`. During report generation (Phase 6), server logs are correlated with each test case by matching the test's time window against log timestamps. Each compose service maps to a container name via `docker compose ps --format json`.

App binaries are always built in production mode:
- Go: `go build -o /tmp/dokimi-app ./cmd/server` (never `go run`, never `air`)
- Node: `node server.js` (never `nodemon`, never `npx ts-node`)
- Python: `python -m uvicorn app:app --host 0.0.0.0` (never `--reload`)

#### Stage 4: Health Check

Wait for each service's health probe to succeed before proceeding:

```go
func (m *Manager) waitHealthy(ctx context.Context, svc *Service) error {
    probe := svc.HealthProbe
    deadline := time.After(probe.Timeout)

    for {
        select {
        case <-deadline:
            logs := m.logBuffer.Last(20)
            return fmt.Errorf("service %s: health check timeout after %s\nRecent logs:\n%s",
                svc.Name, probe.Timeout, logs)
        case <-time.After(probe.Interval):
            switch probe.Type {
            case "http":
                if httpGet(probe.Target) == nil { return nil }
            case "tcp":
                if tcpDial(probe.Target) == nil { return nil }
            case "command":
                if exec.Command("sh", "-c", probe.Target).Run() == nil { return nil }
            }
        }
    }
}
```

Service state transitions: `pending → starting → healthy` or `pending → starting → failed`.

#### Stage 5: Monitor

During test execution, the Service Manager runs heartbeat probes between test cases:

```go
for _, testCase := range testCases {
    // Health check before each test
    if dead := m.findDead(); dead != nil {
        if err := m.recover(ctx, dead); err != nil {
            // Recovery failed — stop testing
            results = append(results, errorResult(testCase, dead))
            break
        }
    }

    // Execute test via Go test runner
    result := runner.Execute(ctx, testCase, m.serviceURLs())
    results = append(results, result)
}
```

Process death is detected two ways:
- **Process exit:** Go spawned the process, so `cmd.Wait()` returns immediately on crash.
- **Probe failure:** HTTP/TCP probe fails between test cases.

#### Stage 6: Recover

On service failure:

1. **Identify** — which service died (process handle + probe failure + log correlation)
2. **Check budget** — has this service exceeded its restart budget (default: 2 per run)?
3. **Restart** — restart that specific service using its registered start method
4. **Wait** — health check the restarted service
5. **Cascade** — if the dead service has dependents, restart those too (in topo order)
6. **Mark, don't re-run** — the interrupted test case is marked `status: error` with the crash details. It is NOT re-run, because the service crash may have left partial state (half-written DB rows, leaked resources). The next test case runs fresh. Re-running after recovery risks false failures from dirty state.

```go
func (m *Manager) recover(ctx context.Context, dead *Service) error {
    if dead.Restarts >= dead.RestartBudget {
        return fmt.Errorf("service %s: restart budget exhausted (%d/%d)",
            dead.Name, dead.Restarts, dead.RestartBudget)
    }

    dead.Restarts++

    if err := m.startOne(ctx, dead); err != nil {
        return fmt.Errorf("service %s: restart failed: %w", dead.Name, err)
    }
    if err := m.waitHealthy(ctx, dead); err != nil {
        return fmt.Errorf("service %s: unhealthy after restart: %w", dead.Name, err)
    }

    // Restart dependents
    for _, dep := range m.dependentsOf(dead) {
        if err := m.recover(ctx, dep); err != nil {
            return err
        }
    }

    return nil
}
```

#### Stage 7: Stop + Escalate

**Stop:** Deterministic teardown in reverse topological order. Only services Dokimi started are stopped. If Dokimi didn't start a compose service (it was already running), Dokimi doesn't stop it.

**Escalate:** If recovery is exhausted (restart budget spent, service won't come back), the run ends with exit code 2 (infrastructure error) and a clear root-cause report:

```
Error: Service "api" crashed during test execution and could not restart.

Root cause: Process exited with signal: SIGSEGV
Restart attempts: 2/2 (budget exhausted)

Recent logs:
  [14:30:22.001] Starting server on :8080
  [14:30:22.450] Connected to database
  [14:30:23.112] panic: runtime error: invalid memory address or nil pointer dereference
  [14:30:23.112] goroutine 1 [running]:
  [14:30:23.113] main.(*Server).handleRequest(...)

Tests completed: 3/6 (2 passed, 1 failed before crash)
Report: .dokimi/reports/2026-02-16-143022.html
```

### Skill & Recipe Architecture

Recipes are thin orchestration (YAML). Skills are deep knowledge (Markdown). Dokimi's Go state machine decides which skills to load for each recipe based on the detected stack and what's needed.

```
recipes/                          # Thin YAML — wire skills + parameters
└── test-generate.yaml            #   analyze + read + write → test specs (the ONLY recipe)

skills/                           # Deep Markdown — domain knowledge
├── core-testing-strategy.md      # What makes a good test, assertion patterns
├── core-change-analysis.md       # How to read diffs, find blast radius
├── core-http-testing.md          # HTTP test structure, auth flows, error checks
├── core-db-verification.md       # SELECT-only checks, before/after comparison
├── core-safety-rules.md          # Command allowlist, what's never allowed
├── stack-go.md                   # Go: build commands, project patterns, AST hints
├── stack-node.md                 # Node: npm scripts, Express patterns
└── stack-python.md               # Python: uvicorn, FastAPI patterns
```

**Core skills** are always loaded. **Stack skills** are loaded based on detected language. **DB verification** is loaded only if a database was detected. This keeps the LLM context focused — a Python project never sees Go-specific instructions.

Skills are encrypted at build time (AES-256-GCM), embedded via `go:embed`, decrypted at runtime, and injected into recipe templates via Jinja2 parameter substitution.

---

## 5. What Happens Behind the Scenes

When the developer runs `dokimi test`, here's the full flow:

### Phase 1: Analyze (Dokimi, pure Go)

```
1. Parse git diff
   - Extract changed files, functions, methods
   - Classify change type: API, DB, logic, config
   - Pure string parsing, no AI needed

2. Load project profile (.dokimi/setup.md)
   - Known services, endpoints, DB tables, auth patterns
   - Empty on first run, grows with every run

3. Load learnings (.dokimi/learnings.md)
   - Test patterns that worked before
   - Known error formats, auth flows, edge cases

4. Check LLM cache
   - Same code + same context = reuse cached response
   - Keyed on hash(diff + profile + prompt)

5. Build change context
   - Combine: diff + profile + learnings + --context flag
   - If no context provided AND profile is thin: ask smart questions
   - Questions are generated from the diff, not generic
   - "This change affects payment retry. What should happen on 3rd failure?"
   - In headless mode: skip questions, use what we have
```

### Phase 2: Discover & Generate (Goose via recipe)

Dokimi writes a recipe YAML to a temp file and invokes Goose as a subprocess:

```bash
~/.dokimi/bin/goose run \
  --recipe /tmp/dokimi-abc123.yaml \
  --output-format json \
  --quiet \
  --no-session
```

The recipe tells Goose:

```yaml
title: "Dokimi: Analyze & Generate"
extensions:
  - type: builtin
    name: dokimi                    # Custom extension — NOT developer
                                    # Tools: dokimi_read_file, dokimi_analyze, dokimi_write_file

instructions: |
  {{ core_testing_strategy }}
  {{ core_change_analysis }}
  {{ core_safety_rules }}
  {{ stack_skill }}

  ## Change Context
  {{ change_context }}

  ## Project Profile
  {{ project_profile }}

  ## Rules
  - You have NO shell access.
  - You can read code with `dokimi_analyze` and `dokimi_read_file`.
  - You can write test specs to `.dokimi/tests/` with `dokimi_write_file`.
  - Do NOT include passwords, API keys, or tokens in any output or file.

  ## Sanitized Environment Metadata
  {{ env_metadata }}

  ## Tasks
  1. Use `dokimi_analyze` to find callers of changed functions (blast radius)
  2. Use `dokimi_read_file` to read docker-compose.yaml, go.mod, package.json, source code
  3. If OpenAPI/Swagger spec exists (openapi.yaml, swagger.json, or served at /docs), read it for full API surface
  4. Detect: services, ports, DB type, auth patterns
  5. Generate test cases that cover changed code paths
  6. Include DB state verification for data-changing endpoints
  7. Include auth flows if JWT/session auth detected
  8. Write each test case as YAML to `.dokimi/tests/<name>.yaml` using `dokimi_write_file`
  9. Update `.dokimi/setup.md` with newly discovered project info using `dokimi_write_file`

prompt: "Analyze the changes, generate tests, and write them to .dokimi/tests/."

response:
  json_schema:
    type: object
    properties:
      service_config:
        type: object
        properties:
          compose_file: { type: string }
          compose_services: { type: array, items: { type: object } }
          app: { type: object }
          db: { type: object }
      discoveries:
        type: object
        properties:
          endpoints: { type: array }
          auth: { type: object }
          db_tables: { type: array }
      test_cases:
        type: array
        items:
          type: object
          properties:
            name: { type: string }
            file: { type: string }
            priority: { type: string }
            steps: { type: array }
      files_written:
        type: array
        items: { type: string }
```

What Goose does:
- Calls `dokimi_analyze` on the project directory — gets AST, call graphs, function signatures
- Calls `dokimi_read_file` to read docker-compose.yaml, go.mod, package.json, source files (content is auto-redacted for secrets)
- Receives sanitized environment metadata from Dokimi (never reads .env directly — blocked by .gooseignore)
- Sends everything to the LLM (Anthropic/OpenAI/whatever the dev configured)
- LLM generates service config, discoveries, and test cases
- Writes test spec YAML files to `.dokimi/tests/` via `dokimi_write_file` (path-restricted to `.dokimi/` in Rust)
- Updates `.dokimi/setup.md` with new discoveries via `dokimi_write_file`
- Returns structured JSON summary (validated against schema)

Goose never runs commands, never reads secret files, and can only write inside `.dokimi/`.

### Phase 3: Prepare + Start Services (Dokimi, pure Go)

```
6. Parse Goose's JSON output + validate written files
   - Extract recipe__final_output from last assistant message (see Output Parsing Contract)
   - Parse into Go structs: service_config + discoveries + files_written
   - Validate test spec YAML files that Goose wrote to .dokimi/tests/
   - Validate setup.md written by Goose (credentials redacted, no secrets)
   - Retry on malformed output or missing files

7. Service Manager: Start
   - Build service catalog from profile (or fresh detection from step 6)
   - Resolve dependency graph (DB before app, compose before build)
   - Start in topo order: compose services → build app → spawn app
   - Health check each service (http/tcp probe with retry + backoff)
   - All processes owned by Go — stdout/stderr piped to log buffer
   - On failure: clear error with root cause + recent logs, exit 2
   (See "Service Manager" section in Architecture for full detail)
```

### Phase 4: Execute Tests (Configurable Runner)

Dokimi supports two test execution runners, selectable via `--runner go` (default) or `--runner goose`:

#### Option A: Go Runner (default) — `--runner go`

No LLM involved. Test execution is mechanical — Go code makes HTTP calls and runs SQL queries based on the structured test specs generated in Phase 2.

```go
// internal/runner/go_runner.go
type GoRunner struct {
    httpClient *http.Client
    dbPool     *sql.DB       // nil if no DB configured
    services   map[string]string  // name → base URL
}

func (r *GoRunner) Execute(ctx context.Context, tc TestCase) TestResult {
    result := TestResult{Name: tc.Name, StartedAt: observe.Now()}
    vars := map[string]string{}   // extracted variables (tokens, IDs, etc.)

    for _, step := range tc.Steps {
        stepResult := r.executeStep(ctx, step, vars)
        result.Steps = append(result.Steps, stepResult)

        // Extract variables for later steps (e.g., auth token, created ID)
        for k, v := range stepResult.Extractions {
            vars[k] = v
        }

        if stepResult.Status == "failed" || stepResult.Status == "error" {
            result.Status = stepResult.Status
            result.Error = stepResult.Error
            break
        }
    }

    if result.Status == "" {
        result.Status = "passed"
    }
    result.Duration = observe.Now().Sub(result.StartedAt)
    return result
}
```

Each test case is a sequence of typed steps:

```go
// internal/runner/types.go
type TestCase struct {
    Name     string   `json:"name"`
    Priority string   `json:"priority"`   // "high", "medium", "low"
    Steps    []Step   `json:"steps"`
}

type Step struct {
    Type       string            `json:"type"`       // "http_request", "db_query", "extract", "assert", "wait"
    Method     string            `json:"method"`     // GET, POST, PUT, DELETE (http_request only)
    URL        string            `json:"url"`        // "/api/todos" (resolved against service base URL)
    Headers    map[string]string `json:"headers"`    // {"Authorization": "Bearer {{auth_token}}"}
    Body       string            `json:"body"`       // JSON string with {{variable}} substitution
    Query      string            `json:"query"`      // SQL SELECT (db_query only)
    Extract    map[string]string `json:"extract"`    // {"auth_token": "$.token", "todo_id": "$.id"}
    Assertions []Assertion       `json:"assertions"` // what to check
}

type Assertion struct {
    Type     string `json:"type"`     // "status", "json_path", "header", "row_count", "row_value"
    Path     string `json:"path"`     // JSONPath expression or header name
    Expected string `json:"expected"` // expected value (supports {{variable}} substitution)
    Operator string `json:"operator"` // "eq", "contains", "gt", "lt", "exists", "not_exists"
}
```

Example test case (generated by Goose in Phase 2, executed by Go runner here):

```json
{
  "name": "POST /api/todos creates a todo and persists it",
  "priority": "high",
  "steps": [
    {
      "type": "http_request",
      "method": "POST",
      "url": "/api/todos",
      "headers": {"Content-Type": "application/json"},
      "body": "{\"title\": \"Buy groceries\", \"completed\": false}",
      "extract": {"todo_id": "$.id"},
      "assertions": [
        {"type": "status", "expected": "201", "operator": "eq"},
        {"type": "json_path", "path": "$.title", "expected": "Buy groceries", "operator": "eq"}
      ]
    },
    {
      "type": "db_query",
      "query": "SELECT title, completed FROM todos WHERE id = {{todo_id}}",
      "assertions": [
        {"type": "row_count", "expected": "1", "operator": "eq"},
        {"type": "row_value", "path": "title", "expected": "Buy groceries", "operator": "eq"},
        {"type": "row_value", "path": "completed", "expected": "false", "operator": "eq"}
      ]
    }
  ]
}
```

Step execution by type:

| Step Type | What Go Does |
|-----------|-------------|
| `http_request` | `http.NewRequest()` → send → read response → check assertions |
| `db_query` | `db.QueryContext()` with read-only SELECT → scan rows → check assertions |
| `extract` | JSONPath extraction from last response → store in variables map |
| `assert` | Standalone assertion on a variable or computed value |
| `wait` | `time.Sleep()` — for eventual consistency (e.g., async workers) |

**Why use the Go runner?**
- **Deterministic** — same spec + same state = same result, every time
- **Zero LLM cost** — no API calls during execution
- **Precise timing** — Go measures each request to the millisecond
- **Type-safe assertions** — Go code, not string matching
- **DB connection pooling** — one pool, not spawning per query
- **Best for CI** — fast, cheap, reproducible

#### Option B: Goose Runner — `--runner goose`

LLM-driven execution via a Goose execution recipe. Goose reads the test spec YAMLs and uses `dokimi_http_request` and `dokimi_db_query` tools to execute tests. The LLM interprets each test case and decides how to call the tools.

```go
// internal/runner/goose_runner.go
type GooseRunner struct {
    gooseManager *goose.Manager
    services     map[string]string  // name → base URL
}

func (r *GooseRunner) Execute(ctx context.Context, specs []string) ([]TestResult, error) {
    recipe := goose.Recipe{
        Name: "test-execute",
        Extensions: []goose.Extension{{Type: "builtin", Name: "dokimi"}},
        Params: map[string]string{
            "test_specs":  strings.Join(specs, "\n---\n"),
            "services":    marshalServices(r.services),
        },
    }

    output, err := r.gooseManager.Run(ctx, recipe)
    if err != nil {
        return nil, fmt.Errorf("goose execution: %w", err)
    }

    return parseExecutionResults(output)
}
```

The execution recipe gives Goose the test specs and service URLs. Goose uses:
- `dokimi_http_request(method, url, headers?, body?)` — makes HTTP requests, returns `{status, headers, body, duration_ms}`
- `dokimi_db_query(dsn, query)` — runs read-only SELECT queries, returns `{rows, row_count}`
- `dokimi_read_file(path)` — reads test spec files for context

**Why use the Goose runner?**
- **Adaptive** — LLM can adjust requests based on responses (e.g., handle redirects, parse error messages, try alternative auth flows)
- **Complex flows** — better at multi-step auth, dynamic IDs, conditional logic
- **Exploratory** — can discover additional issues beyond what the test spec covers
- **Natural debugging** — LLM explains WHY a test failed, not just THAT it failed

**Trade-offs:**
- Higher LLM cost (each test run calls the API)
- Non-deterministic (same test may execute slightly differently)
- Slower (LLM inference latency per step)

#### Runner Interface

Both runners implement the same interface:

```go
// internal/runner/runner.go
type Runner interface {
    Execute(ctx context.Context, specs []TestSpec) ([]TestResult, error)
}

func NewRunner(cfg *config.Config, services map[string]string, db *sql.DB) Runner {
    switch cfg.Runner {
    case "goose":
        return NewGooseRunner(services)
    default: // "go"
        return NewGoRunner(services, db)
    }
}
```

#### When to Use Which

| Scenario | Recommended Runner | Why |
|----------|-------------------|-----|
| CI/CD pipeline | Go (default) | Deterministic, zero LLM cost, fast |
| `dokimi regress` | Go (default) | Re-running saved tests mechanically |
| First run on a new project | Goose | Better at handling unknowns, auth discovery |
| Complex auth flows | Goose | LLM adapts to redirects, token refresh, MFA |
| Debugging failures | Goose | LLM explains failure context |
| Cost-sensitive | Go | Zero LLM cost during execution |

Between test cases, the Service Manager runs health checks (see Stage 5: Monitor).

### Phase 5: Stop Services + Report (Dokimi, pure Go)

```
10. Service Manager: Stop
    - Deterministic teardown in reverse topo order
    - Kill only processes Dokimi started
    - docker compose down (if compose was used)
    - Final log flush from ring buffer
```

### Phase 6: Report & Learn (Dokimi, pure Go)

```
11. Parse execution results

12. Generate HTML report
   - Collapsible tree: Test Run > Test Case > Steps
   - All sections collapsed by default
   - Failures auto-expanded
   - Pass = green, fail = red
   - Each case shows: request, expected, actual, DB state, server logs
   - Server logs correlated by timestamp window
   - Self-contained HTML (inline CSS/JS, no external deps)

13. Finalize test specs
    - Goose already wrote test specs to .dokimi/tests/ in Phase 2
    - Passing tests: keep as-is (already saved)
    - Failing tests: move to .dokimi/tests/drafts/ and mark as draft
    - "5 passing tests saved to .dokimi/tests/"

14. Validate project profile (.dokimi/setup.md)
    - Goose already wrote updated setup.md in Phase 2
    - Go validates: credentials redacted, no secrets

15. Append learnings (.dokimi/learnings.md)
    - Go appends structured summary: pass/fail counts, patterns observed
    - "CRUD tests work well for this project"
    - "Auth requires JWT from POST /api/auth/login"
    - "Error responses use {error: string, code: string} format"
    - Next run, Goose reads this file as context for better test generation

16. Update LLM cache
    - Cache this response for future identical changes

17. Open report in browser (unless --headless)

18. Print summary to terminal
```

---

## 6. Test Lifecycle

### Who Writes Tests?

The LLM (via Goose) writes test specifications. In Phase 2, Goose analyzes the codebase using `dokimi_analyze` (tree-sitter AST) and `dokimi_read_file` (file reading with secret redaction), then generates test cases and writes them as YAML files to `.dokimi/tests/` using `dokimi_write_file`. The LLM decides WHAT to test based on the code changes, blast radius, and project profile.

Each test case is a sequence of typed steps — HTTP requests, DB queries, extractions, assertions. These are written as YAML spec files, not executable code. Go validates the written files after Goose completes.

### Who Executes Tests?

Configurable. Two runners, one interface:

**Go runner (default, `--runner go`):** Executes test specs mechanically. The `internal/runner/GoRunner` takes each `TestCase`, iterates through its `Steps`, and executes them using Go's standard library:
- HTTP steps → `net/http.Client`
- DB steps → `database/sql` with read-only SELECT queries
- Extractions → JSONPath evaluation on response bodies
- Assertions → typed comparison (status codes, JSON values, row counts)
- No LLM involved. Deterministic. Zero cost.

**Goose runner (`--runner goose`):** Executes test specs via LLM. Goose reads the test spec YAMLs and uses `dokimi_http_request` and `dokimi_db_query` tools to make requests and check results:
- HTTP steps → `dokimi_http_request` tool (Rust, returns structured response)
- DB steps → `dokimi_db_query` tool (Rust, read-only SELECT)
- LLM interprets responses, adapts to unexpected results
- Non-deterministic. LLM cost per execution.

### Who Generates Reports?

Go generates reports from execution results. The `internal/report/` package takes the array of `TestResult` objects and renders:
- **HTML report** — self-contained file with inline CSS/JS, collapsible sections, pass/fail coloring, server log correlation
- **JUnit XML** — for CI integration (GitHub Actions, Jenkins, etc.)
- **JSON** — machine-readable results for `--output json`
- **Terminal summary** — colored text output

No LLM is involved in report generation.

### The Flow

```
Developer runs `dokimi test [--runner go|goose]`
         |
         v
   Phase 1: Go parses git diff, loads profile + learnings
         |
         v
   Phase 2: Goose (LLM) analyzes code, writes test spec YAMLs to .dokimi/tests/
         |                                    ^
         |                                    |
         |                              ALWAYS uses LLM
         v
   Phase 3: Go starts services (Service Manager)
         |
         v
   Phase 4: Execute tests
         |--- --runner go (default): Go executes mechanically (net/http + database/sql)
         |--- --runner goose:        Goose executes via LLM (dokimi_http_request + dokimi_db_query)
         |
         v
   Phase 5: Go stops services
         |
         v
   Phase 6: Go generates HTML report, saves passing tests, updates profile
```

---

## 7. LLM Involvement Map

The LLM is always involved in Phase 2 (code analysis + test generation). Phase 4 (execution) is **configurable** — the Go runner uses no LLM; the Goose runner uses the LLM.

| Phase | LLM? | What Happens |
|-------|------|-------------|
| Phase 1: Analyze | **No** | Git diff parsing, profile loading, cache check — pure string/file ops |
| Phase 2: Discover & Generate | **Yes** | Goose recipe: AST analysis → test spec generation |
| Phase 3: Start Services | **No** | `exec.Command()`, health probes, dependency DAG resolution |
| Phase 4: Execute Tests | **Configurable** | `--runner go` (default): no LLM. `--runner goose`: LLM executes via tools |
| Phase 5: Stop Services | **No** | Process kill, docker compose down, log flush |
| Phase 6: Report & Learn | **No** | HTML templating, YAML writing, Markdown appends |

### Where the LLM Adds Intelligence

1. **Blast radius analysis** — Given a git diff, which code paths are affected? The LLM uses tree-sitter AST to trace call graphs from changed functions to HTTP handlers and DB operations.

2. **Test case design** — Given affected endpoints, what scenarios should be tested? The LLM applies testing knowledge: happy path, validation errors, auth edge cases, DB state verification.

3. **Project discovery** — On first/early runs, the LLM reads project files (docker-compose, go.mod, package.json, source code) to discover services, ports, DB type, auth patterns.

4. **Smart questions** — When the profile is thin and the change is ambiguous, the LLM generates context-specific questions: "This changes payment retry. What should happen on the 3rd failure?"

5. **Adaptive execution** (Goose runner only) — LLM reads test specs and executes them via `dokimi_http_request` and `dokimi_db_query` tools. Can adapt to unexpected responses, retry with different parameters, and explain failures in context.

### Where the LLM is Optional

- **Test execution** — The Go runner handles this deterministically for free. The Goose runner adds intelligence at the cost of LLM API calls. Developer chooses based on use case.

### Where the LLM is Never Needed

- **Service management** — `exec.Command()` + health probes are deterministic
- **Report rendering** — Go templates produce consistent HTML
- **File I/O** — Profile reading/writing, cache management, YAML serialization

---

## 8. setup.md vs learnings.md

Two storage mechanisms serve different purposes:

### .dokimi/setup.md — Project Knowledge

A Markdown file describing what the project IS. Think of it as auto-generated project documentation.

**Contains:**
- Tech stack (Go, Python, Node + framework)
- Services and how to start them (compose, binary, script)
- Endpoints (method, path, auth requirement)
- Database type, tables, columns
- Auth pattern (JWT, session, API key)
- Service dependencies (API depends on DB and Redis)
- Error response format

**Updated:** Every run. New discoveries are added, existing entries confirmed.

**Readable:** Human-readable Markdown. Designed to be committed to git. Can serve as project documentation for new team members.

**Source:** Goose writes it via `dokimi_write_file` in Phase 2. Go validates the output.

### .dokimi/learnings.md — Test Execution History

A Markdown file storing what HAPPENED during test runs. Think of it as institutional memory about what testing strategies work. Written by Goose, read by Goose — no custom Go code needed for storage.

**Contains:**
- Test patterns that produced passing results ("CRUD tests work for this project's REST API")
- Auth flows that were successfully exercised ("JWT from POST /api/auth/login")
- Error patterns observed ("DELETE endpoints use soft delete with deleted_at column")
- Edge cases that caught bugs ("missing title returns 400, not 500")
- Failed test patterns to avoid regenerating ("testing /health is always useless")

**Updated:** After every test run (Phase 6). Go appends a structured summary (pass/fail counts, patterns observed) to the file. The next run, Goose reads the full file as context.

**Readable:** Human-readable Markdown, like setup.md. Can be committed to git or added to `.gitignore` — developer's choice.

**Source:** Test execution results (Phase 4) feed into learnings. Go writes the raw results; the LLM uses them as context on the next run.

### How They Work Together

```
Run 1:
  setup.md: "Found PostgreSQL on :5432, Go app on :8080"
  learnings.md: "CRUD test on /api/todos passed. Auth not detected yet."

Run 3:
  setup.md: + "Auth: JWT via POST /api/auth/login, Bearer header"
  learnings.md: + "Auth-aware tests pass. Login → token → authorized request works."

Run 10:
  setup.md: "15 endpoints, 8 DB tables, JWT auth, 3 services"
  learnings.md: "90% of generated tests pass. Error format: {error, code}.
                 Soft deletes on todos table. Pagination via ?page=&limit=."
```

The LLM receives both as context in Phase 2: setup.md tells it what the project looks like; learnings.md tells it what testing approaches work.

---

## 9. The Learning Loop

Dokimi gets smarter with every run because it accumulates knowledge about the project.

### Run 1: Knows Nothing

- Discovers: 3 services from docker-compose, 3 endpoints from code
- Generates: basic CRUD tests
- Profile: minimal (services, start method, a few endpoints)

### Run 3: Knows the Basics

- Discovers: auth flow (JWT via POST /api/auth/login), 3 more endpoints
- Generates: auth-aware tests, tests that log in first
- Profile: services, 6 endpoints, auth method, DB connection

### Run 10: Deep Understanding

- Knows: full API surface, all DB tables with columns, error response format
- Generates: edge cases, validation tests, error handling tests
- Profile: comprehensive — could serve as project documentation

### Run 20: Expert

- Reuses proven test patterns from history
- Focuses narrowly on blast radius (doesn't re-test unchanged code)
- Generates highly targeted tests in seconds
- Profile: complete reference document for the project

### What Gets Saved

```
.dokimi/
+-- config.yaml                # LLM provider, model, runner (auto-created)
+-- setup.md                   # living project profile
+-- learnings.md               # test execution history + patterns
+-- tests/
|   +-- todo-crud.yaml         # saved passing tests
|   +-- todo-validation.yaml
|   +-- auth-flow.yaml
+-- reports/
|   +-- 2026-02-16-143022.html
|   +-- 2026-02-17-091545.html
+-- cache/
    +-- <hash>.json            # cached LLM responses
```

### setup.md After 3 Runs

```markdown
# Project Profile

> Auto-generated by Dokimi | Last updated: 2026-02-16 14:30 | Runs: 3

## Services

- **app** (api): http://localhost:8080 [go binary] *(run 1)*
- **PostgreSQL** (database): localhost:5432 [postgres:16] *(run 1)*
- **Redis** (cache): localhost:6379 [redis:7] *(run 1)*

## Start Method

docker compose up -d && go build -o /tmp/app . && /tmp/app

## Endpoints

| Method | Path | Auth | Discovered | Last Confirmed |
|--------|------|------|------------|----------------|
| POST | /api/todos | no | run 1 (Feb 14) | run 3 (Feb 16) |
| GET | /api/todos | no | run 1 (Feb 14) | run 3 (Feb 16) |
| PUT | /api/todos/{id} | no | run 1 (Feb 14) | run 3 (Feb 16) |
| DELETE | /api/todos/{id} | yes | run 2 (Feb 15) | run 3 (Feb 16) |
| POST | /api/auth/login | no | run 2 (Feb 15) | run 3 (Feb 16) |
| GET | /api/users/me | yes | run 3 (Feb 16) | run 3 (Feb 16) |

## Authentication

- Method: JWT
- Login: POST /api/auth/login (email + password)
- Header: Authorization: Bearer <token>

## Database

- Type: PostgreSQL
- Connection: postgresql://myuser:****@localhost:5432/myapp *(credentials in docker-compose.yaml)*

### Tables

- **todos**: id serial, title text, completed bool, user_id int, created_at timestamptz
- **users**: id serial, email text, password_hash text, created_at timestamptz

## Patterns Learned

- Error responses: {"error": "message", "code": "ERROR_CODE"}
- Soft deletes: todos has deleted_at column
- Pagination: ?page=1&limit=20 on list endpoints
```

---

## 10. Tech Stack

### Dokimi (Go)

| Component | Technology |
|-----------|-----------|
| Language | Go 1.22+ |
| CLI | Cobra |
| Test Runner | Go runner (default): net/http + database/sql; Goose runner: LLM via custom tools |
| DB drivers | pgx (PostgreSQL), go-sql-driver (MySQL) |
| Learnings | Markdown file (.dokimi/learnings.md) |
| Config | YAML (gopkg.in/yaml.v3) |
| IDs | ULID (github.com/oklog/ulid/v2) |
| HTML reports | Go html/template with embedded CSS/JS |
| Test specs | YAML files in .dokimi/tests/ |
| Profile | Markdown file (.dokimi/setup.md) |
| LLM cache | Filesystem (JSON files keyed by content hash) |
| Logging | slog (structured JSON) |
| Build | Make + GoReleaser |
| Module | github.com/dokimi-ai/dokimi |

### Goose (Rust fork)

| Component | Technology |
|-----------|-----------|
| Upstream | github.com/block/goose (Apache-2.0) |
| Fork | github.com/dokimi-ai/goose, branch: dokimi-main |
| Tools | 27 built-in; Dokimi uses custom `dokimi` extension: `dokimi_read_file`, `dokimi_analyze`, `dokimi_write_file` (generation) + `dokimi_http_request`, `dokimi_db_query` (execution) |
| Code analysis | tree-sitter (multi-language AST parsing) |
| LLM providers | 22+ (Anthropic, OpenAI, Google, Ollama, Bedrock, etc.) |
| Recipes | YAML workflows with Jinja2 templates |
| Output | Structured JSON with schema validation |
| Retry | Built-in retry with shell-based success checks |
| Extensions | MCP (Model Context Protocol) |
| Custom tools | `crates/goose-mcp/src/dokimi/` — `dokimi_read_file` (secret redaction), `dokimi_analyze` (tree-sitter), `dokimi_write_file` (path-restricted), `dokimi_http_request` (HTTP calls), `dokimi_db_query` (read-only SQL) |

### Supported Stacks

| Stack | Build & Start | DB State Checks | Code Analysis | Requirements |
|-------|--------------|----------------|---------------|-------------|
| Go + PostgreSQL | `go build && ./app` | `database/sql` + pgx driver | tree-sitter AST | Go, Docker |
| Go + MySQL | `go build && ./app` | `database/sql` + mysql driver | tree-sitter AST | Go, Docker |
| Node/Express + PostgreSQL | `node server.js` | `database/sql` + pgx driver | tree-sitter AST | Node.js, Docker |
| Python/FastAPI + PostgreSQL | `uvicorn app:app` | `database/sql` + pgx driver | tree-sitter AST | Python, Docker |

DB state checks use Go's `database/sql` — Dokimi connects directly using the connection string from docker-compose or .env. No `psql` or `mysql` CLI required.

Other stacks (Ruby, Java, PHP, etc.) get best-effort support via pattern-based code analysis and docker-compose service detection.

**Runtime dependencies on developer's machine:**
- **Always required:** Git, an LLM API key
- **For service management:** Docker (if project uses docker-compose)
- **For the project itself:** whatever the project needs (Go, Node, Python, etc.)

`dokimi doctor` checks for all required tools and reports what's missing.

---

## 11. How We Ship

### Build Pipeline

```
goose repo (Rust):
  cargo build --release
  -> produces: goose binary (~30MB)
  -> published as GitHub release artifact
  -> tagged: dokimi-v0.1.0, dokimi-v0.2.0, etc.

dokimi repo (Go):
  1. Download goose binary from latest dokimi-tagged release
  2. go:embed the goose binary
  3. Encrypt recipe/skill files (AES-256-GCM)
  4. go:embed encrypted recipes and skills
  5. GoReleaser builds for: darwin/amd64, darwin/arm64, linux/amd64, linux/arm64
  -> produces: dokimi binary (~50MB)
  -> published to: Homebrew tap, GitHub releases, install script
```

### First Run Extraction

```go
// On first run or version change:
// 1. Extract goose binary from embedded data
// 2. Write to ~/.dokimi/bin/goose
// 3. chmod +x
// 4. Extract encrypted recipes to temp dir
// 5. Decrypt recipes in memory at runtime
```

### Version Management

- Goose fork pinned to stable tags (dokimi-v0.1.0)
- Upstream merges controlled and tested
- Dokimi versions independently (v0.1.0, v0.2.0, etc.)
- Goose version bumps are internal — developer never sees them

---

## 12. Commands

### Primary Commands

| Command | What It Does |
|---------|-------------|
| `dokimi test` | Full flow: diff -> analyze -> generate -> execute -> report -> learn |
| `dokimi regress` | Re-run saved tests from .dokimi/tests/ |
| `dokimi doctor` | Check: LLM API key set, project has git, services reachable |
| `dokimi cleanup` | Prune old reports, cache, runs per retention config |
| `dokimi fmt` | Format test spec YAML files (canonical style) |

### Flags

```
dokimi test [flags]
  --runner go|goose   Execution runner (default: go). "go" = mechanical, zero LLM cost.
                      "goose" = LLM-driven, adaptive, higher cost.
  --context "..."     Provide change context (skips questions)
  --generate-only     Generate tests but don't execute
  --headless          No browser, no questions, CI-friendly
  --output json|text  Output format (default: text)
  --junit FILE        Write JUnit XML report
  --filter "pattern"  Only run matching test cases
  --verbose           Detailed logging
  --model provider:model   Override LLM (e.g., openai:gpt-4o)
```

### Exit Codes

| Code | Meaning |
|------|---------|
| 0 | All tests passed |
| 1 | One or more tests failed |
| 2 | Infrastructure error (service won't start, LLM unreachable) |

### Headless Mode Behavior

When `--headless` is set:
- No browser opened (report path printed to stdout)
- No interactive questions (uses profile + `--context` only)
- No color when output is piped (TTY detection)
- Clean JSON output with `--output json`
- JUnit XML with `--junit path.xml`
- Non-zero exit on failures
- Services still auto-started and stopped
- Reports still saved to `.dokimi/reports/`

Typical CI usage:

```yaml
# GitHub Actions
- name: Run Dokimi tests
  env:
    ANTHROPIC_API_KEY: ${{ secrets.ANTHROPIC_API_KEY }}
  run: |
    dokimi test --headless --junit results.xml

- name: Upload test results
  uses: actions/upload-artifact@v4
  with:
    name: dokimi-results
    path: |
      results.xml
      .dokimi/reports/*.html
```

---

## 13. Design Principles

**Zero friction.** No setup wizard, no config to write, no accounts. Install, set API key, run. Everything else is automatic.

**Ask once, remember forever.** When Dokimi can't figure something out (rare), it asks the developer once and saves the answer to `.dokimi/setup.md`. Never asks the same thing twice.

**Real tests, real services.** No mocks, no stubs, no simulated responses. Real HTTP calls to real endpoints. Real SQL queries against real databases. Real service logs captured and correlated.

**Accumulate knowledge.** The project profile grows with every run — new discoveries are added, existing entries confirmed. The LLM reads setup.md + learnings.md as context, so tests get better over time.

**No secrets in profile.** The project profile (`.dokimi/setup.md`) is designed to be committed to git. Passwords, API keys, and tokens are never written to the profile. DB connection strings are stored with credentials redacted (`postgresql://user:****@localhost:5432/db`). Actual credentials are resolved at runtime from the source where Dokimi found them (docker-compose.yaml, .env files) — never persisted.

**Production mode always.** Services are started in production mode: `go build` then run binary (not `air`), `node server.js` (not `nodemon`), `uvicorn` without `--reload`. Tests should match production behavior.

**Smart, not chatty.** Questions are generated from diff analysis, not generic. "This change affects payment retry. What should happen on the 3rd failure?" — not "What does your application do?"

**Developer never sees Goose.** Goose is an implementation detail. No Goose logs in output, no Goose errors surfaced raw, no Goose commands for the developer to learn. If Goose crashes, Dokimi handles it and retries.

**Go, Node, Python first.** Full support with tree-sitter AST analysis and DB state checks. Other stacks get best-effort pattern matching.

---

## 14. Timeline

**Team:** 1 engineer | **Duration:** 8 weeks | **Start:** Week of Feb 23, 2026

### Week 1: Foundation

| Day | Deliverable |
|-----|-------------|
| 1-2 | Go project scaffold: module, Makefile, CI lint/test, directory structure |
| 3 | Cobra CLI skeleton (`dokimi test`, `dokimi doctor`, `dokimi regress`, `dokimi fmt`, `dokimi cleanup`) |
| 4-5 | Config system (`.dokimi/config.yaml` loader, defaults, validation) + `dokimi doctor` implementation |

**Exit criteria:** `dokimi doctor` runs, detects git/API key/Docker. `dokimi test` prints "not implemented" and exits clean. CI passes.

### Week 2: Goose Fork + Custom Extension

| Day | Deliverable |
|-----|-------------|
| 1-2 | Fork block/goose, create `dokimi-main` branch. Implement `dokimi_read_file` tool in `crates/goose-mcp/src/dokimi/` with secret redaction |
| 3 | Implement `dokimi_analyze` tool (tree-sitter AST: function list, call graph, file tree) |
| 4 | Implement `dokimi_write_file` tool with Rust path enforcement (`.dokimi/` only). Implement `dokimi_http_request` tool (method, url, headers, body → structured response) |
| 5 | Implement `dokimi_db_query` tool (read-only SELECT, returns rows + row_count). Register `dokimi` extension. Integration test: recipe with all 5 tools |

**Exit criteria:** `goose run --recipe test.yaml` using `dokimi` extension can read files (redacted), analyze AST, write to `.dokimi/tests/`, make HTTP requests, and run read-only SQL queries. Writes outside `.dokimi/` are rejected.

### Week 3: Git Diff + Service Manager

| Day | Deliverable |
|-----|-------------|
| 1 | Git diff parser: extract changed files, functions, methods from `git diff HEAD~1` |
| 2-3 | Service Manager stages 1-4: discover (compose parsing), plan (dependency DAG), start (topo order), health check (http/tcp probes) |
| 4 | Service Manager stages 5-7: monitor (heartbeat between tests), recover (restart with budget), stop (reverse topo + escalation) |
| 5 | Compose log collection: `docker compose logs --follow --timestamps` per container, tagged ring buffer |

**Exit criteria:** `dokimi test` on a Go+PostgreSQL project starts compose services, health-checks them, and stops them cleanly. Crash recovery works with restart budget.

### Week 4: Recipe System + Goose Integration

| Day | Deliverable |
|-----|-------------|
| 1 | Recipe template: `test-generate.yaml` with Jinja2 params for skills, context, profile |
| 2 | Skill files: `core-testing-strategy.md`, `core-change-analysis.md`, `core-http-testing.md`, `core-db-verification.md`, `core-safety-rules.md`, `stack-go.md` |
| 3 | Recipe encryption (AES-256-GCM) + `go:embed` + runtime extraction to temp dir |
| 4 | Goose process manager: subprocess spawn, stdout capture, output parsing (extract `recipe__final_output`), retry with backoff |
| 5 | `.gooseignore` writer (Layer 1 secret defense) + sanitized env metadata extraction (Layer 3) |

**Exit criteria:** `dokimi test` analyzes a Go project via Goose recipe, generates test spec YAMLs in `.dokimi/tests/`, and prints discovered services/endpoints. OpenAPI spec auto-read if present. Secrets not leaked.

### Week 5: Dual Test Runners + Assertions

| Day | Deliverable |
|-----|-------------|
| 1-2 | Go runner (`internal/runner/go_runner.go`): `GoRunner.Execute()` with step types — `http_request`, `extract`, `assert`, `wait` + DB query steps via `database/sql` + pgx driver |
| 3 | Goose runner (`internal/runner/goose_runner.go`): execution recipe template, Goose process invocation with `dokimi_http_request` + `dokimi_db_query` tools, result parsing |
| 4 | Runner interface + factory (`NewRunner()`), `--runner` CLI flag, config support. Variable substitution (`{{auth_token}}`), JSONPath extraction, operator evaluation |
| 5 | End-to-end integration test with both runners. Verify: Go runner produces deterministic results, Goose runner produces LLM-driven results, both output same `TestResult` format |

**Exit criteria:** `dokimi test` (Go runner, default) and `dokimi test --runner goose` (Goose runner) both produce test results on a Go+PostgreSQL project. Variable chaining works in both modes (login → token → authorized request → DB verify).

### Week 6: Reports + Learning Loop

| Day | Deliverable |
|-----|-------------|
| 1-2 | HTML report generator: collapsible tree, pass/fail coloring, request/response detail, server log correlation by timestamp, inline CSS/JS (self-contained) |
| 3 | Blast radius Mermaid diagram in report (from `dokimi_analyze` call graph data). Cost summary at bottom (from Goose output metadata) |
| 4 | Profile system: Go validates setup.md written by Goose (credentials redacted, no secrets) |
| 5 | Learnings: Go appends execution summary to `.dokimi/learnings.md`. LLM cache (filesystem, keyed on diff+context+prompt hash) |

**Exit criteria:** `dokimi test` produces an HTML report (opens in browser), saves passing tests to `.dokimi/tests/`, moves failing tests to `drafts/`, validates `setup.md`, appends to `learnings.md`. Second run uses profile + learnings for better tests.

### Week 7: Polish + Remaining Commands

| Day | Deliverable |
|-----|-------------|
| 1 | `dokimi regress` — re-execute saved tests from `.dokimi/tests/`, `--filter` support |
| 2 | `dokimi fmt` — canonical YAML formatting. `dokimi cleanup` — prune old reports and cache |
| 3 | Headless mode: `--headless`, `--output json`, `--junit results.xml`, TTY detection, exit codes |
| 4 | Smart question generator (diff-based, not generic): "This changes payment retry. What should happen on 3rd failure?" |
| 5 | Goose binary embedding: `go:embed` Goose binary, first-run extraction to `~/.dokimi/bin/goose` |

**Exit criteria:** All 5 CLI commands work. `dokimi test --headless --junit results.xml` produces machine-readable output. `dokimi regress --filter "auth*"` re-runs saved tests.

### Week 8: Build Pipeline + Dogfooding

| Day | Deliverable |
|-----|-------------|
| 1-2 | GoReleaser config: darwin/amd64, darwin/arm64, linux/amd64, linux/arm64. Homebrew tap. Install script |
| 3-4 | Dogfood: run Dokimi against 2-3 real open-source projects (Go, Node, Python). Fix failures. Tune recipes/skills based on real output quality |
| 5 | Stack skills for Node (`stack-node.md`) and Python (`stack-python.md`). Final README |

**Exit criteria:** `brew install dokimi/tap/dokimi` works. `dokimi test` runs successfully on at least 2 real-world projects with useful test output. Release v0.1.0 tagged.

### Milestone Summary

| Milestone | Week | What Works |
|-----------|------|-----------|
| **M1: Skeleton** | 1 | CLI runs, doctor checks environment |
| **M2: Goose Extension** | 2 | Custom MCP tools work: read (redacted), analyze (AST), write (restricted), http_request, db_query |
| **M3: Services** | 3 | Docker services start, health-check, recover, stop |
| **M4: Generation** | 4 | `dokimi test` generates real test specs from code changes via LLM |
| **M5: Execution** | 5 | Full flow works end-to-end with both runners: Go (default) + Goose (--runner goose) |
| **M6: Reports** | 6 | HTML report with blast radius viz, learning loop accumulates knowledge |
| **M7: Complete** | 7 | All commands, headless/CI mode |
| **M8: Ship** | 8 | Homebrew install, dogfooded on real projects, v0.1.0 released |

### Critical Path

```
Week 1 (CLI) → Week 2 (Goose fork) → Week 4 (Recipe integration) → Week 5 (Test runner)
                                    ↗
              Week 3 (Service Mgr) ─┘
```

Weeks 1-5 are sequential on the critical path. Weeks 6-8 have some flexibility — report generation and polish can shift if earlier weeks slip. The highest-risk items are Week 2 (Goose fork — unfamiliar Rust codebase) and Week 4 (recipe quality — LLM output depends on skill/prompt engineering).

### Buffer

The 8-week plan has ~3 days of slack built in (Day 5 of weeks 3, 6, 7 are lighter). If Goose fork work takes longer than expected, cut `dokimi fmt` and `dokimi cleanup` from MVP — they're nice-to-have commands that don't affect the core `dokimi test` flow.

---

## 15. What We're NOT Building (MVP)

| Not in MVP | Why |
|------------|-----|
| Cloud backend | Local-only for MVP. No accounts, no dashboard, no team features. |
| Sync/upload | No sending results anywhere. Everything stays on dev machine. |
| CI-as-a-service | Headless mode runs in YOUR CI. We don't host CI. |
| Test editor UI | Tests are YAML files. Edit with any text editor. |
| Multi-repo support | One project at a time. Run in the project directory. |
| Custom test frameworks | Dokimi generates and runs its own tests. Not pytest/jest/go test. |
| Parallel test execution | Sequential for MVP. Parallel is a later optimization. |
| Watch mode | Run `dokimi test` manually. No file watcher daemon. |

---

## 16. Risk & Mitigation

| Risk | Mitigation |
|------|-----------|
| LLM generates bad tests | Structured JSON schema validation. Tests start as drafts on failure. Developer reviews in report. |
| LLM is expensive | Cache responses keyed on (diff + context + prompt hash). Same change = free. |
| LLM is unreachable | Graceful error: "LLM unreachable, try again or check API key." Cached tests still runnable via `regress`. |
| Goose crashes | Dokimi catches crash, retries with backoff. Recipe retry config handles transient failures. |
| Services won't start | Go Service Manager gives clear root-cause: build failure, port conflict, health check timeout — with recent logs. `dokimi doctor` to diagnose. |
| DB not accessible | Fall back to HTTP-only tests. Profile notes "DB not connected." |
| Wrong services detected | Ask-once model: developer corrects, saved to profile. |
| Tests are flaky | Go runner retries flaky HTTP calls (configurable). Flaky tests flagged in report, not auto-saved. |
| Goose runner is expensive | Go runner is default. Goose runner only used when `--runner goose` is explicitly set. Cost shown in report. |
| Goose runner is non-deterministic | Expected trade-off for adaptive execution. Go runner available for reproducible CI runs. |
| Large codebases slow | `analyze` tool has caching. Diff-focused means we only look at changed code + callers. |
| LLM runs dangerous commands | Goose uses custom `dokimi` MCP extension (not `developer`). Generation recipe: 3 tools (`dokimi_read_file`, `dokimi_analyze`, `dokimi_write_file`). Execution recipe (Goose runner only): adds `dokimi_http_request` + `dokimi_db_query` (read-only). Zero shell access in both modes. Go runner uses no LLM at all. |
| Service dies mid-test | Go Service Manager detects via process exit + probe failure. Restarts with budget (max 2). Cascades to dependents. Escalates to exit 2 if unrecoverable. Interrupted test marked `error`, not re-run (avoids dirty state). |
| Secrets leak to LLM | Three-layer defense: (1) `.gooseignore` blocks `.env`, `*.key`, `*.pem`, `credentials.*`; (2) `dokimi_read_file` strips credential patterns from content before LLM sees it; (3) sanitized metadata in recipe params (ports and types only, never secrets). |
| Secrets leak to profile | Credentials redacted before writing to setup.md. Resolved at runtime from source files. Profile safe to commit to git. |
| Profile gets stale | Goose rewrites setup.md each run with fresh analysis. New discoveries added, old entries naturally replaced as the LLM re-observes the project. |

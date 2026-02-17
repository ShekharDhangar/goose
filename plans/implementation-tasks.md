# Dokimi MVP — Implementation Tasks

> Source of truth: `docs/plans/2026-02-17-dokimi-mcp-extension-design.md` (rev 3), `docs/plans/2026-02-17-dokimi-mcp-extension-impl-plan.md`
> Generated: 2026-02-17 | Revised: 2026-02-17
> Status legend: `[ ]` pending | `[~]` in progress | `[x]` done | `[-]` cut

---

## Phase 0: Cleanup [DONE]

### What exists and is reusable
- `cmd/dokimi/main.go` — Entry point with ldflags, slog init, session ID
- `internal/cli/root.go` — 5 commands registered
- `internal/cli/flags.go` — GlobalFlags struct
- `internal/cli/doctor.go` — Checks git/docker/API key
- `internal/cli/messages.go` — MsgNotImplemented
- `internal/config/*` — Config, loader, validator, defaults, tests (with `runner` field)
- `internal/observe/*` — ULID, context propagation, slog handler, wide events
- `examples/sample-api/` — TODO API for dogfooding
- `Makefile`, `.goreleaser.yaml`, `.editorconfig`, `.gitignore`

### 0.1 Remove old staged files from git
- [x] `git rm --cached` all AD-status files (49 old task specs, 4 PRDs, old plans)

### 0.2 Fix CLI stubs to match design doc flags
- [x] `test.go`: `--runner`, `--generate-only`, `--headless`, `--junit`, `--filter`, `--context`
- [x] `regress.go`: `--filter`, `--runner`
- [x] `cleanup.go`: `--dry-run` only

### 0.3 Remove dead code
- [x] `internal/llm/` removed (LLM calls go through Goose subprocess)

### 0.4 Create new package directories
- [x] `internal/runner/`, `internal/service/`, `internal/diff/`, `internal/secret/`, `internal/cache/`, `internal/question/`

---

## Week 1: Foundation [DONE]

### 1.1 Project scaffold
- [x] Go module, Makefile, directory structure
- [x] `.goreleaser.yaml` for cross-platform builds
- [x] `.editorconfig`, `.gitignore`

### 1.2 Cobra CLI skeleton
- [x] Root command with global flags (`--output`, `--verbose`, `--model`)
- [x] 5 subcommands registered: test, regress, doctor, cleanup, fmt
- [x] Stubs updated to match design doc flags

### 1.3 Config system
- [x] `.dokimi/config.yaml` loader with YAML
- [x] Defaults: anthropic/claude-sonnet-4-5, runner=go, 30-day reports, 14-day cache
- [x] Validation: provider, model, runner, retention
- [x] `FindProjectRoot()` walks up to find `.dokimi/`
- [x] Tests for all of the above

### 1.4 Doctor command
- [x] Check git, docker, LLM API key
- [ ] Add check: Goose binary exists (after Goose fork is built)

### 1.5 Observe package
- [x] `observe.NewID()` — ULID generation
- [x] `observe.Now()` — UTC timestamps
- [x] Context propagation (session_id, run_id, execution_id, request_id)
- [x] Structured JSON logger with trace ID injection
- [x] Wide event middleware

---

## Week 2: Goose Fork + Custom Extension (RUST — separate repo)

> These tasks happen in the Goose fork repo, not this Go repo.
> This Go repo needs a Goose process manager (Week 4) to invoke the built binary.
> **Risk:** Unfamiliar Rust codebase. Time-box to 10 days. If stuck, ship Go runner only.

### 2.1 Fork setup
- [x] Fork `github.com/block/goose` -> `github.com/dokimi-ai/goose`
- [x] Create `dokimi-main` branch
- [x] Verify `cargo build --release` produces working binary
- **Done when:** `goose --version` runs from freshly built binary.

### 2.2 `dokimi_read_file` tool
- [ ] Read file content with `path` parameter and optional `view_range` (1-indexed, inclusive)
- [ ] Path confinement via `validate_read_path()` — canonicalize, reject symlink escapes and `..` traversal
- [ ] `view_range` validation: indices >= 1, start <= end, start <= file length
- [ ] Secret redaction (`redact.rs`): strip password/api_key/token/secret patterns in `=`, `:`, URL, and Authorization header formats
- [ ] `kv_rule()` builder for DRY regex patterns; `SECRET_KEYS` constant shared across patterns
- [ ] Returns sanitized content string
- **Done when:** Test reads a file containing `POSTGRES_PASSWORD=hunter2` and returns `POSTGRES_PASSWORD=****`. Path outside project root rejected. Symlink escape rejected. `view_range=[0,5]` rejected.

### 2.3 `dokimi_analyze` tool
- [ ] tree-sitter AST analysis: function list, call graph, file tree
- [ ] Parameters: `path`, `focus` (optional symbol name), `follow_depth` (default 2), `max_depth` (default 3)
- [ ] Auto-selects mode: file → function list, directory → file tree, focus set → call graph
- [ ] Multi-language: Go, Python, JavaScript/TypeScript, Java, Ruby, Rust, Kotlin, Swift
- [ ] Delegates to existing `CodeAnalyzer` from `developer/analyze/`
- [ ] Path confinement via `validate_analyze_path()` — same project-root boundary as `read_file`
- [ ] Ignore patterns built per-request from project root (not process CWD)
- **Limitation:** Call graph is best-effort. Misses interface dispatch, reflection, closures. Acceptable for MVP blast radius.
- **Done when:** Recipe runs `dokimi_analyze` on a project directory, returns structured output with function names. Paths outside project root rejected.

### 2.4 `dokimi_write_file` tool
- [ ] Write content to path (relative to project root)
- [ ] **Rust path enforcement**: reject writes outside `.dokimi/`
- [ ] Allowed paths: `.dokimi/tests/*`, `.dokimi/setup.md`, `.dokimi/learnings.md`
- [ ] Two-phase validation: `parse_write_target()` (pure, `Path::components()`) then `validate_write_path()` (filesystem, symlink check before `create_dir_all`)
- [ ] Error on any path outside allowed prefixes
- **Done when:** Write to `.dokimi/tests/foo.yaml` succeeds; write to `.dokimi/learnings.md` succeeds; write to `main.go` returns error; symlink escape rejected.

### 2.5 `dokimi_http_request` tool
- [ ] Parameters: method, url, headers (optional), body (optional)
- [ ] Make HTTP request, return `{status, headers, body, duration_ms}`
- [ ] SSRF protection: scheme whitelist (`http`/`https`), host allowlist via `DOKIMI_ALLOWED_HTTP_HOSTS` env var (default: `localhost,127.0.0.1,::1`)
- [ ] Default Content-Type: `application/json` when body present and no explicit Content-Type
- [ ] Error sanitization: internal details logged, generic message to client
- [ ] Used by execution recipe (Goose runner only)
- **Done when:** Recipe sends POST to localhost test server and returns structured JSON response. Requests to disallowed hosts rejected. Default Content-Type applied.

### 2.6 `dokimi_db_query` tool
- [ ] Parameters: `query` only — DSN read from `DOKIMI_DB_DSN` env var (never in LLM conversation)
- [ ] **Read-only enforcement** — 3-layer defense: (1) read-only transaction (DB-enforced), (2) keyword scan (pre-flight), (3) server-side statement timeout
- [ ] DB-specific transaction ordering: Postgres = `BEGIN` → `SET TRANSACTION READ ONLY`; MySQL = `SET SESSION TRANSACTION READ ONLY` → `BEGIN`
- [ ] Streaming rows via `TryStreamExt` — never loads full result set into memory
- [ ] Returns `{rows, row_count, truncated}` — truncated at 1000 rows
- [ ] Pool keyed by `SHA-256(dsn)` — raw DSN never logged or stored as key
- [ ] Error sanitization: internal details logged, generic message to client
- [ ] Support PostgreSQL and MySQL
- **Done when:** SELECT returns rows; INSERT/DELETE rejected by keyword scan AND by DB-level read-only transaction. DSN not in params or logs. Rows >1000 truncated.

### 2.7 Register `dokimi` extension
- [ ] `DokimiServer` implements `ServerHandler` with `#[tool_router]` macro
- [ ] Registered via `builtin!(dokimi, DokimiServer)` in `lib.rs` (same pattern as all other extensions)
- [ ] `pub use dokimi::DokimiServer;` added to `lib.rs` re-exports
- [ ] `ValidatedProjectRoot` newtype canonicalizes once — all tool handlers use `.path()`
- [ ] Registration test: `BUILTIN_EXTENSIONS.contains_key("dokimi")`
- [ ] `cargo clippy --all-targets -- -D warnings` clean
- [ ] Generation smoke test: recipe with LLM invoking analyze + read_file + write_file end-to-end
- [ ] Execution smoke test: recipe with LLM invoking http_request + db_query end-to-end (needs local HTTP server + DB)
- **Done when:** `cargo build --release` produces working binary; registration test passes; clippy clean; all 5 tools verified via LLM recipe; security constraints hold.

---

## Week 3: Domain Types + Git Diff + Service Manager

### 3.1 Domain types (`internal/domain/`) [DONE]
- [x] `TestSpec` — parsed from YAML files in `.dokimi/tests/`
- [x] `TestCase`, `Step`, `Assertion` — matches design doc Section 4 structs exactly
- [x] `TestResult`, `StepResult` — execution results
- [x] `TestStatus` constants: "passed", "failed", "error", "skipped"
- [x] YAML + JSON (de)serialization tags
- [x] Runner interface: `Execute(ctx context.Context, spec TestSpec) (*TestResult, error)` — single spec per call, caller iterates
- [x] Required fields: `TestSpec.Name`, `TestSpec.Steps` (≥1), `Step.Type`, `Step.Method` (for http_request)
- [x] Optional fields: `TestSpec.Tags`, `Step.Headers`, `Step.Body`, `Step.Extract`, `Step.Assertions`
- **Done when:** Round-trip YAML marshal/unmarshal preserves all fields. Status constants compile. Missing required field returns validation error.

### 3.2 Test spec parser (`internal/domain/`) [DONE]
- [x] `LoadSpecs(dir string) ([]TestSpec, error)` — read all YAML from `.dokimi/tests/`
- [x] `LoadSpec(path string) (*TestSpec, error)` — read single spec
- [x] Validate: required fields, valid step types, valid assertion operators
- [ ] Variable reference validation: `{{var}}` references exist in earlier extract steps (nice-to-have — runtime error is sufficient; don't pre-validate)
- **Done when:** 3 test fixtures in `testdata/`: valid spec, missing required field, invalid step type. All 3 cases pass.

### 3.3 Git diff parser (`internal/diff/`) [DONE]
- [x] `Parse(projectRoot string) (*DiffResult, error)`
- [x] Extract: changed files, added/removed lines, function-level changes
- [x] Default: `git diff HEAD` (unstaged + staged changes vs last commit)
- [x] Configurable base: `--base <ref>` flag allows `git diff <ref>..HEAD` for multi-commit branches
- [x] Return `DiffResult{Files []FileChange, Functions []FuncChange}`
- **Done when:** 3 fixtures in `testdata/diffs/`: added file, modified function, deleted function. Each produces correct `FileChange`/`FuncChange`.

### 3.4 Service Manager — Discover (`internal/service/`) [DONE]
- [x] `Discover(projectRoot string) ([]Service, error)` — find and parse compose files
- [x] Search for: `docker-compose.yaml`, `docker-compose.yml`, `compose.yaml`, `compose.yml`
- [x] Support multiple compose files (monorepo: walk subdirectories for compose files)
- [x] Parse `services`, `ports`, `depends_on`, `environment`, `healthcheck`
- [x] Detect app binaries: walk for `go.mod` (Go), `package.json` (Node), `pyproject.toml` (Python)
- [x] Support multiple app targets in monorepos/workspaces
- [x] Service struct matches design doc (Name, Type, StartMethod, BuildCmd, DependsOn, HealthProbe, RestartBudget)
- **Done when:** (1) Parses `examples/sample-api/` compose file into correct Service structs. (2) Fixture with 2 compose files in subdirs discovers both. (3) Fixture with go.mod + package.json discovers both app targets.

### 3.5 Service Manager — Plan [DONE]
- [x] `Plan(services []Service) *DAG` — build dependency graph
- [x] Topological sort for start order, reverse for stop order
- [x] Identify boot-critical vs test-scoped services
- **Done when:** DAG from `{app depends_on [db, redis]}` produces start order `[db, redis, app]` and stop order `[app, redis, db]`.

### 3.6 Service Manager — Start + Health Check [DONE]
- [x] Start compose services via Executor interface (real `docker compose` fallback in Executor impl)
- [x] `docker compose -f <file> up -d <service>` (Executor.StartCompose contract)
- [x] Build app binary via Executor.Build (production mode)
- [x] Spawn app process via Executor.SpawnApp with Process interface
- [x] Health check loop: probe with interval + timeout + retries via Executor.Probe
- [x] Health check is **best-effort, never a blocker**: if no health probe configured → emit warning finding, proceed; if probe fails/times out → emit warning finding with details, proceed with test execution anyway
- [x] State machine: pending -> starting -> healthy | unhealthy | unknown (no probe configured)
- [x] `unknown` and `unhealthy` states produce findings in the report, but do NOT stop the test run
- [x] Per-test-case log capture: Executor.CaptureLogs contract defined
- [ ] Last 100 lines per service per test case window — raw material for log analysis (not dumped into report)
- [ ] Return captured logs alongside test result for downstream analysis in report generator
- **Done when:** ~~Integration test starts a postgres container, health-checks it (TCP :5432), stops it cleanly.~~ Unit test with mock exec verifies state machine transitions. ~~Log capture returns lines within test time window.~~
- **Note:** Real Executor implementation (exec.Command wrapping Docker) is deferred to integration testing phase. All orchestration logic verified via mock executor (9 tests).

### 3.7 Service Manager — Monitor + Recover + Stop
- [ ] Monitor: heartbeat probes between test cases (only for services with configured health probes)
- [ ] Detect death: process exit (`cmd.Wait()`) + probe failure (if probe configured)
- [ ] Recover: restart with budget (max 2 per run), cascade to dependents
- [ ] Mark interrupted test as `error` (don't re-run — dirty state risk)
- [ ] Stop: reverse topo order, kill only Dokimi-started processes
- [ ] `docker compose down` if compose was used
- [ ] Escalate: exit code 2 with root-cause report if unrecoverable
- **Done when:** Unit test: mock process dies, recovery restarts it, budget exhaustion triggers escalation. Integration test: start/stop cycle completes without leaked processes.

---

## Week 4: Recipe System + Goose Integration

> **Dev note:** During development, use a locally built Goose binary at a known path.
> Goose binary embedding into the dokimi binary happens in Week 9.

### 4.1 Goose process manager (`internal/goose/`)
- [ ] `Manager` struct: goose binary path, project root, environment
- [ ] `Run(ctx, recipe Recipe) (*Output, error)` — subprocess spawn
- [ ] Build command: `<goose_path> run --recipe <path> --output-format json --quiet --no-session`
- [ ] Capture stdout as JSON, stderr for error info
- [ ] Parse output: scan ALL messages for `recipe__final_output` tool call (not just last — Goose may append messages after final output)
- [ ] Validate JSON with `json.Valid()` before accepting stdout
- [ ] Crash detection: check stderr for panic/SIGSEGV/fatal patterns
- [ ] Extract validated JSON from tool call arguments
- [ ] Retry with backoff (up to 2 retries, 1s/2s/4s) on: non-zero exit, invalid JSON, missing final output, crash detected
- [ ] Timeout enforcement via context
- **Done when:** Unit test with mock goose binary (shell script) that outputs known JSON. Parse extracts correct final output. Retry triggers on bad output. Timeout triggers on hung process. Crash in stderr triggers retry.

### 4.2 Goose output schema (`internal/goose/schema.go`)
- [ ] Go structs matching recipe JSON schema: `AnalysisOutput`, `ServiceConfig`, `Discovery`, `TestCaseSpec`
- [ ] Hand-written JSON schema embedded in recipe template (no code generation — simpler, easier to iterate)
- [ ] Parse + validate output from Goose
- [ ] `ParseFinalOutput(raw json.RawMessage) (*AnalysisOutput, error)`
- [ ] Graceful handling of malformed YAML from LLM: log warning, skip malformed test cases, continue with valid ones
- **Done when:** Fixture JSON from design doc Section 4 parses into correct Go structs. Invalid JSON returns descriptive error. Partially valid output (2 good + 1 malformed case) returns 2 valid cases + warning.

### 4.3 Recipe template (`recipes/test-generate.yaml`)
- [ ] Template with parameters: skills, change_context, project_profile, env_metadata, learnings
- [ ] Extension: `dokimi` (not `developer`)
- [ ] Instructions: core skills + stack skill + safety rules
- [ ] Tasks: analyze -> read -> detect -> generate -> write test specs -> update setup.md
- [ ] Response schema: service_config + discoveries + test_cases + files_written
- [ ] Match schema defined in `internal/goose/schema.go`
- **Done when:** Generated recipe YAML is valid Goose recipe format. All parameters substituted. Manual `goose run --recipe` on `examples/sample-api/` CRUD diff produces tests covering ≥80% of changed endpoints/functions.
- **Risk:** Recipe quality depends on prompt engineering. Budget 2 days of iteration. Quality bar: 3 test diffs (sample-api CRUD, auth, DB) must each achieve ≥80% coverage of changed code paths.

### 4.4 Skill files (`skills/`)
- [ ] `core-testing-strategy.md` — What makes a good test, assertion patterns
- [ ] `core-change-analysis.md` — How to read diffs, find blast radius
- [ ] `core-http-testing.md` — HTTP test structure, auth flows, error checks
- [ ] `core-db-verification.md` — SELECT-only checks, before/after comparison
- [ ] `core-safety-rules.md` — No shell, no writes outside .dokimi/, no secrets
- [ ] `stack-go.md` — Go build commands, project patterns, AST hints
- **Done when:** Each skill is <2000 tokens. Manual recipe run with skills generates `db_query` steps for DB-touching changes; without skills, it doesn't. Measurable improvement, not subjective.

### 4.5 Secret defense — .gooseignore + env sanitizer (`internal/secret/`)
- [ ] `WriteGooseignore(projectRoot string) error` — write .gooseignore before each Goose invocation
- [ ] Patterns: `.env`, `.env.*`, `secrets.*`, `*.key`, `*.pem`, `.ssh/`, `credentials.*`, `*secret*`, `*password*`
- [ ] `SanitizeEnvMetadata(envFile string) string` — extract non-secret metadata (ports, types)
- [ ] `RedactCredentials(content string) string` — strip password/key/token/secret patterns
- **Done when:** 4 test cases: (1) .gooseignore written with correct patterns, (2) `.env` with `DB_PASSWORD=xyz` sanitizes to `DB_PASSWORD=****`, (3) URL `postgres://user:pass@host` redacts to `postgres://user:****@host`, (4) clean string passes through unchanged.

---

## Week 5: Go Runner + Goose Runner

### 5.1 Go runner (`internal/runner/go_runner.go`)
- [ ] `GoRunner` struct implementing `Runner` interface with `http.Client`, `*sql.DB` (optional), service URLs
- [ ] `NewRunner(cfg, services, db) Runner` — factory returns Go or Goose runner based on `cfg.Runner`
- [ ] Step execution by type:
  - [ ] `http_request`: build request, send, read response, check assertions
  - [ ] `db_query`: `db.QueryContext()` with read-only SELECT, scan rows, check assertions
  - [ ] `extract`: JSONPath evaluation on last response -> store in variables map
  - [ ] `assert`: standalone assertion on variable or computed value
  - [ ] `wait`: `time.Sleep()` for eventual consistency
- [ ] Variable substitution: `{{auth_token}}` -> resolved from variables map
- [ ] JSONPath: minimal subset only — `$.field`, `$.nested.field`, `$.array[0]`, `$.array[*].field`. Not full RFC 9535. Use `github.com/ohler55/ojg` or similar.
- [ ] Assertion operators: `eq`, `contains`, `gt`, `lt`, `exists`, `not_exists`
- [ ] Precise timing per step and per test case
- **Done when:** Table-driven tests: 5 step types x 2 assertions each against mock HTTP server. Variable chaining test: step 1 extracts ID, step 2 uses `{{id}}` in URL. All 6 operators tested.

### 5.2 Database connection (`internal/runner/db.go`)
- [ ] Credential resolution: env vars -> .env -> docker-compose environment section (3 sources, no config files)
- [ ] Connect with `database/sql` + pgx driver (PostgreSQL) or mysql driver (MySQL)
- [ ] Connection pool with reasonable defaults
- [ ] `nil` if no DB configured (HTTP-only tests work fine)
- **Done when:** Unit test: credential resolution follows precedence order. Integration test (build-tagged): connect to postgres, run SELECT 1, close.

### 5.3 Goose runner (`internal/runner/goose_runner.go`)
- [ ] `GooseRunner` struct implementing `Runner` interface with `goose.Manager`, service URLs
- [ ] Build execution recipe with test specs + service URLs as params
- [ ] Invoke Goose with `dokimi_http_request` and `dokimi_db_query` tools
- [ ] Parse LLM execution results into same `TestResult` format
- [ ] Execution recipe template: `recipes/test-execute.yaml`
- **Done when:** Unit test with mock goose output parses into correct `TestResult` array. Integration test (API key required, skip in CI): runs against sample-api, produces results.

### 5.4 End-to-end integration test
- [ ] Test against `examples/sample-api/`
- [ ] Go runner: deterministic results
- [ ] Goose runner: LLM-driven results (requires API key, skip in CI without it)
- [ ] Both produce same `TestResult` format
- [ ] Variable chaining: create -> extract ID -> verify
- **Done when:** `go test -tags integration ./internal/runner/` passes with sample-api running.

---

## Week 6: Reports + Learning Loop

### 6.1 HTML report generator (`internal/report/html.go`)
- [ ] Self-contained HTML (inline CSS/JS, no external deps)
- [ ] Collapsible tree: Test Run > Test Case > Steps
- [ ] All sections collapsed by default, failures auto-expanded
- [ ] Pass = green, fail = red
- [ ] Each case shows: request, expected, actual, DB state, **log findings** (not raw log dump)
- [ ] Log analysis per test case: extract errors, warnings, stack traces, panics from captured logs
- [ ] Structured findings: `{level, message, source_service, timestamp}` — not entire log output
- [ ] Raw logs available via expandable "Show raw logs" section (hidden by default)
- [ ] Cost summary at bottom (from Goose output metadata)
- [ ] Template in `internal/report/templates/report.html` (embedded via `go:embed`)
- **Done when:** Generate report from fixture `TestResult` + log data. Findings section shows extracted errors/warnings. Raw logs hidden behind toggle. Collapsible sections work, failures auto-expand.

### 6.2 JUnit XML report (`internal/report/junit.go`)
- [ ] Standard JUnit XML format for CI integration
- [ ] Test suite name, test case names, pass/fail/error/skip counts
- [ ] Failure messages with assertion details
- [ ] Duration per test case
- **Done when:** Generated XML validates against JUnit XSD. GitHub Actions can parse it.

### 6.3 Terminal + JSON output (`internal/report/output.go`)
- [ ] Terminal: colored output (green/red) with TTY detection
- [ ] Terminal: compact summary "Results: 5 passed, 1 failed", report path, cost
- [ ] JSON: machine-readable `--output json` with full test results + summary
- **Done when:** Terminal output matches design doc example. JSON round-trips through `jq`. No color when stdout is not a TTY.

### 6.4 Profile validation
- [ ] After Goose writes `setup.md`, Go validates:
  - [ ] No raw credentials (regex check for password/key/token/secret patterns)
  - [ ] Well-formed Markdown (parseable, not empty)
- [ ] No "required sections" enforcement — Goose output format varies, just check no-secrets
- **Done when:** 2 fixtures: valid profile passes, profile with `password=hunter2` fails validation.

### 6.5 Learnings writer
- [ ] Go appends structured summary to `.dokimi/learnings.md` after each run (Go writes, not Goose)
- [ ] Format: date, pass/fail counts, patterns observed, new discoveries
- [ ] Human-readable Markdown
- **Done when:** Two consecutive appends produce valid Markdown with both entries. File is human-readable.

### 6.6 LLM cache (`internal/cache/`)
- [ ] `Get(key string) (*CachedResponse, error)` — filesystem lookup
- [ ] `Put(key string, response *CachedResponse) error` — write JSON file
- [ ] Key: `hash(diff + prompt)` — exclude profile from hash (profile changes every run, would kill cache hit rate)
- [ ] TTL: respect `config.Retention.CacheDays`
- [ ] File structure: `.dokimi/cache/<hash>.json`
- **Limitation:** Cache is most useful for re-running same diff without code changes. Profile excluded from key to improve hit rate.
- **Done when:** Put then Get returns identical data. Expired entry returns miss. Two different inputs produce different hashes.

### 6.7 Log analyzer (`internal/report/logparse.go`)
- [ ] `AnalyzeLogs(raw []LogLine) []LogFinding` — extract structured findings from raw service logs
- [ ] Detect: errors (ERROR/FATAL/PANIC), warnings (WARN), stack traces (goroutine/traceback), HTTP 5xx
- [ ] Parse common log formats: JSON (`{"level":"error",...}`), logfmt (`level=error`), plain text (`[ERROR]`)
- [ ] Each finding: `{Level, Message, Service, Timestamp, RawLine}`
- [ ] Deduplicate repeated errors (same message within same test case → count)
- **Done when:** Fixture with 50 log lines (3 errors, 2 warnings, 45 info) produces 5 findings. JSON and plain text formats both parsed. Repeated error counted, not duplicated.

### 6.8 Test spec finalization
- [ ] Passing tests: keep YAML in `.dokimi/tests/`
- [ ] Failing tests: move to `.dokimi/tests/drafts/`
- [ ] Print summary: "5 passing tests saved, 1 draft"
- **Done when:** 3 specs (2 pass, 1 fail): 2 remain in `tests/`, 1 moved to `tests/drafts/`, summary printed.

---

## Week 7: Orchestration + Commands

### 7.1 `dokimi test` — wire phases 1-2 (analyze + generate)
- [ ] Parse git diff (internal/diff)
- [ ] Load profile (.dokimi/setup.md) + learnings (.dokimi/learnings.md)
- [ ] Check LLM cache — skip generation on hit
- [ ] Write .gooseignore + invoke Goose generation recipe
- [ ] Parse Goose output + validate written specs
- [ ] Handle `--generate-only` (stop here, print specs written)
- **Done when:** `dokimi test --generate-only` on `examples/sample-api/` with a CRUD diff produces test specs covering ≥80% of changed endpoints. Each spec has valid structure (name, steps, assertions).

### 7.2 `dokimi test` — wire phases 3-5 (start + execute + stop)
- [ ] Start services (internal/service)
- [ ] Execute tests (internal/runner — Go or Goose based on `--runner`)
- [ ] Stop services (reverse topo, defer)
- [ ] Handle `--filter` (only matching test cases)
- **Done when:** `dokimi test` on `examples/sample-api/` starts postgres + app, runs generated tests, stops both cleanly. `--filter "crud*"` runs only matching cases. No leaked processes after exit.

### 7.3 `dokimi test` — wire phase 6 (report + learn)
- [ ] Generate reports (HTML + optional JUnit/JSON)
- [ ] Finalize specs (passing -> keep, failing -> drafts)
- [ ] Validate profile, append learnings, update cache
- [ ] Open report in browser (unless --headless)
- [ ] Print terminal summary
- [ ] Error handling: exit 1 on test failures, exit 2 on infra errors
- **Done when:** Full `dokimi test` on `examples/sample-api/` end-to-end: diff -> generate -> start -> execute -> stop -> report -> learn. Exit 0 on all pass, exit 1 on any failure, exit 2 on infra error. HTML report opens with correct pass/fail coloring.

### 7.4 Headless mode
- [ ] `--headless` flag on `test` command
- [ ] No browser open, no interactive questions
- [ ] No color when piped (TTY detection)
- [ ] Clean exit codes for CI
- **Done when:** `dokimi test --headless --output json` produces JSON to stdout, no browser, exit code matches test results.

### 7.5 `dokimi regress` implementation
- [ ] Load saved test specs from `.dokimi/tests/`
- [ ] Skip generation phase — go directly to execution
- [ ] Start services -> execute -> stop -> report
- [ ] `--filter` and `--runner` support
- **Done when:** `dokimi regress` re-runs saved tests without LLM call. `--filter "auth*"` selects matching specs.

### 7.6 `dokimi cleanup` implementation
- [ ] Prune `.dokimi/reports/` older than `config.Retention.ReportsDays`
- [ ] Prune `.dokimi/cache/` older than `config.Retention.CacheDays`
- [ ] `--dry-run`: print what would be deleted without deleting
- [ ] Print summary: "Deleted 5 reports (120MB), 12 cache entries (8MB)"
- **Done when:** Create 3 old + 2 new files. Cleanup deletes 3. `--dry-run` prints but doesn't delete.

### 7.7 `dokimi fmt` implementation
- [ ] Load all YAML from `.dokimi/tests/`
- [ ] Normalize: key ordering, 2-space indent, quoting style, trailing newlines
- [ ] Write back (idempotent)
- [ ] `--check`: exit non-zero if files need formatting (CI mode)
- **Done when:** Messy YAML normalizes. Running fmt twice produces no diff. `--check` on dirty file exits 1.

---

## Week 8: Build Pipeline + Dogfooding

### 8.1 GoReleaser finalization
- [ ] Verify cross-platform builds: darwin/amd64, darwin/arm64, linux/amd64, linux/arm64
- [ ] Homebrew tap formula
- [ ] Install script (`install.sh`)
- [ ] GitHub Actions release workflow
- **Done when:** `goreleaser release --snapshot --clean` produces 4 binaries. Homebrew formula installs locally.

### 8.2 Dogfooding
- [ ] Run `dokimi test` against `examples/sample-api/` (Go + in-memory)
- [ ] Run against a real Go + PostgreSQL project (candidate: `examples/sample-pg-api/` — create a minimal CRUD API with postgres)
- [ ] Fix failures, tune recipes/skills
- [ ] Document findings in learnings
- **Done when:** `dokimi test` produces useful test output on both projects. Generated tests cover ≥80% of changed endpoints/functions. Recipe/skill changes committed.

### 8.3 Final documentation
- [ ] Update README.md with final commands and examples
- [ ] Verify CLAUDE.md matches implementation
- [ ] Tag v0.1.0
- **Done when:** README matches actual CLI output. `make build && make test` passes. Tag pushed.

---

## Week 9: MVP Polish

> These are in the MVP but deferred to the end — core flow ships first, then these land.
> Build after Week 8 dogfooding validates the core loop works.

### 9.1 Recipe encryption + embedding
- [ ] AES-256-GCM encryption of recipe/skill files at build time
- [ ] `go:embed` encrypted files in `encrypted_recipes/` and `encrypted_skills/`
- [ ] Runtime decryption to temp directory
- [ ] Cleanup temp directory on exit (defer)
- [ ] Update Makefile with `encrypt` target
- **Done when:** Encrypted recipes embedded. Runtime decryption produces identical YAML. Temp dir cleaned on exit.
- **Note:** Until this ships, recipes are embedded as plaintext via `go:embed`.

### 9.2 Goose binary embedding
- [ ] `go:embed` Goose binary into dokimi binary
- [ ] First-run extraction to `~/.dokimi/bin/goose`
- [ ] Version check: re-extract on version mismatch
- [ ] Update `doctor` command to check Goose binary
- **Constraint:** Requires per-platform builds (darwin/amd64, darwin/arm64, linux/amd64, linux/arm64) — 4 binaries, each embedding the correct Goose binary for that platform. GoReleaser build matrix must handle this.
- **Done when:** Fresh install extracts goose to `~/.dokimi/bin/goose`. Version mismatch triggers re-extraction. `dokimi doctor` reports goose status.
- **Note:** Until this ships, user installs goose binary manually or via setup script.

### 9.3 Mermaid blast radius diagram
- [ ] Generate Mermaid flowchart from `dokimi_analyze` call graph data
- [ ] Embed inline in HTML report (no external Mermaid CDN)
- [ ] Show: changed functions -> affected handlers -> test coverage
- **Done when:** Fixture with 3 changed functions produces Mermaid diagram with 3 nodes, edges matching call graph, no orphan nodes. Renders in report HTML.

### 9.4 Smart question generator (`internal/question/`)
- [ ] Generate context-specific questions from diff analysis
- [ ] "This change affects payment retry. What should happen on 3rd failure?"
- [ ] NOT generic questions like "What does your app do?"
- [ ] Only asked when: interactive mode AND profile is thin AND change is ambiguous
- [ ] In headless mode: skip entirely
- [ ] Wire into `dokimi test` orchestration (7.1 step 4)
- **Done when:** Diff fixture for payment code produces question about error handling. Generic diff produces no questions. Headless mode skips.
- **Note:** Until this ships, users provide context via `--context` flag.

### 9.5 Stack skills (Node, Python)
- [ ] `stack-node.md` — Node.js: npm scripts, Express/Fastify patterns
- [ ] `stack-python.md` — Python: uvicorn, FastAPI/Django patterns
- **Done when:** Manual recipe run on a Node project uses node skill, produces framework-aware tests. Same for Python.
- **Note:** Until this ships, Go projects get full support. Node/Python get best-effort pattern matching.

### 9.6 Dogfood on Node.js project
- [ ] Run `dokimi test` against a real Node.js + PostgreSQL project
- [ ] Requires 9.5 (stack-node.md skill)
- [ ] Fix failures, tune skills
- **Done when:** `dokimi test` produces useful test output on a Node.js project.

---

## Dependencies Graph

```
Week 1 (foundation) [DONE] ──────────────────────────────────────────┐
  All done: scaffold, CLI, config, doctor, observe                    │
                                                                      v
Week 2 (Goose fork) <── separate repo, parallel with Week 3     Week 4 (recipes)
  ├── 2.1 fork setup                                              ├── 4.1 goose manager
  ├── 2.2 dokimi_read_file                                        ├── 4.2 goose schema
  ├── 2.3 dokimi_analyze                                          ├── 4.3 recipe template
  ├── 2.4 dokimi_write_file                                       ├── 4.4 skills
  ├── 2.5 dokimi_http_request                                     └── 4.5 secrets
  ├── 2.6 dokimi_db_query                                            │
  └── 2.7 register extension                                         │
                                                                      v
Week 3 (domain + services) <── parallel with Week 2             Week 5 (runners)
  ├── 3.1 domain types    <── no deps, start here                ├── 5.1 Go runner
  ├── 3.2 spec parser     <── needs 3.1                          ├── 5.2 DB connection
  ├── 3.3 git diff parser <── no deps                            ├── 5.3 Goose runner
  ├── 3.4 discover        <── no deps                            └── 5.4 e2e test
  ├── 3.5 plan            <── needs 3.4                              │
  ├── 3.6 start + health  <── needs 3.5                              v
  └── 3.7 monitor + stop  <── needs 3.6                         Week 6 (reports)
                                                                  ├── 6.1 HTML
                                                                  ├── 6.2 JUnit XML
                                                                  ├── 6.3 terminal + JSON
                                                                  ├── 6.4 profile validation
                                                                  ├── 6.5 learnings
                                                                  ├── 6.6 cache
                                                                  ├── 6.7 log analyzer
                                                                  └── 6.8 spec finalization
                                                                      │
                                                                      v
                                                                 Week 7 (orchestration)
                                                                  ├── 7.1 test: analyze + generate
                                                                  ├── 7.2 test: start + execute + stop
                                                                  ├── 7.3 test: report + learn
                                                                  ├── 7.4 headless mode
                                                                  ├── 7.5 regress command
                                                                  ├── 7.6 cleanup command
                                                                  └── 7.7 fmt command
                                                                      │
                                                                      v
                                                                 Week 8 (ship)
                                                                  ├── 8.1 GoReleaser
                                                                  ├── 8.2 dogfooding
                                                                  └── 8.3 docs + v0.1.0
                                                                      │
                                                                      v
                                                                 Week 9 (MVP polish)
                                                                  ├── 9.1 recipe encryption
                                                                  ├── 9.2 goose embedding
                                                                  ├── 9.3 mermaid diagrams
                                                                  ├── 9.4 smart questions
                                                                  ├── 9.5 stack skills (node, python)
                                                                  └── 9.6 node dogfooding
```

## Parallelizable Work (no shared dependencies)

These can be built simultaneously by multiple agents or in any order:

| Group | Tasks | Dependency |
|-------|-------|-----------|
| A | 3.1 domain types, 3.3 git diff, 3.4 discover, 4.5 secrets, 6.6 cache | None (start immediately) |
| B | 3.2 spec parser, 3.5 plan | After 3.1 / 3.4 |
| C | 5.1 Go runner, 5.2 DB connection | After 3.1 |
| D | 6.1-6.8 reports | After 3.1 (needs TestResult types) |

## Critical Path

```
Week 1 [DONE] -> Week 2 (Goose fork) -> Week 4 (Recipes) -> Week 5 (Runners) -> Week 7 (Orchestration)
                                        ^
                Week 3 (Services) ──────┘
```

## Risk Register

| Risk | Impact | Mitigation |
|------|--------|-----------|
| Goose fork takes >10 days | Blocks recipes, Goose runner | Time-box. Fallback: ship Go runner only, manual test writing. |
| Recipe output quality is poor | Low coverage of changed code | Budget 2 days iteration. Quality bar: ≥80% coverage of changed endpoints/functions across 3 test diffs. |
| Goose JSON output format changes | Breaks output parsing | Pin Goose to specific commit. Schema tests catch breaking changes. |
| tree-sitter call graph is shallow | Weak blast radius | Best-effort. Misses interface dispatch, reflection, closures. Acceptable for MVP. |
| Service manager complexity | Bugs in start/stop/recover | Happy path (start/health/stop) first in 3.6. Recovery (monitor/recover/cascade) in 3.7. |
| LLM produces malformed YAML | Parse failures, zero test cases | Skip malformed cases, continue with valid ones. Log warning. Covered in 4.2. |
| Cache rarely hits | Wasted infra, false sense of speed | Profile excluded from cache key. Cache helps identical re-runs, not iterative development. |
| Goose binary per-platform | 4 build matrix entries, large binary | GoReleaser handles matrix. Each platform embeds its own Goose binary. Deferred to 9.2. |
| `docker compose` vs `docker-compose` | Fails on older Docker setups | Detect at startup, fall back gracefully. Covered in 3.6. |

## What's Actionable NOW (Week 3 — parallel with Goose fork)

Start these in the Go repo immediately — zero dependency on Goose:

1. **3.1 Domain types** — enables everything downstream
2. **3.3 Git diff parser** — pure Go string parsing
3. **3.4 Service discover** — parse compose YAML
4. **4.5 Secret defense** — pure Go, standalone
5. **6.6 LLM cache** — pure Go filesystem ops
6. **6.7 Log analyzer** — pure Go string parsing, no external deps

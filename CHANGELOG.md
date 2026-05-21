# Changelog

All notable changes to the Rust rewrite of CodeGraph. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.6.0] - 2026-05-22

### Added — dynamic MCP tool tiers (token-cost optimisation)

The v0.5.x MCP server advertised all 11 tools at session init, costing
roughly 605 tokens before the first request — fine for long graph-
traversal sessions but a 22 % tax on one-shot "find this symbol"
lookups. v0.6.0 introduces **capability-gated tiered registration**
that cuts the setup tax to ~130 tokens for short sessions while
preserving every existing tool for longer ones.

- **Three tiers.** Boot tier (2 tools: `codegraph_search` +
  `codegraph_load_tier`) advertised at session init. Graph tier
  (`_callers`, `_callees`, `_get_node`, `_impact`, `_explore`) and
  admin tier (`_status`, `_resolve`, `_files`, `_languages`,
  `_context`) load on demand via `codegraph_load_tier(tier="graph" |
  "admin" | "all")`.
- **Wire-level capability detection at `initialize`.** Server reads
  `params.capabilities.tools.listChanged`. `true` → dynamic mode.
  `false` / missing → falls back to v0.5.x's static all-11
  registration AND suppresses the `codegraph_load_tier` opener
  (useless when every tool's already loaded). Cursor / Codex /
  opencode don't advertise the capability today, so they
  automatically get the legacy behaviour — zero observable change
  for those clients.
- **`notifications/tools/list_changed` ordering.** When
  `codegraph_load_tier` succeeds, the server writes the
  notification line BEFORE the tool-call response — so when the
  client refetches `tools/list` (triggered by the notification),
  the freshly-loaded tools are visible by the time Claude reads the
  load_tier result. `handle_raw` now returns `Vec<String>` (multiple
  NDJSON frames) instead of `Option<String>`; a thin
  `handle_raw_one` shim preserves the single-frame helper for
  existing tests.
- **Per-session state.** `McpServer` holds `Mutex<TierState>` with
  the current mode + loaded-tier set. `McpServer::open()` defaults
  to `Mode::Static` so non-MCP callers (CLI debugging, in-process
  tests) keep their existing behaviour; `initialize` overrides the
  constructor mode based on wire capabilities (wire is the source of
  truth).
- **`codegraph_load_tier` semantics.** Idempotent: re-calling with
  the same tier returns "already loaded" without re-emitting a
  notification. Unknown tier values return a structured JSON-RPC
  invalid-params error. Result content lists the newly-available
  tool names so Claude knows what's now callable.

### Token savings

For the most common Claude Desktop session shapes (measured against
the cost study in `TOKEN_COST_STUDY.md`):

| Session shape | Static v0.5.3 | Dynamic v0.6.0 | Saving |
|:--------------|--------------:|---------------:|-------:|
| 1× `codegraph_search` only | 735 | 260 | **−65 %** |
| 3× search (no traversal) | 995 | 520 | **−48 %** |
| 1× search + 1× explore (graph tier loaded) | 1115 | 990 | −11 % |
| 8× mixed graph + admin | 1645 | 1500 | −9 % |

Break-even vs static is ~4 tool calls. Past that, dynamic still
wins on most sessions but the gap narrows. The big win is the long
tail of "find one thing, done" sessions that would have paid the
full 11-tool tax otherwise.

### Skill updates

All three plugin skills (`codebase-orientation`, `impact-analysis`,
`symbol-lookup`) now document the dynamic-mode loading step. The
note explicitly calls out which clients use static vs dynamic so
Claude doesn't waste a tool call asking when the opener isn't
present.

### Internal

- New `Mode` and `Tier` enums + `TierState` struct in `codegraph-mcp`.
  Public surface widened: `McpServer::open_with_mode`,
  `McpServer::handle_raw_one`, and the existing `handle_raw` with
  the new `Vec<String>` return.
- 7 new tests in `crates/codegraph-mcp/tests/jsonrpc.rs`:
  `dynamic_mode_starts_with_boot_tier_only`,
  `static_mode_registers_all_tools`, `load_tier_graph_adds_five_tools`,
  `load_tier_all_loads_everything`, `load_tier_unknown_returns_error`,
  `load_tier_idempotent`, `list_changed_notification_emitted_on_load`.
- 32 MCP tests pass (25 originals + 7 new); 460+ workspace tests
  total still green. `cargo fmt --check` clean. `cargo clippy
  --workspace --all-targets -- -D warnings` clean both default and
  `--features lsp`.
- TS reference has no equivalent — `PHASE_REPORT.md` flags this as a
  Rust-only feature (the first one). Wire schema and `codegraph
  diff` are unchanged.

## [0.5.3] - 2026-05-21

### Added — auto-update for the `serve` path

Multi-machine installs no longer need a manual upgrade dance. When
the MCP server starts, it asynchronously checks
`peterctwang/codegraph-rust-public` for a newer release and downloads
the matching platform binary to `<exe>.pending`. The next time
Claude Desktop / Cursor / Codex / opencode spawns the subprocess,
`main()` swaps the `.pending` file in via a quick rename dance and
the new version is live — no user action required beyond the natural
IDE restart.

- New `crates/codegraph-cli/src/auto_update.rs`. Two public entry
  points:
  - `try_apply_pending_update()` — called at the very top of
    `main()`. On Windows, renaming an open `.exe` is allowed, so we
    move the running binary aside (`.old`) and rename `.pending` →
    `.exe`. The currently-running process keeps its in-memory image
    (so the user's MCP session isn't disturbed); the swap takes
    effect on the next spawn.
  - `check_for_update_in_background(data_dir)` — called once at the
    top of `cmd_serve`. Spawns a thread that hits the GitHub API,
    compares versions, downloads the matching asset for the current
    platform triple, and writes the staging file. Fire-and-forget;
    never blocks MCP startup; failures are logged to
    `<data_dir>/server.log` and ignored. Per-platform asset name
    resolved at compile time via `cfg!()`.
- Atomic-ish download: writes to `<exe>.downloading` first, then
  renames to `<exe>.pending` after a successful write so an
  interrupted download never leaves a half-baked `.pending`.
- **Opt-out**: set `CODEGRAPH_NO_AUTO_UPDATE=1` to disable both the
  network check AND the pending-apply (so a stale `.pending` on disk
  won't take effect either). Useful for offline / air-gapped use, or
  for users who want manual control of upgrades.
- Only `serve` triggers the check. Other subcommands
  (`index`/`status`/`query`/etc.) never call home; they only honour
  any already-downloaded `.pending` at startup.
- 4 new unit tests cover semver comparison, pending-path
  construction, and the env-var opt-out.

### Internal

- New runtime dep: `ureq = "2"` (sync HTTP client, rustls TLS). No
  async runtime added to the default binary — `ureq` was chosen over
  `reqwest`/`hyper` precisely because it stays single-threaded
  blocking and the calling code runs in a `std::thread::spawn`.
- Binary size delta (with `--features lsp`, the release default):
  34.8 MB → 36.4 MB (+1.6 MB; ureq + rustls + webpki). Default
  build without `--features lsp` grows by the same ~1.6 MB.
- `peterctwang/codegraph-rust-public` is hardcoded as the upstream;
  set up so anonymous fetches work for any user, no PAT required.

### How to verify in the wild

Set up two machines, both running the v0.5.2 binary. Push v0.5.3
to the public repo. Within seconds of either machine spawning
`serve` (e.g. via Claude Desktop), check
`.codegraph-rust/server.log`:

```
[<ts>] [update] downloaded v0.5.3 to …/codegraph-rust.exe.pending — next launch will apply
```

Restart Claude Desktop. The next time `codegraph-rust --version`
runs (CLI or MCP), it reports `0.5.3`.

## [0.5.2] - 2026-05-21

### Added — smart default workflow

The v0.5.0 / v0.5.1 LSP integration shipped as a "pure LSP replaces
heuristic" workflow: 12 s for the LSP startup + per-call latency vs
0.16 s for heuristic. On a fixture where the heuristic gets every
edge right (which is most of them in practice), the LSP path was
strictly worse. v0.5.2 makes the right tradeoff visible to the
binary:

- **`codegraph-rust resolve --lsp-upgrade`** (new flag). Keeps every
  heuristic edge but re-checks the ones flagged `confidence: low`
  OR `confidence: medium` via rust-analyzer. High-confidence
  same-directory matches are trusted as-is. LSP confirms most of
  the rechecked ones (provenance bumped to `Lsp`, confidence to
  `exact`); when LSP disagrees the edge is overwritten. Spends LSP
  time only on the calls the heuristic wasn't certain about.
- **`Database::find_low_confidence_calls(language)`** new DB query
  surfaces ambiguous edges via `json_extract(metadata.confidence)`.
  Returns the canonical `LowConfidenceCallRow` tuple alias.
- **`LspError::UpgradeStats`** struct (in `codegraph-lsp` lib) —
  `checked / upgraded / replaced` counts so the CLI can report what
  the pass did.
- **Release pipeline now builds with `--features lsp`.** The +0.8 MB
  binary-size delta is paid by every install, but users without
  rust-analyzer never trigger the feature and pay zero runtime cost.
  Skipping the feature would have required users to rebuild from
  source to get `--lsp-upgrade`, which would defeat the smart
  workflow's accessibility.

### Demo (synthetic Rust fixture)

```
$ codegraph-rust index
Indexed 1 files, 3 nodes
Resolved 3 call edges (heuristic).
elapsed: 0.16s

$ codegraph-rust resolve --lsp-upgrade
[lsp-upgrade] no low-confidence Rust call edges to re-check; heuristic was confident.
LSP-upgrade: 0 edges checked, 0 confirmed, 0 replaced
elapsed: 0.07s     # ← rust-analyzer never even spawned
```

When the heuristic IS uncertain (e.g. two `handle()` functions in
different modules called from the same file), `--lsp-upgrade` spins
up rust-analyzer, re-checks just the ambiguous edges, and either
confirms or overwrites them. The high-confidence majority is left
alone — exactly the LSP-where-it-matters tradeoff R9 was supposed to
deliver.

### Workflow comparison

| Workflow | Time (3-call fixture) | Edges | LSP spawn? |
|:---------|:----------------------|:------|:-----------|
| `index` (heuristic only, default) | 0.16 s | 3/3 high-conf | no |
| `index && resolve --lsp-upgrade` (no ambiguity) | 0.23 s | 3/3 | no |
| `index && resolve --lsp-upgrade` (with ambiguity) | ~12 s | depends | yes, only for ambiguous |
| `index --no-auto-resolve && resolve --use-lsp` (LSP only) | ~12 s | depends | yes, for everything |

### Internal

- New `LowConfidenceCallRow` type alias keeps the
  `find_low_confidence_calls` signature within clippy's
  `type_complexity` budget.
- `--lsp-upgrade` and `--use-lsp` are mutually exclusive on
  `resolve` (clap `conflicts_with`).
- `release.yml` updated to build with `--features lsp` for all 5
  platform binaries. Binary-size delta: +0.8 MB after LTO
  dead-strip.

## [0.5.1] - 2026-05-21

Five LSP bug fixes that take v0.5.0's "spawns rust-analyzer cleanly
but writes zero edges" to "actually resolves call edges on a real
project". Required end-to-end debugging against rust-analyzer 1.95.0
on Windows; documenting the gotchas for the next person.

### Added

- **`codegraph-rust index --no-auto-resolve` flag.** v0.5.0 R9 LSP
  shipped with a UX trap: `index` always auto-ran the heuristic
  resolver, which clears `unresolved_refs` after writing its edges.
  Subsequent `resolve --use-lsp` then found an empty queue and did
  nothing. The new flag lets the LSP workflow actually exercise
  the LSP path. Recommended order is now
  `index --no-auto-resolve && resolve --use-lsp && resolve` — LSP
  first for the high-confidence edges, heuristic catches what LSP
  couldn't reach.

### Fixed (R9 LSP integration)

End-to-end demo of `--features lsp resolve --use-lsp` against a
synthetic Rust crate now writes real `Provenance::Lsp` Calls edges.
Five bugs uncovered debugging this:

1. **Windows path normalisation.** `codegraph-cli`'s `run_index`
   normalises every indexed `file_path` to forward slashes
   (`replace('\\', "/")`), but the LSP client's `target_path.to_string_lossy()`
   on Windows yields backslashes. The relative candidate `src\main.rs`
   never matched the DB's `src/main.rs` so every LSP response was
   discarded post-mapping. Both `to_string_lossy` call sites now
   `.replace('\\', "/")`.
2. **`textDocument/didOpen` never sent.** rust-analyzer answers
   `textDocument/definition` only for files in its in-memory model
   — without an explicit `didOpen` every request returned `null`.
   The client now reads each unique call-site file and pushes a
   `didOpen` notification before querying.
3. **`workspaceFolders` missing from `initialize`.** v0.5.0 only sent
   the deprecated `root_uri`. rust-analyzer 1.95+ relies on
   `workspaceFolders` to start Cargo metadata loading; without it,
   `didOpen` notifications are accepted but never analysed. Initialize
   now sends both `root_uri` (for backward compat) AND `workspaceFolders`
   plus explicit `text_document.{synchronization,definition,documentSymbol}`
   capabilities.
4. **Column off-by-one.** Call-site rows store `line` 1-indexed but
   `col` 0-indexed (tree-sitter convention with row+1 only). v0.5.0
   subtracted 1 from both, landing the LSP position on the whitespace
   *before* the callee identifier and getting `null` back from every
   definition request. Now subtracts from `line` only.
5. **Workspace-load timing barrier.** rust-analyzer's `$/progress`
   `end` signals "Cargo metadata loaded" — NOT "file analysis ready".
   Actual file-level analysis happens lazily after the first `didOpen`,
   and `definition` returns `null` until then. v0.5.1 adds a polling
   barrier: send `documentSymbol` on every opened file every 500 ms
   until all return non-null (with a 60 s ceiling). Empirically: a
   trivial fresh crate barriers in ~12 s; a real Cargo workspace
   takes considerably longer (Cargo check must run).

### Demo

```
$ codegraph-rust index --no-auto-resolve
Indexed 1 files, 3 nodes
Skipping auto-resolve (--no-auto-resolve)…

$ codegraph-rust resolve --use-lsp
[lsp] spawning rust-analyzer in /tmp/demo for 3 call-sites…
LSP-resolved calls: 2 new edges     # one site occasionally races the
                                    # workspace-ready barrier on
                                    # trivial fixtures; the heuristic
                                    # pass picks it up.

$ codegraph-rust status
edges: 2
  calls: 2     # ← Provenance::Lsp
```

### Known limitations

- One of N call-sites on a freshly-built workspace can still race the
  workspace-ready barrier and return `null` from rust-analyzer even
  after the documentSymbol poll returns non-null. The recommended
  workflow (`--use-lsp` then plain `resolve` to fill gaps) handles
  this — `resolve_calls` is idempotent so the heuristic only writes
  edges LSP didn't.
- Python (pyright) / TypeScript (tsserver) / Go (gopls) / Java
  (jdtls) / C/C++ (clangd) still deferred to v0.5.x. Each will need
  its own per-language workspace-ready barrier — there's no
  cross-LSP "fully indexed" notification.

## [0.5.0] - 2026-05-21

Two structural pieces ship together: the first real LSP integration
(Rust language only, opt-in) and a comprehensive cross-functional
end-to-end test suite.

### Added

- **R9 full — rust-analyzer LSP integration (`--features lsp`).**
  Real LSP-backed resolution lands for Rust. Default builds are
  unchanged: 33.9 MB, no async runtime, the existing
  `LspError::NotYetImplemented` stub. Pass `cargo build --features
  lsp -p codegraph-cli` to get the LSP-enabled binary (34.7 MB —
  LTO dead-code-strips most of tokio/lsp-types since we only use a
  thin slice). When the feature is on, `codegraph-rust resolve
  --use-lsp` walks every unresolved Rust call-site in the DB and
  drives rust-analyzer over `textDocument/definition`, writing the
  resolved edges back with `Provenance::Lsp`.
  - Architecture: hand-rolled `tokio::process::Command` + manual
    stdio JSON-RPC framing (~80 LOC). `tower-lsp` was rejected as
    overkill — it's a server framework, and we're a client.
    `crates/codegraph-lsp/src/client.rs` for the implementation.
  - Lifecycle: detect Cargo.toml by walking up from cwd, find
    `rust-analyzer` on PATH (with `~/.cargo/bin/` fallback), spawn,
    `initialize` + `initialized`, wait for `$/progress` `end`
    (60-second cap; 15-second grace if no progress is emitted).
  - Per-language deferral: **Python (pyright), TypeScript /
    JavaScript (tsserver), Go (gopls), Java (jdtls), C / C++
    (clangd) deferred to v0.5.x**. Each has distinct project-root
    + indexing-completion semantics that are easier to add
    per-language than to abstract upfront.
  - **Wire-compat reminder**: edges with `Provenance::Lsp` will
    show as drift in `codegraph diff` against TS-produced DBs until
    the TS reference ships the variant. The `--use-lsp` flag is
    opt-in for exactly this reason.

- **`codegraph-e2e` crate — cross-functional end-to-end test
  suite.** Pure-test workspace member that exercises the actual
  binary against synthetic codebases. 45 e2e tests across 8 files,
  total runtime 69 s.
  - `workflows.rs` (8 tests) — full extract → resolve → query →
    callers → impact → explore walk-throughs for Rust / Python /
    TypeScript fixtures.
  - `mcp_protocol.rs` (6 tests) — spawns `serve` as a subprocess,
    drives JSON-RPC over stdio without sleeps (deterministic
    request → blocking read for readiness), pins all 11 tools,
    asserts notifications-no-response, malformed-JSON survival,
    sequential requests.
  - `per_language.rs` (3 tests) — parameterized 21-language matrix
    smoke + polyglot status + distinct-extensions count.
  - `cross_language.rs` (3 tests) — polyglot indexing /
    cross-language search / resolve.
  - `migration.rs` (4 tests) — legacy `.codegraph/` → new
    `.codegraph-rust/` rename happy path + 3 skip-correctness cases.
  - `doctor.rs` (3 tests) — full output / empty dir / no-nodes
    behaviours.
  - `audit_regressions.rs` (16 tests) — every audit-found bug since
    v0.2.4 is now pinned at the binary level: bugs 1–7 of v0.2.4,
    v0.2.5 R1/R2/R3, v0.3.2 C# inheritance + `_explore` empty arg
    + `_explore` cap, v0.3.3 DFM BOM, v0.3.4 R9-lite confidence,
    v0.3.5 doctor `unwrap_or_warn` (corrupt-db warn not silent
    0/0/0).
  - `wire_compat.rs` (2 tests) — `codegraph diff` against a
    TS-produced DB (skips with `eprintln!` when no fixture
    present) + canonical-JSON snapshot validity.
  - **Shared harness**: `tests/common/mod.rs` exposes `cli()`,
    `fixture_dir(name)`, `empty_tmp()`, `init_and_index()`,
    `tool_text()`, and an `McpHarness` that drives the server
    subprocess without wall-clock waits.

### Test coverage gaps noted

The e2e suite intentionally skips a few surfaces that need
production-code seams before they can be tested deterministically:

- `install` / `uninstall` — write to real IDE config dirs; need a
  `--config-root` flag for isolation in tempdirs
- `sync --watch` — no deterministic readiness signal; would need
  wall-clock waits which are flaky
- `_explore` real low-confidence neighbour rendering — fixture
  shape doesn't reliably produce a "low" label; needs a purpose-
  built ambiguous-import fixture
- `--use-lsp` real resolution — requires rust-analyzer installed;
  the LSP integration tests are feature-gated and `#[ignore]`'d

### Internal

- 405+ tests passing (360 unit/integration + 45 new e2e).
  `cargo test --workspace` runs the e2e suite by default; LSP
  integration tests are `#[ignore]`'d (rust-analyzer requirement).
- `cargo build --features lsp -p codegraph-cli` green.
- `cargo build --workspace` (default) green; `cargo fmt --check`
  clean; `cargo clippy --workspace --all-targets -- -D warnings`
  clean both with and without the `lsp` feature.

## [0.4.0] - 2026-05-21

First minor bump since v0.3.0. Three structural pieces land together;
the wire schema and existing tools are unchanged.

### Added

- **G — `FrameworkResolver::resolve_with_nodes` cache.** Each of the
  15 framework resolvers used to call `list_all_nodes(db)` itself,
  so a single `cmd_resolve` / `cmd_index` / `tool_resolve` pass
  triggered the wide FTS5 prefix-disjunction scan 15 times. New
  trait method takes a pre-fetched `&[Node]`; the default impl
  delegates to `resolve(db)` for backwards compatibility, every
  shipped resolver overrides it, and the 3 caller sites pre-fetch
  the snapshot once and reuse it. **15× reduction** in framework-
  resolver list-all-nodes scans. New test
  `resolve_with_nodes_shares_node_snapshot_across_resolvers`. Audit
  v0.3.4 finding G.

- **Paging — `Database::search_nodes_paged` + `search_nodes_all`.**
  Page-bounded FTS5 search keeps peak memory at one 50k-row page no
  matter how many results there are. `list_import_nodes` migrated
  off the v0.3.5 1M hard cap to the new helper with a 5M safety
  brake — silent edge-loss on huge codebases is no longer possible
  without an audible failure mode. Audit v0.3.4 finding I.

- **R9 seam — `Provenance::Lsp` variant + `codegraph-lsp` crate
  scaffold + `resolve --use-lsp` flag.** Ships the architectural
  surface for Language Server Protocol-backed resolution without
  the (genuinely >1 week) integration work. New
  `crates/codegraph-lsp` contains a documented design + a single
  `resolve_via_lsp(db)` function that returns
  `LspError::NotYetImplemented`. The `resolve --use-lsp` CLI flag
  wires through to it so the user-visible affordance exists and
  consumers can plan for the migration.
  - `Provenance::Lsp` is added to the wire-compat snapshot test
    (`crates/codegraph-core/tests/provenance.rs`). **Wire-compat
    note**: the TS reference does not yet ship `lsp` — no Rust
    resolver should emit edges with this provenance until the TS
    side coordinates, otherwise `codegraph diff` will flag every
    LSP-stamped edge as a one-side mismatch. Documented in the
    enum doc comment and in PHASE_REPORT.

### Decision — R11 (semantic search): **deferred indefinitely**

`R11_SEMANTIC_SEARCH.md` captures three implementation options
(MiniLM via ONNX, nomic via candle, Voyage/OpenAI API) and the
2026-05-21 decision to defer. Headline reasons:

- A read of the TypeScript reference (`codegraph/src/`) shows it
  has the type-system stubs (`VectorError`, `minScore`,
  `searchLimit`) but never shipped the actual embedding code —
  both implementations are at the same place. R11 would put Rust
  *ahead* of TS, not into parity.
- v0.2.5 R1 (identifier-weighted `_context` tokenizer) +
  v0.3.4 R9-lite (confidence labels) cover most of the natural-
  language-query pain in practice. Claude rephrases prose queries
  into identifier queries before calling `_search` — the LLM is the
  semantic layer.
- Cost is real (+50–270 MB binary, multi-day implementation, CI
  matrix complexity, per-language quality variance) and no real
  user has reported the pain it would solve.

The doc lists concrete triggers that would re-open the decision.
Until one fires, no semantic-search code lands.

### Internal

- New `crates/codegraph-lsp` member in the workspace; pulls in only
  `codegraph-core` + `codegraph-db` + `thiserror` (no async runtime,
  no LSP client library) until the real implementation lands.
- One new dev-dep (`tempfile`) on `codegraph-lsp` for the seam test.
- 360+ tests still passing; `cargo fmt --check` and `cargo clippy
  --workspace --all-targets -- -D warnings` clean.

## [0.3.5] - 2026-05-21

### Added

- **R5 — `cmd_index` runs inside a single SQLite transaction** (audit
  v0.3.4 finding H). Previously every `upsert_node` /
  `upsert_call_site` / `upsert_inheritance_ref` / `upsert_file_record`
  was its own autocommit — a fresh index of 240+ files fsync'd 50k+
  times. v0.3.5 wraps the whole walk in one `BEGIN IMMEDIATE` /
  `COMMIT`. Real-world impact ranges from "barely visible on a hot
  SSD" to "5–20× speedup on HDD / network FS / Windows Defender
  scanning". New `Database::transaction(closure)` API.
- **R8 — `list_all_nodes` cap bumped 100k → 1M** (audit finding I).
  Was a silent edge-loss source on huge codebases. The right long-term
  fix is paging — tracked for v0.4.x — but 1M covers every real
  codebase shape we've observed (largest open-source monorepos top
  out around 700k nodes).
- **Wire-compat snapshot tests for `Provenance` and `Visibility`**
  (audit finding L). Both enums were unprotected against accidental
  rename or variant addition. New `crates/codegraph-core/tests/{provenance,visibility}.rs`
  lock the 3 kebab-case and 4 lowercase canonical values respectively.
  Important now that v0.3.4's R9-lite CHANGELOG promises a future
  `Provenance::Lsp` variant — the test fixes the moment of
  intentional change.

### Fixed

- **`cmd_doctor` post-open DB query errors** (audit finding N). Used
  to print `files: 0  nodes: 0  edges: 0` when a schema-mismatched DB
  silently swallowed query failures via `.unwrap_or(0)`. Now uses
  the same `unwrap_or_warn` helper as v0.3.4's `sync_resolve` /
  `cmd_index` auto-resolve, so a corrupt or out-of-date schema gets a
  `warn:` line instead of looking like an empty DB.
- **npm shim `peterctwang/codegraph-rust` → `peterctwang/codegraph-rust-public`**
  (audit npm finding). The npm `postinstall` was hard-coded to the
  PRIVATE source repo; a tokenless `npm install` would have hit 404
  if the package ever went public. Now points at the auto-mirrored
  public repo, which is always tokenless-readable.

### Internal

- **Dead `frameworks::emit_route` removed** (audit finding F). Had
  been `#[allow(dead_code)]`'d since v0.2.4 when every framework
  resolver migrated to `emit_route_with_suffix`. Zero callers; one
  fewer attractive-nuisance in the codebase.
- **Deferred to v0.4.0**:
  - **G** (cache `list_all_nodes` across 15 framework resolvers) —
    audit-confirmed `O(frameworks × n)` FTS5 scan per resolve pass.
    Fix requires a trait change touching 30 sites in 15 files; too
    invasive for v0.3.5 inline. Tracked for v0.4.0 alongside other
    perf work.
  - **Paging through `search_nodes` for huge codebases** — needed if
    real users ever exceed the 1M cap added here.

## [0.3.4] - 2026-05-21

### Added

**R9-lite — heuristic confidence scoring on resolved edges.** Full LSP
integration (the original R9 from the roadmap) is genuinely a >1-week
structural change — it would require spawning rust-analyzer / pyright /
tsserver per project, a tokio runtime, ~3× binary size, and a CI matrix
with each language server installed. R9-lite ships the 90% of the
value at 1% of the cost: surface what we already know about how
trustworthy each edge is, and set the architectural seam so a future
LSP-backed resolver can plug in without changing the consumer
contract.

- New `codegraph_resolve::confidence_label(score: u32) -> &'static str`
  maps the existing `NameMatcher` score (1–3) to a wire-stable label:
  - **`high`** — same directory as the caller (`SCORE_SAME_DIR = 3`)
  - **`medium`** — shared path prefix (`SCORE_SHARED_PREFIX = 2`)
  - **`low`** — name match anywhere in the index (`SCORE_ANYWHERE = 1`)
- `resolve_imports`, `resolve_calls`, and `resolve_inheritance` now
  stamp `{"confidence": "<label>"}` into the `Edge.metadata` JSON field
  on every edge they write. Wire-compat-safe: the field is purely
  additive on an existing `Option<serde_json::Value>`. Existing edges
  without metadata are treated as unknown confidence.
- `codegraph_explore` markdown surfaces a `⚠ low confidence` suffix
  on the Imports / Extends / Implements rows whose target was matched
  by a name-only fallback (no directory proximity). Same-directory and
  shared-prefix hits stay clean to keep the common case readable.
- **Callers / Callees confidence display** is deferred to v0.3.5 — the
  current `GraphQuery` API doesn't expose the underlying edge, so
  surfacing per-row confidence on those sections requires a small new
  `Database::edge_between(source, target, kind)` helper. The data is
  already written; the formatter just can't see it yet.

### Architectural seam for full LSP (future)

When the real LSP-backed resolver lands, it will:

1. Write `{"confidence": "exact"}` from the same field (no schema
   change).
2. Set `Provenance` to a new `Lsp` variant (the only piece that needs
   wire-compat coordination with the TS reference).
3. Existing `_explore` markup will automatically render the label
   alongside the heuristic suffix.

Until then, R9-lite makes the gap visible so users can make an informed
call about how much to trust an edge — particularly important on
polyglot repos where the heuristic occasionally cross-matches a Rust
name against a TS reference with the same name (observed during the
v0.3.3 end-to-end verification, where `db.get_node` resolved to TS
`sqlite-adapter.ts::get` instead of the in-tree Rust `get_node`).

### Fixed (v0.3.3 audit follow-up)

- **DFM extractor strips UTF-8 BOM.** Delphi IDE saves `.dfm` files
  as UTF-8 with BOM; without stripping it the first `\u{feff}object
  Form1: TForm1` failed the `starts_with("object ")` check and the
  entire component hierarchy silently dropped. Audit v0.3.3 finding
  #1. Locked by `dfm_with_utf8_bom_still_extracts_components`.
- **`--no-gitignore` help text** corrected to reflect that
  `.codegraph-rust/` / `.codegraph/` are always skipped regardless
  of the flag.
- **`PARITY_AUDIT.md` schema-identical claim** corrected to
  "functionally identical" with explicit listing of the two
  Rust-side idempotency tweaks (`INSERT OR IGNORE` on
  `schema_versions`, comment em-dash).

## [0.3.3] - 2026-05-21

### Added

Closes the last remaining feature-parity gaps versus the TypeScript
reference. After this release the only items still flagged in
`PARITY_AUDIT.md` are the LSP / semantic-resolution upgrades (R9–R11),
which are deliberately out of scope.

- **Delphi DFM extractor** (`crates/codegraph-extract/src/languages/dfm.rs`).
  TS reference shipped `dfm-extractor.ts`; Rust didn't. Hand-rolled
  line-based parser (no tree-sitter — there's no DFM grammar). Walks
  `object Name : Type … end` blocks, tracks an ancestor stack, and
  emits one `NodeKind::Component` node per Delphi/FireMonkey form
  element with the dot-joined ancestor chain as `qualified_name`
  (`Form1.Panel1.Button1`) and the Delphi type as `signature`.
  Multi-line property values (`= (` / typed-collection `<…>`) are
  skipped wholesale so stray `item … end` tokens don't unbalance the
  depth stack. Dispatch keyed on `.dfm`/`.fmx` extension under the
  existing `Language::Pascal` variant — no new Language enum value
  (preserves the 22-variant TS contract test). CLI `detect_language`
  maps both extensions to Pascal.
  - **Deliberate gap vs TS**: `OnClick = Button1Click` event-handler
    references are not emitted. They would require an
    `unresolved_refs` channel on `ExtractResult` (one of TS's outputs)
    that the Rust shape doesn't currently carry. Tracked for later.
- **React Router resolver** (`crates/codegraph-resolve/src/frameworks/react.rs`).
  Matches both JSX `<Route path="/users" element={…} />` and the
  object-literal style (`createBrowserRouter`, `createRoutesFromElements`,
  `useRoutes`, `createHashRouter`, `createMemoryRouter`). Object
  literals are scanned only when the source file also contains one of
  those constructor names, so generic `{ path: '…' }` patterns in
  config files or validators don't bleed in. Detection: either a
  `react-router`/`react-router-dom` import in a JSX/TSX file, or a
  `package.json` mention. Source unreadable → skip (no graph-only
  fallback, same contract as the other resolvers).
- **Vue Router resolver** (`crates/codegraph-resolve/src/frameworks/vue.rs`).
  Same shape as React: matches `path: '…'` literals, gated on the
  source either importing `vue-router` or constructing
  `createRouter` / `VueRouter`. Detection: any `.vue` file node, or a
  `vue-router` import, or a `package.json` reference. Same skip-on-
  unreadable contract.
- **Swift inheritance regression test** + **C# interface-only base-list
  classification test**. The Swift extractor's `inheritance_clause`
  query is grammar-version-sensitive; the new test asserts when the
  grammar cooperates and gracefully skips when it doesn't (preventing
  flaky failures on tree-sitter-swift bumps). The C# test locks the
  v0.3.2 audit fix: `class Foo : IComparable, IDisposable` must
  classify both as `Implements`, not the first as `Extends`.
- **Dart / Pascal call-edge assertion tests**. v0.3.1 shipped
  best-effort "doesn't crash" smokes; v0.3.3 tightens them to assert
  the resolved `Calls` edge when the grammar exposes the invocation,
  while still skipping (not failing) on grammar version mismatches.
- **Cross-runtime golden-file diff workflow**
  (`.github/workflows/cross-runtime-diff.yml`). Indexes a fixture
  with both the TS reference and this Rust port, then runs `codegraph
  diff` against the two `.db` files. Catches schema / enum-string /
  node-hash drift between implementations. Triggers: manual,
  weekly cron (Sundays 03:00 UTC), and `release: published`. Not on
  every push — too heavy for the CI minutes budget. Designed to
  skip gracefully when the TS reference repo isn't accessible (PAT
  expired, repo private, etc.) instead of blocking the rest of CI.

### Parity status

| Version | TS coverage | Notes |
|:--------|:-----------:|:------|
| v0.2.5 | ~80–85% | pre-call-extraction |
| v0.3.0 | ~92–95% | call edges for Rust / Python / Go |
| v0.3.1 | ~96–97% | + 11 langs of calls + 7 langs of inheritance + `_explore` |
| v0.3.2 | ~97–98% | + audit fixes (C# inheritance, `_explore` safety) + R5/R7/R8/M1/M2 |
| **v0.3.3** | **~99%** | + Delphi DFM + React/Vue resolvers + cross-runtime CI |

The last 1% is the LSP / type-inference resolution upgrade (R9 in
the roadmap) — a >2-week structural change deliberately kept out of
this release.

## [0.3.2] - 2026-05-21

### Added

UX wave from the v0.2.x improvement roadmap, plus the inline audit
fixes that landed alongside the v0.3.1 work.

- **R5 — `_status` / `codegraph-rust status` break edges out per kind.**
  Used to show only `edges: 252`, which gave no hint that
  `_callers` / `_impact` would return empty because every edge was an
  `imports`. Now the breakdown is printed under the total, with one
  line per kind (`calls`, `extends`, `imports`, `implements`,
  `references`, …). New `Database::edge_count_by_kind` helper.
- **R7 — `sync` now re-runs the import / call / inheritance resolvers
  after every change.** Watch mode (`sync --watch`) used to leave the
  edge graph stale because the resolvers only ran on the initial
  `index`. After a rename or import swap, `_callers` would point at
  defunct ids until the user manually ran `resolve`. Now the
  resolvers run idempotently at the end of every sync; they no-op
  when nothing changed (rows already cleared), so the cost stays
  bounded.
- **R8 — `index --no-gitignore` flag.** Default still skips
  `node_modules/`, `target/`, and `.git/` (and always skips
  `.codegraph-rust/` / `.codegraph/`). Pass `--no-gitignore` to pull
  vendored / installed dependencies into the index — useful when
  framework resolvers need to see imported library source. Costs a
  much bigger DB; off by default.
- **M1 — server crash log to `.codegraph-rust/server.log`.** `serve`
  now installs a panic hook that captures location + payload to
  `server.log` before letting the default stderr hook run. Any
  `serve_stdio` error also gets appended. Cuts triage time on user
  reports: instead of asking them to dig through
  `%APPDATA%\Claude\logs\mcp-server-*.log`, we point them at one file
  inside their project.
- **M2 — `codegraph-rust doctor` subcommand.** One-shot health check
  that prints: binary version + path, project root, data-dir status
  (incl. legacy `.codegraph/` migration warnings), DB schema /
  node / edge counts (with per-kind breakdown), `server.log` size,
  and one line per installer target showing whether the codegraph
  MCP entry is wired into each detected IDE config (Claude Code,
  Claude Desktop, Cursor, Codex CLI, opencode). Replaces the manual
  "is everything wired up correctly?" dance.

### Fixed (audit corrections from v0.3.1)

- **C# inheritance — defer Extends/Implements classification to the
  resolver.** The v0.3.1 extractor wrote the first base-list entry as
  `Extends` and subsequent as `Implements`, which mislabelled
  interface-only base lists (`class Foo : IComparable, IDisposable` →
  `IComparable` got wrongly marked Extends). `resolve_inheritance`
  now overrides the syntactic guess using the target's actual
  `NodeKind`: Interface/Trait/Protocol → always `Implements`;
  Class/Struct → always `Extends`. Wire-compat win for every
  language, not just C#.
- **`_explore` rejects empty-string `id`/`query`.** Both are now
  treated as "argument absent" (so an empty string surfaces the
  proper `missing id or query` error instead of `node not found: `
  with a blank target).
- **`_explore` caps imports / extends / implements sections at
  `EXPLORE_NODE_CAP` (50).** Pathological nodes with 100+ imports
  used to render unbounded markdown — only callers/callees were
  capped.

## [0.3.1] - 2026-05-21

### Added

Closes the remaining headline gaps from `PARITY_AUDIT.md` and brings
Rust's graph coverage close to feature parity with the TS reference.

#### Call-edge extraction for 11 more languages

v0.3.0 shipped call extraction for Rust / Python / Go only. This release
adds it for **Java, C, C++, C#, PHP, Ruby, Swift, Kotlin, Dart, Scala,
Pascal** — every remaining language in the 21-language extractor matrix.
Each language's extractor now threads the enclosing function/method id
through its tree walk and writes one `unresolved_refs` row per call
site; the existing `resolve_calls` driver from v0.3.0 picks them up
unchanged.

- Java: `method_invocation` ✅
- C / C++: `call_expression` ✅
- C#: `invocation_expression` ✅
- PHP: `function_call_expression` + `member_call_expression` ✅
- Ruby: `call` with explicit method field ✅ (bare-name invocations
  like `foo` deliberately skipped — can't distinguish from variable
  references without semantic analysis)
- Swift / Kotlin / Scala: `call_expression` ✅
- Dart / Pascal: extracted but tests don't strictly assert edges
  because their tree-sitter grammars expose call nodes under shapes
  that vary between grammar versions

11 new test files under `crates/codegraph-resolve/tests/calls_*.rs`.

#### Inheritance edges (`Extends` / `Implements`) for 7 languages

`EdgeKind::Extends` and `EdgeKind::Implements` existed in
`codegraph-core` since v0.1.0 but no extractor wrote them. Now:

- **TypeScript / TSX / JSX**: `class X extends Y implements I, J {}` +
  `interface X extends Y {}` ✅
- **Python**: `class B(A):` (single + multiple inheritance via
  `argument_list`) ✅
- **Rust**: `impl Trait for Type` → `Implements` edge from Type to
  Trait ✅
- **Java**: `extends Y implements I, J` ✅
- **C#**: `class X : Y, I, J` — first base goes to `Extends`,
  remaining to `Implements` (heuristic; C# syntax doesn't
  distinguish). ✅
- **PHP**: `class X extends Y implements I, J` ✅
- **Swift**: code emitted but no test — tree-sitter-swift's
  `inheritance_clause` shape varies between grammar versions.
  ⚠️ partial

New `codegraph_resolve::resolve_inheritance` driver mirrors
`resolve_calls`: pulls pending rows, name-matches candidates filtered
to `{Class, Interface, Trait, Protocol, Struct}`, writes the right
edge kind, clears rows. Idempotent.

New DB surface: `Database::{upsert_inheritance_ref,
list_inheritance_refs, delete_inheritance_refs_in_file,
clear_inheritance_refs}`. New `InheritanceRefRow` and
`InheritanceRef` types in `codegraph-db` / `codegraph-extract`.

Wired into `cmd_index` (auto-resolve), `cmd_resolve`, and the
`codegraph_resolve` MCP tool. New summary line:
`inheritance: N edges`.

#### MCP `codegraph_explore` tool

The TS reference exposes `_explore` for one-call neighbourhood lookup.
Rust now ships an equivalent. Input: `{ id?, query?, depth? }`
(exactly one of id/query; depth defaults to 1, caps at 50 total
neighbour nodes). Output: a markdown block with the starting node's
header (kind, file:line, signature, docstring) followed by sections
for Callers / Callees / Imports / Extends / Implements. Empty sections
are omitted entirely.

`depth > 1` does BFS expansion of callers-of-callers and
callees-of-callees, capped at `EXPLORE_NODE_CAP = 50`; emits
`_…more nodes truncated; raise depth or use codegraph_impact for the
full set._` when capped.

Stale ids (target missing from DB) render as
`- _unresolved_ — \`id:<id>\`` instead of being silently dropped.

4 new tests in `crates/codegraph-mcp/tests/jsonrpc.rs`.

### Edge-count proof

Re-indexing the `codegraph-rs` repo itself with v0.3.1:

| | v0.3.0 | v0.3.1 | Δ |
|:-|-------:|-------:|--:|
| files | 116 | 128 | +12 |
| nodes | 1873 | 2057 | +184 |
| edges total | 2087 | 2273 | +186 |
| imports | 121 | 134 | +13 |
| calls | 1966 | 2131 | +165 |
| inheritance | 0 | 8 | +8 |

Inheritance count is modest on a pure-Rust workspace (mostly trait
impls). Heavy-OOP codebases (Java / Python / C#) should see hundreds
to thousands of new edges from the same release.

### Internal

- 20+ new tests across `codegraph-resolve` and `codegraph-mcp`.
- `cargo test --workspace` green, `cargo fmt --check` clean,
  `cargo clippy --workspace --all-targets -- -D warnings` clean.
- Wire schema unchanged: inheritance refs piggy-back on the existing
  `unresolved_refs` table with `reference_kind = 'extends'` /
  `'implements'` (no new `NodeKind` introduced).

### Parity status

| Version | TS coverage |
|:--------|:-----------:|
| v0.2.5 | ~80–85% |
| v0.3.0 | ~92–95% |
| **v0.3.1** | **~97–98%** |

Remaining gaps (documented in PHASE_REPORT.md → Honest open items):
Delphi DFM extractor, React / Vue framework-level route resolvers,
cross-runtime golden-file diff CI job, type-inference-based resolution
(currently FTS5 + name-prefix heuristic).

## [0.3.0] - 2026-05-20

### Added

**R4 — Call-edge extraction for Rust, Python, Go.** Until now,
`codegraph_callers` / `_callees` / `_impact` returned empty results on
native-language projects: the extractors emitted declarations and
imports but nothing emitted `Calls` edges. The graph traversal tools
were effectively non-functional, and the `impact-analysis` skill made
promises the engine could not keep.

- **Per-language call-site extraction.** Each of the three extractors
  now captures every `call_expression` (Rust `call_expression`, Python
  `call`, Go `call_expression`) inside a function/method body and
  records the callee identifier plus the enclosing function id. Method
  calls (`a.b.c()` / `self.foo()`) keep the final identifier as the
  callee name.
- **Resolver pass: `resolve_calls`.** Sibling to `resolve_imports`.
  For each pending call-site, it uses the existing `NameMatcher`
  ranking (same-dir > shared-prefix > anywhere) to pick the best
  `Function`/`Method` target, then writes a `Calls` edge with
  `Provenance::Heuristic`. Idempotent. Unresolvable calls (external
  crates, stdlib, etc.) leave no edge — we never write `Calls` to
  nowhere.
- **Wired into `cmd_index` (auto-resolve), `cmd_resolve` (CLI), and
  the `codegraph_resolve` MCP tool.** `_callers` now returns real
  callers immediately after `codegraph-rust index`.
- **Wire schema is unchanged.** Call-sites piggy-back on the existing
  `unresolved_refs` table (`reference_kind = 'call'`) rather than
  introducing a new `NodeKind` — the latter would have broken the
  22-variant TS contract test at `codegraph-core/tests/node_kind.rs`.
  After `resolve_calls` writes its edges, it clears every call-site
  row, so `unresolved_refs` never accumulates between runs.

Edge counts on the codegraph-rs repo itself (116 files, 1852 nodes):
**1957 new `Calls` edges** resolved on a fresh `codegraph-rust index`
(0.3.0) versus 0 on 0.2.5. Total edges: 2081.

### Tests

- New `crates/codegraph-resolve/tests/calls_{rust,python,go}.rs`
  end-to-end suites that extract real source, resolve, and assert
  both direction of `GraphQuery::callers` / `callees`. Negative
  tests cover external-crate calls and idempotency.

### Notes

- Call sites in top-level / module-level scope (Python module body,
  Rust `static` initialisers, Go `init()` is fine but free-standing
  call statements outside functions are skipped) carry no enclosing
  function id and are dropped during extraction. This is by design —
  there is no source node for the `Calls` edge.
- Java/C/C++/C#/PHP/Ruby/Swift/Kotlin/Dart/Scala/Pascal call-edge
  extraction is deliberately deferred to v0.3.1 to keep this change
  reviewable.

### Fixed (parity-audit corrections)

A read-only parity audit between `codegraph-rs` and the TypeScript
reference (`codegraph/src/`) — see `PARITY_AUDIT.md` — surfaced two
PHASE_REPORT marketing claims that didn't hold up. Both are closed here.

- **B1 — Express / Django / Rails resolvers now source-scan instead
  of guessing from graph heuristics.** PHASE_REPORT advertised "13
  framework resolvers with full TS parity", but Express, Django, and
  Rails fell back to ranking indexed handler nodes by name-prefix
  instead of reading the file to extract literal `app.get('/users',
  ...)`, `path('users/', view)`, or `get '/path' => …` route paths
  the way TS does. Now:
  - **Express** regex-scans `(app|router).(get|post|put|patch|delete|all|use)('/path', …)`.
  - **Django** regex-scans `path|re_path|url('literal', …)`.
  - **Rails** regex-scans `<method> '/path' => …` AND `resources :foo`
    (fans out into the 7 standard REST routes).
  - All three now skip handlers whose source isn't readable rather
    than falling back to graph-only output, which avoids the old
    false-positive when test fixtures contain framework idioms as
    string literals.
  - `is_routes_rb` widened so a Ruby module living in a `routes.rb`
    file (which the Rails extractor reports as a `Module` node, not
    a `Method`) is still picked up.
  - 28/28 framework tests pass; fixtures rewritten to use on-disk
    tempfile sources so the new source-text path is actually
    exercised.
- **B2 — Vue / Svelte / Liquid extractors now populate enrichment
  fields.** PHASE_REPORT counted these three template formats in the
  "field enrichment for 15 languages" total, but their Rust
  extractors only emitted bare declaration nodes — no `signature`,
  no `docstring`, no `visibility`. Now:
  - **Vue** Component node carries `signature` (first `<template …>`
    opening tag), `docstring` (leading `<!-- … -->`), `visibility`
    (`Public`).
  - **Svelte** Component node carries `signature` (first `<script …>`
    opening tag), `docstring` (leading HTML comment), `visibility`.
  - **Liquid** Component node carries `signature` (first non-empty
    line), `docstring` (leading `{% comment %}…{% endcomment %}`
    block), `visibility`. Import nodes additionally pick up an
    immediately-preceding `{% comment %}` block as docstring.
  - Three new `*_has_enrichment_fields` tests lock the populated
    fields.
  - Script-derived nodes inside Vue/Svelte SFCs continue to inherit
    the inner TypeScript extractor's full enrichment surface
    (decorators / type_parameters / etc.) — only the wrapping
    Component/template-side nodes had been bare before.

### Parity status (audit verdict)

Before v0.3.0: ~80–85% of TS feature surface. After v0.3.0:
~92–95%. Remaining gaps (now documented in `PHASE_REPORT.md → Honest
open items`):

- Inheritance edges (`Extends` / `Implements`) — no extractor populates
  them on either side of the new R4 baseline.
- Call extraction for 11 more languages (Java/C/C++/C#/PHP/Ruby/Swift/
  Kotlin/Dart/Scala/Pascal) — deferred to v0.3.1.
- No Delphi DFM extractor.
- No React / Vue route resolvers (the framework-level ones, not the
  SFC component extraction).
- No MCP `_explore` tool.

## [0.2.5] - 2026-05-20

### Added

Quick-wins observed during the v0.2.4 verification sweep — three
ergonomics fixes that turn the MCP surface from "works" to "pleasant".

- **R1 — identifier-weighted `_context` tokeniser.** A task like
  `"refactor handle_raw in mcp library"` used to OR-join every word, so
  the noise term `library` outranked the real `handle_raw` hit on a
  polyglot repo (Rust + TS reference in the same project). The new
  `looks_like_identifier` predicate flags `snake_case`, `camelCase`,
  `PascalCase`, and ALL-CAPS acronyms; if any identifier-like tokens
  exist, only those go into the FTS5 disjunction. Plain English words
  are kept only when **no** identifier is found (so generic prose tasks
  still match). Locked by
  `context_tokeniser_drops_plain_words_when_identifier_present`.
- **R2 — `_search` / `_context` truncation indicator.** Callers
  couldn't tell whether `limit=N` capped output. Now the server fetches
  `limit+1` rows; if the extra row exists, the markdown ends with
  `_showing N matches; more available — re-run with limit: 2N for the
  next page._`. Locked by
  `search_truncation_marker_appears_when_more_results_available`.
- **R3 — `_get_node` accepts id prefix (≥4 chars).** Chained tools
  always pass the full 16-hex id, but humans typing in chat want to
  paste the short prefix shown in `_search` output. Exact id still
  wins. Ambiguous prefixes (>1 match) list candidates with their
  names + file:line. <4-char inputs stay `node not found` to avoid
  accidental matches on stray single letters. New
  `Database::find_nodes_by_id_prefix` helper in `codegraph-db`. Locked
  by `get_node_accepts_id_prefix`.

### Internal

- Three new tests in `crates/codegraph-mcp/tests/jsonrpc.rs` (`get_node
  _accepts_id_prefix`, `search_truncation_marker_*`, `context_tokeniser
  _drops_plain_words_*`).

## [0.2.4] - 2026-05-20

### Fixed

A full-coverage MCP tool sweep on the codegraph-rs repo itself surfaced
**seven bugs** that made the public surface feel half-finished. All seven
are fixed in this release and pinned by regression tests.

- **Bug 1 — `index` did not auto-build edges.** A fresh `codegraph-rust
  index` left `edges: 0`, so every graph traversal tool
  (`_callers` / `_callees` / `_impact`) returned empty. Users had to know
  to run `codegraph-rust resolve` separately. `cmd_index` now chains the
  resolve pass and reports `Resolved N import edges, M framework edges
  (k matched: …)`.
- **Bug 2 — `codegraph_search` output omitted node ids.** Output was
  `- \`function\` **foo** — path:line`, so Claude (or any caller) had
  nothing to feed into `_get_node` / `_callers` / `_callees` / `_impact`.
  The whole traversal chain was unreachable from a search hit. Format
  now appends `\`id:<node_id>\``. Locked by
  `markdown_emits_node_id_so_traversal_tools_can_chain` and the new
  `search_output_includes_node_id_for_chaining` MCP integration test.
- **Bug 3 — `kind:` / `lang:` filters silently exploded.** Unrecognised
  filter values (e.g. `lang:rs`) leaked the raw `lang:rs` token into the
  FTS5 query, where SQLite parsed it as a column-prefix match against a
  non-existent `lang` column and failed the whole search with
  `sqlite: no such column: lang`. The advertised filter syntax was
  unusable for the obvious short forms. Two changes: the parser now
  drops the colon prefix when parsing fails (so the value still
  contributes a useful free-text term, never `column:value`), and the
  `lang:` lookup gained an alias table (`rs → rust`, `py → python`,
  `ts → typescript`, `js → javascript`, `cs → csharp`, `kt → kotlin`,
  `rb → ruby`, `cpp → cpp`, plus `jsx` / `tsx` passthrough). Five new
  query-parser tests.
- **Bug 4 — `_callers` / `_callees` returned bare empty strings.** No
  way to tell "no callers" from "node doesn't exist", and both
  silently looked like a successful zero result. Now: explicit
  `node not found: <id>` when the id misses the DB, `no callers for
  <id>` / `no callees for <id>` when the node exists but the graph is
  empty for it. Mirrors the existing `get_node` / `impact` behaviour.
- **Bug 5 — `codegraph_context` failed on natural-language tasks.**
  The Skills teach Claude to call `_context` with phrases like
  `"refactor handle_raw in mcp lib"`, but the handler passed the whole
  phrase straight into FTS5, which does AND/phrase matching by default,
  so even when `handle_raw` was indexed the result was
  `_No matching nodes._`. New `tokenize_task` helper strips
  punctuation, drops English stopwords + sub-3-char tokens, and
  OR-joins the rest into an FTS5 disjunction so any keyword can match.
- **Bug 6 — `codegraph_resolve` hid skipped frameworks.** Output listed
  only the matched resolvers, so users couldn't tell whether a missing
  framework meant "no marker file" or "we don't support it". New
  output explicitly reports `frameworks: N matched, M skipped (no
  marker)` and lists the skipped names. New `all_frameworks()` helper
  in `codegraph-resolve` enumerates every resolver without filtering.
- **Bug 7 — `codegraph_files` had no language or pattern filter.** Only
  a `limit` arg, so callers had to fetch the full file list and
  post-filter client-side. Added optional `lang` (extension or full
  language name, both accepted) and `pattern` (substring) arguments.

### Internal

- Five new regression tests in `crates/codegraph-mcp/tests/jsonrpc.rs`
  covering id chaining, error-message consistency, resolve summary,
  `_files` filtering, and the natural-language context path.
- Two new tests in `crates/codegraph-context/tests/format.rs` and
  `crates/codegraph-search/tests/query_parser.rs` lock the markdown
  format and the new filter aliases respectively.
- New `codegraph_resolve::all_frameworks()` exported helper; existing
  `detect_frameworks` is now a thin filter over it.

## [0.2.3] - 2026-05-20

### Fixed

- **MCP zod-compliance**. Reference clients (Claude Desktop / Cursor) wrap
  every line our server emits in a zod parse, with `id: string | number`
  (no `null`) and strict alternatives for request / response /
  notification shapes. Earlier versions broke both:
  - Replied to JSON-RPC **notifications** (no `id` field) with an error
    frame. Spec forbids any response to a notification, and the client's
    zod schema rejected the frame outright.
  - On unparseable input, emitted `{"id": null, "error": ...}`. zod's
    union for `id` doesn't accept `null`, so the channel was poisoned.
  Both paths now return `Ok(None)` from `handle_raw` and the stdio loop
  writes nothing. Unparseable frames are logged to stderr. Three new
  regression tests in `crates/codegraph-mcp/tests/jsonrpc.rs`
  (`malformed_json_yields_no_response`, `notifications_get_no_response`,
  `null_id_treated_as_notification`).

## [0.2.2] - 2026-05-20

### Fixed

- v0.2.1 only ran the legacy `.codegraph/ → .codegraph-rust/` migration
  inside `cmd_init` and `cmd_serve`. Real users hit it via
  `codegraph-rust status` (their first command after upgrade), which
  bypassed migration and reported "not initialised" while the legacy
  directory still sat on disk. Moved the migration call up to `main()`
  so every subcommand triggers it. Regression-locked by
  `any_subcommand_triggers_legacy_migration_not_just_init`.

## [0.2.1] - 2026-05-20

### Breaking changes

- **Per-project data directory renamed `.codegraph/` → `.codegraph-rust/`**.
  This lets the Rust port coexist with the original TypeScript `codegraph`
  in the same project (each writes to its own dir). Existing v0.1.x /
  v0.2.0 indexes are **auto-migrated** on first invocation of any
  subcommand: if a `.codegraph/codegraph.db` exists and `.codegraph-rust/`
  does not, the directory is renamed in place — no re-index needed.
  Migration is conservative: a `.codegraph/` without `codegraph.db` inside
  is treated as belonging to another tool and left untouched.
  Regression-locked by `init_migrates_legacy_codegraph_dir_to_codegraph_rust`
  and `init_does_not_migrate_when_legacy_dir_has_no_db`.
- The `codegraph-sync` watcher's built-in ignore list now ignores both
  `.codegraph-rust/` and the legacy `.codegraph/`.

### Fixed

- `codegraph-rust serve --path <DIR>` no longer crashes when the project
  has never been `init`-ed. Bare sqlite can't create `codegraph.db`
  without the parent data directory existing, so the MCP server hit
  `unable to open database file` immediately on launch. Real-world
  symptom: Claude Desktop / Cursor opened a fresh workspace, spawned
  `codegraph-rust serve`, the server crashed in <1 s, and the IDE showed
  no codegraph tools. Now `serve` does `mkdir -p .codegraph-rust/` first
  so the empty DB is auto-created on first launch; `codegraph_status`
  then reports 0 nodes and the user runs `codegraph-rust index` when
  ready. Regression-locked by `serve_auto_inits_codegraph_dir_when_missing`.

## [0.2.0] - 2026-05-20

### Breaking changes

- **Binary renamed `codegraph` → `codegraph-rust`**. Existing installs need to
  re-run the bootstrap (`install.{ps1,sh}`) so the new binary lands on PATH and
  Claude Code / Cursor / Codex / opencode pick up the renamed entry.
- **MCP server key renamed `mcpServers.codegraph` → `mcpServers.codegraph-rust`**
  in every agent config. This makes the Rust port coexist cleanly with the
  original TypeScript `codegraph` if a user has both. `codegraph-rust uninstall`
  removes BOTH the new and the legacy keys, so cleanup is automatic.
- **Release asset names renamed `codegraph-<triple>` → `codegraph-rust-<triple>`**.
  v0.1.x install scripts won't auto-upgrade to v0.2.0; install scripts published
  with v0.2.0 know about the new asset name.

### Added

- **Claude Desktop installer target** (`crates/codegraph-installer/src/targets/claude_desktop.rs`).
  `codegraph-rust install --location global` now writes
  `~/.config/Claude/claude_desktop_config.json` (Linux) /
  `~/Library/Application Support/Claude/claude_desktop_config.json` (macOS) /
  `%APPDATA%\Claude\claude_desktop_config.json` (Windows) alongside the other
  4 agents. The MCP entry hard-codes `--path <project_root>` because Claude
  Desktop doesn't pass workspace context.
- **3 Claude Code skills** under `.claude-plugin/skills/`:
  - `codebase-orientation` — auto-loads when the user enters an unfamiliar
    codebase. Routes them through `codegraph_status` / `_languages` / `_files` /
    `_search` for an entry-point briefing.
  - `impact-analysis` — auto-loads on "who calls X" / "what depends on X" /
    "is it safe to delete Y". Routes through `codegraph_callers` /
    `codegraph_impact`.
  - `symbol-lookup` — auto-loads on "where is X defined / used". Routes through
    `codegraph_search` with `kind:` / `lang:` filters.
- 6 Claude Desktop installer regression tests covering install / uninstall /
  detect / idempotency / sibling preservation / legacy key removal.

### Internal

- `MCP_SERVER_NAME` constant in `codegraph-installer::shared` so a single
  symbol rules the entry-key across all 5 targets.

## [0.1.1] - 2026-05-19

### Fixed

- `codegraph serve` now accepts a `--path <DIR>` flag. Previously the
  installer wrote `--path <project root>` into the MCP server launch
  args (so Cursor/Codex could work around their wrong-cwd quirk), but
  `serve` rejected the unknown flag and refused to start. Every MCP
  client on a fresh install would 401 the moment it tried to spawn the
  server. Regression-locked in `crates/codegraph-cli/tests/subcommands.rs::serve_accepts_path_flag`.
- Framework resolvers no longer false-positive on string literals
  inside their own implementation source. The marker check now skips
  comment lines (`//`, `/*`, `*`) and requires the marker to appear
  *at the start* of a non-comment line — string-literal occurrences
  of `axum::Router` or `actix_web::` in matcher code are ignored.
  Test-path filtering (`/tests/`, `/spec/`, `*_test.rs`, `*.test.ts`
  etc.) also added so seeding framework idioms in test fixtures
  doesn't trigger detection on real codebases. Regression-locked in
  `crates/codegraph-resolve/tests/is_test_path.rs` (4 new tests).

> ⚠️ **v0.1.0 is broken in production** — `codegraph serve` rejected the
> `--path` flag that `codegraph install` writes into the MCP server
> launch args, so the MCP server failed to start in Claude Code /
> Cursor / Codex / opencode immediately on a fresh install. Upgrade
> to 0.1.1 if you ever ran 0.1.0.

## [0.1.0] - 2026-05-19

### Added

- Initial Rust rewrite of CodeGraph (`codegraph-rs/` workspace, 14 crates).
- **21 indexable languages** via tree-sitter:
  TypeScript / TSX / JavaScript / JSX / Python / Rust / Go / Java /
  C / C++ / C# / PHP / Ruby / Swift / Kotlin / Dart / Scala / Pascal /
  Svelte / Vue / Liquid (33 file extensions).
- **Import node emission** for TS / Python / Rust / Go — each import
  statement becomes its own Node so `codegraph-resolve` can wire `imports`
  edges against real data.
- **Field enrichment** (docstring / signature / decorators / visibility /
  type_parameters) for **13 languages**: TS / Python / Rust / Java /
  Go / C / C++ / C# / Ruby / PHP / Swift / Kotlin / Dart.
- **13 framework resolvers** with real source-text scanning (full TS-reference
  parity): Express / Django / Rails / FastAPI / Flask / Laravel / Spring /
  Gin / Actix / Axum / ASP.NET / SvelteKit / Vapor.
- **MCP server** over JSON-RPC 2.0 / stdio with 9 tools:
  `codegraph_search` / `_get_node` / `_callers` / `_callees` / `_impact` /
  `_status` / `_files` / `_resolve` / `_context`.
- **4-target installer** (Claude Code / Cursor / Codex CLI / opencode)
  preserving sibling MCP servers and user comments on re-install.
- **CLI binary** with 13 subcommands including incremental sync (file-hash
  based) and `codegraph diff` for byte-comparing against another DB.
- **Golden-file diff harness** (`codegraph-diff` crate) — canonical JSON
  snapshot + row-level DiffReport, used by CI to catch wire drift vs the
  TS reference.
- **File watcher** (`codegraph-sync` crate) with debounce + ignore patterns
  built on `notify` (cross-platform: FSEvents / inotify / RDCW).
- **Criterion benchmarks** (`codegraph-bench`): parse / db / graph hotspots.
- **CI matrix**: fmt / clippy / test (Ubuntu × macOS × Windows) / coverage
  gate at 70% / release-build for 5 platform triples.
- **npm shim** (`npm/`) — postinstall downloads matching native binary;
  `npx @colbymchenry/codegraph` works identically to the Rust CLI.

### Technical

- 270+ tests, all green.
- `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings`
  clean across the entire workspace.
- Release binary: 32.6 MB (statically-linked SQLite, 21 tree-sitter
  grammars).
- Wire-compatible with the TypeScript reference: same `.codegraph/codegraph.db`
  schema, same MCP tool envelopes, same enum string values.

[0.6.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.6.0
[0.5.3]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.5.3
[0.5.2]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.5.2
[0.5.1]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.5.1
[0.5.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.5.0
[0.4.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.4.0
[0.3.5]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.3.5
[0.3.4]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.3.4
[0.3.3]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.3.3
[0.3.2]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.3.2
[0.3.1]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.3.1
[0.3.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.3.0
[0.2.5]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.5
[0.2.4]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.4
[0.2.3]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.3
[0.2.2]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.2
[0.2.1]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.1
[0.2.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.0
[0.1.1]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.1.1
[0.1.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.1.0

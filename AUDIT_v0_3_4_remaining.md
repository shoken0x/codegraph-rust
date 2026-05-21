# v0.3.4 remaining-work + code quality sweep

Read-only health check after R9-lite ships. Time-boxed ~20 min. Skips
items already triaged in `AUDIT_v0_3_3.md` (DFM BOM, `_explore` wording,
`cmd_doctor` `unwrap_or(0)`, etc.).

## 🔴 Must fix before tagging v0.3.5

| # | Issue | Location | Severity | Fix complexity |
|:-:|:------|:---------|:--------:|:---------------|
| A | **README and plugin.json advertise "10 tools" — actual is 11 (`_explore` shipped v0.3.1).** End-user surface lies about the product. | `README.md:37-40`, `.claude-plugin/plugin.json:5,37`, `PHASE_REPORT.md:75,427,228` | Medium (user-visible) | 3 × one-line edits |
| B | **`resolve_imports`/`resolve_calls`/`resolve_inheritance` errors silently swallowed with `.unwrap_or(0)` in BOTH `cmd_index` auto-resolve AND `cmd_sync`'s `sync_resolve`.** Same anti-pattern audit-v0.3.3 caught in `cmd_doctor`, but here on the *primary* index path. A schema bug, OOM, or DB lock would print "+0 imports, +0 calls, +0 inheritance" with no diagnostic. | `crates/codegraph-cli/src/main.rs:287-289` (sync), `:650-652` (index) | Medium | `match` arms; ≤10 min |
| C | **3 plugin Skills out of date.** `codebase-orientation/SKILL.md:39` references `.codegraph/` (project uses `.codegraph-rust/` since v0.2.1). All three skills only cite 4–6 tools and never mention `codegraph_explore` (the most useful one for orientation). | `.claude-plugin/skills/*/SKILL.md` | Medium (Claude follows these) | 15-min rewrite |
| D | **`codegraph-resolve/src/lib.rs:18-23` doc says "current extractors don't yet emit `Import` nodes, so running [`resolve_imports`] against a freshly indexed real project is effectively a no-op."** False since v0.1.0 (TS/Py/Rs/Go emit imports; Liquid since v0.3.0). This is the user-facing rustdoc on the only public entry point of the resolve crate. | `crates/codegraph-resolve/src/lib.rs:8-28` | Medium (docs) | 5-min rewrite |
| E | **`PHASE_REPORT.md` headline still says "Released v0.2.5"** despite 4 inline releases since. Section 0a-0g lists "still open" items that are all closed (DFM extractor, React/Vue resolvers, `_explore` tool, call edges for non-Rust langs, inheritance edges). | `PHASE_REPORT.md:5,200-232` | Low (docs but high visibility) | 15-min update |

## 🟡 Nice-to-fix (v0.3.5+)

| # | Issue | Location | Notes |
|:-:|:------|:---------|:------|
| F | `frameworks::emit_route` (`#[allow(dead_code)]` since v0.2.4) is genuinely unused. All 15 resolvers call `emit_route_with_suffix` instead. Delete it. | `crates/codegraph-resolve/src/frameworks/mod.rs:139-188` | -50 LOC of dead code |
| G | **15 framework resolvers each call `list_all_nodes()` once or twice per `cmd_resolve` pass — each pulls **every node** in the DB via a `name:a* OR name:b* OR …` FTS5 query capped at 100,000.** On a 100k-node monorepo that's ~30 full scans per `resolve` invocation. `cmd_resolve` could fetch once and pass the slice down. | `crates/codegraph-resolve/src/frameworks/mod.rs:123-134`, called from each `frameworks/*.rs` | O(frameworks × n); real cost on big repos |
| H | **No batch INSERT transactions.** `cmd_index` calls `db.upsert_node` per node and `db.upsert_edge` per edge in a tight loop (`main.rs:757-769ish`, each a separate `conn.execute`). On a 50k-node index that's 50k autocommits. Wrapping `run_index`'s file-loop in a single `tx` would 5-20× index speed. | `crates/codegraph-db/src/lib.rs:86,270` + caller pattern | Performance |
| I | **`100_000` row cap in `list_all_nodes` / `list_import_nodes` is a hard ceiling on a 1M-node project.** No paging fallback. Silent truncation = silent edge loss. | `crates/codegraph-resolve/src/lib.rs:125`, `frameworks/mod.rs:133` | Scalability |
| J | **`cmd_sync` watch loop fires re-index + re-resolve on every event** (acknowledged in v0.3.3 audit Likely #6 but still open). | `crates/codegraph-cli/src/main.rs:394-402` | Performance |
| K | **Inconsistent error reporting.** Mixed `eprintln!` (cli `main.rs:587,594,753`, mcp `lib.rs:62`) with `println!` warnings (`main.rs:215,219,223`). No `tracing` / `log` anywhere in workspace. Per-crate decision was probably intentional ("we don't pull tokio in"), but the **prefix convention** ("warn:", "skip", "⚠", "✗") is not uniform. | various | Low |
| L | **`Provenance` enum has no wire-compat contract test** under `codegraph-core/tests/`. R9-lite CHANGELOG promises adding a `Lsp` variant later — without a snapshot test, a casual reorder will silently break TS DB diff. `Visibility` likewise untested. | `crates/codegraph-core/tests/` (4 files cover `NodeKind`/`EdgeKind`/`Language`/node-edge JSON) | Wire-compat gap |
| M | **Regex `.unwrap()` on hard-coded patterns in 15 resolvers + 3 extractors.** Infallible at compile time but offends consistency. Move to `once_cell::sync::Lazy<Regex>` w/ `expect("BUG: hard-coded regex")` — at least the message is honest. | listed in grep above; ~40 sites | Code health |
| N | `.unwrap_or(0)` on `node_count`/`edge_count`/`distinct_file_paths` in `cmd_status` (`main.rs:528`) has the same triage-blindness as the doctor case but on the user-facing `status` subcommand. | `crates/codegraph-cli/src/main.rs:528` | Same as B |
| O | **`PARITY_AUDIT.md:127-134` `Could not verify` re cross-runtime `codegraph diff`** still open. CI cross-runtime workflow exists (v0.3.3) but the actual TS-DB-vs-Rust-DB row diff is gated on the workflow not skipping. | `PARITY_AUDIT.md:127-134` | Verification debt |
| P | **Sync watcher debounce drift.** `Watcher::start(..., 500ms)` already debounces but `cmd_sync` then processes the *single* drained event one at a time — never coalesces a burst. (Audit-v0.3.3 Likely #6, still open.) | `main.rs:391-402` | Already documented |

## 🟢 Code health observations (not bugs)

- **Doc/comment cleanup needed at**: `codegraph-resolve/src/lib.rs:8-28` (lies about extractor capability), `PHASE_REPORT.md:5-20,200-232` (Phases section frozen at v0.2.5), `PARITY_AUDIT.md:127` (`could not verify` outdated by v0.3.3 CI workflow).
- **Dead code candidates**: only `frameworks::emit_route` (1 fn). No other `#[allow(dead_code)]` in the workspace.
- **Test gaps**: `cmd_doctor`, `--no-gitignore`, `install_server_log_panic_hook`, `cmd_sync` auto-resolve (R7), `edge_count_by_kind`, `Provenance`/`Visibility` wire enums, `_explore` 50-edge truncation marker, MCP graceful-degradation on schema-mismatch DB.
- **TODOs/FIXMEs/HACKs/XXXs in source**: ZERO outside one test fixture string (`extract_kotlin.rs:130` uses `TODO()` as Kotlin source code, not a marker). Clean.
- **Public surface**: `Database`, `McpServer`, `NameMatcher` lack doc examples; `DbErrorMsg` is `struct` not `pub(crate)` but used only internally (`mcp/src/lib.rs:793`) — could be `pub(crate)`.
- **Build/packaging**: `Cargo.toml` workspace is tidy. Only 3 workspace deps (`serde`, `serde_json`, `thiserror`); per-crate deps are minimal. No `tokio`. No `walkdir` feature-bloat. No unused workspace member.
- `.gitignore` covers `target/`, both `.codegraph*/` sandbox dirs, npm artifacts, coverage. Solid.

## 📦 Per-category findings

### Stale docs / comments
- `codegraph-resolve/src/lib.rs:8-28` — see D.
- `PHASE_REPORT.md` — see E. Also `:75` ("**10 tools**"), `:228-231` ("No MCP `_explore` tool"), `:200-232` (the entire "0a-0g still-open" block is now closed).
- `README.md:37-40` — see A. Ten tools listed; should be eleven.
- `.claude-plugin/plugin.json:5,37` — see A.
- `crates/codegraph-resolve/src/frameworks/mod.rs:119-122` module-level comment claims "`list_import_nodes` uses [this trick] in `lib.rs`" — true but assumes reader has read both files; would benefit from naming it the "synthetic-FTS-bucket-list" idiom.

### Dead code
- `frameworks::emit_route` (`crates/codegraph-resolve/src/frameworks/mod.rs:139`) — see F. Only consumer in any branch is the test file `frameworks_tests.rs` (verified by grep). Delete.
- No other dead-code allowances exist.

### TODOs / FIXMEs
None. The only `TODO` hit (`extract_kotlin.rs:130`) is a Kotlin source-code fixture string, not a code marker.

### Error handling
- 6 `.unwrap_or(0)` sites in `cli/src/main.rs` (B, N + the existing doctor case).
- Tight `regex!(…).unwrap()` cluster (40+ sites) — see M.
- `eprintln!` vs `println!` inconsistency — see K.
- `mcp/src/lib.rs:72` `raw_id.cloned().unwrap()` is guarded by `is_none() || is_null()` two lines up (safe).
- `codegraph-context/src/lib.rs:9-45` writes to a `String` with `.unwrap()` — infallible, fine.

### Performance
- Per-framework O(n) full-graph scan — see G.
- 100k row cap on the FTS5 list helpers — see I.
- No batching transactions in index path — see H.
- Sync watcher fires per-event — see J/P.
- `db.search_nodes` constructs a fresh prepared statement per call (`codegraph-db/src/lib.rs:466`); no `prepare_cached` use anywhere in the codebase.

### Public API
- `Database`, `McpServer`, `NameMatcher`, `PathAliases` constructors un-exampled.
- `DbErrorMsg` (`mcp/src/lib.rs:793`) could be `pub(crate)`.
- `confidence_label` is rightly `pub` (R9-lite seam), but `confidence_metadata` could be `pub(crate)`.

### Test gaps
- See 🟢 observations. The Doctor + sync auto-resolve + `--no-gitignore` cases all need at least a `assert_cmd::Command` smoke test under `crates/codegraph-cli/tests/`.
- `Provenance` / `Visibility` need a `serde_json::to_string(&V::Public).unwrap() == "\"public\""`-style contract test next to the existing `node_kind.rs`/`edge_kind.rs`.

### Build / packaging
- All deps current. No unused `[workspace.dependencies]`. Workspace package version pinned to `0.3.4`.
- Suggest pinning `walkdir`, `sha2`, `anyhow`, `clap` versions through `workspace.dependencies` (currently per-crate) so the next version-bump is one commit, not 13.

### Wire-compat coverage
- ✓ NodeKind / EdgeKind / Language: covered (`codegraph-core/tests/`).
- ✗ Provenance: untested (see L).
- ✗ Visibility: untested.
- ✓ `Edge.metadata` confidence field: locked by R9-lite unit test (per CHANGELOG).

### Recent regression checks
- **`codegraph diff` against an old TS DB**: code path intact (`codegraph-diff` crate, 6 tests). No actual cross-runtime run-on-this-repo has been recorded in PARITY_AUDIT — see O.
- **npm shim `install-binary.js`**: hard-codes `peterctwang/codegraph-rust` (private repo) at line 31. README profile A points users at `peterctwang/codegraph-rust-public` (line 19). If npm package ships, the postinstall URL targets the **wrong** repo — users without a PAT will hit 404. Probably intentional (npm package is for contributors with token access), but worth confirming and adding a comment.
- **`install --location global` after Claude Desktop**: registry walks 5 targets (`claude`, `claude_desktop`, `cursor`, `codex`, `opencode`). `claude_desktop.rs:12` notes "no per-project variant — global only" — Local-location install on this target is a no-op? Worth a test.
- **Plugin Skills**: see C. All three need refresh — `_explore` exists, `.codegraph-rust/` is the real dir.

## Ship verdict

**CONDITIONAL — three doc-only fixes are essentially free; one real bug
(B) is one-`match` away.**

### Pre-tag fixes (≤30 min combined)
1. **A** — bump "10 tools" → "11 tools" + add `codegraph_explore` to the listed names in `README.md:37`, `plugin.json:5,37`, `PHASE_REPORT.md:75`.
2. **B** — replace `.unwrap_or(0)` on 3 `resolve_*` calls in `sync_resolve` and `cmd_index` auto-resolve with a `match` printing the error.
3. **D** — rewrite the `codegraph-resolve` rustdoc top-of-`lib.rs` to drop the "extractors don't emit Imports" claim and add a one-liner about the `confidence` metadata field (since R9-lite landed there).

### v0.3.5 candidates (real work)
1. **C** — Skills refresh (15 min).
2. **E** — PHASE_REPORT.md rewrite (15 min).
3. **H** — wrap `run_index` in a `Database::transaction` (medium; needs `&mut self` or a `with_tx` closure helper). 5-20× speedup justifies it.
4. **G** — single-fetch `list_all_nodes` shared across frameworks during `cmd_resolve` (medium; threads a `&[Node]` through `FrameworkResolver::resolve`).
5. **F** — delete `emit_route` (5 min).
6. **L** — add Provenance/Visibility wire tests (10 min).
7. **N** — fix `cmd_status` `.unwrap_or(0)` (5 min).
8. **J/P** — sync watcher event coalescing (deferred from v0.3.3 audit).
9. **I** — paged `list_all_nodes` (deferred until someone hits the cap).

### v0.3.6+ / nice-to-have
- `tracing` crate adoption + structured spans (K).
- `prepare_cached` on hot SQLite statements.
- Cross-runtime DB diff actually run on a real shared repo, results pasted into PARITY_AUDIT (O).
- `--target` flag on `codegraph install` (PHASE_REPORT promises it but only `--location` exists in clap).

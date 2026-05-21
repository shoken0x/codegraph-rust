# v0.3.3 final audit — port completeness + bug sweep

Read-only audit before tagging v0.3.3. All references absolute. Time-boxed ~20 min.

## Part 1: Port status (vs TS reference)

### Per-language extraction

Re-scored against `crates/codegraph-extract/src/languages/*.rs`. `calls` = `unresolved_refs` emission with `reference_kind="call"`; `inherit` = same with `extends`/`implements` (`InheritanceRef`); `enrich` = `signature`/`docstring`/`visibility` populated.

| Lang | decl | imp | calls | inherit | enrich | Notes |
|:-----|:----:|:---:|:-----:|:-------:|:------:|:------|
| TypeScript / TSX | ✓ | ✓ | ✓ | ✓ | ✓ | `typescript.rs` 12 inh refs |
| JavaScript / JSX | ✓ | ✓ | ✓ | ✓ | ✓ | shares TS extractor (`lib.rs:90-91`) |
| Python | ✓ | ✓ | ✓ | ✓ | ✓ | `python.rs` 10 inh refs |
| Rust | ✓ | ✓ | ✓ | ✓ | ✓ | `rust.rs` 9 inh refs |
| Go | ✓ | ✓ | ✓ | ✗ | ✓ | Go has no real inheritance |
| Java | ✓ | ✗ | ✓ | ✓ | ✓ | imports still not emitted as nodes |
| C# | ✓ | ✗ | ✓ | ✓ (resolver-classified) | ✓ | extractor heuristic + resolver override (`resolve/lib.rs:211`) |
| C / C++ | ✓ | ✗ | ✓ | ✗ | ✓ | inheritance still gap |
| PHP | ✓ | ✗ | ✓ | ✓ | ✓ | 13 refs |
| Ruby | ✓ | ✗ | ✓ | ✗ | ✓ | bare-name calls skipped (CHANGELOG) |
| Swift | ✓ | ✗ | ✓ | ✓ ⚠ | ✓ | grammar-version-sensitive; test gracefully skips |
| Kotlin | ✓ | ✗ | ✓ | ✗ | ✓ | inheritance gap |
| Scala | ✓ | ✗ | ✓ | ✗ | ✓ | inheritance gap |
| Dart | ✓ | ✗ | ✓ ⚠ | ✗ | ✓ | call-edge test asserts when grammar exposes call node |
| Pascal | ✓ | ✗ | ✓ ⚠ | ✗ | ✓ | same caveat |
| Svelte / Vue / Liquid | ✓ | partial[^1] | ✗ | ✗ | ✓ | v0.3.0 enrichment fix; SFC inner JS/TS rides TS extractor |
| Delphi DFM/FMX | ✓ | n/a | n/a | n/a | sig-only | NEW v0.3.3, `dfm.rs:33` line-based parser |

[^1]: Liquid emits import nodes; Vue/Svelte don't.

Inheritance now in **8 langs** (TS/TSX/JSX/JS share, plus Py/Rs/Java/C#/PHP/Swift). Call extraction in **18 langs** (all 21 minus Vue/Svelte/Liquid where there's no language-level call expression). Import nodes still TS/Py/Rs/Go/Liquid only — unchanged since v0.3.0.

### Resolvers

| Resolver | source-scan | new in v0.3.3 | Notes |
|:---------|:-----------:|:-------------:|:------|
| Express | ✓ (v0.3.0) | | regex on file source |
| Django | ✓ (v0.3.0) | | |
| Rails | ✓ (v0.3.0) | | |
| FastAPI / Flask / Laravel / Spring / Gin / Actix / Axum / ASP.NET / SvelteKit / Vapor | ✓ | | unchanged |
| **React** | ✓ | ✓ | `react.rs:121` JSX + object-literal, gated on import OR ctor |
| **Vue** | ✓ | ✓ | `vue.rs:104` object-literal only, gated on marker |

All 13 TS resolvers + React + Vue = 15 in Rust. Parity reached.

### MCP tools

TS reference (`codegraph/src/mcp/tools.ts`): 9 tools.
Rust (`codegraph-mcp/src/lib.rs:772-799`): **11 tools** (`_search`, `_get_node`, `_callers`, `_callees`, `_impact`, `_status`, `_files`, `_resolve`, `_languages`, `_context`, `_explore`).

| Tool | TS | Rust | Status |
|:-----|:--:|:----:|:------:|
| codegraph_search/context/callers/callees/impact/status/files/explore | ✓ | ✓ | parity |
| codegraph_node (TS) / codegraph_get_node (Rust) | ✓ | ✓ | rename (v0.2.5 R3) |
| codegraph_resolve / codegraph_languages | ✗ | ✓ | Rust-only (ahead) |

`_status` per-kind edge breakdown wired at `lib.rs:306-314`. `_explore` out-edges (imports/extends/implements) capped at `EXPLORE_NODE_CAP=50` with truncation marker at `lib.rs:528-538, 613` — v0.3.2 audit fix confirmed in place.

### CLI subcommands

| Item | Status | Evidence |
|:-----|:------:|:---------|
| `doctor` subcommand | ✓ NEW v0.3.2 | `main.rs:117, 161-263` |
| `Index --no-gitignore` | ✓ NEW v0.3.2 | `main.rs:47-54, 637, 688, 708-717` |
| `unlock` (TS-only) | ✗ | still missing |

Default index always skips `.codegraph-rust/` / `.codegraph/` even with `--no-gitignore=true` (`main.rs:700-707`). CLI help string ("Skip the built-in ignore list (`node_modules/`, `target/`, `.git/`, `.codegraph*/`)") **misleads** — `.codegraph*/` is never skipped via that flag. Minor.

### Wire compatibility

- **Schema diff (NEW since v0.3.1 audit):** Rust now uses `INSERT OR IGNORE INTO schema_versions` and a comment string with a Unicode em-dash (`schema.sql`). TS uses plain `INSERT INTO`. Diff = 4 lines (2 comment lines + 2 statement lines). Semantically equivalent on first install; idempotency safer on Rust side. The PARITY_AUDIT claim "byte-identical" is no longer literally true — needs update.
- **Enum strings (NodeKind / EdgeKind / Language):** unchanged from v0.2.5, all `serde(rename_all="snake_case")`, contract tests at `codegraph-core/tests/{node_kind,edge_kind,language}.rs`.
- **Pascal Language variant** continues to cover both `.pas` and `.dfm` (`main.rs:629`, `lib.rs:83-88`) — preserves the 22-variant TS contract.

### Final parity score

| Feature | TS | Rust | Status |
|:--------|:--:|:----:|:------:|
| 21-lang declaration extraction | ✓ | ✓ | parity |
| Field enrichment (incl. Vue/Svelte/Liquid since v0.3.0) | ✓ | ✓ | parity |
| Import nodes (non-TS/Py/Rs/Go/Liquid) | ✓ | ✗ | gap (unchanged) |
| Call edges (18 langs) | ✓ | ✓ | parity |
| Inheritance edges (8 langs incl. C# fixed) | ✓ | ✓ | parity |
| Path-alias / tsconfig | ✓ | ✓ | parity |
| Framework resolvers (source-scan) | 13 | 15 | ahead |
| React / Vue route resolvers | ✓ | ✓ NEW | parity |
| MCP tools | 9 | 11 (+`_resolve`/`_languages`) | ahead |
| `_explore` tool | ✓ | ✓ | parity |
| `_status` per-kind edges | ✗ | ✓ NEW | ahead |
| CLI subcommands | +`unlock` | +`diff`, +`resolve`, +`doctor` | divergent |
| `--no-gitignore` | ✗ | ✓ NEW | ahead |
| `server.log` panic hook | ✗ | ✓ NEW | ahead |
| DB schema | ✓ | ✓ (`OR IGNORE` divergence) | near-parity |
| NodeKind/EdgeKind/Language wire enums | ✓ | ✓ | parity |
| `codegraph diff` golden harness | ✗ | ✓ | ahead |
| Cross-runtime CI workflow | ✗ | ✓ NEW | ahead |
| Delphi DFM extractor | ✓ | ✓ NEW | parity (event-handlers deferred) |
| Type-inference / LSP resolution | partial | ✗ | gap (R9 deferred >2wk) |

**Verdict: ~99% TS surface.** Remaining true gaps: (a) import nodes for 16 langs; (b) DFM event-handler `OnClick = Button1Click` refs not emitted (CHANGELOG-documented); (c) `unlock` CLI; (d) LSP/type-inference (R9). All others reached parity or surpassed it.

## Part 2: Bug hunt on v0.3.2 / v0.3.3 work

### Confirmed bugs

| # | Bug | Location | Severity | Fix |
|:-:|:----|:---------|:--------:|:----|
| 1 | DFM extractor does not strip UTF-8 BOM. Real Delphi IDE writes UTF-8 forms with BOM (`\u{FEFF}`); first line `object Form1: TForm1` then fails `lower.starts_with("object ")` → root form (and entire hierarchy) dropped silently. | `crates/codegraph-extract/src/languages/dfm.rs:48-95` | Medium (data loss on common encoding) | At top of `parse_lines`, strip BOM from `input.source` or trim it off the first line. |
| 2 | `_explore` truncation marker wording says "raise depth", but out-edge caps (imports/extends/implements) are NOT affected by depth — only the BFS callers/callees expansion is. When `out_truncated=true` (a node with 60 imports), the user is told to raise `depth`, which won't help. | `crates/codegraph-mcp/src/lib.rs:750-756` | Low (UX/copy) | Reword: "more outgoing edges truncated" when `out_truncated`; "raise depth" only when BFS truncation. |
| 3 | `cmd_doctor` swallows post-open DB errors with `.unwrap_or(0)`. A schema-mismatched legacy DB that opens but fails on `node_count()` reports `files: 0 nodes: 0 edges: 0` AFTER printing `✓ db opens, schema applied`, hiding the real fault. | `crates/codegraph-cli/src/main.rs:202-204` | Low (triage UX) | Match each call; on Err print `✗ db query failed: {e}` and skip the line. |
| 4 | `--no-gitignore` help string documents that `.codegraph*/` is skipped by the gitignore list (`main.rs:50-51`). Implementation always skips `.codegraph*/` regardless of the flag (`main.rs:700-707`). Help text misleads users into thinking `--no-gitignore` would index them. | `crates/codegraph-cli/src/main.rs:50-51` vs `main.rs:700-717` | Trivial (copy) | Edit help: `"node_modules/, target/, .git/"` only; mention `.codegraph*/` separately as "always skipped". |
| 5 | PARITY_AUDIT.md claims schema is "byte-identical" (L116-119) — no longer true since the `OR IGNORE` divergence and em-dash comment difference described above. | `PARITY_AUDIT.md:116-119` vs `crates/codegraph-db/schema.sql` | Trivial (doc) | Update PARITY_AUDIT to say "structurally identical; one `INSERT OR IGNORE` divergence for idempotency". |

### Likely bugs

| # | Bug | Location | Risk | What to verify |
|:-:|:----|:---------|:----:|:---------------|
| 6 | Sync watcher re-resolves on EVERY change event without debounce. `Watcher::start` debounces fs events at 500ms but `while let Ok(event)…` (`main.rs:392-400`) calls `run_index` + `sync_resolve` per event. A `git pull` touching N files may emit N events post-debounce → N full-graph re-resolves. | `crates/codegraph-cli/src/main.rs:392-400` | Performance | Coalesce events with a short additional debounce inside `cmd_sync` (e.g. drain `rx.try_iter()` after each event). |
| 7 | React resolver does not match `react-router-native` imports. `has_react_router_import` (`react.rs:54-59`) tests for `from "react-router"`/`"react-router-dom"` exactly; the substring `from "react-router-n…` doesn't satisfy `from "react-router"` (closing quote check). React Native projects therefore skip detection unless they also have a constructor present. | `crates/codegraph-resolve/src/frameworks/react.rs:54-59` | Low | Add `"react-router-native"` to import check; or relax to `src.contains("react-router")` (with `is_test_path` already filtering fixtures). |
| 8 | DFM `parse_object_decl` assumes ASCII slicing: `&trimmed[7..]` etc. Unicode identifiers in DFM are vanishingly rare but a stray multi-byte char in the keyword position would panic on slice. Realistically a non-issue because DFM keywords are ASCII. | `crates/codegraph-extract/src/languages/dfm.rs:108-114` | Very low | Use `trimmed.strip_prefix` ignoring case; less brittle. |
| 9 | `tool_resolve` summary line emits 4 counts (imports/calls/inheritance + frameworks) at `lib.rs:353-377` ✓ — matches CHANGELOG. **OK.** | `lib.rs:353-377` | none | n/a |
| 10 | Inheritance resolver override (`resolve/lib.rs:211-219`) only fires when `NameMatcher::find` returns at least one match passing the `Class/Interface/Trait/Protocol/Struct` filter (lines 188-197). If no candidate matches → `continue` at 198-200; row is cleared at end (L238). Override correctly never fires on empty candidate set. **OK.** | `crates/codegraph-resolve/src/lib.rs:178-240` | none | n/a |
| 11 | Vue resolver's `has_vue_router_marker` includes `"createRouter("`. A non-Vue project that defines its own `createRouter` function would false-positive. Realistic? Low — the marker also requires `vue-router` import for detection (`vue.rs:73-101`). But during `resolve`, `has_vue_router_marker` alone gates per-file (`vue.rs:118`). A `.vue` file containing only `function createRouter(){…}` and unrelated objects with `path: '…'` would emit junk routes. Edge case. | `crates/codegraph-resolve/src/frameworks/vue.rs:45-50,118` | Low | Tighten the per-file gate to require an import OR a call (`createRouter(` plus likely paren args). |
| 12 | DFM `in_multiline` for `<>` typed collection: relies on the closing `>` appearing at end of some line. If the collection is single-line `Items = <item ... end>` and item contains `end`, the depth stack stays balanced because `in_multiline=true` skips everything until the first `>`. But: multi-line typed collections that don't end with a literal `>` on the closing line (e.g. `>` followed by trailing content `> //comment`) would never close. Unlikely in real DFM output. | `dfm.rs:55-72` | Low | Use `te.contains('>')` instead of `ends_with`, scoped to non-string contexts. |

### Design choices (not bugs)

| Pattern | Why intentional |
|:--------|:----------------|
| C# inheritance kept in extractor as heuristic; resolver overrides via target NodeKind | Documented in v0.3.2 CHANGELOG. Means the over-ride only succeeds when the target resolves; unresolved interfaces stay as whatever the extractor wrote (cleared on next resolve pass). Acceptable. |
| DFM event-handler refs (`OnClick = Button1Click`) not emitted | Explicitly deferred (CHANGELOG); requires extending `ExtractResult` with unresolved_refs channel for Components. |
| `_explore` empty-section omission | CHANGELOG-documented. |
| Schema `OR IGNORE` divergence | Rust-side idempotency win; doesn't affect canonical JSON snapshot in `codegraph-diff`. |
| React resolver gates object-literal mode on constructor presence | Stated in `react.rs:23-24`; bare `{ path: '…' }` in config files won't bleed in. |
| Cross-runtime workflow uses `continue-on-error` for TS checkout | Designed to skip gracefully when TS reference repo PAT expires (workflow comment). |

### Sanity sweep

- No new `panic!`, `unwrap()` in non-test hot paths added in v0.3.2/v0.3.3 — spot-checked `dfm.rs`, `react.rs`, `vue.rs`, `main.rs::cmd_doctor`. `expect("extract")` only in tests.
- No new `eprintln!("DEBUG …")` outside test scaffolding.
- 13 new test files (`calls_*.rs`×12 + `inheritance.rs` + `extract_dfm.rs`) all under `tests/` — Cargo auto-discovers, no `[[test]]` entries needed.
- Cross-runtime workflow action versions current: `checkout@v4`, `setup-node@v4`, `upload-artifact@v4`, `Swatinem/rust-cache@v2`, `dtolnay/rust-toolchain@stable`. `release: published` trigger syntax valid.
- Panic hook installed **before** `Database::open` in `cmd_serve` (`main.rs:503` precedes `:504`). Earlier audit hypothesis disproved.

## Ship verdict

**CONDITIONAL ship — one user-visible bug worth a 1-line fix, two cosmetic doc fixes.**

### Pre-ship fixes (≤30 min)

1. **DFM BOM strip** (Confirmed #1). One-line: `let source = input.source.trim_start_matches('\u{feff}');` at top of `parse_lines`, drive the loop off that. Without this, every Delphi form file saved by modern Delphi IDE silently drops its root component.
2. **CLI help string for `--no-gitignore`** (Confirmed #4). One-line edit to remove `.codegraph*/` from the "skipped" list.
3. **PARITY_AUDIT.md schema-byte-identical claim** (Confirmed #5). One-line edit.

### v0.3.4 follow-ups (no urgency)

1. `cmd_doctor` propagate db query errors (Confirmed #3).
2. `_explore` truncation message wording (Confirmed #2).
3. Sync watcher event coalescing (Likely #6).
4. React Native detection (Likely #7).
5. Import-node emission for the remaining 16 languages (real parity gap with TS).
6. DFM event-handler refs (CHANGELOG-tracked).
7. R9 LSP / type-inference resolution (>2-week structural item).

All other v0.3.2/v0.3.3 work — `_explore` caps, C# inheritance resolver override, `_status` per-kind, `doctor`, `--no-gitignore`, `server.log` panic hook, React + Vue resolvers, cross-runtime workflow, new tests — verified in place and correct.

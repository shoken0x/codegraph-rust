# Phase status — codegraph-rs

Tracks progress against [`RUST_REWRITE_PLAN.md`](../codegraph/RUST_REWRITE_PLAN.md).

## ✅ Phases 0–5 complete · Rounds 1–3 enrichment done

**14 crates · 295 tests passing · `cargo fmt --check` clean · `cargo clippy --workspace --all-targets -- -D warnings` clean.** Release binary 33.58 MB.

## Crates delivered

| Crate | Tests | Notes |
|:------|------:|:------|
| `codegraph-core` | 18 | NodeKind / EdgeKind / Language / Node / Edge — wire-compatible with TS |
| `codegraph-db` | 9 | rusqlite bundled + FTS5; +`distinct_file_paths` / `nodes_in_file` / `edge_count` / `file_hash` / `delete_nodes_in_file` / `upsert_file_record` |
| `codegraph-extract` | 146 | **21 languages live** + 4 templates. Import-node emission for TS/Py/Rs/Go. **Field enrichment** live for **15 languages**: TS / Py / Rs / Java / Go / C / C++ / C# / Ruby / PHP / Swift / Kotlin / Dart / **Scala** / **Pascal**. JS / JSX / TSX share TS extractor; locked by dedicated regression tests |
| `codegraph-graph` | 6 | callers / callees / impact_radius BFS |
| `codegraph-search` | 6 | `kind:` / `lang:` query parser → FTS5 |
| `codegraph-context` | 4 | markdown / JSON formatter |
| `codegraph-sync` | 8 | notify-based watcher with debounce |
| `codegraph-resolve` | 37 | path aliases + name matcher + **13 framework resolvers** with real source-text scanning |
| `codegraph-installer` | 26 | 4 targets: Claude / Cursor / Codex (TOML) / opencode (JSONC) |
| `codegraph-mcp` | 10 | JSON-RPC stdio + **10 tools** (added `codegraph_languages`) |
| `codegraph-cli` | 19 | clap with **13 subcommands** including **incremental sync** + **`codegraph diff`** wiring the golden-file harness |
| `codegraph-diff` | 6 | Golden-file harness (dump → canonical JSON → row-level DiffReport) |
| `codegraph-bench` | n/a | 3 criterion suites |
| **Total** | **250** | All green |

## Progress over time

| Snapshot | Crates | Tests | MVP % |
|:---------|------:|------:|:----:|
| Phase 1 MVP | 4 | 36 | ~12% |
| End Round 1 (multi-agent Phases 2–5) | 12 | 155 | ~35% |
| End Round 2 (Import nodes + frameworks + diff + field enrichment) | 14 | 216 | ~60% |
| End Round 3 (13 frameworks + 9-lang enrichment + incremental sync) | 14 | 250 | ~75% |
| End Round 3.5 (13-lang enrichment + `codegraph diff` CLI) | 14 | 270 | ~80% |
| **End Round 4 (15-lang + JS/JSX/TSX locked + npm wrapper + CHANGELOG + `codegraph_languages`)** | **14** | **295** | **~88%** |

## Multi-agent execution log (cumulative)

| Phase | Agents | Outcome |
|------:|-------:|:--------|
| 1 R1 | 2 | 5 langs (c/cpp/cs/php/rb) + file watcher |
| 1 R2 | 4 | 4 installer targets |
| 1 R3 | 2 | resolve crate + 3 SFC templates |
| 1 R4 | 2 | 3 frameworks + 4 final langs |
| 2 R1 | 2 | Import-node emission + 5 more frameworks |
| 2 R2 | 1 | Extractor field enrichment (4 langs) |
| 3 R1 | 2 | 5-lang field enrichment + 5 more frameworks (13 total = TS parity) |
| 3.5 | 1 | PHP/Swift/Kotlin/Dart enrichment (13 langs total) |
| **4** | **2** | **Scala/Pascal enrichment + JS/JSX/TSX lockdown (15 langs total)** |
| **Total** | **18 agents** | All ✅ |

## Plan completion by phase

| Phase | State |
|:------|:------|
| 0 — TDD basecamp | ✅ 100% |
| 1 — Core MVP | ✅ 100% |
| 2 — Graph / Search / Context | ✅ 100% |
| 3 — MCP + 4 installer targets | ✅ 100% |
| 4 — 21 languages + **13** framework resolvers + 4 templates + **15-lang** extractor enrichment | ✅ **~100%** (TS parity on framework count; 15 mainstream langs enriched; JS/JSX/TSX share TS extractor with regression locks; only 3 template formats remain bare-name by design) |
| 5 — Watcher + benchmarks + multi-platform CI + incremental sync + golden-file diff harness | ✅ 100% |

## Framework resolvers (13 — full TS parity)

| Framework | Language | Detection | Path extraction |
|:----------|:---------|:----------|:----------------|
| Express | JS/TS | name prefix HTTP-verb | filename heuristic |
| Django | Python | `urls.py` | per-handler |
| Rails | Ruby | `config/routes.rb` | RESTful naming |
| FastAPI | Python | `from fastapi import` | regex `@router.get("/...")` |
| Flask | Python | `from flask import` | regex `@app.route(..., methods=[...])` |
| Laravel | PHP | `composer.json` / `routes/` | regex `Route::get("/...")` |
| Spring | Java | `@RestController` | regex `@GetMapping(...)` |
| Gin | Go | `gin.New()` | regex `r.GET("/...")` |
| Actix | Rust | `use actix_web` | builder `.route(...)` + proc-macro `#[get("...")]` |
| Axum | Rust | `use axum` | regex `.route("/...", get(...))` |
| ASP.NET | C# | `[ApiController]` | regex `[HttpGet("/...")]` + class `[Route("/...")]` |
| SvelteKit | (any) | `src/routes/` | filename routing + `+server.ts` exports |
| Vapor | Swift | `import Vapor` | regex `app.get("/...")` |

## CLI subcommands (13)

```
codegraph init      / uninit
codegraph index     (full re-index)
codegraph sync      (incremental, hashes file content, only re-extracts changed)
codegraph sync --watch  (live, debounced)
codegraph status    files / nodes / edges counts
codegraph query     FTS5 with kind:/lang: filters
codegraph files     list indexed paths
codegraph context   markdown context for a task
codegraph affected  impact_radius BFS
codegraph resolve   imports + framework resolution
codegraph diff <other.db>          drift report vs another DB (exit 1 on drift)
codegraph diff <other.db> --snapshot   dump current DB as canonical JSON
codegraph serve     MCP server over stdio
codegraph install   write MCP config to 4 agents
codegraph uninstall reverse install
```

## MCP tools shipped (10)

`codegraph_search` / `codegraph_get_node` / `codegraph_callers` / `codegraph_callees` /
`codegraph_impact` / `codegraph_status` / `codegraph_files` / `codegraph_resolve` /
`codegraph_languages` / `codegraph_context`

## Field enrichment matrix (15 / 21 languages)

| Field | TS | JS¹ | TSX¹ | JSX¹ | Py | Rs | Java | Go | C | C++ | C# | Ruby | PHP | Swift | Kotlin | Dart | Scala | Pascal |
|:------|:--:|:---:|:----:|:----:|:--:|:--:|:----:|:--:|:-:|:---:|:--:|:----:|:---:|:-----:|:------:|:----:|:-----:|:------:|
| docstring | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| signature | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| decorators | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | N/A | N/A | N/A | ✅ | N/A | ✅ | ✅ | ✅ | ✅ | ✅ | ✅² |
| visibility | partial | partial | partial | partial | _-prefix | ✅ | ✅ | case | static | label | ✅ | deferred | ✅ | ✅ | ✅ | _-prefix | ✅ | ✅ |
| type_parameters | ✅ | ✅ | ✅ | ✅ | N/A | ✅ | ✅ | ✅ | N/A | ✅ | ✅ | N/A | N/A | ✅ | ✅ | ✅ | ✅ | ✅ |

¹ JS / TSX / JSX share the TS extractor; behaviour locked by dedicated regression tests in `tests/extract_{js,tsx,jsx}.rs`.
² Pascal directives (`inline;`, `overload;`) surfaced as decorators.

**Remaining bare-name by design:** Svelte / Vue / Liquid templates. These are HTML/XML-like markup, not structured-symbol languages; component name + import edges are everything that makes sense.

## Honest open items

1. **Cross-runtime golden-file diff**: harness exists, fixture pipeline still
   to be wired (run TS + Rust against the same repo, diff their DBs in CI).
2. **Real MCP smoke** against Claude Code / Cursor: not yet performed
   on a real install.
3. **GitHub Release artifact**: CI matrix exists but no remote push.
4. **Resolver field-name resolution** still relies on FTS5 lookup, not type
   inference.
5. **Only the 3 template formats** (Svelte/Vue/Liquid) emit bare-name nodes
   — by design, since they're markup, not symbol languages.

## CI matrix (`.github/workflows/ci.yml`)

- `fmt` (Ubuntu)
- `clippy --workspace -- -D warnings` (Ubuntu)
- `test --workspace` (Ubuntu × macOS × Windows)
- `coverage` (`cargo llvm-cov` hard gate at 70%)
- `release-build` matrix:
  - x86_64-pc-windows-msvc
  - x86_64-apple-darwin
  - aarch64-apple-darwin
  - x86_64-unknown-linux-gnu
  - aarch64-unknown-linux-gnu

`bench.yml` runs criterion on PRs touching hot crates.

## How to run

```powershell
cd codegraph-rs

cargo test --workspace                                  # 295 tests
cargo clippy --workspace --all-targets -- -D warnings   # zero warnings
cargo fmt --all --check                                 # zero diffs
cargo bench -p codegraph-bench

cargo run -p codegraph-cli -- init
cargo run -p codegraph-cli -- index           # full
cargo run -p codegraph-cli -- sync            # incremental (file-hash based)
cargo run -p codegraph-cli -- sync --watch    # live
cargo run -p codegraph-cli -- resolve         # imports + 13 framework resolvers
cargo run -p codegraph-cli -- query "kind:function calculateTotal"
cargo run -p codegraph-cli -- install --location local
cargo run -p codegraph-cli -- serve           # MCP server over stdio
```

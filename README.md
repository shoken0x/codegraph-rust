# codegraph-rs

Rust rewrite of [CodeGraph](../codegraph). Local-first code-intelligence
library, CLI, and MCP server. Parses any supported language with tree-sitter,
stores symbols + edges in SQLite (FTS5), and exposes the knowledge graph to
AI agents (Claude Code, Cursor, Codex CLI, opencode) over MCP.

> The TypeScript source in `../codegraph/` is **not modified**. This workspace
> is an independent, sibling rewrite; the two evolve in lockstep until the
> Rust binary supersedes the npm package.

## Status

Phase | Scope | State
:-----|:------|:------
0 | TDD basecamp + tree-sitter spike | ✅ done
1 | Core MVP — TS/JS/Python index + CLI | ✅ done
2 | Graph traversal + FTS5 search + Markdown context | ✅ done
3 | MCP server + 4-agent installer (Claude / Cursor / Codex / opencode) | ✅ done
4 | Languages 6→11 (Rust/Go/Java + C/C++/C#/PHP/Ruby) + resolve | 🚧 in flight
5 | File watcher + criterion benchmarks + multi-target CI release | ✅ done

## Workspace layout

```
crates/
  codegraph-core/        # NodeKind / EdgeKind / Language / Node / Edge enums + structs
  codegraph-db/          # rusqlite + bundled SQLite + FTS5; schema.sql is source of truth
  codegraph-extract/     # tree-sitter parsers, one file per language under languages/
  codegraph-graph/       # BFS callers / callees / impact radius (cycle-safe)
  codegraph-search/      # query parser ("kind:function lang:python foo") + FTS5 search
  codegraph-context/     # markdown / JSON formatter for MCP context tool
  codegraph-sync/        # notify-based file watcher with debounce + ignore patterns
  codegraph-resolve/     # import / path-alias / name resolution (writes Imports edges)
  codegraph-installer/   # AgentTarget trait + 4 implementations + shared JSON/TOML helpers
  codegraph-mcp/         # JSON-RPC 2.0 over stdio with 5 tools
  codegraph-cli/         # clap-based bin: codegraph init / index / serve
  codegraph-bench/       # criterion benchmarks (parse / db / graph)
```

## Build, test, run

```powershell
# All unit + integration tests
cargo test --workspace

# Lints + formatter
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check

# Benchmarks
cargo bench -p codegraph-bench

# Use the local build as the CLI
cargo run -p codegraph-cli -- init
cargo run -p codegraph-cli -- index
cargo run -p codegraph-cli -- serve   # MCP server over stdio
```

## TDD discipline

Every PR follows **Red → Green → Refactor**. See
[`../codegraph/RUST_REWRITE_PLAN.md`](../codegraph/RUST_REWRITE_PLAN.md) §4
for the full ruleset. Hard rules:

- Tests live alongside the crate they cover (`tests/` per crate).
- No `pub fn` without a corresponding `#[test]`.
- Coverage gate (CI): core crates ≥ 70% line coverage.
- Benchmark gate (CI): no individual bench may regress > 20% vs baseline.

## Wire compatibility with the TS reference

The on-disk `.codegraph/codegraph.db` schema and the MCP tool JSON shapes are
**byte-compatible** with the TypeScript implementation. A user can swap the
npm `codegraph` for the Rust binary without re-indexing or reconfiguring
their agent.

Pinned via contract tests:
- `crates/codegraph-core/tests/{node_kind,edge_kind,language,node_edge}.rs`
  pin every enum string and struct field name to the TS reference.
- `crates/codegraph-db/tests/db_smoke.rs` pins the migrated table set.
- `crates/codegraph-mcp/tests/jsonrpc.rs` pins the JSON-RPC envelope shape.

## Distribution (Phase 5)

GitHub Actions release matrix (`.github/workflows/ci.yml`):

- `x86_64-pc-windows-msvc`
- `x86_64-apple-darwin`
- `aarch64-apple-darwin`
- `x86_64-unknown-linux-gnu`
- `aarch64-unknown-linux-gnu`

Each produces a single static binary (rusqlite `bundled` feature). The npm
`@colbymchenry/codegraph` shim is preserved; its `postinstall` script
downloads the matching platform binary so existing users keep `npm i -g`.

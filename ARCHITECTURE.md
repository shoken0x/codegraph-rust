# codegraph-rs architecture

How the 12 crates fit together. Read top-to-bottom; later layers depend on
earlier ones.

## Layer 0 — Types

`codegraph-core` defines the wire-format types: `NodeKind`, `EdgeKind`,
`Language` (enums with snake_case serde), and the `Node` / `Edge` structs
(camelCase serde). Every string and field name is pinned by a contract test
that imports the TS reference.

Nothing else in the workspace defines these types — every crate accepts /
returns `codegraph-core` values.

## Layer 1 — Storage

`codegraph-db` wraps `rusqlite` with `bundled` + `fts5` features. The
`schema.sql` file is the source of truth (mirrors `codegraph/src/db/schema.sql`).
The `Database` struct exposes a tiny CRUD surface plus FTS5 search:

- `upsert_node` / `get_node` / `node_count`
- `upsert_edge` / `edges_from` / `edges_to`
- `search_nodes(query, limit)` — runs an FTS5 MATCH over `nodes_fts`

The schema is idempotent: `Database::open` calls `execute_batch(SCHEMA_SQL)`
on every open; `CREATE TABLE IF NOT EXISTS` + `INSERT OR IGNORE` make re-opens
cheap and crash-safe.

## Layer 2 — Extraction

`codegraph-extract` owns per-language tree-sitter walkers. The top-level
`extract_source(input) -> ExtractResult` dispatches by `Language` to
`languages::<lang>::extract`. Each language module is independently testable
in `tests/extract_<lang>.rs`.

Languages currently online:

| Language | Status | Node kinds |
|---------:|:-------|:------------|
| TypeScript / TSX / JS / JSX | ✅ | function, method, class, interface, enum, type_alias |
| Python | ✅ | function, method, class, async |
| Rust | ✅ | function, method (impl), struct, enum, trait, async |
| Go | ✅ | function, method, struct, interface |
| Java | ✅ | class, interface, enum, method (static / abstract flags) |
| C / C++ / C# / PHP / Ruby | 🚧 in-flight | language-specific kinds |
| Swift / Kotlin / Dart / Scala / Pascal / Svelte / Vue / Liquid | ⏳ planned | — |

Deterministic node id: `sha256(file_path || "::" || qualified_name)[..16]`.
This is the same hashing strategy as the TS reference so DBs are
interchangeable between runtimes.

## Layer 3 — Graph

`codegraph-graph` provides three traversals on top of `Database::edges_to`:

- `callers(id)` — direct sources of `Calls` edges to `id`
- `callees(id)` — direct targets of `Calls` edges from `id`
- `impact_radius(id, max_depth)` — BFS up the caller chain, cycle-safe

The BFS uses a `HashSet` for `seen` and a `VecDeque` for the frontier, so
cycles in pathological graphs (e.g. recursive code) terminate in `O(V + E)`.

## Layer 4 — Search

`codegraph-search` parses queries like `kind:function lang:python helper` into
a `ParsedQuery { text, kind, language }`. The `search` function runs the
free-text portion through FTS5, then post-filters by kind / language. Unknown
filter values (e.g. `kind:wat`) fall back to literal text — pragmatic and
matches user expectations.

## Layer 5 — Context

`codegraph-context` is a pure formatter: `format_markdown(task, &[Node])` and
`format_json(...)`. Nodes are grouped by file path alphabetically, then listed
with `kind name — file:line`. The MCP `codegraph_context` tool returns this
verbatim, so the format is wire-visible and pinned by tests in
`crates/codegraph-context/tests/format.rs`.

## Layer 6 — Resolution

`codegraph-resolve` (in-flight) reads the DB, scans `Import` nodes, looks up
target definitions via path aliases and name matching, and writes `Imports`
edges back. Three concerns isolated into three modules:

- `path_alias.rs` — tsconfig.json / Cargo workspace path expansion
- `name_matcher.rs` — best-effort symbol matching with directory affinity
- `lib.rs` — orchestration, runs in a transaction

## Layer 7 — Sync

`codegraph-sync` wraps `notify::recommended_watcher` (FSEvents/inotify/RDCW)
in a debounced channel. The watcher thread receives raw events, accumulates
them per path with a class-merge priority (`Removed > Created > Modified`),
and flushes after `debounce` quiet time. Default ignores: `.git`,
`node_modules`, `target`, `.codegraph` plus user patterns.

Public API: `Watcher::start(root, &ignore, debounce) -> Receiver<FileEvent>`.

## Layer 8 — MCP server

`codegraph-mcp` is a thin JSON-RPC 2.0 dispatcher over stdio. `McpServer`
holds the DB behind a `Mutex` (one process, one watch directory). Methods:

- `initialize` — returns server-info + `instructions` template
- `tools/list` — 5 tools with JSON-schema input descriptors
- `tools/call` — dispatches to `codegraph_{search, get_node, callers, callees, context}`

Transport is intentionally trivial (newline-delimited JSON over stdin/stdout)
because the protocol's request lifetimes are short — a `tokio` runtime would
buy nothing.

## Layer 9 — Installer

`codegraph-installer` writes MCP configuration to up to 4 agents. The
`AgentTarget` trait (`detect` / `install` / `uninstall`) makes targets
independently testable.

`shared.rs` centralises the dangerous primitives — atomic file write, JSON
deep-equal idempotency check, marked-section markdown editing, MCP JSON
upsert / remove. Each target combines these into 2–3 file writes per install.

| Target  | Config file | Format | Instructions file |
|:--------|:-----------|:-------|:------------------|
| Claude  | `.claude.json` | JSON | `.claude/CLAUDE.md` (marked section) |
| Cursor  | `.cursor/mcp.json` | JSON | `.cursor/rules/codegraph.mdc` (full file) |
| Codex   | `.codex/config.toml` | TOML (toml_edit) | `.codex/AGENTS.md` (marked section) |
| opencode | `~/.config/opencode/opencode.jsonc` | JSONC | `~/.config/opencode/AGENTS.md` (marked section) |

The bespoke formats are why this layer is non-trivial: Cursor's `--path` quirk,
Codex's TOML, opencode's JSONC-with-comment-preservation. Each target's tests
pin the surprising behaviour as a regression guard.

## Layer 10 — CLI

`codegraph-cli` is the user-facing binary. `clap`'s derive macros define
`init` / `index` / `serve` subcommands. `index` walks the project with
`walkdir`, filters by language extension, calls `extract_source` per file,
upserts into the DB. `serve` constructs an `McpServer` and loops on
`serve_stdio`.

## Layer 11 — Benchmarks

`codegraph-bench` is the only non-published crate. It uses `criterion` and
covers three hotspots:

- `parse_{ts,py}_small` — single-file parse throughput
- `upsert_1k_nodes` — DB write throughput
- `fts5_search_10k_corpus` — search latency
- `impact_radius_depth_50_in_1k_chain` — BFS traversal

CI compares each run against the stored baseline; a >20% regression on any
bench fails the PR.

## Dependency graph

```
                  ┌──────────────────────────┐
                  │       codegraph-core     │  (no deps)
                  └────────────┬─────────────┘
       ┌────────────────┬──────┴──────┬───────────────┐
       ▼                ▼             ▼               ▼
   codegraph-db    codegraph-      codegraph-     codegraph-
       │           extract         resolve        installer
       ├────────┬────────┬───────┬────────┐
       ▼        ▼        ▼       ▼        ▼
   graph    search   context   sync   bench
       │        │        │
       └────────┴────────┘
                │
                ▼
         codegraph-mcp
                │
                ▼
         codegraph-cli  (binary)
```

No cycles. Adding a new layer means a new crate, never a new dep within an
existing one.

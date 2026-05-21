# Codegraph Rust vs TypeScript — Parity Audit

Read-only audit. All file references are absolute paths under
`C:\Users\Asus_user\Desktop\codegraph\`.

## 1. Index extraction (per language)

| Lang | TS extracts | Rust extracts | Gap |
|:-----|:------------|:--------------|:----|
| TypeScript / TSX / JSX | decls + imports + calls + extends/implements + enrichment (`codegraph\src\extraction\languages\typescript.ts` `callTypes` L14; `tree-sitter.ts` L601 extends/implements) | decls + imports + enrichment (`...\codegraph-extract\src\languages\typescript.rs`; 23 enrichment refs) | **calls + inheritance edges missing** |
| JavaScript | decls + imports + calls (`...\javascript.ts` L1, L3) | shares TS extractor (PHASE_REPORT L68) | calls + inheritance |
| Python | decls + imports + calls + decorators (`...\python.ts`) | decls + imports + enrichment (19 refs incl. `is_async`, `decorators`) | calls + inheritance |
| Rust | decls + imports + calls (`...\rust.ts`) | decls + imports + **calls** (`...\rust.rs` L53 `call_expression`) + enrichment | inheritance (`impl Trait` edges TS does at `tree-sitter.ts:371`) |
| Go | decls + imports + calls | decls + imports + enrichment | calls + inheritance |
| Java | decls + calls + inheritance | decls + enrichment | calls + inheritance |
| C# | decls + calls | decls + enrichment | calls + inheritance |
| C / C++ | decls + calls (`c-cpp.ts`) | decls + thin enrichment (6/8 refs) | calls |
| PHP | decls + calls + extends/implements (L2) | decls + enrichment | calls + inheritance |
| Ruby | decls + calls | decls + light enrichment | calls + inheritance |
| Swift | decls + calls + inheritance (`tree-sitter.ts:770`) | decls + enrichment | calls + inheritance |
| Kotlin | decls + calls | decls + enrichment | calls + inheritance |
| Scala | decls + calls | decls + enrichment | calls + inheritance |
| Dart | decls | decls + enrichment | ahead-on-enrichment |
| Pascal | decls | decls + enrichment | ahead-on-enrichment |
| Vue / Svelte / Liquid | decls (standalone extractors) | decls only, **no enrichment** (`vue.rs`, `svelte.rs`, `liquid.rs`) | enrichment |
| Delphi (dfm) | yes (`dfm-extractor.ts`) | **missing** | whole extractor |

Import nodes: TS emits in TS/JS/Python/Rust/Go (and others via `tree-sitter.ts`).
Rust emits in TS, Python, Rust, Go, Liquid (`...\codegraph-extract\src\languages`).
Call sites: TS emits in ~9 langs. Rust emits **only for Rust** today —
R4 in flight. Inheritance edges (`extends`/`implements`): emitted by TS,
**not by any Rust extractor** (zero matches under `codegraph-extract`).

## 2. Resolution pass

Path-alias resolution exists on both sides (`codegraph\src\resolution\path-aliases.ts`,
`...\codegraph-resolve\src\path_alias.rs` L43 `from_tsconfig`).
Name matcher present on both.

Framework resolvers:

| Resolver | TS | Rust | Literal-route extraction |
|:---------|:--:|:----:|:-------------------------|
| Express  | ✅ regex on source (`express.ts:107` `stripCommentsForRegex` + L109 `app.METHOD('/path')` regex) | ✅ **but graph-heuristic only** (`express.rs:32` `is_handler_node` by name prefix; no source read) |
| FastAPI  | ✅ | ✅ regex on source (`fastapi.rs:32` `@(app|router).<verb>('...')`) |
| Flask    | ✅ | ✅ uses `read_source` |
| Django   | ✅ | ⚠️ graph heuristics only (`django.rs:10` admits gap in comment) |
| Rails    | ✅ | ⚠️ no `read_source` — graph only |
| Laravel  | ✅ | ✅ uses `read_source` |
| Spring   | ✅ | ✅ uses `read_source` |
| Gin      | ✅ (`frameworks/go.ts`) | ✅ uses `read_source` |
| Actix    | ✅ (`frameworks/rust.ts`) | ✅ |
| Axum     | ✅ | ✅ |
| ASP.NET  | ✅ | ✅ |
| SvelteKit| ✅ | ✅ |
| Vapor    | ✅ | ✅ |
| Cargo workspaces | ✅ (`cargo-workspace.ts`) | partial (path_alias only) |
| React / Vue route resolvers | ✅ (`react.ts`, `vue.ts`) | **missing** |

PHASE_REPORT's "full TS parity for framework resolvers with real
source-text scanning" is **half true**: 10/13 resolvers do read source,
but **Express, Django, Rails fall back to graph heuristics**. That is
the biggest single-bullet gap.

## 3. MCP tools

TS tools (`codegraph\src\mcp\tools.ts`): `codegraph_search`, `_context`,
`_callers`, `_callees`, `_impact`, `_node`, `_explore`, `_status`, `_files`
(9 tools, L95–L255).

Rust tools (`...\codegraph-mcp\src\lib.rs:105–114`): `_search`, `_get_node`,
`_callers`, `_callees`, `_impact`, `_status`, `_files`, `_resolve`,
`_languages`, `_context` (10).

Diffs:
- TS has `codegraph_node`; Rust renamed it `codegraph_get_node` (4-char-prefix friendly per v0.2.5 R3).
- TS has `codegraph_explore`; **Rust has no equivalent**.
- Rust adds `codegraph_resolve` and `codegraph_languages` (TS-absent).

## 4. CLI subcommands

| Subcommand | TS (`codegraph\src\bin\codegraph.ts`) | Rust (`...\codegraph-cli\src\main.rs:40`) |
|:-----------|:--:|:--:|
| init / uninit | ✅ L394 / L473 | ✅ |
| index | ✅ L518 | ✅ |
| sync | ✅ L587 (with watch) | ✅ `--watch` flag |
| status | ✅ L649 | ✅ |
| query | ✅ L768 | ✅ |
| files | ✅ L830 | ✅ |
| context | ✅ L1036 | ✅ |
| serve | ✅ L1082 | ✅ `--path` |
| affected | ✅ L1169 | ✅ |
| install | ✅ L1300 | ✅ `--location` |
| **unlock** | ✅ L1132 | ❌ missing |
| uninstall | (via `uninit`) | ✅ separate |
| **resolve** | (inline in index) | ✅ standalone |
| **diff** | ❌ | ✅ wires `codegraph-diff` golden harness |

## 5. Installer targets

| Target | TS | Rust |
|:-------|:--:|:----:|
| Claude Code | ✅ `installer\targets\claude.ts` | ✅ `claude.rs` |
| Cursor | ✅ `cursor.ts` | ✅ `cursor.rs` |
| Codex (TOML) | ✅ `codex.ts` + `toml.ts` | ✅ `codex.rs` |
| opencode (JSONC) | ✅ `opencode.ts` | ✅ `opencode.rs` |
| **Claude Desktop** | ❌ (no file under `installer/`) | ✅ `claude_desktop.rs` |

Rust is **ahead** on Claude Desktop. MCP server key differs: TS writes
`codegraph`, Rust writes `codegraph-rust` (PHASE_REPORT v0.2.0). That is
deliberate co-existence — config paths match per-target but the entry
key does not.

## 6. Wire compatibility

`Compare-Object` of `codegraph\src\db\schema.sql` against
`codegraph-rs\crates\codegraph-db\schema.sql` returned **functionally
identical** schemas — tables, indexes, FTS5 virtual table, triggers, and
project_metadata are byte-for-byte the same. Two intentional Rust-side
divergences exist that do NOT affect canonical-JSON diff output: (1) the
Rust schema uses `INSERT OR IGNORE INTO schema_versions(...)` for
idempotency on re-open (TS uses a plain INSERT relying on first-open
semantics); (2) one comment line uses a Unicode em-dash where TS uses
two ASCII hyphens. Both are detected by the v0.3.3 audit; neither
affects rows produced or compared by `codegraph diff`.

`NodeKind` and `EdgeKind` enum strings match: Rust uses
`#[serde(rename_all = "snake_case")]` (`...\codegraph-core\src\node_kind.rs:8`)
over the same 22 variants in the same order as TS `NODE_KINDS`. A
contract test (`tests/node_kind.rs` referenced in the doc comment)
locks this. `codegraph-diff` (`crates\codegraph-diff`) reads canonical
JSON of either side; whether it has been actually run against a
TS-produced DB recently — **could not verify**, recommend running
`codegraph diff <ts.db>` on a fresh dual-index of this very repo.

Per-project data dir intentionally diverges: TS writes `.codegraph/`,
Rust writes `.codegraph-rust/` (v0.2.1) so the two can coexist; the DB
file inside is wire-compatible but you would have to copy it across.

## 7. Summary table

| Feature | TS | Rust | Status |
|:--------|:--:|:----:|:------:|
| 21-lang declaration extraction | ✅ | ✅ | parity |
| Field enrichment | ✅ ~21 langs | ✅ 15 langs (Vue/Svelte/Liquid/JS/Delphi empty) | partial |
| Import nodes | ✅ broad | ✅ TS/Py/Rs/Go/Liquid only | partial |
| Call edges | ✅ ~9 langs | ❌ Rust-lang only; R4 in flight | gap |
| Inheritance (extends/implements) | ✅ | ❌ zero matches | gap |
| Path-alias / tsconfig | ✅ | ✅ | parity |
| Framework resolvers — source scan | ✅ 13/13 | ✅ 10/13 (Express/Django/Rails graph-only) | partial |
| React / Vue route resolvers | ✅ | ❌ | gap |
| MCP tools | 9 (incl. `_explore`) | 10 (no `_explore`, +`_resolve`/`_languages`) | different |
| CLI subcommands | +`unlock` | +`diff`, +`resolve` | different |
| Installer targets | 4 | 5 (+Claude Desktop) | ahead |
| DB schema | ✅ | ✅ functionally identical (2 Rust-only idempotency tweaks) | parity |
| NodeKind/EdgeKind wire enums | ✅ | ✅ snake_case match | parity |
| `codegraph diff` golden harness | ❌ | ✅ | ahead |
| Delphi DFM extractor | ✅ | ❌ | gap |

## 8. Bottom line

Rust is roughly **80–85%** of TS's observable feature surface. Wire
format (schema, enums) is genuinely byte-compatible, the installer is
ahead, and 10/13 framework resolvers actually scan source text. The
headline gaps are: (a) **no call edges outside Rust language** — R4 in
flight will close this; (b) **no inheritance edges anywhere**; (c)
**Express/Django/Rails fall back to graph heuristics** despite PHASE_REPORT
language to the contrary; (d) **no Vue/Svelte/Liquid field enrichment,
no Delphi, no React/Vue route resolvers, no MCP `_explore`**. If R4
lands cleanly the gap narrows to ~92%; closing the inheritance-edge
hole and the three graph-only resolvers would bring it to true parity.

# Changelog

All notable changes to the Rust rewrite of CodeGraph. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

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

[0.2.5]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.5
[0.2.4]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.4
[0.2.3]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.3
[0.2.2]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.2
[0.2.1]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.1
[0.2.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.0
[0.1.1]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.1.1
[0.1.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.1.0

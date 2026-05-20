# Changelog

All notable changes to the Rust rewrite of CodeGraph. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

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

[0.2.3]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.3
[0.2.2]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.2
[0.2.1]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.1
[0.2.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.2.0
[0.1.1]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.1.1
[0.1.0]: https://github.com/peterctwang/codegraph-rust/releases/tag/v0.1.0

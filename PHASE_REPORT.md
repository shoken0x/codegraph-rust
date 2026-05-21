# Phase status — codegraph-rs

Tracks progress against [`RUST_REWRITE_PLAN.md`](../codegraph/RUST_REWRITE_PLAN.md).

## ✅ Phases 0–5 complete · Released v0.3.4 · End-to-end Claude integration verified · ~99% TS parity

**14 crates · 360+ tests passing · `cargo fmt --check` clean · `cargo clippy --workspace --all-targets -- -D warnings` clean.** Release binary ~33.6 MB per platform.

## Releases

| Tag | What shipped |
|:----|:-------------|
| v0.1.0 | First binary release. **Broken** — `serve` rejected `--path` flag, no MCP integration worked. |
| v0.1.1 | Fix #1: `serve --path` flag. Fix #2: framework resolver self-detect false-positive. Fix #3: workflow `actions: read`. |
| v0.2.0 | Rename binary `codegraph` → `codegraph-rust`. MCP server key renamed. Claude Desktop installer target (5th). 3 Skills bundled into plugin. |
| v0.2.1 | (1) `serve` auto-init when DB missing so Claude Desktop doesn't crash on first launch. (2) Per-project data dir renamed `.codegraph/` → `.codegraph-rust/` to coexist with the TS reference. (3) Legacy `.codegraph/` auto-migrated. |
| v0.2.2 | Migration trigger moved from init/serve to `main()` so every subcommand fires it. |
| v0.2.3 | **MCP zod compliance**: drop responses for JSON-RPC notifications + parse errors (Claude Desktop's strict zod schema rejected `id: null` and any-reply-to-notification). |
| v0.2.4 | **7-bug graph + search sweep** (full-coverage MCP tool test on this repo surfaced them). #1 `index` auto-runs resolve. #2 search emits node id. #3 `lang:` / `kind:` alias table + drop colon prefix to stop FTS5 column-match explosion. #4 callers/callees emit explicit not-found / no-callers strings. #5 `_context` tokenises NL task before FTS. #6 `_resolve` lists skipped frameworks. #7 `_files` gains `lang` + `pattern` filters. |
| v0.2.5 | **UX polish wave** (R1–R3 from the v0.2.4 verification observations). R1 `_context` tokeniser weights identifier-like tokens over plain English words. R2 `_search` / `_context` print `more available` marker when results were truncated. R3 `_get_node` accepts 4-char id prefix; ambiguous prefixes list candidates. |
| v0.3.0 | **R4 — Call edges for Rust / Python / Go.** `_callers` / `_callees` / `_impact` finally return real results on native-language repos (0 → 1957 Calls edges on this repo). + **Parity-audit corrections (B)**: Express / Django / Rails resolvers now regex-scan source; Vue / Svelte / Liquid extractors populate enrichment. |
| v0.3.1 | **11-lang call extraction** (Java / C / C++ / C# / PHP / Ruby / Swift / Kotlin / Dart / Scala / Pascal) + **inheritance edges for 7 langs** (TS / Python / Rust / Java / C# / PHP / Swift) + **MCP `codegraph_explore`** tool. Closed PARITY_AUDIT's call-edges + inheritance gaps. |
| v0.3.2 | **R5/R7/R8/M1/M2 + audit fixes.** `_status` shows per-kind edge counts; `sync` auto-re-runs resolvers; `--no-gitignore` flag; `serve` writes panic log to `.codegraph-rust/server.log`; new `codegraph-rust doctor` health-check subcommand. Plus: C# inheritance classification now defers to target NodeKind (audit-found bug); `_explore` rejects empty-string id/query and caps every section at 50. |
| v0.3.3 | **Delphi DFM extractor + React/Vue route resolvers** (closes last two PARITY_AUDIT items) + cross-runtime golden-file diff workflow + Swift inheritance test + Dart/Pascal call assertions + DFM UTF-8 BOM strip (audit-found bug). |
| **v0.3.4** | **R9-lite — confidence scoring on resolved edges.** `imports` / `calls` / `inheritance` edges now carry `{"confidence": "high/medium/low"}` metadata from `NameMatcher` score. `_explore` surfaces `⚠ low confidence` on weak matches. Sets the seam for future LSP-backed `confidence: exact`. Plus 3 doc-staleness audit fixes. |

## Distribution

| Profile | Repo | Visibility | What's there |
|:--------|:-----|:----------|:-------------|
| **A. Quick install** (Claude/Cursor users) | [peterctwang/codegraph-rust-public](https://github.com/peterctwang/codegraph-rust-public) | **Public** | Bootstrap scripts + Claude plugin manifest + mirrored release binaries. No source. |
| **B. Development** (contributors) | [peterctwang/codegraph-rust](https://github.com/peterctwang/codegraph-rust) | Private | Full 14-crate Cargo workspace + CI + benchmarks. |

End-user install on a fresh machine (no token, no Rust, no Node):

```powershell
# Windows
iwr https://github.com/peterctwang/codegraph-rust-public/raw/main/scripts/install.ps1 | iex
```
```bash
# macOS / Linux
curl -fsSL https://github.com/peterctwang/codegraph-rust-public/raw/main/scripts/install.sh | bash
```

## CI / release pipeline (fully automated)

```
peterctwang/codegraph-rust (private, source)
  push to main      ─► ci.yml          (fmt/clippy/coverage/test 3 OS × 5 platform builds)
  push tag v*       ─► release.yml     (5 binaries → private GitHub Release + notes from CHANGELOG.md)
  release.published ─► mirror-to-public.yml
                            │ uses secret PUBLIC_REPO_TOKEN (classic PAT, repo scope)
                            ▼
                      peterctwang/codegraph-rust-public (public)
                            ▼
                      bootstrap script ──► end user's $HOME/.codegraph/bin/codegraph
                                          + MCP config wired in for all 4 agents
```

## Released versions

| Tag | Date | Public | Notes |
|:----|:-----|:------:|:------|
| v0.1.0 | 2026-05-19 | ⚠️ exists but broken — `codegraph serve` rejected the installer's `--path` flag, so MCP never started in IDEs |
| **v0.1.1** | 2026-05-19 | ✅ | Fix #1: `serve --path`. Fix #2: framework resolver false-positive on test fixtures + self-detect from string literals in resolver source. Fix #3: workflow `actions: read` permission so `download-artifact@v4` works across jobs. |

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
| `codegraph-mcp` | 10 | JSON-RPC stdio + **11 tools** (added `codegraph_languages`, then `codegraph_explore` in v0.3.1) |
| `codegraph-cli` | 20 | clap with **13 subcommands** including **incremental sync**, **`codegraph diff`** wiring the golden-file harness, and **`serve --path <DIR>`** (regression-locked, fixes the v0.1.0 install bug) |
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
| End Round 4 (15-lang + JS/JSX/TSX locked + npm wrapper + CHANGELOG + `codegraph_languages`) | 14 | 295 | ~88% |
| **End Round 5 (real-world dogfood: 2 bugs fixed + public mirror live + v0.1.1 shipped)** | **14** | **300** | **~95%** |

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
| 4 | 2 | Scala/Pascal enrichment + JS/JSX/TSX lockdown (15 langs total) |
| **5** | **0** | **Real-world dogfood — bugs surfaced + fixed by me, no agent needed** |
| **Total** | **18 agents** | All ✅ |

## Plan completion by phase

| Phase | State |
|:------|:------|
| 0 — TDD basecamp | ✅ 100% |
| 1 — Core MVP | ✅ 100% |
| 2 — Graph / Search / Context | ✅ 100% |
| 3 — MCP + 4 installer targets | ✅ 100% |
| 4 — 21 languages + **13** framework resolvers + 4 templates + **15-lang** extractor enrichment | ✅ **~100%** (TS parity on framework count; 15 mainstream langs enriched; JS/JSX/TSX share TS extractor with regression locks; only 3 template formats remain bare-name by design) |
| 5 — Watcher + benchmarks + multi-platform CI + incremental sync + golden-file diff harness + **multi-platform release artifacts on GitHub + public install repo + auto-mirror workflow** | ✅ 100% |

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

## MCP tools shipped (11)

`codegraph_search` / `codegraph_get_node` / `codegraph_callers` / `codegraph_callees` /
`codegraph_impact` / `codegraph_status` / `codegraph_files` / `codegraph_resolve` /
`codegraph_languages` / `codegraph_context` / `codegraph_explore`

The 11th tool (`codegraph_explore`) shipped in v0.3.1 — one-call
neighbourhood lookup that bundles header + callers + callees +
imports + extends + implements in a single markdown block.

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

> **2026-05-21 update — parity audit superseded.** The seven items
> below (0a–0g) were all the gaps the v0.3.0 parity audit found.
> Every one is closed by v0.3.4 except the LSP / type-inference
> resolver, which remains deliberately out of scope (R9, >1 week of
> structural work — the R9-lite confidence scoring landed in v0.3.4
> as the architectural seam). See `AUDIT_v0_3_3.md` and
> `AUDIT_v0_3_4_remaining.md` for the post-fix verification records.

0a. **Framework resolvers — only 10/13 actually source-scan.**
    Earlier wording in this document implied "full TS parity" with
    "real source-text scanning" for all 13 resolvers. The audit
    showed **Express, Django, Rails** fell back to graph-only
    heuristics: they ranked indexed handler nodes by name-prefix
    rather than reading the file to extract literal `app.get("/users",
    ...)` route paths the way the TS resolvers do. v0.3.0 closes
    this — see the v0.3.0 B workstream.

0b. **Field enrichment — Vue / Svelte / Liquid were counted but not
    enriched.** The "15 languages with enrichment" figure included
    these three template formats; in practice their Rust extractors
    only emitted declaration nodes and never populated docstring /
    signature / decorators / visibility / type_parameters. Counted
    them anyway because TS does some of those, but our Rust side
    didn't. v0.3.0 closes this for the fields that semantically
    apply (templates have no decorators, no visibility — but they
    can have a signature from the `<script>` block and a docstring
    from a leading comment).

0c. **Call edges only emitted for Rust language.** v0.2.5 had call
    extraction working for `.rs` files only; TS / Python / Go /
    Java / C# / C / C++ / PHP / Ruby / Swift / Kotlin / Scala all
    extracted declarations but no call sites, so `_callers` /
    `_callees` / `_impact` returned empty on those languages. v0.3.0
    R4 expands this to Python and Go, deferring the rest.

0d. **Inheritance edges (`Extends` / `Implements`) — zero extractors
    populate them.** Both EdgeKinds exist in `codegraph-core`; no
    Rust extractor has ever written one. The TS reference does this
    for TS / Python / Rust / Swift / PHP / Java / C#. Still open
    after v0.3.0.

0e. **No Delphi DFM extractor.** TS ships `dfm-extractor.ts`; Rust
    has no equivalent crate. Low priority — Delphi is uncommon in
    the target user base.

0f. **No React / Vue route resolvers.** TS ships `react.ts` and
    `vue.ts` framework resolvers; Rust has neither. Low priority
    until a user opens an issue.

0g. **No MCP `_explore` tool.** TS exposes one; Rust ships 10 tools
    but not this graph-exploration variant. Open question whether
    Skill-driven calls (codebase-orientation) already cover the
    workflow `_explore` was meant for.

1. **Cross-runtime golden-file diff**: harness exists (`codegraph-diff`) and
   `codegraph diff` CLI works, but no CI job yet runs TS + Rust against the
   same repo and compares.
2. **Real MCP smoke** ✅ done — codegraph installed via
   `codegraph install --location local` on this machine, all 4 agent
   configs written; `cmd /c "type req.txt | codegraph serve --path ..."`
   returned valid JSON-RPC for `initialize`, `tools/list`, `tools/call
   codegraph_search`, `tools/call codegraph_status` (4/4).
3. **GitHub Release artifacts** ✅ done — v0.1.1 has 5 platform binaries on
   both the private repo and the auto-mirrored public repo.
4. **Resolver field-name resolution** still relies on FTS5 lookup, not type
   inference.
5. **Only the 3 template formats** (Svelte/Vue/Liquid) emit bare-name nodes
   — by design, since they're markup, not symbol languages.
6. **PUBLIC_REPO_TOKEN** is a 30-day classic PAT. After expiry the auto-mirror
   workflow will silently fail to update — set a calendar reminder, or
   bump the expiry to 1 year next rotation. Re-set via
   `gh secret set PUBLIC_REPO_TOKEN --repo peterctwang/codegraph-rust --body "ghp_..."`
   (use `--body`, **never pipe** — PowerShell's pipe injects CRLF and the
   secret round-trips with a trailing newline that fails API auth).

## CI / release workflows (`.github/workflows/`)

| File | Trigger | What it does |
|:-----|:--------|:-------------|
| `ci.yml` | push to main / PR | fmt / clippy / coverage (70% gate) / test on Ubuntu × macOS × Windows / 5-target release-build (artifact-only) |
| `bench.yml` | PR touching hot crates | criterion against baseline, 20% regression gate |
| `release.yml` | push tag `v*` | builds 5 platform binaries, creates GitHub Release with notes auto-extracted from `CHANGELOG.md` |
| `mirror-to-public.yml` | `release.published` | downloads binaries from this repo's release, creates / overwrites identical release on `peterctwang/codegraph-rust-public` using `PUBLIC_REPO_TOKEN` secret |

Required secrets:
- `GITHUB_TOKEN` — auto-injected by Actions, used for own-repo writes.
- `PUBLIC_REPO_TOKEN` — manually-set classic PAT (scope: `repo`) for
  cross-repo release writes. **Use `--body` not pipe** when setting via
  `gh secret set` (see open item #6 above).

## How to run

```powershell
cd codegraph-rs

cargo test --workspace                                  # 312 tests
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

---

## Plugin-making lessons (v0.1 → v0.2.3 dogfood diary)

Every bug in the table below was found by **actually trying to use** the
release, not by writing more unit tests. They are listed in the order we
hit them. Each row's `fix` column shows the regression test that now
guards the lesson.

### 1. Static tests aren't enough — dogfood is the test

| # | Bug | Symptom | Fix |
|--:|:----|:--------|:----|
| 1 | `codegraph install` wrote `--path` into MCP launch args, but `codegraph serve` rejected the unknown flag. | Claude Code / Cursor / Codex spawned the server with `--path X`; clap exited code 2 in <1 ms; the IDE listed zero codegraph tools. | `serve_accepts_path_flag` |
| 2 | Framework resolvers (actix, axum) matched on their **own implementation source** because the matcher string `"axum::Router"` appears in their `has_axum_marker` function as a string literal. | `codegraph resolve` reported "Framework axum: 18 route edges" on a project that has zero axum code. | `resolver_does_not_self_detect_from_its_own_module_source` + `is_test_path` filter for `/tests/`, `/spec/`, `_test.rs` etc. |
| 3 | `codegraph serve --path X` opened sqlite at `X/.codegraph/codegraph.db` — but bare sqlite can't create the file unless the parent dir exists. Fresh clones crashed in <1 ms. | Claude Desktop launched server on workspace open, server crashed, IDE silent. | `serve_auto_inits_codegraph_dir_when_missing` |
| 4 | Migration `.codegraph/` → `.codegraph-rust/` was only triggered inside `cmd_init` and `cmd_serve`. Real users' first command after upgrade is `status` — bypassed migration, reported "not initialised" while legacy dir still on disk. | Upgrade looked broken. | `any_subcommand_triggers_legacy_migration_not_just_init` |
| 5 | MCP server replied to JSON-RPC **notifications** (`{method, params}` without `id`) with an error frame whose `id` was `null`. Claude Desktop's strict zod schema requires `id: string \| number` and forbids replies to notifications. | After plugin install + Claude Desktop restart: the *new chat* tool list showed codegraph-rust, but every interaction produced a zod parse-error in the IDE logs. | `notifications_get_no_response`, `null_id_treated_as_notification`, `malformed_json_yields_no_response` |

**Five real, IDE-breaking bugs. None of them surfaced via 300+ unit
tests.** Every single one was found within 60 seconds of trying to use
the actual release binary the way a normal user would.

### 2. Wire-format clients are stricter than the wire spec

JSON-RPC 2.0 explicitly allows `{"id": null, "error": ...}` on parse
errors. We dutifully emitted those. **Claude Desktop's zod schema doesn't
accept it.** The de-facto spec is "what the reference implementation
parses," not "what the RFC says."

Lesson: when shipping a server that needs to talk to a stricter
ecosystem, validate against the *client's* schema, not the protocol's.
Sometimes that means dropping responses the spec says you *may* emit.

### 3. GitHub Actions has undocumented gotchas around release pipelines

We hit each of these in turn shipping v0.1.0 → v0.2.0:

| Gotcha | Diagnosis | Fix |
|:-------|:----------|:----|
| `release-build` job uploaded artifacts named `codegraph-<triple>`, but the install script looked for `codegraph-rust-<triple>`. | Renamed binary in Cargo.toml but missed the hard-coded `cp` destination in the release workflow. | Single string-literal change to `codegraph-rust-<triple>`. |
| `release.yml` triggered, succeeded, but **`mirror-to-public.yml` never ran** even though it listens to `release: types: [published]`. | GitHub Actions silently filters out events triggered by the auto-injected `GITHUB_TOKEN` to prevent infinite loops. | Have `release.yml`'s publish step use a **PAT** (`PUBLIC_REPO_TOKEN`) instead of `GITHUB_TOKEN`. Downstream workflows then fire. |
| Mirror workflow's `actions/download-artifact@v4` returned `403 Failed to ListArtifacts`. | `permissions: contents: write` is enough to *create* releases but not to *read* cross-job artifacts. | Add `actions: read` to the job's `permissions:`. |
| Set `PUBLIC_REPO_TOKEN` via `"ghp_..." \| gh secret set ...`. Mirror still 401'd. | PowerShell's `\|` injects CRLF. The secret was stored as `ghp_…\r\n`, which the GitHub API treats as a different token. | Use `gh secret set --body "ghp_..."` (no pipe). |
| `gh auth token` returns a `gho_*` OAuth token. Setting that as `PUBLIC_REPO_TOKEN` worked locally but 401'd inside Actions. | `gho_*` tokens aren't valid GitHub REST API credentials in CI environments — they need to be exchanged via the gh CLI auth flow, which isn't available to bare `gh` invocations in a workflow. | Generate a **classic PAT** (`ghp_*`) with `repo` scope in the GitHub web UI and store that as the secret. |

### 4. Distribution split (private dev / public install) actually matters

Original v0.1.0 plan: one private repo serves both purposes. Reality:

- **Private repo cannot host anonymous installs.** Any `curl ... | bash`
  bootstrap requires a `GITHUB_TOKEN` env var. Useless for "send this
  one-liner to a teammate."
- **Public repo cannot host the source** (yet — we've chosen to keep
  the source private for now).

Solution: 2-repo setup with auto-mirror.

```
codegraph-rust (private, source)
  ├── ci.yml          (fmt/clippy/coverage/test/release-build)
  ├── release.yml     (5-target binary, uploads to private GitHub Release)
  │   └── token: PUBLIC_REPO_TOKEN   ← so release.published fires downstream
  └── mirror-to-public.yml (release.published → copies binaries cross-repo)
       └── uses: PUBLIC_REPO_TOKEN (classic PAT, repo scope)

codegraph-rust-public (public)
  ├── scripts/install.{ps1,sh}   (bootstrap, anonymous fetch)
  ├── .claude-plugin/{plugin.json, marketplace.json, skills/}
  └── releases/v*  ← auto-populated by mirror
```

Single `git tag vX.Y.Z && git push origin vX.Y.Z` triggers the entire
chain end-to-end. **Zero manual steps after a developer pushes a tag.**

### 5. Claude plugin format = MCP server + Skills, not just MCP server

When we first shipped v0.1.x, the "plugin" was just an MCP server
manifest. Claude could see the tools, but it had **no idea when to use
which one**. Asking "where is McpServer defined" sometimes drove a
`codegraph_search` call and sometimes drove `grep`. Coin-flip.

Adding three Skills (`codebase-orientation`, `impact-analysis`,
`symbol-lookup`) under `.claude-plugin/skills/SKILL.md` with explicit
trigger descriptions made tool selection deterministic. The Skill body
gives Claude a recipe ("first call `codegraph_status`, then
`codegraph_languages`, then…") rather than letting it improvise.

> A Plugin = MCP tools + Skills that teach when to use them. Shipping
> just the server is shipping a screwdriver without telling anyone it's
> for screws.

### 6. The data directory namespace matters

We started with `.codegraph/` — same name as the TypeScript reference.
A user with **both** installs would clobber the same SQLite file. v0.2.1
renamed to `.codegraph-rust/` and added auto-migration. **Tools that
share install ecosystems must use disambiguated namespaces from day one**
— retrofit migrations are cheap, name collisions in production are not.

### 7. Verification ≠ "all tests pass"

After every release, before announcing "shipped," do this checklist:

1. **Anonymous download** the published binary from the public release
   (no token).
2. **Run `--version`** — confirm the right tag is on disk.
3. **Run the primary user-facing command** in a fresh directory you've
   never seen (`init && index && status && query`).
4. **Install into a real MCP client** (`install --location global`),
   restart the client, look at the *client's* logs for parse errors.
5. **Trigger the most-used MCP tool** from a fresh chat. Watch
   stdout/stderr from the server process.

Steps 4–5 are the ones that caught every IDE-breaking bug in section 1
above. They cannot be automated end-to-end in CI (need real desktop
apps); but they take 5 minutes manually and they catch what nothing else
catches.

### 8. Full-coverage MCP self-test surfaces what unit tests miss

v0.2.4 came out of a single 5-minute exercise: open the indexed
`codegraph-rs` repo, run every one of the 10 MCP tools in sequence, and
write down anything that surprised. Seven bugs fell out — none of which
were covered by the existing 312 unit tests because they were all about
how the tools *compose* with each other:

| Hidden bug | Why unit tests missed it |
|:-----------|:-------------------------|
| `index` left `edges: 0` until you also ran `resolve` | Each command tested in isolation; the **expected order** wasn't pinned anywhere. |
| `_search` output dropped node ids | format was tested for "contains the name"; no assertion required `id:` to be reachable downstream. |
| `lang:rs` exploded with `no such column: lang` | The parser test only exercised `lang:rust`; the alias path was untested and the leak-into-FTS path was untested. |
| `_callers` returned empty string for missing id | Tested with a valid id only; the negative case wasn't asserted. |
| `_context` returned no matches for natural-language tasks | Tested with single-identifier queries; the realistic "phrase with stopwords" case wasn't asserted. |
| `_resolve` hid skipped frameworks | Tested `detect_frameworks`; **the user-visible output line** wasn't asserted. |
| `_files` had no filter | API was tested as designed; "designed for limit only" was itself the bug. |

The lesson: **after every release, sit down as a fresh user and walk
through the 10 tools in 5 minutes**. Write down anything that surprises.
Each surprise is a test you should have had, plus a release you should
have shipped.

---

## Improvement roadmap (post-v0.2.5)

Ordered by user-visible impact ÷ effort. Tasks at the top are quick UX
wins; lower tasks are structural upgrades that change what the tool can
do.

### v0.2.6 candidates (~1 day each)

- **R5 — `Calls` edge count in `_status`.** Currently `edges: 252` is a
  single bucket. Break out `imports / calls / extends / references / routes`
  so users can spot when call extraction (R4) has actually populated.
- **R8 — `--no-gitignore` flag.** `cmd_index` honours `.gitignore` but
  there's no escape hatch; some users want to index `node_modules` /
  `vendor/` for resolver completeness.
- **M1 — Server crash log.** `serve_stdio` should write panic / DB error
  to `.codegraph-rust/server.log` instead of relying on Claude Desktop's
  log path. Cuts triage time on user reports by ~80%.
- **M2 — `codegraph-rust doctor` subcommand.** One-shot health check:
  binary version, DB schema version, file count, stale `.codegraph/`,
  presence of MCP entry in each of the 5 IDE configs. Replaces the
  manual "is everything wired up correctly?" dance.

### v0.3.0 — graph coverage (1 week)

- **R4 — Rust / Python / Go / Java call-expression extraction.** The
  big one. Currently `_callers` / `_callees` / `_impact` work on
  imports + routes only, so on a Rust repo they return empty even
  when functions visibly call each other. Per-language tree-sitter
  call queries → emit `Calls` edges via `name_matcher`. Without this,
  the `impact-analysis` Skill is a marketing claim, not a working
  feature.
- **R6 — Inheritance edges.** `Extends` / `Implements` EdgeKinds exist
  but no extractor populates them. `class X(Y)` (Python), `impl Foo for
  Bar` (Rust), `class X extends Y` (TS) → graph edges. Enables "who
  inherits from X" questions.
- **R7 — Incremental `resolve` in `sync`.** Today `sync` updates nodes
  but doesn't re-run resolve; edge graph drifts under `watch` mode.
  Fix: track which files changed, drop and re-emit only the affected
  edges.

### v0.4.x — leverage upgrades (≥1 week each)

- **R9 — Confidence-scored resolution.** Name matcher is a heuristic;
  same-name collisions only get the "closest path" guess. Adding a
  `provenance: heuristic` vs `provenance: lsp_exact` field lets clients
  fall back when confidence is low. (Already exists in the `Edge`
  struct — extractor needs to start populating it differentially.)
- **R10 — LSP-driven exact references.** For Rust / TypeScript /
  Python, spawn the language server in the background, ask
  `textDocument/references` instead of guessing. Massive precision
  bump, also massive complexity (binary size, startup time, per-lang
  install). Open question: is the precision worth the operational
  burden?
- **R11 — Semantic search (embeddings).** FTS5 is BM25 only; phrases
  like "the entry point that handles JSON-RPC" can't find
  `handle_raw`. Local embedding model + sqlite-vec or hnsw index.
  Tension with the "local-first, no external deps" philosophy: needs
  a >100 MB model or a server connection. Probably an opt-in feature.
- **R12 — `codegraph_diff_branch` MCP tool.** "What structural
  changes are in this branch vs `main`?" The `diff` CLI already does
  it across two DBs; MCP wrapper just needs to checkout in a temp dir
  and reuse the existing pipeline.

### Constants (don't drop)

The current covenant the project keeps:

- **Wire compatibility** with the TS reference DB schema. v0.2.5
  passed `codegraph diff` against TS-produced DBs as part of release
  gating. Every roadmap item here must continue to.
- **Bundled SQLite + FTS5** — no system dependency. Anyone with the
  binary should never need to install anything else.
- **`fmt --check` + `clippy -D warnings`** clean on every release.
- **270+ tests passing on Ubuntu × macOS × Windows** matrix in CI.
- **`local-first`** — no telemetry, no cloud, no auth, no API key. All
  feature gates that would require any of those land behind an opt-in
  flag with a clear note in `--help`.

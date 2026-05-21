# v0.3.1 audit — gaps + bugs

Read-only audit immediately before shipping v0.3.1. All file references
absolute. Time-boxed ~15 min.

## Part 1: Still not done

### From v0.2.x roadmap (post-v0.2.5)

| Item | Status | Evidence |
|:-----|:-------|:---------|
| R4 — Call extraction (Rust/Py/Go) | DONE v0.3.0 | `rust.rs:59`, `python.rs`, `go.rs:63` |
| R4 — Call extraction (11 more langs) | DONE v0.3.1 | `java.rs:51`, `csharp.rs:51`, `c.rs:45`, `cpp.rs:49`, `php.rs:51,65`, `ruby.rs:48`, `swift.rs:53`, `kotlin.rs:49`, `scala.rs:47`, `dart.rs:58`, `pascal.rs:66` |
| R6 — Inheritance edges | DONE (7 langs) / PARTIAL Swift | `typescript.rs:157`, `python.rs`, `rust.rs:132–164`, `java.rs`, `csharp.rs:149`, `php.rs`. Swift code emitted but no test (changelog). |
| R7 — Incremental `resolve` in `sync` | NOT STARTED | No new code in `codegraph-sync`; only `cmd_index` chains resolve. |
| R5 — Break out edge counts in `_status` | NOT STARTED | `tool_status` (`lib.rs:287`) still reports a single `edges:` bucket. |
| R8 — `--no-gitignore` flag | NOT STARTED | `run_index` (`main.rs:489`) hard-codes ignore list at 497–508. |
| M1 — Server crash log | NOT STARTED | `serve_stdio` (`lib.rs:588`) writes errors to eprintln only. |
| M2 — `doctor` subcommand | NOT STARTED | No new clap arm. |
| R9–R12, M3 (LSP, embeddings, diff-branch MCP) | NOT STARTED | n/a |

### From PARITY_AUDIT.md gaps

| Item | Status | Evidence |
|:-----|:-------|:---------|
| Call edges for 11 langs | DONE | see above |
| Inheritance edges 7 langs | DONE | see above |
| Express/Django/Rails source-scan | DONE v0.3.0 | already shipped |
| Vue/Svelte/Liquid enrichment | DONE v0.3.0 | already shipped |
| Delphi DFM extractor | NOT STARTED | no `dfm.rs` |
| React / Vue framework route resolvers | NOT STARTED | no `react.rs`/`vue.rs` under `frameworks/` |
| MCP `_explore` tool | DONE | `lib.rs:123,442,762` |
| Cross-runtime golden-file CI job | NOT STARTED | no workflow file references TS-produced DB |
| Type-inference resolution | NOT STARTED | still FTS5 + NameMatcher |
| Import nodes for non-TS/Py/Rs/Go | NOT STARTED | no change since v0.3.0 |

### Verification of v0.3.1 claims

1. **`resolve_inheritance` wired into `cmd_index` + `tool_resolve`**: confirmed `main.rs:301` (cmd_resolve), `main.rs:454` (cmd_index auto-resolve), `lib.rs:338` (MCP tool_resolve). All three paths invoke it.
2. **11 new language extractors reachable**: all 19 `Language::*` arms wired in `extract.rs:79–101`; Java/C/Cpp/Csharp/Php/Ruby/Swift/Kotlin/Dart/Scala/Pascal all dispatched. None added-but-unregistered.
3. **`codegraph_explore` in `tools_list()` and `tools_call` dispatch**: yes — `lib.rs:762` (list) + `lib.rs:123` (dispatch arm).
4. **Inheritance EdgeKind wire compat**: `EdgeKind::Extends`/`Implements` already in `codegraph-core` since v0.1.0 (rename_all = snake_case). Contract test at `codegraph-core/tests/edge_kind.rs` presumed locked (kind names emitted via `serde_json::to_value` at `kind_str`, `lib.rs:638`). No new NodeKind introduced.
5. **`clear_inheritance_refs` exists and is called**: confirmed `codegraph-db/src/lib.rs:440` definition; called at `codegraph-resolve/src/lib.rs:225` after the loop. Unconditional clear (mirrors R4's fix for `clear_call_sites`).
6. **Call extraction code exists for Dart/Pascal/Scala**: confirmed `dart.rs:58`, `pascal.rs:66`, `scala.rs:47`. CHANGELOG admits Dart/Pascal tests don't strictly assert edges, but the extractor code is in place.

## Part 2: Bug hunt

### Confirmed bugs

| Bug | Location | Severity | Suggested fix |
|:----|:---------|:---------|:--------------|
| C# inheritance: "first base = Extends" misclassifies interfaces. `class Foo : IComparable, IDisposable` writes IComparable as `Extends`. C# grammar's `base_list` is unordered + indistinguishable — but the candidate's NodeKind is already known after `NameMatcher::find`. | `codegraph-extract/src/languages/csharp.rs:163` | Medium (wrong edge semantics on interface-only inheritance lists) | Defer classification: emit all bases as `kind = "extends_or_implements"`, then in `resolve_inheritance` pick `Extends` vs `Implements` from candidate's `NodeKind`. |
| `tool_explore` `EXPLORE_NODE_CAP` only counts `callers + callees`; `imports / extends / implements` from `out_edges` (lib.rs:498–505) are added separately with no cap. Pathological node with 100 imports renders all of them. | `codegraph-mcp/src/lib.rs:531,557` | Low (cosmetic — markdown gets long but no infinite loop) | Apply cap across all sections, or document the per-section semantics. |
| `tool_explore` accepts empty-string `id` (e.g. `{"id": ""}`) — falls through `get_node("")`/`find_nodes_by_id_prefix` returning None, surfaces `node not found:` with empty id in message. Minor UX. | `lib.rs:462–466` | Low | Reject empty `id` / `query` as `InvalidParams`. |

### Likely bugs

| Bug | Location | Risk | What to verify |
|:----|:---------|:-----|:---------------|
| `unresolved_refs` schema has **no CHECK constraint** on `reference_kind` (`schema.sql:70–81`). New `'extends'`/`'implements'` values write fine, and `resolve_calls` correctly filters `WHERE reference_kind = 'call'` (`lib.rs:334`), so the three resolvers don't cross-contaminate. **Not a bug** — but worth a contract test asserting the three filters never overlap. | `codegraph-db/schema.sql:74` | Sanity | Add a test re-running all three resolvers in sequence and asserting `unresolved_refs` is empty after. |
| `resolve_inheritance` clears **all** `extends`/`implements` rows at end (`lib.rs:225`), even those whose enclosing node was missing or unmatched. Matches `resolve_calls` semantics — intentional per R4's fix — but means partial-failure mid-loop drops rows that an retry might have resolved. | `codegraph-resolve/src/lib.rs:225` | Low | Same as `resolve_calls`. Documented design. |
| Java `method_invocation` — nested `a().b().c()` is a tree of three method_invocation nodes; the walker visits each (`java.rs:51` is a per-node check inside the recursive walk), so all three call sites should fire. **Likely OK** but no test asserts chained-method-call extraction count. | `java.rs:51` | Low | Add a test fixture `a().b().c()` expecting 3 call sites. |
| Idempotency of `resolve_inheritance`: relies on `edge_exists` (`lib.rs:208`) AND on clearing rows after each pass. Re-running `cmd_index` triggers `delete_inheritance_refs_in_file` (`main.rs:530`) before re-extracting, so rows are first re-populated then re-resolved → edges already exist → `edge_exists` short-circuits. **Looks correct.** | `lib.rs:208–225` | Low | Existing tests in `calls_*` follow this shape; add equivalent inheritance idempotency test. |
| TSX/JSX inheritance: `Language::Tsx`/`Jsx` route to `languages::typescript::extract` (`extract.rs:81–82`). The same `emit_ts_inheritance` runs for `.tsx` files. **OK.** | `extract.rs:82` | none | n/a |
| Rust inherent `impl Foo {}`: code at `rust.rs:141` requires **both** `trait` and `type` fields via tuple destructure; inherent impls lack `trait` and are skipped. **Correct.** | `rust.rs:141` | none | n/a |
| PHP catches both `function_call_expression` and `member_call_expression` (also `scoped_call_expression`). **OK.** | `php.rs:51,65` | none | n/a |

### Design choices (not bugs)

| Pattern | Why it's intentional |
|:--------|:---------------------|
| `tool_resolve` counts are per-call, not cumulative | Matches v0.3.0 wording; `resolve_calls`/`resolve_inheritance` clear their rows, so subsequent calls return 0. Documented in `resolve_calls` doc comment. |
| Ruby skips bare-name invocations | Documented in CHANGELOG; can't distinguish from variable reference without type info. |
| `_explore` empty section omission | Stated in CHANGELOG ("Empty sections are omitted entirely"). |
| `unresolved_refs` piggy-back without CHECK constraint | Documented as wire-schema-preserving (no migration). |

### Sanity sweep

- TODO/FIXME/HACK/XXX added in v0.3.1: only one match outside test fixtures — `frameworks/mod.rs:133 #[allow(dead_code)]` is pre-existing. No new `eprintln!("DEBUG …")`. The single `unwrap()` in `lib.rs:72` is preceded by an `is_none`/`is_null` guard — safe.
- Only one new `#[allow(clippy::too_many_arguments)]` on `render_explore` (`lib.rs:680`) — justified, eight refs.
- No `panic!` / new `expect()` in v0.3.1 hot paths.

## Ship verdict

**Conditional.** v0.3.1 is technically green — code compiles, claims verify, all wiring confirmed. But one **wrong-semantics** bug should be acknowledged before tagging:

### Recommended pre-ship actions

1. **C# inheritance heuristic** — either (a) downgrade the v0.3.1 changelog note for C# from "✅" to "⚠️ heuristic; misclassifies interface-only base lists", or (b) defer classification to the resolver where target NodeKind is known. Option (a) is a 1-line CHANGELOG edit and ships now.
2. **(Optional)** Add a regression test asserting the three `unresolved_refs` resolvers don't cross-contaminate, given schema has no CHECK constraint.

### Recommended v0.3.2 follow-up items

1. Fix C# inheritance classification by deferring to resolver (uses NodeKind of resolved candidate).
2. Apply `EXPLORE_NODE_CAP` across all sections (imports / extends / implements), not just callers+callees.
3. Reject empty `id`/`query` in `tool_explore` with `InvalidParams`.
4. Add Java chained-method-call (`a().b().c()`) test fixture.
5. Pick up roadmap stragglers: R5 (per-edge-kind counts in `_status`), R7 (incremental resolve in `sync`), R8 (`--no-gitignore`), M1 (`server.log`), M2 (`doctor`).
6. Swift inheritance test — code is in but unverified.
7. Dart/Pascal call-edge assertion tests (CHANGELOG flagged as deferred).

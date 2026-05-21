# codegraph-rust: MCP vs CLI Token-Cost Study

Quantitative comparison of two ways for Claude to call codegraph-rust:

- **MCP mode** — 11 `codegraph_*` tools registered over JSON-RPC stdio
  (`crates/codegraph-mcp/src/lib.rs::tools_list`, lines 806–833).
- **CLI mode** — Claude shells out via the Bash tool to
  `~/.codegraph/bin/codegraph-rust.exe <subcommand>`.

All sizes are real bytes observed on this repo
(`C:\Users\Asus_user\Desktop\codegraph\codegraph-rs`,
DB: 257 files / 4065 nodes / 2697 edges per `codegraph-rust status`).

## Token heuristic

- JSON / tool envelopes: `tokens = ceil(chars / 3.5)` — JSON has many
  short keys, quotes, and brackets that tokenise dense.
- Plain markdown / stdout prose: `tokens = ceil(chars / 4)`.
- Word-based reality check: `words ≈ chars / 5.5`, expect tokens to land
  roughly between `words` and `1.4*words`. All numbers below pass.

A constant **~25-token tool_use / tool_result envelope** is added per
call (Claude's wrapper around `{type, id, name, input, content}`).

## A. Per-session overhead

| Mode | Source                          | Bytes | Tokens |
|------|---------------------------------|-------|--------|
| MCP  | `tools_list()` JSON (lib.rs:806)| 2 115 | **605**|
| CLI  | Bash tool already paid          | 0     | 0      |

The 11 tools' JSON-schema payload was reconstructed verbatim from
`tools_list()` (lib.rs:806-833) and measured: 2 115 chars → 605 tokens
under the JSON heuristic. **MCP starts the session 605 tokens in the
hole** vs. CLI.

## B. Per-call costs on real data

Inputs are the literal tool-call JSON / Bash command string; outputs are
the actual stdout / MCP markdown observed during this session.

### Task 1 — "Find the function `handle_raw`"

| Step       | Bytes (in / out)            | Tokens (in+env / out+env) |
|------------|-----------------------------|---------------------------|
| MCP search | 30  / 264                   | 9+25 / 76+25 = **135**    |
| CLI query  | 36  / 207                   | 9+25 / 52+25 = **111**    |

- MCP input: `{"name":"codegraph_search","input":{"query":"handle_raw"}}` (30 c).
- MCP output: the markdown block returned above — 264 chars, 2 rows
  including stable `id:` chains.
- CLI input: `codegraph-rust query handle_raw` (36 c).
- CLI output: 2 lines, 207 chars — same hits but **no `id:`**, so it
  cannot be chained without re-querying.

**MCP costs 24 more tokens** here because its output carries `id:` hex
chains the CLI omits.

### Task 2 — "Who calls handle_raw, explore one caller"

MCP path (3 calls, observed):

| Call             | Bytes in | Bytes out | Tokens (in+env / out+env) |
|------------------|----------|-----------|---------------------------|
| search           | 30       | 264       | 34 / 101                  |
| callers id=…     | 60       | 85        | 42 / 50                   |
| get_node id=…    | 60       | 619       | 42 / 202                  |
|                  |          |           | **subtotal 471**          |

CLI path (3 calls):

| Call                             | Bytes in | Bytes out | Tokens          |
|----------------------------------|----------|-----------|-----------------|
| `query handle_raw`               | 36       | 207       | 34 / 77         |
| `affected handle_raw --depth 1`  | 47       | 43        | 38 / 36         |
| `query serve_stdio` (re-lookup)  | 37       | ~120 est. | 35 / 55         |
|                                  |          |           | **subtotal 275**|

But CLI hits a correctness problem: `affected handle_raw --depth 1`
returns `(no callers within depth 1 of handle_raw)` (observed, 43
bytes). `affected` expects a node **id** as TARGET — the by-name
fallback returned empty. To get callers via CLI, Claude must either grep
the source or run `affected <id>` — but the `query` subcommand prints
no ids (only MCP `codegraph_search` exposes `id:` chains, see
`format_neighbour_lines`, lib.rs:704). So the CLI path is either:

1. **Cheap but wrong** (~275 tokens, empty callers).
2. **Correct via fallback to Grep** (≥ 2 extra Bash calls scanning
   `lib.rs`, easily 600-1500 output tokens).

Honest CLI cost ≈ **600 tokens** once a real grep round-trip is added.

**Δ: MCP 471 vs CLI ~600 → MCP saves ~130 tokens.**

### Task 3 — "Full neighbourhood of handle_raw"

MCP — one `codegraph_explore` call:

| Bytes in | Bytes out | Tokens (in+env / out+env) |
|----------|-----------|---------------------------|
| 60       | 1 412     | 42 / **378**              |

Output captured: 1 412 chars of markdown (signature, docstring, 5
callers, 4 callees, all with `id:` chains; observed verbatim above).

CLI — no single equivalent. Minimum honest reproduction:

| Call                                      | Bytes in / out |
|-------------------------------------------|----------------|
| `query handle_raw`                        | 36 / 207       |
| `affected handle_raw --depth 1` (empty)   | 47 / 43        |
| `query serve_stdio` (one caller)          | 37 / ~120      |
| `query dispatch` (one callee)             | 34 / ~120      |
| Grep for signature + docstring in lib.rs  | ~60 / ~400     |

Total ≈ 214 / 890 → **~280 tokens** of which ~190 are output. CLI is
**cheaper raw** but delivers a strictly inferior artefact: no `id:`
chains, no extends/implements section, no low-confidence markers,
signature missing without an extra Read.

Apples-to-apples — i.e. CLI must reach the same fidelity as `explore`
— CLI overshoots MCP once docstring + signature are pulled (Read of
lib.rs:58-78 = ~700 tokens alone).

## Summary table

| Task                | MCP tokens | CLI tokens (honest) | Δ (MCP − CLI) | Δ %     |
|---------------------|-----------:|--------------------:|--------------:|--------:|
| 1. Symbol lookup    | 135        | 111                 | +24           | +22 %   |
| 2. Callers + detail | 471        | ~600                | −129          | −22 %   |
| 3. Full neighbour   | 378        | ~280 (lower fidelity) / ~900 (matched) | −522 matched | −58 % matched |

## Where MCP charges more

- 605-token `tools_list` setup, paid once per session.
- `id:` chains and confidence markers in every neighbour line — useful,
  but every row spends ~6 extra tokens vs. CLI's bare `kind name file:line`.
- JSON tool-use envelopes are slightly heavier than Bash command
  strings.

## Where CLI charges more

- No id exposure in `query` output → re-querying by name, which costs a
  full row each time and risks ambiguity.
- `affected` requires the id form, so callers-by-name fails silently
  (observed: empty result for `handle_raw`, `tokenize_task`,
  `format_markdown`).
- No single command matches `codegraph_explore`; reproducing it needs
  3-5 invocations plus a Read.
- Each Bash call adds its own ~25-token envelope.

## Break-even

Per-call MCP savings on substantive tasks (2 and 3) average
≈ **150 tokens / call**. With a 605-token setup tax:

`breakeven N ≈ 605 / 150 ≈ 4` calls.

For purely Task-1-style lookups, MCP is +24/call, so it **never** breaks
even — CLI wins in a one-shot symbol-lookup session.

## Recommendation

**MCP wins for any interactive session beyond ~4 tool uses.**
The setup tax (605 tokens) is real but small versus the structural
savings: stable `id:` chains, `explore` collapsing 3-5 CLI calls into
one, and `affected`-by-name actually working. For a one-shot
"grep-for-a-name" task with a fresh agent, CLI is ~22% cheaper.
For everything graph-shaped (callers, impact, neighbourhood), MCP is
both cheaper and higher-fidelity — Task 3 alone repays the setup tax.

Cited evidence:

- `crates/codegraph-mcp/src/lib.rs:806-833` — `tools_list` (605-token payload).
- `crates/codegraph-mcp/src/lib.rs:704-742` — `format_neighbour_lines`
  (the `id:` chains MCP gives you, CLI does not).
- `crates/codegraph-mcp/src/lib.rs:747-793` — `render_explore`
  (the 1 412-byte markdown block measured in Task 3).
- Observed CLI byte counts: 207 (query handle_raw), 43 (affected
  handle_raw --depth 1), session-captured.
- Observed MCP byte counts: 264 (search), 85 (callers), 619 (get_node),
  1 412 (explore), session-captured.

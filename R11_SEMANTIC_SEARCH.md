# R11 — Semantic search design proposal

**Status (2026-05-21): DEFERRED indefinitely.** No implementation
work scheduled. Document kept on file as the canonical reference if
the decision is ever revisited.

## Why deferred

1. **The TypeScript reference also never built it.** A read of
   `codegraph/src/` finds a stub `VectorError` class and unused
   `minScore` / `searchLimit` option fields, but **zero embedding
   code**, **zero `new VectorError(...)` instantiations**, and the
   actual `searchNodes` path uses FTS5/BM25 — same as Rust. The
   "Rust is behind TS" framing that motivated the original proposal
   was wrong. Both are at the same place. Shipping R11 in Rust would
   actually put Rust **ahead** of TS — a feature without a wire-compat
   constraint, but also without a peer to validate the design choices
   against.
2. **The pain it solves is already partially solved.**
   - v0.2.5 R1 (identifier-weighted `_context` tokenizer) extracts
     identifier-like tokens from natural-language tasks and OR-joins
     them into FTS5 — covers most "find the function that does X"
     queries where X contains a recognisable identifier.
   - v0.3.4 R9-lite (confidence labels on resolved edges) tells
     Claude when an inferred match is shaky so it can fall back to
     reading source. Reduces the cost of imperfect retrieval.
   - In practice Claude rephrases natural-language queries into
     identifier queries before calling `_search` — the LLM is the
     semantic layer.
3. **The cost is real and recurring.**
   - +50–270 MB binary depending on model
   - First-time embedding pass (1–5 minutes for a mid-sized project)
   - Storage overhead (vector dimensions × node count)
   - CI matrix needs the model to be reachable / cached
   - Per-language quality varies — code-tuned models work better
     than general-purpose, but neither is uniformly excellent across
     21 indexed languages
4. **No real user has asked for it.** Adding 50 MB to the binary
   and a multi-day implementation for an "AI-internal" improvement
   the AI is already routing around is the wrong tradeoff right
   now.

## When to revisit

Concrete triggers that would re-open this:

- A real user reports `_search` failing on a query they can articulate
  but that BM25 + identifier tokenization can't reach
- The TypeScript reference ships semantic search, creating a
  wire-compat decision
- A bundled code-tuned model under 50 MB ships with quality
  comparable to today's 160 MB options
- We start shipping `codegraph-rust` to non-Claude consumers (other
  agents may not be as good at the lexical-rephrase trick)

If any of those happens, this document is the starting point — read
the "Three options" section below and pick. The technical analysis
remains valid even when the answer changes.

---

## Original proposal (preserved for future reference)

## The problem

FTS5 is BM25 (sparse keyword bag-of-words). It can answer "where is
`handle_raw` defined?" but not "where's the entry point that handles
JSON-RPC requests?" — even though the latter is semantically identical
to the former.

Today users have to mentally translate intent → identifier before
calling `_search`. That's a leak of the underlying tech into the user
experience.

## The shape of a fix

Add a parallel index keyed by an embedding vector. At index time
each node's `name + signature + docstring` gets embedded; at query
time the user's free-text query gets embedded; we return the
top-N nearest neighbours by cosine similarity.

The MCP tool surface stays roughly:

```
codegraph_search query="..." mode="lexical|semantic|hybrid" limit=10
```

`hybrid` (default for natural-language queries) runs both and merges,
biasing toward semantic for prose and lexical for camelCase /
snake_case identifiers.

## What's hard

Three things genuinely conflict with the project's existing
constraints. Each option below picks a different compromise.

| Constraint | Today | After R11 (any option) |
|:-----------|:------|:-----------------------|
| Local-first, zero network deps | ✅ | ✅ if embedded model, ❌ if API |
| Binary size ~33 MB | ✅ | 100–600 MB depending on model |
| Cross-platform CI | ✅ | ✅ if ONNX, ⚠️ if PyTorch |
| Bundled SQLite for storage | ✅ | + sqlite-vec extension OR HNSW |
| 30+ s install on a slow link | ✅ | grows with model size |

## Three options

### Option A — `all-MiniLM-L6-v2` via ONNX Runtime + sqlite-vec

- **Model:** ~90 MB ONNX, 384-dim embeddings, fast (~5 ms / query on
  CPU)
- **Storage:** `sqlite-vec` extension compiled in, same DB file
- **Index time:** ~1–2 minutes for a 4k-node project (cold), ~seconds
  incremental
- **Binary impact:** +~50 MB (ONNX runtime libs + embedded model)
- **Quality:** good for "find the function that does X" English-prose
  queries; mediocre for cross-language semantic matching
- **CI:** straightforward — `ort` crate, no system deps
- **License:** model is Apache 2.0, sqlite-vec is Apache 2.0
- **Opt-in mechanism:** Cargo feature `semantic` (off by default).
  Without the feature the binary stays 33 MB and `mode="semantic"`
  returns an explicit "semantic search not compiled into this build"
  error.

**Tradeoff:** +50 MB binary by default if we ship the feature on; we
can keep it opt-in via Cargo feature but then users have to know to
rebuild.

### Option B — `nomic-embed-text-v1.5` via candle (pure Rust)

- **Model:** ~270 MB safetensors, 768-dim embeddings, slower (~20 ms /
  query on CPU)
- **Storage:** in-memory HNSW (`hora` or `instant-distance`), separate
  `.codegraph-rust/vectors/` directory
- **Index time:** ~3–5 minutes cold, similar incremental
- **Binary impact:** +~20 MB (candle is leaner than ONNX) but **the
  model is downloaded on first run** to keep the binary small —
  cached in `~/.codegraph/models/`
- **Quality:** noticeably better than MiniLM for code-related prose
- **CI:** medium — candle is pure Rust but compile time is
  significant
- **License:** model is Apache 2.0
- **Opt-in mechanism:** runtime — `codegraph-rust enable-semantic`
  downloads the model and writes a flag; subsequent indexes use it

**Tradeoff:** first-run latency + opt-in UX flow + the model has to
be downloaded which violates the strict "no network" rule. Acceptable
if explicitly opted into.

### Option C — Embeddings service API (Voyage / OpenAI / Cohere)

- **Model:** state-of-the-art (voyage-code-3 / text-embedding-3-small)
- **Storage:** same as Option A
- **Index time:** dominated by API latency + rate limit
- **Binary impact:** zero
- **Quality:** best
- **CI:** requires API key, mock in tests
- **License:** N/A (subject to API terms)
- **Opt-in mechanism:** runtime config — `~/.codegraph/config.toml`
  with API key; nothing happens without it

**Tradeoff:** violates "local-first" hard. Users send their code
identifiers + docstrings to a third party. Acceptable only as an
explicit opt-in with prominent warnings.

## Recommended decision matrix

| If you care most about… | Pick |
|:------------------------|:-----|
| Strict local-first, zero network ever | **A** with `semantic` Cargo feature off-by-default. Power users build with `--features semantic`. |
| Best quality, willing to download once | **B**. Default install stays slim, opt-in via subcommand. |
| State-of-the-art quality, OK with cloud calls | **C** for users with API keys; A or B as fallback. |
| Don't ship R11 yet | Defer indefinitely. The `_search` BM25 path is "good enough" for identifier-driven workflows, and Claude can rephrase semantic queries as identifier queries when prompted. |

## My recommendation

Ship **Option A** behind a Cargo feature, with a runtime fallback to
the existing BM25 search when the feature isn't compiled in. Rationale:

1. Preserves the 33 MB default binary
2. No network dependency
3. No new runtime requirement (everything statically linked)
4. The semantic mode is genuinely useful when present, and the
   absence is gracefully handled
5. Easy to upgrade to Option B later if MiniLM quality proves
   insufficient

Implementation estimate: **3–5 days** with the agent / inline split.
Most of the time is in (a) wiring the Cargo feature into the right
crates, (b) the index-time embedding loop with progress reporting,
(c) the hybrid scoring function.

## Decision (2026-05-21)

**Deferred.** See the top-of-document rationale. BM25 + the v0.2.5
identifier tokenizer + v0.3.4 confidence labels cover most of what
R11 would solve, and the TypeScript reference reaching the same
conclusion (implicitly — they have the type-level stub but never
shipped the implementation) reinforces that this isn't a parity
gap. Re-evaluate when one of the triggers listed at the top fires.

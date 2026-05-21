---
name: codebase-orientation
description: When dropped into an unfamiliar codebase or asked for a project overview / "what does this project do" / "show me the structure", use codegraph MCP tools instead of `ls`-ing the file tree. Faster, semantic, and skips noise.
---

# Codebase orientation via codegraph

The user just opened a project you don't know. Before spelunking with
`grep` / `ls`, ask codegraph for a structured snapshot.

## Recipe

1. **`codegraph_status`** — confirm the index exists. The output now
   breaks edges out per kind (calls / imports / extends / implements);
   if `calls: 0` on a non-trivial repo, the user probably needs to
   re-index with the current binary. If `nodes: 0` tell them to run
   `codegraph-rust init && codegraph-rust index` first (don't do it
   yourself unless asked).
2. **`codegraph_languages`** — extension breakdown. Tells you the
   dominant language(s). If you see `ts: 200, py: 5`, the project is a
   TypeScript app with token Python; don't ask "is this Python?".
3. **`codegraph_files` limit:30** — first 30 indexed paths. Cluster by
   directory in your head — `src/`, `tests/`, `crates/foo/`, etc.
4. **`codegraph_search` `kind:function main`** (or the language's
   entry-point pattern: `kind:function main` / `kind:class App` /
   `kind:function handler`). Gives you the program's spine.
5. **`codegraph_explore` query:"<top hit name>"** — one-call expansion
   of the entry-point's neighbourhood (callers + callees + imports +
   extends + implements + signature + docstring). Often the single
   most useful tool for getting oriented; previously required 4 chained
   calls.

After those 5 calls you have a 1-minute briefing. Now answer the user.

## Loading more tools (v0.6.0+)

If `codegraph_status` / `codegraph_files` / `codegraph_languages` etc.
aren't visible in your tool list, the server is in **dynamic mode** —
only `codegraph_search` + `codegraph_load_tier` are advertised at boot.
Call `codegraph_load_tier(tier="admin")` to enable the orientation
tools (status / files / languages / resolve / context) and
`tier="graph"` for callers / callees / explore / get_node / impact.
`tier="all"` enables everything in one shot. Static-mode clients
(Cursor / Codex / opencode) skip this step entirely — every tool is
already on.

## What NOT to do

- Don't `grep` for symbol existence — `codegraph_search` is FTS5-indexed,
  faster, and language-aware.
- Don't read every file under `src/` to "understand the architecture" —
  use `codegraph_callers` / `codegraph_callees` on the entry point
  function to expand outward in dependency order.
- Don't dump raw file lists at the user — synthesise.

## When this skill does NOT apply

- The user already pointed you at a specific file / function. Just read it.
- The codebase has no `.codegraph-rust/` dir AND the user hasn't asked
  you to index it. Indexing is a side-effect, ask first. (The legacy
  `.codegraph/` directory belongs to the original TypeScript port; the
  Rust port uses `.codegraph-rust/` to coexist.)

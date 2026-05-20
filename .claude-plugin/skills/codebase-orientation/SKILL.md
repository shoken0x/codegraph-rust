---
name: codebase-orientation
description: When dropped into an unfamiliar codebase or asked for a project overview / "what does this project do" / "show me the structure", use codegraph MCP tools instead of `ls`-ing the file tree. Faster, semantic, and skips noise.
---

# Codebase orientation via codegraph

The user just opened a project you don't know. Before spelunking with
`grep` / `ls`, ask codegraph for a structured snapshot.

## Recipe

1. **`codegraph_status`** — confirm the index exists. If `nodes: 0` tell
   the user to run `codegraph-rust init && codegraph-rust index` first
   (don't try to do it yourself unless they ask).
2. **`codegraph_languages`** — extension breakdown. Tells you the
   dominant language(s). If you see `ts: 200, py: 5`, the project is a
   TypeScript app with token Python; don't ask "is this Python?".
3. **`codegraph_files` limit:30** — first 30 indexed paths. Cluster by
   directory in your head — `src/`, `tests/`, `crates/foo/`, etc.
4. **`codegraph_search` `kind:function name:main`** (or the language's
   entry-point pattern: `kind:function name:main` / `kind:class name:App` /
   `kind:function name:handler`). Gives you the program's spine.

After those 4 calls you have a 1-minute briefing. Now answer the user.

## What NOT to do

- Don't `grep` for symbol existence — `codegraph_search` is FTS5-indexed,
  faster, and language-aware.
- Don't read every file under `src/` to "understand the architecture" —
  use `codegraph_callers` / `codegraph_callees` on the entry point
  function to expand outward in dependency order.
- Don't dump raw file lists at the user — synthesise.

## When this skill does NOT apply

- The user already pointed you at a specific file / function. Just read it.
- The codebase has no `.codegraph/` dir AND the user hasn't asked you to
  index it. Indexing is a side-effect, ask first.

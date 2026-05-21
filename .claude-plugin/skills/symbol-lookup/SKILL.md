---
name: symbol-lookup
description: When the user asks "where is X defined" / "find function Y" / "show me class Z", or you need to locate a symbol to read/edit it, use codegraph_search instead of grep + manually parsing the result.
---

# Symbol lookup via codegraph

`codegraph_search` is FTS5-indexed, kind-aware, and returns precise file
+ line offsets. Use it as the first step of any "where is X" task.

## Query syntax

The query parser supports three things stacked freely:

| Form | Meaning |
|:-----|:--------|
| Bare words | FTS5 match on `name`, `qualified_name`, `docstring`, `signature` |
| `kind:<NodeKind>` | Filter by symbol kind. Values: `function` / `method` / `class` / `interface` / `struct` / `enum` / `trait` / `route` / `module` / `import` / 22 more. |
| `lang:<Language>` | Full name OR short alias: `rust`/`rs`, `python`/`py`, `typescript`/`ts`, `javascript`/`js`, `csharp`/`cs`, `kotlin`/`kt`, `ruby`/`rb`, plus `go`, `java`, `c`, `cpp`, `php`, `swift`, `dart`, `scala`, `pascal`, `svelte`, `vue`, `liquid`, `jsx`, `tsx` |

Unrecognised `kind:`/`lang:` values silently drop the prefix (the
value still contributes as a free-text term) — v0.2.4+ behaviour.

### Examples

```
codegraph_search query="calculateTotal"
codegraph_search query="kind:function lang:rs handler"
codegraph_search query="kind:class User" limit=10
codegraph_search query="kind:method lang:py __init__" limit=20
```

## Loading more tools (v0.6.0+)

If `codegraph_get_node` / `codegraph_explore` / `codegraph_callers` etc.
aren't visible in your tool list, the server is in **dynamic mode** —
only `codegraph_search` and `codegraph_load_tier` are advertised at
session start. Call `codegraph_load_tier(tier="graph")` first to enable
graph-traversal tools (one call adds 5 tools). For admin tools
(`_status`, `_resolve`, etc.) use `tier="admin"`. Use `tier="all"` to
get everything in one call. The server itself decides static vs.
dynamic from the client's `tools.listChanged` capability — older or
less-conformant clients (Cursor / Codex / opencode at the time of
writing) automatically get the legacy all-tools-up-front mode, so you
won't see `codegraph_load_tier` there.

## After search

Each result includes an `id:<value>` suffix (v0.2.4+) so you can chain
into other tools directly. Results also include `name`, `kind`,
`file_path`, `start_line`, `end_line`, plus enriched fields where
available (`signature`, `docstring`, `decorators`, `visibility`,
`type_parameters`).

If output ends with `_…more available — re-run with limit: N…_`, the
result set was capped — raise `limit` or refine the query.

- To get one node's full payload: `codegraph_get_node id=<id>` (4+
  char prefix also works — `codegraph_get_node id="028b"` resolves
  uniquely if no other id shares the prefix).
- To get neighbourhood in one call (callers + callees + imports
  + extends + implements): `codegraph_explore id=<id>` or
  `codegraph_explore query="<name>"`. This is usually faster than
  chaining search + get_node + callers.
- To read the actual source: open the file at `start_line`–`end_line`.

## Multiple matches

When the user's term is ambiguous (e.g. several `handler` functions),
do NOT just guess the first one. List the top 3-5 with their
`file_path:start_line` and ask which one. Don't dump 50 results.

## What NOT to do

- Don't `grep -r ClassName` — it'll match comments, strings, and
  occurrences inside other languages. `codegraph_search` filters by
  parsed AST, so `class ClassName { }` matches but `// see ClassName`
  doesn't.
- Don't open all files matching the name and let the user scroll. Pick
  the most likely, summarise it, and offer alternatives.
- Don't search if the user already gave you a fully-qualified path
  (`src/foo/bar.ts:42`). Just read.

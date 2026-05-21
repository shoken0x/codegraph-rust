---
name: impact-analysis
description: When the user is about to change a function and wants to know what breaks, or asks "what depends on X" / "what calls X" / "is it safe to delete Y", use codegraph_callers / codegraph_impact instead of grep.
---

# Impact analysis via codegraph

The user is contemplating a change and needs to know its blast radius
before touching code. `grep -r function_name` gives you a *textual*
match list — codegraph gives you the *call graph*.

## Decision tree

| User says… | Tool to call | Notes |
|:----------|:-------------|:------|
| "Who calls X?" | `codegraph_callers id=<X>` | Direct callers only. |
| "Where is X used?" | `codegraph_callers id=<X>` then if empty `codegraph_search query=X` | Callers covers function-call usage; search covers mentions in docstrings / strings. |
| "Is it safe to delete X?" | `codegraph_impact id=<X> depth=10` | If output is empty, X has no callers in this codebase. Still warn about cross-language callers. |
| "What does X depend on?" | `codegraph_callees id=<X>` | Direct callees. |
| "What breaks if I rename X's signature?" | `codegraph_impact id=<X> depth=5` | List every transitive caller; suggest renaming them too. |
| "Show me everything about X" | `codegraph_explore query=<name>` | One-call summary: signature + docstring + callers + callees + imports + extends + implements. Use this instead of chaining 4 tools. |

## Getting the node id

You usually start with a symbol *name*, not an id. Two paths:

- **Quick**: `codegraph_explore query="<name>"` resolves the top hit
  AND shows you the neighbourhood in one call.
- **Manual**: `codegraph_search query="<name>" limit=5`, then pick
  the matching node and feed its `id` into the impact tool. The id
  appears as `id:<value>` at the end of each search row; the first 8
  chars are usually enough (v0.2.5+ accepts id prefixes).

## Loading more tools (v0.6.0+)

If `codegraph_callers` / `codegraph_impact` / `codegraph_explore` etc.
aren't visible in your tool list, the server is in **dynamic mode** —
only `codegraph_search` + `codegraph_load_tier` are advertised at boot.
Call `codegraph_load_tier(tier="graph")` first to enable graph-
traversal tools (one call adds 5 tools: callers / callees / impact /
explore / get_node). For admin tools use `tier="admin"`; `tier="all"`
loads both. Static-mode clients (Cursor / Codex / opencode) won't see
the opener — they get every tool up-front like in v0.5.x.

## Confidence labels (v0.3.4+)

`_explore`'s Imports / Extends / Implements rows may carry a
`⚠ low confidence` marker — that edge was matched by name only with
no path-proximity signal. Treat low-confidence rows as hints, not
confirmed links — especially on polyglot repos where the same name
may exist in multiple languages.

## When to recommend codegraph_resolve first

`index` auto-runs resolve since v0.2.4 — usually nothing to do. But
if `codegraph_status` shows `calls: 0` on a non-trivial repo, the DB
was probably built by an older binary that pre-dates v0.3.0 call
extraction. Have the user re-index:

```
codegraph-rust index
```

## What NOT to do

- Don't `grep` for callers in a polyglot project — TS callers of a Python
  function won't show up textually but codegraph's framework resolvers
  (FastAPI / Express etc.) will surface routing-level references.
- Don't claim "safe to delete" without checking `codegraph_impact` at
  depth ≥ 5. Depth 1 misses transitive consumers.

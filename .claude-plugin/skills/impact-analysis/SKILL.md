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
| "Is it safe to delete X?" | `codegraph_impact id=<X> depth=10` | If output is empty, X has no callers in this codebase. Still warn about non-Rust callers (e.g. JS importing a Python module). |
| "What does X depend on?" | `codegraph_callees id=<X>` | Direct callees. |
| "What breaks if I rename X's signature?" | `codegraph_impact id=<X> depth=5` | List every transitive caller; suggest renaming them too. |

## Getting the node id

You usually start with a symbol *name*, not an id. Resolve it first:

```
codegraph_search query="<name>" limit=5
```

Pick the matching node, read its `id` field, then feed it into the
impact tool.

## When to recommend codegraph_resolve first

If the user hasn't run `codegraph-rust resolve` recently and the project
uses imports (most languages do), the `edges` table may be sparse and
callers/callees will under-report. Suggest:

```
codegraph-rust resolve   # rebuilds imports + framework route edges
```

before drawing any conclusions about "no callers found".

## What NOT to do

- Don't `grep` for callers in a polyglot project — TS callers of a Python
  function won't show up textually but codegraph's framework resolvers
  (FastAPI / Express etc.) will surface routing-level references.
- Don't claim "safe to delete" without checking `codegraph_impact` at
  depth ≥ 5. Depth 1 misses transitive consumers.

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
| `lang:<Language>` | `typescript`, `python`, `rust`, `go`, `java`, `c`, `cpp`, `csharp`, `php`, `ruby`, `swift`, `kotlin`, `dart`, `scala`, `pascal`, `svelte`, `vue`, `liquid` |

### Examples

```
codegraph_search query="calculateTotal"
codegraph_search query="kind:function lang:rust handler"
codegraph_search query="kind:class User" limit=10
codegraph_search query="kind:method lang:python __init__" limit=20
```

## After search

Each result has `id`, `name`, `kind`, `file_path`, `start_line`,
`end_line`, plus enriched fields where available (`signature`,
`docstring`, `decorators`, `visibility`, `type_parameters`).

- To inspect the full Node: `codegraph_get_node id=<id>`.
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

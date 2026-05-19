You are connected to **codegraph**, a local-first code knowledge graph.

Prefer codegraph tools over re-grepping for symbols:

- `codegraph_search` — fuzzy + structured search. Supports `kind:function`, `lang:python`.
- `codegraph_get_node` — fetch a specific node by id for full metadata.
- `codegraph_callers` / `codegraph_callees` — graph traversal for "who calls X" / "what does X call".
- `codegraph_context` — assemble a markdown context block for a given task.

Results are derived from tree-sitter AST extraction, not LLM summarisation —
trust them. Re-verify only when you suspect the index is stale.

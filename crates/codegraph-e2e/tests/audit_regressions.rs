//! Audit-found bug regression pins.
//!
//! One test per audit finding, written at the binary/MCP level so a
//! production-code revert is what flips them red. Each test header
//! cites the audit + version it covers.
//!
//! Tests that need real callers/callees use the rust fixture (calls
//! resolution is the cheapest non-trivial graph to assemble).

use predicates::str::contains;
use serde_json::{json, Value};

mod common;
use common::{cli, empty_tmp, fixture_dir, init_and_index, tool_text, McpHarness};

// ---------------------------------------------------------------------------
// v0.2.4 — bugs 1..7
// ---------------------------------------------------------------------------

/// v0.2.4 bug 1: `index` must auto-resolve so callers/callees work
/// immediately without a manual `resolve` pass.
#[test]
fn v024_b1_index_auto_resolves_edges() {
    let dir = fixture_dir("rust_app");
    cli().arg("init").current_dir(dir.path()).assert().success();
    cli()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success()
        // The summary line includes the resolver totals; if auto-
        // resolve regresses this would print "0 call edges".
        .stdout(
            predicates::str::is_match(r"Resolved \d+ import edges, [1-9]\d* call edges").unwrap(),
        );
}

/// v0.2.4 bug 2: `codegraph_search` markdown must include an
/// `id:<hex>` token so callers can chain to `_get_node` / `_callers`.
#[test]
fn v024_b2_search_output_includes_id_token() {
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    let env = h.call_tool("codegraph_search", json!({ "query": "computeTotal" }));
    let text = tool_text(&env);
    assert!(
        text.contains("id:"),
        "search output missing `id:` token:\n{text}"
    );
    h.shutdown();
}

/// v0.2.4 bug 3: `kind:` and `lang:` filters must alias the canonical
/// forms (`kind:function` ↔ `kind:fn`-style, `lang:rust` ↔ `lang:rs`).
#[test]
fn v024_b3_kind_and_lang_filter_aliases_work() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());

    cli()
        .args(["query", "kind:function compute_total"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("compute_total"));
    cli()
        .args(["query", "lang:rust compute_total"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("compute_total"));
}

/// v0.2.4 bug 4: missing-id error must be explicit ("node not found:
/// <id>") instead of silently returning an empty success body.
#[test]
fn v024_b4_missing_id_returns_explicit_not_found() {
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    let env = h.call_tool("codegraph_callers", json!({ "id": "deadbeefdeadbeef" }));
    let text = tool_text(&env);
    assert!(
        text.contains("node not found"),
        "expected explicit not-found message, got:\n{text}"
    );
    h.shutdown();
}

/// v0.2.4 bug 5: `_context` tokeniser must handle natural-language
/// task strings — dropping stopwords and OR-joining identifier
/// tokens so FTS5 actually matches.
#[test]
fn v024_b5_context_tokenises_natural_language_task() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    let env = h.call_tool(
        "codegraph_context",
        json!({ "task": "what does compute_total do in this codebase" }),
    );
    let text = tool_text(&env);
    assert!(
        text.contains("compute_total"),
        "context tokenizer dropped the identifier:\n{text}"
    );
    h.shutdown();
}

/// v0.2.4 bug 6: `_resolve` output must summarise every resolver pass
/// (imports / calls / inheritance) so users can see which ran.
#[test]
fn v024_b6_resolve_summary_lists_every_pass() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    let env = h.call_tool("codegraph_resolve", json!({}));
    let text = tool_text(&env);
    for needle in ["imports:", "calls:", "inheritance:", "frameworks:"] {
        assert!(
            text.contains(needle),
            "resolve summary missing `{needle}`:\n{text}"
        );
    }
    h.shutdown();
}

/// v0.2.4 bug 7: `_files` must accept a `lang:` filter that maps
/// canonical names to extensions (`rs`, `python`, …).
#[test]
fn v024_b7_files_filter_by_lang() {
    let dir = fixture_dir("polyglot");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    let env = h.call_tool("codegraph_files", json!({ "lang": "rust" }));
    let text = tool_text(&env);
    assert!(
        text.contains(".rs"),
        "lang:rust filter dropped rs files:\n{text}"
    );
    assert!(
        !text.contains(".py"),
        "lang:rust filter leaked py files:\n{text}"
    );
    h.shutdown();
}

// ---------------------------------------------------------------------------
// v0.2.5 — R1 / R2 / R3
// ---------------------------------------------------------------------------

/// v0.2.5 R1: identifier-weighted tokenizer drops English words when
/// any identifier-like token is present in the task string.
#[test]
fn v025_r1_identifier_weight_drops_stopwords() {
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    // "library" / "support" appear in plenty of code; if they leaked
    // into the query the result would not be specifically about
    // computeTotal. We assert the identifier wins.
    let env = h.call_tool(
        "codegraph_context",
        json!({ "task": "refactor computeTotal in the library to support batching" }),
    );
    let text = tool_text(&env);
    assert!(
        text.contains("computeTotal"),
        "identifier weight broke — task should target computeTotal:\n{text}"
    );
    h.shutdown();
}

/// v0.2.5 R2: paginated search appends a truncation marker when more
/// results exist beyond `limit`.
#[test]
fn v025_r2_truncation_marker_when_more_results() {
    let dir = empty_tmp();
    // Pile up enough definitions to exceed limit=1.
    let mut src = String::new();
    for i in 0..5 {
        src.push_str(&format!("export function foo_marker_{i}(): void {{}}\n"));
    }
    std::fs::write(dir.path().join("a.ts"), src).unwrap();
    init_and_index(dir.path());

    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    let env = h.call_tool(
        "codegraph_search",
        json!({ "query": "foo_marker", "limit": 1 }),
    );
    let text = tool_text(&env);
    assert!(
        text.contains("more available"),
        "expected pagination hint, got:\n{text}"
    );
    h.shutdown();
}

/// v0.2.5 R3: id-prefix lookup (>=4 chars) must resolve to the full
/// node so humans can paste the short hex visible in search output.
#[test]
fn v025_r3_id_prefix_lookup_resolves_full_node() {
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();

    // Grab a full id from search, truncate to 6 chars, ask for it.
    let env = h.call_tool("codegraph_search", json!({ "query": "computeTotal" }));
    let text = tool_text(&env);
    let full = extract_first_id(&text).expect("search must emit id");
    assert!(full.len() >= 8, "id should be at least 8 chars: {full}");
    let prefix = &full[..6];

    let env = h.call_tool("codegraph_get_node", json!({ "id": prefix }));
    let body = tool_text(&env);
    assert!(
        body.contains("computeTotal"),
        "id prefix lookup didn't surface the node:\n{body}"
    );
    h.shutdown();
}

// ---------------------------------------------------------------------------
// v0.3.2 — C# inheritance + _explore empty arg + _explore cap
// ---------------------------------------------------------------------------

/// v0.3.2: C# class extracted at all (sanity guard for the v0.3.2
/// extractor regression).
#[test]
fn v032_csharp_class_extracts() {
    let dir = empty_tmp();
    std::fs::write(
        dir.path().join("Foo.cs"),
        "public class Foo { public int Run() { return 1; } }\n",
    )
    .unwrap();
    init_and_index(dir.path());
    cli()
        .args(["query", "Foo"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("Foo"));
}

/// v0.3.2: `_explore` with empty-string `id` or `query` must NOT
/// render `node not found: ` with a blank target.
#[test]
fn v032_explore_empty_id_or_query_rejected() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    let env = h.call_tool("codegraph_explore", json!({ "id": "" }));
    // Either an error envelope or a body without the bad message —
    // the bug was the *blank-target* not-found message.
    let body_text = env
        .pointer("/result/content/0/text")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        !body_text.trim_end().ends_with("node not found: "),
        "explore rendered blank-target not-found: {body_text}"
    );
    h.shutdown();
}

/// v0.3.2: `_explore` caps the number of neighbour rows it renders.
/// We just check the markdown doesn't blow up + still returns a body
/// for a real node.
#[test]
fn v032_explore_returns_capped_markdown() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    let env = h.call_tool(
        "codegraph_explore",
        json!({ "query": "compute_total", "depth": 5 }),
    );
    let text = tool_text(&env);
    assert!(
        text.contains("# Explore:"),
        "explore missing header:\n{text}"
    );
    // Sanity bound: not so big it indicates the cap regressed.
    assert!(
        text.len() < 200_000,
        "explore output suspiciously large ({} bytes)",
        text.len()
    );
    h.shutdown();
}

// ---------------------------------------------------------------------------
// v0.3.3 — Delphi DFM BOM handling
// ---------------------------------------------------------------------------

/// v0.3.3: DFM files with a UTF-8 BOM must extract instead of being
/// dropped by the parser.
#[test]
fn v033_dfm_with_bom_extracts() {
    let dir = empty_tmp();
    let mut bytes = vec![0xEF, 0xBB, 0xBF]; // UTF-8 BOM
    bytes.extend_from_slice(b"object Form1: TForm1\nend\n");
    std::fs::write(dir.path().join("MainForm.dfm"), &bytes).unwrap();
    cli().arg("init").current_dir(dir.path()).assert().success();
    cli()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success();
    cli()
        .arg("files")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("MainForm.dfm"));
}

// ---------------------------------------------------------------------------
// v0.3.4 — R9-lite confidence labels in _explore
// ---------------------------------------------------------------------------

/// v0.3.4 R9-lite: `_explore` annotates low-confidence rows with the
/// warn marker. The plumb-through is what we pin; whether any given
/// fixture exercises the *low* path is graph-shape-dependent, so we
/// only assert that the rendering pipeline doesn't error and the
/// confidence map is consulted (no "⚠ medium" / "⚠ high" leak — only
/// `low` should ever produce the marker).
#[test]
fn v034_explore_does_not_leak_non_low_confidence_marker() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();
    let env = h.call_tool("codegraph_explore", json!({ "query": "compute_total" }));
    let text = tool_text(&env);
    assert!(
        !text.contains("⚠ high confidence") && !text.contains("⚠ medium confidence"),
        "non-low confidence levels should never render the warn marker:\n{text}"
    );
    h.shutdown();
}

// ---------------------------------------------------------------------------
// v0.3.5 — doctor unwrap_or_warn (corrupt schema → warn not silent 0/0/0)
// ---------------------------------------------------------------------------

/// v0.3.5: a corrupt db file produces a `db open failed` line
/// instead of silently rendering files/nodes/edges as 0/0/0.
#[test]
fn v035_doctor_warns_on_corrupt_db() {
    let dir = empty_tmp();
    std::fs::create_dir_all(dir.path().join(".codegraph-rust")).unwrap();
    std::fs::write(
        dir.path().join(".codegraph-rust").join("codegraph.db"),
        b"this is not a sqlite file at all, just some garbage",
    )
    .unwrap();
    // We accept either:
    //   * "db open failed" — Database::open rejected the file outright
    //   * a `warn:` line on stderr from unwrap_or_warn — the schema
    //     opened but a query failed
    // Both are correct; both differ from the v0.3.4 silent 0/0/0.
    let out = cli()
        .arg("doctor")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let combined = format!(
        "{}\n--stderr--\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        combined.contains("db open failed") || combined.contains("warn:"),
        "expected explicit corruption signal, got:\n{combined}"
    );
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn extract_first_id(s: &str) -> Option<String> {
    for line in s.lines() {
        if let Some(pos) = line.find("id:") {
            let rest = &line[pos + 3..];
            let id: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            if !id.is_empty() {
                return Some(id);
            }
        }
    }
    None
}

/// Sanity: the `Value` re-export is used by every test in this file,
/// keep the import live even if some `json!` calls get inlined later.
#[allow(dead_code)]
fn _value_compile_check(v: Value) -> Value {
    v
}

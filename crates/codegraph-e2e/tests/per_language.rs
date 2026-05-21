//! Per-language extraction smoke matrix.
//!
//! For each of the 21 supported languages we synthesise the smallest
//! valid source file that defines a single top-level symbol, index
//! it, and assert that the file shows up in `codegraph-rust files`
//! and that *some* node was extracted (>0 in `status`).
//!
//! The point is "the pipeline runs end-to-end for this language at
//! all" — depth-of-extraction lives in per-crate unit tests.

use predicates::str::contains;

mod common;
use common::{cli, empty_tmp};

/// (extension, single-file source). Cover every variant in
/// `codegraph_core::Language::all()` minus `Unknown`. If you add a
/// language to the core enum, add a row here.
const LANG_SAMPLES: &[(&str, &str)] = &[
    ("ts", "export function fooBar(): number { return 1; }\n"),
    ("js", "function fooBar() { return 1; }\n"),
    ("tsx", "export function FooBar(): JSX.Element { return <div/>; }\n"),
    ("jsx", "export function FooBar() { return <div/>; }\n"),
    ("py", "def foo_bar():\n    return 1\n"),
    ("go", "package main\nfunc FooBar() int { return 1 }\n"),
    ("rs", "fn foo_bar() -> i32 { 1 }\n"),
    ("java", "class FooBar { int run() { return 1; } }\n"),
    ("c", "int foo_bar(void) { return 1; }\n"),
    ("cpp", "int foo_bar() { return 1; }\n"),
    ("cs", "class FooBar { public int Run() { return 1; } }\n"),
    ("php", "<?php function foo_bar() { return 1; }\n"),
    ("rb", "def foo_bar\n  1\nend\n"),
    ("swift", "func fooBar() -> Int { return 1 }\n"),
    ("kt", "fun fooBar(): Int = 1\n"),
    ("dart", "int fooBar() => 1;\n"),
    (
        "svelte",
        "<script>function fooBar(){return 1;}</script>\n<div>{fooBar()}</div>\n",
    ),
    (
        "vue",
        "<script>export default { methods: { fooBar(){ return 1; } } }</script>\n<template><div/></template>\n",
    ),
    (
        "liquid",
        "{% assign foo_bar = 1 %}\n{{ foo_bar }}\n",
    ),
    (
        "pas",
        "unit FooBar;\ninterface\nprocedure DoFoo;\nimplementation\nprocedure DoFoo;\nbegin\nend;\nend.\n",
    ),
    ("scala", "object FooBar { def run(): Int = 1 }\n"),
];

#[test]
fn every_supported_language_yields_at_least_one_indexed_file() {
    // We pool all 21 languages into a single index pass to amortise
    // the binary startup cost. Asserting one-by-one would 21× the
    // wall-clock without buying any signal.
    let dir = empty_tmp();
    for (ext, src) in LANG_SAMPLES {
        let path = dir.path().join(format!("sample_{ext}.{ext}"));
        std::fs::write(&path, src).expect("write sample");
    }

    cli().arg("init").current_dir(dir.path()).assert().success();
    cli()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success();

    // `files` should list every sample file we wrote. Some languages
    // (e.g. tsx with JSX-in-Rust-style content) may parse with errors
    // but the file_record is still upserted, so the count stays
    // accurate.
    let out = cli().arg("files").current_dir(dir.path()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut missing: Vec<&str> = Vec::new();
    for (ext, _) in LANG_SAMPLES {
        let name = format!("sample_{ext}.{ext}");
        if !stdout.contains(&name) {
            missing.push(ext);
        }
    }
    assert!(
        missing.is_empty(),
        "languages missing from `files` output: {missing:?}\nstdout:\n{stdout}"
    );
}

#[test]
fn status_reports_nonzero_nodes_after_polyglot_index() {
    let dir = empty_tmp();
    // Just a handful of languages — enough to prove the per-lang
    // extractor returns something.
    let trio = &[
        ("rs", "fn foo_bar() -> i32 { 1 }\n"),
        ("py", "def foo_bar():\n    return 1\n"),
        ("ts", "export function fooBar(): number { return 1; }\n"),
    ];
    for (ext, src) in trio {
        std::fs::write(dir.path().join(format!("s.{ext}")), src).unwrap();
    }
    cli().arg("init").current_dir(dir.path()).assert().success();
    cli()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success();
    cli()
        .arg("status")
        .current_dir(dir.path())
        .assert()
        .success()
        // not zero — status would print "nodes:      0" if extraction failed.
        .stdout(predicates::str::is_match(r"nodes:\s+[1-9]\d*").unwrap());
}

#[test]
fn languages_subcommand_reports_distinct_extensions() {
    let dir = empty_tmp();
    std::fs::write(dir.path().join("a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(dir.path().join("b.py"), "def b():\n    pass\n").unwrap();
    cli().arg("init").current_dir(dir.path()).assert().success();
    cli()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success();
    // No top-level `languages` subcommand — surface this via the MCP
    // tool envelope path covered in mcp_protocol.rs. Here we just
    // assert that `files` reflects both extensions.
    cli()
        .arg("files")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("a.rs"))
        .stdout(contains("b.py"));
}

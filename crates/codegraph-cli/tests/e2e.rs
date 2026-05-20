//! End-to-end smoke test of the full pipeline:
//!   init → index → search via MCP

use assert_cmd::Command;
use std::fs;
use std::io::{Read, Write};
use std::process::{Command as StdCommand, Stdio};
use std::time::Duration;
use tempfile::TempDir;

fn bin() -> Command {
    Command::cargo_bin("codegraph-rust").unwrap()
}

#[test]
fn e2e_full_pipeline_indexes_typescript_and_finds_via_mcp_search() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("a.ts"),
        "export function calculateTotal(x: number, y: number) { return x + y; }",
    )
    .unwrap();

    bin().arg("init").current_dir(dir.path()).assert().success();
    bin()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success();

    // Spin up the serve subcommand as a subprocess, send one MCP request.
    let bin_path = assert_cmd::cargo::cargo_bin("codegraph-rust");
    let mut child = StdCommand::new(&bin_path)
        .arg("serve")
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve");

    let mut stdin = child.stdin.take().unwrap();
    let req = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"codegraph_search","arguments":{"query":"calculateTotal"}}}"#;
    writeln!(stdin, "{req}").unwrap();
    drop(stdin);

    // Give the server up to 5s to reply, then kill.
    std::thread::sleep(Duration::from_millis(500));
    let _ = child.kill();
    let mut out = child.stdout.take().unwrap();
    let mut buf = String::new();
    let _ = out.read_to_string(&mut buf);
    let _ = child.wait();

    assert!(
        buf.contains("calculateTotal"),
        "MCP search did not surface indexed node. stdout:\n{buf}"
    );
}

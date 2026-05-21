//! Shared test harness: fixtures, CLI runner, and MCP stdio driver.

#![allow(dead_code)] // each integration test file uses a subset

use assert_cmd::Command;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as StdCommand, Stdio};
use tempfile::TempDir;

/// Fresh `Command` bound to the `codegraph-rust` binary under test.
/// Always pair with `.current_dir(...)` so `init` / `index` write to
/// the throwaway tempdir instead of the developer's home.
pub fn cli() -> Command {
    Command::cargo_bin("codegraph-rust").expect("codegraph-rust binary built by cargo")
}

/// Resolve the absolute path to the built binary so subprocess-based
/// tests (MCP serve) can spawn it without relying on `PATH`.
pub fn bin_path() -> PathBuf {
    assert_cmd::cargo::cargo_bin("codegraph-rust")
}

/// Repository-relative path to the checked-in fixtures dir.
fn fixtures_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

/// Recursively copy a checked-in fixture into a fresh tempdir and
/// return the dir handle. Callers MUST hold the `TempDir` for the life
/// of the test — dropping it deletes the directory.
pub fn fixture_dir(name: &str) -> TempDir {
    let src = fixtures_root().join(name);
    assert!(
        src.is_dir(),
        "fixture `{name}` not found at {}",
        src.display()
    );
    let tmp = TempDir::new().expect("create tempdir");
    copy_recursive(&src, tmp.path());
    tmp
}

/// Make a tempdir with no fixture content — used by per-language and
/// audit-regression tests that synthesise their own source files.
pub fn empty_tmp() -> TempDir {
    TempDir::new().expect("create tempdir")
}

fn copy_recursive(src: &Path, dst: &Path) {
    for entry in std::fs::read_dir(src).expect("read fixture dir") {
        let entry = entry.expect("dir entry");
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let ty = entry.file_type().expect("file type");
        if ty.is_dir() {
            std::fs::create_dir_all(&to).expect("mkdir");
            copy_recursive(&from, &to);
        } else if ty.is_file() {
            std::fs::copy(&from, &to).expect("copy file");
        }
        // Symlinks intentionally skipped — fixtures never use them.
    }
}

/// Run `init` + `index` in one shot and return the indexed dir. Most
/// workflow tests start from this state, so factoring it out keeps
/// individual tests focused on the *post-index* assertions.
pub fn init_and_index(dir: &Path) {
    cli().arg("init").current_dir(dir).assert().success();
    cli().arg("index").current_dir(dir).assert().success();
}

/// JSON-RPC over stdio harness for the `serve` subcommand. Spawns the
/// binary, writes one request per line, reads one response per line.
///
/// Deliberately avoids any sleep/timeout: the MCP server is synchronous
/// (one request → one response) so a `read_line()` blocks until the
/// next response is available. Tests that assert on notifications
/// drive a follow-up real request and read its response to flush.
pub struct McpHarness {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl McpHarness {
    pub fn spawn(project_root: &Path) -> Self {
        let mut child = StdCommand::new(bin_path())
            .arg("serve")
            .arg("--path")
            .arg(project_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn codegraph-rust serve");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        }
    }

    /// Send `initialize`, return the parsed response. Always the first
    /// call after `spawn` for protocol-spec parity.
    pub fn initialize(&mut self) -> Value {
        self.request("initialize", json!({}))
            .expect("initialize must return a response")
    }

    /// Send a request that expects a response. Returns the parsed
    /// `result` body (or the full envelope if you need to peek at
    /// `error`).
    pub fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let frame = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        self.write_line(&frame.to_string());
        let line = self.read_line();
        let v: Value = serde_json::from_str(&line)
            .unwrap_or_else(|e| panic!("server returned non-JSON: {e}: {line}"));
        Some(v)
    }

    /// Call `tools/call` for a given tool name + arguments, return the
    /// JSON envelope. Most tool tests want `.result.content[0].text`.
    pub fn call_tool(&mut self, name: &str, args: Value) -> Value {
        self.request("tools/call", json!({ "name": name, "arguments": args }))
            .expect("tools/call must return a response")
    }

    /// Send a notification (no `id` field). Returns immediately — the
    /// spec forbids the server from responding.
    pub fn notify(&mut self, method: &str, params: Value) {
        let frame = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        self.write_line(&frame.to_string());
    }

    /// Send a raw string verbatim (used by the malformed-JSON test).
    pub fn write_raw(&mut self, raw: &str) {
        self.write_line(raw);
    }

    fn write_line(&mut self, s: &str) {
        writeln!(self.stdin, "{s}").expect("write stdin");
        self.stdin.flush().expect("flush stdin");
    }

    fn read_line(&mut self) -> String {
        let mut buf = String::new();
        let n = self.stdout.read_line(&mut buf).expect("read response line");
        assert!(n > 0, "server closed stdout before responding");
        buf
    }

    /// Shut down cleanly: kill the child after the test's last
    /// request returns. `Drop` is the single owner of the wait so we
    /// don't run into "cannot move out of type with Drop".
    pub fn shutdown(self) {
        // Just drop self; `Drop` kills + waits.
        drop(self);
    }
}

impl Drop for McpHarness {
    fn drop(&mut self) {
        // Best-effort cleanup. We kill rather than relying on stdin
        // EOF because `ChildStdin` lives behind `&mut self` and the
        // simplest correct behaviour is "always reap on drop".
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Pull the first `id:<hex>` token out of `codegraph-rust query`
/// stdout. Returns the bare hex (no `id:` prefix).
///
/// Used by workflow tests to chain query → callers / impact /
/// get_node without committing to a specific node-id format.
pub fn parse_first_node_id(query_stdout: &str) -> Option<String> {
    // Query output today is `kind name path:line` (no id column), so
    // we instead read it back through `affected` which only needs the
    // node name. Kept here for the day `query` grows an id column.
    for tok in query_stdout.split_whitespace() {
        if let Some(rest) = tok.strip_prefix("id:") {
            return Some(rest.trim().to_string());
        }
    }
    None
}

/// Extract `text` from a tools/call response envelope:
/// `{"result":{"content":[{"type":"text","text":"..."}],"isError":false}}`.
pub fn tool_text(envelope: &Value) -> String {
    envelope
        .pointer("/result/content/0/text")
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| {
            panic!(
                "tool response missing /result/content/0/text:\n{}",
                serde_json::to_string_pretty(envelope).unwrap_or_default()
            )
        })
        .to_string()
}

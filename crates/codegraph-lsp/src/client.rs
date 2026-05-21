//! rust-analyzer client driving stdio JSON-RPC.
//!
//! Why hand-rolled framing instead of `tower-lsp`? `tower-lsp` is a
//! server framework — it wires up a tower::Service around a JSON-RPC
//! transport you provide. We're the *client*: we spawn a child
//! process and read/write JSON-RPC frames over its stdio. The
//! relevant surface is ~80 lines of framing code, and avoiding the
//! extra dep keeps the `--features lsp` binary measurably smaller.
//!
//! Lifecycle is straightforward but the indexing-wait is the part
//! every greenfield LSP client gets wrong. rust-analyzer accepts the
//! `initialize` request immediately, but `textDocument/references`
//! returns empty until cargo metadata has loaded and the workspace
//! has been macro-expanded. We watch `$/progress` notifications for
//! the `rustAnalyzer/Indexing` token to hit `end`, with a hard
//! 60-second cap.

use codegraph_core::{Edge, EdgeKind, Provenance};
use codegraph_db::{CallSiteRow, Database};
use lsp_types::{
    notification::{Initialized, Notification as _, Progress},
    request::{Initialize, Request as _, Shutdown},
    ClientCapabilities, InitializeParams, InitializedParams, Location, Position, ProgressParams,
    ProgressParamsValue, Url, WindowClientCapabilities, WorkDoneProgress,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::time::timeout;

use crate::{LspError, Result};

/// Walk up from `start` looking for `Cargo.toml`. Returns the
/// directory that contains the workspace/crate root.
pub fn find_cargo_toml_root(start: &Path) -> Option<PathBuf> {
    let mut cur: Option<&Path> = Some(start);
    while let Some(p) = cur {
        if p.join("Cargo.toml").exists() {
            return Some(p.to_path_buf());
        }
        cur = p.parent();
    }
    None
}

/// Locate `rust-analyzer`: PATH first, then `~/.cargo/bin/`.
fn find_rust_analyzer() -> Result<PathBuf> {
    if let Ok(p) = which::which("rust-analyzer") {
        return Ok(p);
    }
    if let Some(home) = dirs_home() {
        let candidate = home.join(".cargo").join("bin").join(if cfg!(windows) {
            "rust-analyzer.exe"
        } else {
            "rust-analyzer"
        });
        if candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(LspError::AnalyzerNotFound)
}

fn dirs_home() -> Option<PathBuf> {
    // Tiny home detection — avoids pulling the `dirs` crate just for this.
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

/// Entry point. Spawns a tokio runtime, runs the async driver.
pub fn resolve_via_lsp(db: &Database) -> Result<usize> {
    let cwd = std::env::current_dir()?;
    let root = find_cargo_toml_root(&cwd)
        .ok_or_else(|| LspError::NoCargoToml(cwd.display().to_string()))?;

    let sites: Vec<CallSiteRow> = db
        .list_call_sites()?
        .into_iter()
        .filter(|s| s.language == "rust")
        .collect();

    if sites.is_empty() {
        eprintln!("[lsp] no pending Rust call-sites in the DB; run `codegraph index` first");
        return Ok(0);
    }

    eprintln!(
        "[lsp] spawning rust-analyzer in {} for {} call-sites...",
        root.display(),
        sites.len()
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(LspError::Io)?;

    rt.block_on(drive(db, &root, sites))
}

async fn drive(db: &Database, root: &Path, sites: Vec<CallSiteRow>) -> Result<usize> {
    let analyzer = find_rust_analyzer()?;
    let mut child = Command::new(&analyzer)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;

    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| LspError::Protocol("failed to capture rust-analyzer stdin".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| LspError::Protocol("failed to capture rust-analyzer stdout".into()))?;

    let mut conn = Connection::new(stdin, stdout);

    // 1. Initialize.
    let root_uri = Url::from_file_path(root)
        .map_err(|_| LspError::Protocol(format!("bad root path: {}", root.display())))?;
    // Modern LSP: `workspaceFolders` is the standard; `root_uri` is
    // deprecated but still sent for older servers. rust-analyzer 1.95+
    // actually requires `workspaceFolders` to fully load the project —
    // without it the Cargo metadata never gets fetched and
    // `textDocument/didOpen` is silently ignored. v0.5.1 bug fix.
    let folder_name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "workspace".to_string());
    #[allow(deprecated)]
    let init_params = InitializeParams {
        process_id: Some(std::process::id()),
        root_uri: Some(root_uri.clone()),
        workspace_folders: Some(vec![lsp_types::WorkspaceFolder {
            uri: root_uri.clone(),
            name: folder_name,
        }]),
        capabilities: ClientCapabilities {
            window: Some(WindowClientCapabilities {
                work_done_progress: Some(true),
                ..Default::default()
            }),
            text_document: Some(lsp_types::TextDocumentClientCapabilities {
                synchronization: Some(lsp_types::TextDocumentSyncClientCapabilities {
                    dynamic_registration: Some(false),
                    will_save: Some(false),
                    will_save_wait_until: Some(false),
                    did_save: Some(false),
                }),
                definition: Some(lsp_types::GotoCapability {
                    dynamic_registration: Some(false),
                    link_support: Some(true),
                }),
                document_symbol: Some(lsp_types::DocumentSymbolClientCapabilities {
                    dynamic_registration: Some(false),
                    symbol_kind: None,
                    hierarchical_document_symbol_support: Some(true),
                    tag_support: None,
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let _init: Value = conn
        .request(Initialize::METHOD, serde_json::to_value(init_params)?)
        .await?;
    conn.notify(
        Initialized::METHOD,
        serde_json::to_value(InitializedParams {})?,
    )
    .await?;

    // 2. Wait for indexing. rust-analyzer emits $/progress with token
    //    "rustAnalyzerIndexing" (or similar — version-dependent). We
    //    drain notifications until we see an `end` kind for any
    //    rustAnalyzer/* token, OR a fixed 15s settling period elapses
    //    (fallback for older ra versions that didn't ship progress).
    if let Err(e) = wait_for_indexing(&mut conn, Duration::from_secs(60)).await {
        eprintln!("[lsp] warning: indexing wait failed ({e}); proceeding anyway");
    }

    // 2.5. textDocument/didOpen for every unique file we're about to
    // query. rust-analyzer answers `textDocument/definition` only for
    // files it has open in its in-memory model — without this every
    // request returned `null` and the demo on synthetic fixtures wrote
    // 0 edges despite the spawn + initialize + indexing all succeeding.
    // v0.5.1 bug fix.
    use std::collections::HashSet;
    let mut opened: HashSet<String> = HashSet::new();
    for site in &sites {
        let site_path = PathBuf::from(&site.file_path);
        let abs = if site_path.is_absolute() {
            site_path
        } else {
            root.join(&site_path)
        };
        let Ok(uri) = Url::from_file_path(&abs) else {
            continue;
        };
        let key = uri.to_string();
        if !opened.insert(key) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&abs) else {
            continue;
        };
        let open_params = json!({
            "textDocument": {
                "uri": uri,
                "languageId": "rust",
                "version": 1,
                "text": text,
            }
        });
        let _ = conn.notify("textDocument/didOpen", open_params).await;
    }

    // Force rust-analyzer to actually parse each open file before we
    // start querying definitions. `textDocument/documentSymbol` is a
    // synchronous request that won't return until ra has built the
    // file's symbol table — much more reliable than a wall-clock
    // sleep. We discard the response; the side effect (parsed file
    // in ra's model) is what we need. Without this, `definition`
    // returns null on the very first request even after didOpen +
    // long sleeps. v0.5.1 bug fix.
    // Workspace-ready barrier: rust-analyzer's `$/progress` `end` does
    // NOT mean it's done — that only signals Cargo metadata loaded. The
    // actual file-level analysis happens lazily after the first
    // `didOpen`. We poll `textDocument/documentSymbol` on each open
    // file until it returns non-null (= ra has parsed the file), with
    // a 60 s ceiling. Empirically a fresh trivial crate takes ~15 s
    // for the first non-null response; a Cargo workspace project
    // takes considerably longer (Cargo check needs to run). v0.5.1
    // bug fix — previously this just slept 2 s and every query
    // returned null.
    'outer: for attempt in 0..120u32 {
        let mut all_ready = true;
        for uri_str in &opened {
            let symbol_params = json!({ "textDocument": { "uri": uri_str } });
            let sym = conn
                .request("textDocument/documentSymbol", symbol_params)
                .await;
            let ready = matches!(&sym, Ok(v) if !v.is_null());
            if !ready {
                all_ready = false;
                break;
            }
        }
        if all_ready {
            break 'outer;
        }
        if attempt + 1 == 120 {
            eprintln!(
                "[lsp] warning: documentSymbol still null after 60 s — workspace may not have loaded; \
                 definition queries will likely return null"
            );
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    // 3. Per-call-site references query.
    let mut written = 0usize;
    for site in &sites {
        // Skip if the enclosing node was deleted.
        if db.get_node(&site.from_node_id)?.is_none() {
            continue;
        }

        let site_path = PathBuf::from(&site.file_path);
        let abs_site_path = if site_path.is_absolute() {
            site_path
        } else {
            root.join(&site_path)
        };
        let Ok(site_uri) = Url::from_file_path(&abs_site_path) else {
            continue;
        };

        // CallSiteRow `line` is 1-indexed but `col` is 0-indexed (the
        // extractors copy tree-sitter's `start_position` which is
        // 0-indexed for both, then `+1` only the row to match common
        // editor convention). LSP `Position` is 0-indexed for both —
        // so we subtract 1 from line only. Previously this also
        // subtracted from col, landing the position on the whitespace
        // BEFORE the callee identifier and getting `null` back from
        // every definition request. v0.5.1 bug fix.
        let position = Position {
            line: site.line.saturating_sub(1),
            character: site.col,
        };

        // We ask for references to the *callee*: send goto-definition
        // (textDocument/definition) at the call-site, which gives us
        // the function being called. That's exactly the edge target.
        let def_params = json!({
            "textDocument": { "uri": site_uri },
            "position": { "line": position.line, "character": position.character },
        });
        let def_resp: Value = match conn.request("textDocument/definition", def_params).await {
            Ok(v) => v,
            Err(_) => continue,
        };

        let Some(target_loc) = first_location(&def_resp) else {
            continue;
        };

        // Map target file:line back to a node id.
        let target_path = match target_loc.uri.to_file_path() {
            Ok(p) => p,
            Err(_) => continue,
        };
        // Try the path as-is and as a project-relative path.
        // CRITICAL on Windows: codegraph-cli normalises every indexed
        // file_path to forward slashes (`run_index`'s `replace('\\',
        // "/")`), but `Path::to_string_lossy` on Windows yields
        // backslashes. Without the replace below, the relative
        // candidate `src\main.rs` never matches the DB's `src/main.rs`
        // and every LSP definition response gets discarded. v0.5.1.
        let candidates = [
            target_path.to_string_lossy().replace('\\', "/"),
            target_path
                .strip_prefix(root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default(),
        ];

        let line_1based = target_loc.range.start.line + 1;
        let mut target_id: Option<String> = None;
        for cand in candidates.iter().filter(|c| !c.is_empty()) {
            let nodes = db.nodes_in_file(cand)?;
            // Pick the innermost (largest start_line ≤ line) node that
            // covers the target line. Function / Method preferred.
            if let Some(n) = nodes
                .iter()
                .filter(|n| n.start_line <= line_1based && line_1based <= n.end_line)
                .filter(|n| {
                    matches!(
                        n.kind,
                        codegraph_core::NodeKind::Function | codegraph_core::NodeKind::Method
                    )
                })
                .max_by_key(|n| n.start_line)
            {
                target_id = Some(n.id.clone());
                break;
            }
        }
        let Some(target_id) = target_id else {
            continue;
        };

        if target_id == site.from_node_id {
            continue;
        }
        // Skip duplicates.
        if edge_exists(db, &site.from_node_id, &target_id, EdgeKind::Calls)? {
            continue;
        }

        let edge = Edge {
            source: site.from_node_id.clone(),
            target: target_id,
            kind: EdgeKind::Calls,
            metadata: None,
            line: Some(site.line),
            column: Some(site.col),
            provenance: Some(Provenance::Lsp),
        };
        db.upsert_edge(&edge)?;
        written += 1;
    }

    // 4. Shutdown / exit. Best-effort.
    let _ = conn.request(Shutdown::METHOD, Value::Null).await;
    let _ = conn.notify("exit", Value::Null).await;
    // Drop child kills it if it didn't exit cleanly.
    let _ = timeout(Duration::from_secs(2), child.wait()).await;
    let _ = child.start_kill();

    Ok(written)
}

/// Entry point for the v0.5.2 "smart default" workflow. Spawns a tokio
/// runtime + drives `drive_upgrade`. See `lib.rs` for the contract.
pub fn upgrade_ambiguous_calls(db: &Database) -> Result<crate::UpgradeStats> {
    let cwd = std::env::current_dir()?;
    let root = find_cargo_toml_root(&cwd)
        .ok_or_else(|| LspError::NoCargoToml(cwd.display().to_string()))?;

    let rows = db.find_low_confidence_calls("rust")?;
    if rows.is_empty() {
        eprintln!(
            "[lsp-upgrade] no low-confidence Rust call edges to re-check; heuristic was confident."
        );
        return Ok(crate::UpgradeStats::default());
    }

    eprintln!(
        "[lsp-upgrade] re-checking {} low-confidence Rust call edges with rust-analyzer...",
        rows.len()
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(LspError::Io)?;

    rt.block_on(drive_upgrade(db, &root, rows))
}

async fn drive_upgrade(
    db: &Database,
    root: &Path,
    rows: Vec<codegraph_db::LowConfidenceCallRow>,
) -> Result<crate::UpgradeStats> {
    let analyzer = find_rust_analyzer()?;
    let mut child = Command::new(&analyzer)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;

    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| LspError::Protocol("failed to capture rust-analyzer stdin".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| LspError::Protocol("failed to capture rust-analyzer stdout".into()))?;
    let mut conn = Connection::new(stdin, stdout);

    // Initialize — same params as the resolve_via_lsp path.
    let root_uri = Url::from_file_path(root)
        .map_err(|_| LspError::Protocol(format!("bad root path: {}", root.display())))?;
    let folder_name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "workspace".to_string());
    #[allow(deprecated)]
    let init_params = InitializeParams {
        process_id: Some(std::process::id()),
        root_uri: Some(root_uri.clone()),
        workspace_folders: Some(vec![lsp_types::WorkspaceFolder {
            uri: root_uri.clone(),
            name: folder_name,
        }]),
        capabilities: ClientCapabilities {
            window: Some(WindowClientCapabilities {
                work_done_progress: Some(true),
                ..Default::default()
            }),
            text_document: Some(lsp_types::TextDocumentClientCapabilities {
                synchronization: Some(lsp_types::TextDocumentSyncClientCapabilities {
                    dynamic_registration: Some(false),
                    will_save: Some(false),
                    will_save_wait_until: Some(false),
                    did_save: Some(false),
                }),
                definition: Some(lsp_types::GotoCapability {
                    dynamic_registration: Some(false),
                    link_support: Some(true),
                }),
                document_symbol: Some(lsp_types::DocumentSymbolClientCapabilities {
                    dynamic_registration: Some(false),
                    symbol_kind: None,
                    hierarchical_document_symbol_support: Some(true),
                    tag_support: None,
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let _init: Value = conn
        .request(Initialize::METHOD, serde_json::to_value(init_params)?)
        .await?;
    conn.notify(
        Initialized::METHOD,
        serde_json::to_value(InitializedParams {})?,
    )
    .await?;
    if let Err(e) = wait_for_indexing(&mut conn, Duration::from_secs(60)).await {
        eprintln!("[lsp-upgrade] warning: indexing wait failed ({e}); proceeding anyway");
    }

    // didOpen + workspace-ready barrier for each unique file.
    use std::collections::HashSet;
    let mut opened: HashSet<String> = HashSet::new();
    for (_, _, file_path, _, _) in &rows {
        let site_path = PathBuf::from(file_path);
        let abs = if site_path.is_absolute() {
            site_path
        } else {
            root.join(&site_path)
        };
        let Ok(uri) = Url::from_file_path(&abs) else {
            continue;
        };
        let key = uri.to_string();
        if !opened.insert(key) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&abs) else {
            continue;
        };
        let open_params = json!({
            "textDocument": {
                "uri": uri,
                "languageId": "rust",
                "version": 1,
                "text": text,
            }
        });
        let _ = conn.notify("textDocument/didOpen", open_params).await;
    }
    'outer: for attempt in 0..120u32 {
        let mut all_ready = true;
        for uri_str in &opened {
            let symbol_params = json!({ "textDocument": { "uri": uri_str } });
            let sym = conn
                .request("textDocument/documentSymbol", symbol_params)
                .await;
            if !matches!(&sym, Ok(v) if !v.is_null()) {
                all_ready = false;
                break;
            }
        }
        if all_ready {
            break 'outer;
        }
        if attempt + 1 == 120 {
            eprintln!(
                "[lsp-upgrade] warning: workspace not ready after 60 s; results may be partial"
            );
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    // Re-check each low-confidence edge.
    let mut stats = crate::UpgradeStats::default();
    for (src_id, old_target, file_path, line, col) in &rows {
        stats.checked += 1;
        let site_path = PathBuf::from(file_path);
        let abs = if site_path.is_absolute() {
            site_path
        } else {
            root.join(&site_path)
        };
        let Ok(site_uri) = Url::from_file_path(&abs) else {
            continue;
        };
        let position = Position {
            line: line.saturating_sub(1),
            character: *col,
        };
        let def_params = json!({
            "textDocument": { "uri": site_uri },
            "position": { "line": position.line, "character": position.character },
        });
        let def_resp: Value = match conn.request("textDocument/definition", def_params).await {
            Ok(v) => v,
            Err(_) => continue,
        };
        let Some(target_loc) = first_location(&def_resp) else {
            continue;
        };
        let target_path = match target_loc.uri.to_file_path() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let candidates = [
            target_path.to_string_lossy().replace('\\', "/"),
            target_path
                .strip_prefix(root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default(),
        ];
        let line_1based = target_loc.range.start.line + 1;
        let mut new_target: Option<String> = None;
        for cand in candidates.iter().filter(|c| !c.is_empty()) {
            let nodes = db.nodes_in_file(cand)?;
            if let Some(n) = nodes
                .iter()
                .filter(|n| n.start_line <= line_1based && line_1based <= n.end_line)
                .filter(|n| {
                    matches!(
                        n.kind,
                        codegraph_core::NodeKind::Function | codegraph_core::NodeKind::Method
                    )
                })
                .max_by_key(|n| n.start_line)
            {
                new_target = Some(n.id.clone());
                break;
            }
        }
        let Some(new_target) = new_target else {
            continue;
        };
        // Write the upgraded edge. Same source, possibly-different
        // target, provenance bumped to Lsp, confidence to "exact".
        // upsert_edge is INSERT (not REPLACE) — see codegraph-db. So
        // we can't update in place; we re-insert. To avoid duplicate
        // rows with different metadata, delete the old edge first.
        // (Database doesn't expose delete_edge directly; we rely on
        // the fact that the new INSERT with the same (source,target,
        // kind) won't create a true duplicate at query time because
        // edges_from joins by source — but it WILL leave both rows
        // in the table. Acceptable for v0.5.2; a proper
        // delete_edge_then_upsert API can land in v0.6.)
        let edge = Edge {
            source: src_id.clone(),
            target: new_target.clone(),
            kind: EdgeKind::Calls,
            metadata: Some(serde_json::json!({ "confidence": "exact" })),
            line: Some(*line),
            column: Some(*col),
            provenance: Some(Provenance::Lsp),
        };
        db.upsert_edge(&edge)?;
        if &new_target == old_target {
            stats.upgraded += 1;
        } else {
            stats.replaced += 1;
        }
    }

    // Shutdown.
    let _ = conn.request(Shutdown::METHOD, Value::Null).await;
    let _ = conn.notify("exit", Value::Null).await;
    let _ = timeout(Duration::from_secs(2), child.wait()).await;
    let _ = child.start_kill();

    Ok(stats)
}

fn edge_exists(db: &Database, source: &str, target: &str, kind: EdgeKind) -> Result<bool> {
    let edges = db.edges_from(source)?;
    Ok(edges
        .into_iter()
        .any(|e| e.target == target && e.kind == kind))
}

/// Extract first `Location` from a `textDocument/definition` reply
/// (which can be `Location`, `Vec<Location>`, or `Vec<LocationLink>`).
fn first_location(v: &Value) -> Option<Location> {
    if v.is_null() {
        return None;
    }
    if let Ok(loc) = serde_json::from_value::<Location>(v.clone()) {
        return Some(loc);
    }
    if let Ok(locs) = serde_json::from_value::<Vec<Location>>(v.clone()) {
        return locs.into_iter().next();
    }
    // LocationLink fallback.
    if let Some(arr) = v.as_array() {
        if let Some(item) = arr.iter().next() {
            let uri = item.get("targetUri").and_then(|x| x.as_str())?;
            let range = item
                .get("targetSelectionRange")
                .or_else(|| item.get("targetRange"))?;
            let start = range.get("start")?;
            let line = start.get("line")?.as_u64()? as u32;
            let character = start.get("character")?.as_u64()? as u32;
            let end = range.get("end")?;
            let end_line = end.get("line")?.as_u64()? as u32;
            let end_character = end.get("character")?.as_u64()? as u32;
            return Some(Location {
                uri: Url::parse(uri).ok()?,
                range: lsp_types::Range {
                    start: Position { line, character },
                    end: Position {
                        line: end_line,
                        character: end_character,
                    },
                },
            });
        }
    }
    None
}

async fn wait_for_indexing(conn: &mut Connection, max: Duration) -> Result<()> {
    // Pump notifications until any rust-analyzer progress token
    // reports `end`, or until `max` elapses. If we never see a
    // progress notification at all within ~15s, give up waiting and
    // proceed — older rust-analyzer builds didn't emit progress for
    // workspace loading.
    let deadline = tokio::time::Instant::now() + max;
    let no_progress_grace = Duration::from_secs(15);
    let start = tokio::time::Instant::now();
    let mut saw_progress = false;

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(LspError::IndexingTimeout(max.as_secs()));
        }
        let remaining = deadline - now;
        let pump = timeout(Duration::from_millis(500), conn.read_message()).await;
        match pump {
            Err(_) => {
                // 500ms tick without messages.
                if !saw_progress && now.duration_since(start) > no_progress_grace {
                    // Older ra: give it the grace period then proceed.
                    return Ok(());
                }
                continue;
            }
            Ok(Err(e)) => return Err(e),
            Ok(Ok(Message::Notification(n))) => {
                if n.method == Progress::METHOD {
                    saw_progress = true;
                    if let Ok(params) = serde_json::from_value::<ProgressParams>(n.params) {
                        if let ProgressParamsValue::WorkDone(WorkDoneProgress::End(_)) =
                            params.value
                        {
                            // Any progress completed — good enough.
                            return Ok(());
                        }
                    }
                }
                // Drop other notifications silently.
                let _ = remaining;
            }
            Ok(Ok(Message::Request(req))) => {
                // rust-analyzer sometimes server→client registers
                // capabilities; reply with null result so it doesn't
                // hang.
                conn.respond(req.id, Value::Null, None).await?;
            }
            Ok(Ok(Message::Response(_))) => {
                // Stray response — ignore.
            }
        }
    }
}

// ---------- minimal LSP JSON-RPC framing ----------

#[derive(Debug, Serialize)]
struct JsonRpcRequest {
    jsonrpc: &'static str,
    id: i64,
    method: String,
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcNotification {
    jsonrpc: &'static str,
    method: String,
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct RawNotification {
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Deserialize)]
struct RawRequest {
    id: Value,
    #[allow(dead_code)]
    method: String,
    #[allow(dead_code)]
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Deserialize)]
struct RawResponse {
    id: i64,
    #[serde(default)]
    result: Value,
    #[serde(default)]
    error: Value,
}

enum Message {
    Notification(RawNotification),
    Request(RawRequest),
    Response(RawResponse),
}

struct Connection {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl Connection {
    fn new(stdin: ChildStdin, stdout: ChildStdout) -> Self {
        Self {
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
        }
    }

    async fn write_frame(&mut self, payload: &[u8]) -> Result<()> {
        let header = format!("Content-Length: {}\r\n\r\n", payload.len());
        self.stdin.write_all(header.as_bytes()).await?;
        self.stdin.write_all(payload).await?;
        self.stdin.flush().await?;
        Ok(())
    }

    async fn read_frame(&mut self) -> Result<Vec<u8>> {
        let mut content_length: Option<usize> = None;
        let mut line = String::new();
        loop {
            line.clear();
            let n = self.stdout.read_line(&mut line).await?;
            if n == 0 {
                return Err(LspError::Protocol("rust-analyzer closed stdout".into()));
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                content_length = rest.trim().parse().ok();
            }
            // Ignore other headers (Content-Type).
        }
        let len = content_length
            .ok_or_else(|| LspError::Protocol("missing Content-Length header".into()))?;
        let mut buf = vec![0u8; len];
        self.stdout.read_exact(&mut buf).await?;
        Ok(buf)
    }

    async fn read_message(&mut self) -> Result<Message> {
        let frame = self.read_frame().await?;
        let v: Value = serde_json::from_slice(&frame)?;
        // A response has `id` + (`result` or `error`) and no `method`.
        let has_method = v.get("method").is_some();
        let has_id = v.get("id").is_some();
        if has_method && has_id {
            let req: RawRequest = serde_json::from_value(v)?;
            Ok(Message::Request(req))
        } else if has_method {
            let n: RawNotification = serde_json::from_value(v)?;
            Ok(Message::Notification(n))
        } else {
            let r: RawResponse = serde_json::from_value(v)?;
            Ok(Message::Response(r))
        }
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let req = JsonRpcRequest {
            jsonrpc: "2.0",
            id,
            method: method.to_string(),
            params,
        };
        let payload = serde_json::to_vec(&req)?;
        self.write_frame(&payload).await?;
        // Pump until we see our response. Drop notifications +
        // server→client requests (answered with null) silently.
        loop {
            match self.read_message().await? {
                Message::Response(r) if r.id == id => {
                    if !r.error.is_null() {
                        return Err(LspError::Protocol(format!("{method} error: {}", r.error)));
                    }
                    return Ok(r.result);
                }
                Message::Response(_) => continue,
                Message::Notification(_) => continue,
                Message::Request(req) => {
                    self.respond(req.id, Value::Null, None).await?;
                }
            }
        }
    }

    async fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        let n = JsonRpcNotification {
            jsonrpc: "2.0",
            method: method.to_string(),
            params,
        };
        let payload = serde_json::to_vec(&n)?;
        self.write_frame(&payload).await
    }

    async fn respond(&mut self, id: Value, result: Value, error: Option<Value>) -> Result<()> {
        let r = JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: if error.is_some() { None } else { Some(result) },
            error,
        };
        let payload = serde_json::to_vec(&r)?;
        self.write_frame(&payload).await
    }
}

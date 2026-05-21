use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use codegraph_core::Language;
use codegraph_db::Database;
use codegraph_extract::{extract_source, ExtractInput};
use codegraph_installer::{registry, InstallOptions, Location};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

mod auto_update;

fn content_hash(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    let digest = h.finalize();
    let mut out = String::with_capacity(16);
    for b in digest.iter().take(8) {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

fn language_tag(lang: Language) -> String {
    serde_json::to_value(lang)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

#[derive(Parser)]
#[command(
    name = "codegraph-rust",
    version,
    about = "Local-first code intelligence (Rust)"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create `.codegraph-rust/` and an empty database in the current directory.
    Init,
    /// Remove `.codegraph-rust/` (deletes the DB).
    Uninit,
    /// Walk the project, extract symbols for supported languages, persist to DB.
    Index {
        /// Skip the built-in dependency ignore list (`node_modules/`,
        /// `target/`, `.git/`) so vendored / installed dependencies are
        /// indexed alongside your own code. Useful when framework
        /// resolvers need to see library source. Costs a much larger DB.
        /// `.codegraph-rust/` and `.codegraph/` are always skipped
        /// regardless of this flag — indexing them would create cycles.
        #[arg(long)]
        no_gitignore: bool,
        /// Skip the auto-resolve pass after indexing. Useful when you
        /// plan to run `resolve --use-lsp` next — the heuristic
        /// resolvers normally clear `unresolved_refs` after writing
        /// their edges, leaving the LSP pass with nothing to do.
        /// Recommended LSP workflow: `index --no-auto-resolve &&
        /// resolve --use-lsp && resolve` (LSP first, heuristic catches
        /// what LSP couldn't). v0.5.1.
        #[arg(long)]
        no_auto_resolve: bool,
    },
    /// Incrementally re-index files changed since last index (one-shot).
    /// Pass `--watch` to keep running and reprocess on every change.
    Sync {
        #[arg(long)]
        watch: bool,
    },
    /// Print DB stats (path, file count, node count, edge count).
    Status,
    /// Search the index. Supports `kind:function lang:python ...` filters.
    Query {
        query: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// List every distinct file path currently in the index.
    Files,
    /// Build a markdown context block for a task.
    Context {
        task: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// List node ids transitively impacted by changing `target` (BFS up callers).
    Affected {
        target: String,
        #[arg(long, default_value_t = 5)]
        depth: usize,
    },
    /// Run reference resolution (imports + frameworks) and write edges back.
    Resolve {
        /// Pure LSP-backed resolution. Walks `unresolved_refs`, queries
        /// rust-analyzer for each, writes `Calls` edges with
        /// `Provenance::Lsp`. Requires `index --no-auto-resolve` first
        /// (otherwise the heuristic clears the queue). Slow: ~12 s LSP
        /// startup + per-call latency. Use `--lsp-upgrade` for the
        /// recommended workflow instead.
        #[arg(long)]
        use_lsp: bool,
        /// **Smart default** (v0.5.2). Re-checks only heuristic edges
        /// flagged `confidence: low` via rust-analyzer. Most are
        /// confirmed (provenance bumped to Lsp); a few get
        /// overwritten with the LSP answer. Skips the high-confidence
        /// majority, so LSP startup is amortised across the
        /// actually-ambiguous cases. Recommended workflow:
        /// `index && resolve --lsp-upgrade`.
        #[arg(long, conflicts_with = "use_lsp")]
        lsp_upgrade: bool,
    },
    /// Diff this project's DB against another codegraph.db file. Reports
    /// nodes/edges only on one side or with mismatched fields. Exit code 1
    /// on drift, 0 on identical.
    Diff {
        /// Path to the other codegraph.db file (typically TS-produced).
        other: PathBuf,
        /// Print canonical JSON snapshot of this side and skip comparison.
        #[arg(long)]
        snapshot: bool,
    },
    /// Run MCP server over stdio (for Claude Code / Cursor / etc).
    Serve {
        /// Override the project root (defaults to cwd). MCP clients like
        /// Cursor launch sub-processes with the wrong cwd, so the installer
        /// always injects this flag.
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// Install MCP config into every detected agent (or `--target` to pick).
    Install {
        #[arg(long, value_enum, default_value_t = LocationArg::Local)]
        location: LocationArg,
    },
    /// Reverse `install` — strip the codegraph MCP entry from every target.
    Uninstall {
        #[arg(long, value_enum, default_value_t = LocationArg::Local)]
        location: LocationArg,
    },
    /// One-shot health check: binary version, DB schema, file/node/edge
    /// counts, leftover `.codegraph/` legacy dir, MCP entry in each
    /// detected IDE config. Print a green ✓ per check, red ✗ on
    /// trouble.
    Doctor,
}

#[derive(Copy, Clone, ValueEnum)]
enum LocationArg {
    Local,
    Global,
}

impl From<LocationArg> for Location {
    fn from(a: LocationArg) -> Self {
        match a {
            LocationArg::Local => Location::Local,
            LocationArg::Global => Location::Global,
        }
    }
}

fn main() -> Result<()> {
    // v0.5.3 — if a previous `serve` background-downloaded a newer
    // binary to `<exe>.pending`, swap it in NOW so the spawn picks
    // up the new version. No-op when no .pending is present or when
    // `CODEGRAPH_NO_AUTO_UPDATE=1`. Runs BEFORE clap parsing so the
    // new binary's argument surface is honoured (e.g. flags added
    // between versions).
    if let Some(msg) = auto_update::try_apply_pending_update() {
        eprintln!("[update] {msg}");
    }
    let cli = Cli::parse();
    let cwd = std::env::current_dir()?;
    // One-shot migration of legacy `.codegraph/` from v0.1.x/v0.2.0 →
    // `.codegraph-rust/`. Safe to call on every invocation: bails immediately
    // if the new dir already exists or the legacy dir doesn't look like ours.
    migrate_legacy_data_dir(&cwd);
    match cli.command {
        Cmd::Init => cmd_init(&cwd),
        Cmd::Uninit => cmd_uninit(&cwd),
        Cmd::Index {
            no_gitignore,
            no_auto_resolve,
        } => cmd_index(&cwd, no_gitignore, no_auto_resolve),
        Cmd::Sync { watch } => cmd_sync(&cwd, watch),
        Cmd::Status => cmd_status(&cwd),
        Cmd::Query { query, limit } => cmd_query(&cwd, &query, limit),
        Cmd::Files => cmd_files(&cwd),
        Cmd::Context { task, limit } => cmd_context(&cwd, &task, limit),
        Cmd::Affected { target, depth } => cmd_affected(&cwd, &target, depth),
        Cmd::Resolve {
            use_lsp,
            lsp_upgrade,
        } => cmd_resolve(&cwd, use_lsp, lsp_upgrade),
        Cmd::Diff { other, snapshot } => cmd_diff(&cwd, &other, snapshot),
        Cmd::Serve { path } => cmd_serve(path.as_deref().unwrap_or(&cwd)),
        Cmd::Install { location } => cmd_install(location.into()),
        Cmd::Uninstall { location } => cmd_uninstall(location.into()),
        Cmd::Doctor => cmd_doctor(&cwd),
    }
}

fn cmd_doctor(root: &Path) -> Result<()> {
    println!("codegraph-rust doctor");
    println!("---------------------");
    // Binary version (always works).
    println!("✓ binary: codegraph-rust {}", env!("CARGO_PKG_VERSION"));
    println!(
        "  exe:    {}",
        std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "<unknown>".into())
    );

    // Project root + data dir.
    println!("  cwd:    {}", root.display());
    let dir = codegraph_dir(root);
    let legacy = root.join(LEGACY_DATA_DIR_NAME);
    if legacy.exists() && !dir.exists() {
        println!("✗ legacy `.codegraph/` still on disk — run `codegraph-rust init` to migrate");
    } else if legacy.exists() && dir.exists() {
        println!(
            "⚠ both `.codegraph/` and `.codegraph-rust/` present — legacy will be left alone (probably TS's)"
        );
    }
    if dir.exists() {
        println!("✓ data dir: {}", dir.display());
    } else {
        println!(
            "✗ data dir missing: {} — run `codegraph-rust init`",
            dir.display()
        );
        return Ok(());
    }

    // DB stats.
    let dbp = db_path(root);
    if !dbp.exists() {
        println!("✗ db file missing: {}", dbp.display());
        return Ok(());
    }
    match Database::open(&dbp) {
        Ok(db) => {
            // Surface query errors instead of silently rendering 0/0/0,
            // which used to look identical to a freshly-init'd empty DB
            // even when the schema was actually corrupt or out-of-date.
            // Audit v0.3.4 finding N (mirroring the v0.3.4 finding B fix
            // for sync_resolve / cmd_index auto-resolve).
            let files = unwrap_or_warn(
                db.distinct_file_paths().map(|v| v.len()),
                "distinct_file_paths",
            );
            let nodes = unwrap_or_warn(db.node_count(), "node_count");
            let edges = unwrap_or_warn(db.edge_count(), "edge_count");
            println!("✓ db opens, schema applied");
            println!("  files: {files}  nodes: {nodes}  edges: {edges}");
            match db.edge_count_by_kind() {
                Ok(by_kind) => {
                    for (k, c) in &by_kind {
                        println!("    {k}: {c}");
                    }
                }
                Err(e) => println!("⚠ edge_count_by_kind failed: {e}"),
            }
            if nodes == 0 {
                println!("⚠ no nodes — run `codegraph-rust index`");
            }
            if edges == 0 && nodes > 0 {
                println!(
                    "⚠ no edges — run `codegraph-rust resolve` or re-index (v0.2.4+ auto-resolves)"
                );
            }
        }
        Err(e) => println!("✗ db open failed: {e}"),
    }

    // server.log (M1) tail (if present).
    let log = dir.join("server.log");
    if log.exists() {
        if let Ok(m) = std::fs::metadata(&log) {
            println!("• server.log: {} bytes", m.len());
        }
    }

    // MCP entry sanity in each installer target.
    println!();
    println!("MCP wiring:");
    for target in codegraph_installer::registry() {
        let det = target.detect(Location::Local);
        let mark = if det.already_configured {
            "✓"
        } else if det.installed {
            "⚠"
        } else {
            "•"
        };
        let suffix = match (det.installed, det.already_configured) {
            (true, true) => "wired up",
            (true, false) => "installed but no codegraph entry",
            _ => "not installed here",
        };
        let path_str = det
            .config_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        println!(
            "{mark} {:<14} {:<8}  {}",
            target.display_name(),
            suffix,
            path_str
        );
    }

    Ok(())
}

fn cmd_uninit(root: &Path) -> Result<()> {
    let dir = codegraph_dir(root);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).with_context(|| format!("remove {}", dir.display()))?;
        println!("Removed {}", dir.display());
    } else {
        println!("Nothing to remove ({} does not exist).", dir.display());
    }
    Ok(())
}

/// Re-run import / call / inheritance resolvers after a sync. The
/// resolvers are idempotent (skip existing edges, clear processed
/// unresolved_refs rows), so the cost is bounded by the number of
/// *newly unresolved* references that the latest sync produced. Edges
/// from deleted nodes are not actively pruned here — that's done by
/// `delete_nodes_in_file` inside `run_index` via the foreign-key
/// cascade.
fn sync_resolve(root: &Path) -> Result<()> {
    let db = Database::open(db_path(root)).context("open db for sync-resolve")?;
    let imp = unwrap_or_warn(codegraph_resolve::resolve_imports(&db), "resolve_imports");
    let cal = unwrap_or_warn(codegraph_resolve::resolve_calls(&db), "resolve_calls");
    let inh = unwrap_or_warn(
        codegraph_resolve::resolve_inheritance(&db),
        "resolve_inheritance",
    );
    if imp + cal + inh > 0 {
        println!("  resolve: +{imp} imports, +{cal} calls, +{inh} inheritance");
    }
    Ok(())
}

/// Treat a resolver error as a warning rather than aborting the whole
/// command — sync/index pipelines should still complete on a single
/// resolver hiccup. Previously these were `.unwrap_or(0)` which
/// silently printed `+0` and hid every DB-lock / schema mismatch.
/// Audit v0.3.4 finding B.
fn unwrap_or_warn<T: Default, E: std::fmt::Display>(r: std::result::Result<T, E>, pass: &str) -> T {
    match r {
        Ok(v) => v,
        Err(e) => {
            eprintln!("warn: {pass} failed ({e}); continuing with 0 from this pass");
            T::default()
        }
    }
}

fn cmd_status(root: &Path) -> Result<()> {
    let p = db_path(root);
    if !p.exists() {
        println!("Status: not initialised. Run `codegraph init` first.");
        return Ok(());
    }
    let db = Database::open(&p).context("open db")?;
    let files = db.distinct_file_paths()?.len();
    let nodes = db.node_count()?;
    let edges = db.edge_count()?;
    let by_kind = db.edge_count_by_kind()?;
    println!("Status: ok");
    println!("  db path:    {}", p.display());
    println!("  backend:    rusqlite (bundled, FTS5)");
    println!("  files:      {}", files);
    println!("  nodes:      {}", nodes);
    println!("  edges:      {}", edges);
    // Per-kind breakdown so users can see at a glance whether the graph
    // tools will return anything for them. R5 in the v0.2.x roadmap.
    for (k, c) in &by_kind {
        println!("    {:<14}{}", format!("{k}:"), c);
    }
    Ok(())
}

fn cmd_query(root: &Path, query: &str, limit: usize) -> Result<()> {
    let db = Database::open(db_path(root)).context("open db")?;
    let parsed = codegraph_search::ParsedQuery::parse(query);
    let nodes = codegraph_search::search(&db, &parsed, limit)?;
    if nodes.is_empty() {
        println!("(no matches for {query:?})");
        return Ok(());
    }
    for n in &nodes {
        let kind = serde_json::to_value(n.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        println!(
            "{kind:<12} {name:<40} {path}:{line}",
            name = n.name,
            path = n.file_path,
            line = n.start_line
        );
    }
    Ok(())
}

fn cmd_files(root: &Path) -> Result<()> {
    let db = Database::open(db_path(root)).context("open db")?;
    for f in db.distinct_file_paths()? {
        println!("{f}");
    }
    Ok(())
}

fn cmd_context(root: &Path, task: &str, limit: usize) -> Result<()> {
    let db = Database::open(db_path(root)).context("open db")?;
    let parsed = codegraph_search::ParsedQuery::parse(task);
    let nodes = codegraph_search::search(&db, &parsed, limit)?;
    let md = codegraph_context::format_markdown(task, &nodes);
    print!("{md}");
    Ok(())
}

fn cmd_affected(root: &Path, target: &str, depth: usize) -> Result<()> {
    let db = Database::open(db_path(root)).context("open db")?;
    let q = codegraph_graph::GraphQuery::new(&db);
    let ids = q.impact_radius(target, depth)?;
    if ids.is_empty() {
        println!("(no callers within depth {depth} of {target})");
    } else {
        println!("{} nodes affected (depth {depth}):", ids.len());
        for id in &ids {
            println!("  {id}");
        }
    }
    Ok(())
}

fn cmd_sync(root: &Path, watch: bool) -> Result<()> {
    // Incremental: only re-extract files whose content hash drifted.
    let stats = run_index(root, false, false)?;
    println!(
        "Sync: {} touched ({} new, {} updated, {} unchanged), {} nodes",
        stats.touched, stats.new, stats.updated, stats.unchanged, stats.nodes
    );
    // R7: after sync re-runs the resolvers so edges don't go stale when
    // a function rename / import change touches an existing file. Cost:
    // one extra full-graph pass on every sync. The resolvers themselves
    // are idempotent so cost is bounded.
    sync_resolve(root)?;
    if !watch {
        return Ok(());
    }
    let (_w, rx) = codegraph_sync::Watcher::start(root, &[], std::time::Duration::from_millis(500))
        .context("start watcher")?;
    println!("Watching {} (Ctrl-C to stop)…", root.display());
    while let Ok(event) = rx.recv() {
        println!("change: {:?}", event);
        let s = run_index(root, false, false)?;
        println!(
            "  → {} touched, {} updated, {} nodes",
            s.touched, s.updated, s.nodes
        );
        sync_resolve(root)?;
    }
    Ok(())
}

fn cmd_install(loc: Location) -> Result<()> {
    let binary = std::env::current_exe().context("locate codegraph binary")?;
    let project_root = match loc {
        Location::Local => Some(std::env::current_dir()?),
        Location::Global => None,
    };
    let opts = InstallOptions {
        binary_path: binary,
        project_root,
    };
    for target in registry() {
        let r = target
            .install(loc, &opts)
            .with_context(|| format!("install {}", target.display_name()))?;
        println!("== {} ==", target.display_name());
        for f in &r.files {
            println!("  {:?} {}", f.action, f.path.display());
        }
        for note in &r.notes {
            println!("  note: {}", note);
        }
    }
    Ok(())
}

fn cmd_uninstall(loc: Location) -> Result<()> {
    for target in registry() {
        let r = target
            .uninstall(loc)
            .with_context(|| format!("uninstall {}", target.display_name()))?;
        println!("== {} ==", target.display_name());
        for f in &r.files {
            println!("  {:?} {}", f.action, f.path.display());
        }
    }
    Ok(())
}

fn cmd_resolve(root: &Path, use_lsp: bool, lsp_upgrade: bool) -> Result<()> {
    let db = Database::open(db_path(root)).context("open db")?;
    if lsp_upgrade {
        // v0.5.2 smart default — re-check only the heuristic edges
        // flagged confidence:low.
        let stats =
            codegraph_lsp::upgrade_ambiguous_calls(&db).map_err(|e| anyhow::anyhow!("{e}"))?;
        println!(
            "LSP-upgrade: {} edges checked, {} confirmed (heuristic was right), {} replaced \
             (LSP found a better target)",
            stats.checked, stats.upgraded, stats.replaced
        );
        return Ok(());
    }
    if use_lsp {
        // v0.5.0 R9 — real rust-analyzer integration when built with
        // `--features lsp`. Without the feature, the stub still returns
        // a clearer install-hint error.
        let n = codegraph_lsp::resolve_via_lsp(&db).map_err(|e| anyhow::anyhow!("{e}"))?;
        println!("LSP-resolved calls: {n} new edges");
        return Ok(());
    }
    let import_edges = codegraph_resolve::resolve_imports(&db)?;
    println!("Imports resolved: {import_edges} new edges");
    let call_edges = codegraph_resolve::resolve_calls(&db)?;
    println!("Calls resolved: {call_edges} new edges");
    let inheritance_edges = codegraph_resolve::resolve_inheritance(&db)?;
    println!("Inheritance resolved: {inheritance_edges} new edges");
    let frameworks = codegraph_resolve::frameworks::detect_frameworks(&db);
    if frameworks.is_empty() {
        println!("No frameworks detected.");
    } else {
        // v0.4.0 G: fetch nodes once and share across all resolvers
        // instead of re-running the wide FTS5 scan per framework.
        let all_nodes = codegraph_resolve::frameworks::list_all_nodes(&db)
            .context("framework list_all_nodes")?;
        for fw in frameworks {
            let n = fw
                .resolve_with_nodes(&db, &all_nodes)
                .with_context(|| format!("framework {}", fw.name()))?;
            println!("Framework {}: {} route edges", fw.name(), n);
        }
    }
    Ok(())
}

fn cmd_diff(root: &Path, other: &Path, snapshot_only: bool) -> Result<()> {
    let here = Database::open(db_path(root)).context("open this db")?;
    let mine = codegraph_diff::dump(&here)?;
    if snapshot_only {
        println!("{}", mine.to_pretty_json()?);
        return Ok(());
    }
    let there = Database::open(other).with_context(|| format!("open {}", other.display()))?;
    let theirs = codegraph_diff::dump(&there)?;
    let report = codegraph_diff::diff(&theirs, &mine);
    println!("{}", report.drift_summary());
    if !report.is_identical() {
        for id in report.nodes_only_in_left.iter().take(20) {
            println!("- node only in {}: {id}", other.display());
        }
        for id in report.nodes_only_in_right.iter().take(20) {
            println!("+ node only here: {id}");
        }
        for id in report.nodes_mismatched.iter().take(20) {
            println!("~ node mismatch: {id}");
        }
        std::process::exit(1);
    }
    println!("identical ✓");
    Ok(())
}

fn cmd_serve(root: &Path) -> Result<()> {
    // Auto-init: Claude Desktop / Cursor launch `serve --path X` on workspace
    // open, often before the user has run `codegraph-rust init`. Bare sqlite
    // can't create the .db unless the parent dir exists, so we ensure it
    // here. The DB schema is created on first `Database::open` regardless.
    migrate_legacy_data_dir(root);
    let dir = codegraph_dir(root);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    // Crash log: panics and serve errors get appended to
    // `.codegraph-rust/server.log` so we can debug without scraping the
    // IDE's MCP log path (`%APPDATA%\Claude\logs\mcp-server-*.log` etc).
    // stderr keeps working — this is additive.
    install_server_log_panic_hook(&dir);
    // v0.5.3 — kick off the GitHub release check in a background
    // thread. Never blocks MCP startup; if a newer release exists,
    // the binary lands at `<exe>.pending` and the NEXT spawn (e.g.
    // after the user restarts Claude Desktop) swaps it in via
    // `auto_update::try_apply_pending_update`. Disable via
    // `CODEGRAPH_NO_AUTO_UPDATE=1`.
    auto_update::check_for_update_in_background(dir.clone());
    let server = codegraph_mcp::McpServer::open(db_path(root)).context("open db for serve")?;
    if let Err(e) = server.serve_stdio() {
        append_server_log(&dir, &format!("serve_stdio error: {e:#}"));
        return Err(e).context("serve stdio");
    }
    Ok(())
}

/// Append `msg` (with timestamp + newline) to `<dir>/server.log`.
/// Best-effort; silently ignores I/O errors so log failure can never
/// kill the MCP server itself.
fn append_server_log(dir: &Path, msg: &str) {
    use std::io::Write;
    let path = dir.join("server.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

/// Register a panic hook that captures panic location + message into
/// `server.log` before letting the default stderr-printing hook run.
/// Idempotent — installed once per `serve` invocation.
fn install_server_log_panic_hook(dir: &Path) {
    let dir = dir.to_path_buf();
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "<non-string panic payload>".to_string());
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".to_string());
        append_server_log(&dir, &format!("PANIC at {location}: {payload}"));
        default_hook(info);
    }));
}

/// Per-project data directory. Distinct from the TS reference's
/// `.codegraph/` so both can index the same project without colliding.
const DATA_DIR_NAME: &str = ".codegraph-rust";

/// Legacy v0.1.x / v0.2.0 data directory. Auto-migrated on first use of
/// any subcommand that resolves `codegraph_dir()`.
const LEGACY_DATA_DIR_NAME: &str = ".codegraph";

fn codegraph_dir(root: &Path) -> PathBuf {
    root.join(DATA_DIR_NAME)
}

fn db_path(root: &Path) -> PathBuf {
    codegraph_dir(root).join("codegraph.db")
}

/// If a user's project still has the legacy `.codegraph/codegraph.db` from
/// v0.2.0 or earlier and no new `.codegraph-rust/` exists yet, rename the
/// dir in place. Idempotent and best-effort — on failure we leave the
/// legacy dir alone and the user gets a fresh empty index in the new dir.
fn migrate_legacy_data_dir(root: &Path) {
    let new_dir = root.join(DATA_DIR_NAME);
    let legacy_dir = root.join(LEGACY_DATA_DIR_NAME);
    if new_dir.exists() || !legacy_dir.exists() {
        return;
    }
    // Only treat the legacy dir as ours if it has a codegraph.db inside —
    // otherwise it could be a directory the TS implementation owns.
    if !legacy_dir.join("codegraph.db").exists() {
        return;
    }
    if let Err(e) = std::fs::rename(&legacy_dir, &new_dir) {
        eprintln!(
            "warn: could not migrate {} → {} ({}). A fresh empty index will be created.",
            legacy_dir.display(),
            new_dir.display(),
            e
        );
    } else {
        eprintln!(
            "migrated {} → {} (from v0.1/v0.2.0)",
            legacy_dir.display(),
            new_dir.display()
        );
    }
}

fn cmd_init(root: &Path) -> Result<()> {
    migrate_legacy_data_dir(root);
    let dir = codegraph_dir(root);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let _ = Database::open(db_path(root)).context("open db")?;
    println!("Initialised {}", dir.display());
    Ok(())
}

fn detect_language(path: &Path) -> Option<Language> {
    let ext = path.extension()?.to_str()?;
    Some(match ext {
        "ts" => Language::Typescript,
        "tsx" => Language::Tsx,
        "js" | "mjs" | "cjs" => Language::Javascript,
        "jsx" => Language::Jsx,
        "py" => Language::Python,
        "rs" => Language::Rust,
        "go" => Language::Go,
        "java" => Language::Java,
        "c" | "h" => Language::C,
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Language::Cpp,
        "cs" => Language::Csharp,
        "php" => Language::Php,
        "rb" => Language::Ruby,
        "swift" => Language::Swift,
        "kt" | "kts" => Language::Kotlin,
        "dart" => Language::Dart,
        "scala" | "sc" => Language::Scala,
        "pas" | "pp" | "dpr" | "dfm" | "fmx" => Language::Pascal,
        "svelte" => Language::Svelte,
        "vue" => Language::Vue,
        "liquid" => Language::Liquid,
        _ => return None,
    })
}

fn cmd_index(root: &Path, no_gitignore: bool, no_auto_resolve: bool) -> Result<()> {
    let stats = run_index(root, false, no_gitignore)?;
    println!(
        "Indexed {} files ({} new, {} updated, {} unchanged), {} nodes",
        stats.touched, stats.new, stats.updated, stats.unchanged, stats.nodes
    );
    // v0.5.1: `--no-auto-resolve` skips the heuristic pass so that
    // `resolve --use-lsp` can see the freshly-extracted
    // `unresolved_refs` rows. Without this, the heuristic pass clears
    // every row after writing its edges, and the LSP pass finds an
    // empty queue.
    if no_auto_resolve {
        println!(
            "Skipping auto-resolve (--no-auto-resolve). Run `codegraph-rust resolve` \
             (heuristic) or `codegraph-rust resolve --use-lsp` (LSP) next."
        );
        return Ok(());
    }
    // Auto-resolve so `_callers` / `_callees` / `_impact` work
    // immediately after `index`. v0.2.3 left edges:0 unless the user
    // also ran `codegraph-rust resolve` manually — the graph traversal
    // tools looked broken to anyone who didn't read the docs.
    let db = Database::open(db_path(root)).context("open db for auto-resolve")?;
    let import_edges = unwrap_or_warn(codegraph_resolve::resolve_imports(&db), "resolve_imports");
    let call_edges = unwrap_or_warn(codegraph_resolve::resolve_calls(&db), "resolve_calls");
    let inheritance_edges = unwrap_or_warn(
        codegraph_resolve::resolve_inheritance(&db),
        "resolve_inheritance",
    );
    let mut framework_edges = 0usize;
    let mut matched: Vec<&'static str> = Vec::new();
    // v0.4.0 G: fetch the wide FTS5 node snapshot once and share it
    // across every resolver instead of re-running the prefix-
    // disjunction scan 15× per pass.
    let all_nodes = unwrap_or_warn(
        codegraph_resolve::frameworks::list_all_nodes(&db),
        "list_all_nodes",
    );
    for fw in codegraph_resolve::all_frameworks() {
        if fw.detect(&db) {
            if let Ok(n) = fw.resolve_with_nodes(&db, &all_nodes) {
                framework_edges += n;
                matched.push(fw.name());
            }
        }
    }
    println!(
        "Resolved {import_edges} import edges, {call_edges} call edges, {inheritance_edges} inheritance edges, {framework_edges} framework edges ({} matched: {})",
        matched.len(),
        if matched.is_empty() {
            "none".to_string()
        } else {
            matched.join(", ")
        }
    );
    Ok(())
}

#[derive(Default)]
struct IndexStats {
    touched: usize,
    new: usize,
    updated: usize,
    unchanged: usize,
    nodes: usize,
}

/// Walk + extract + upsert, skipping files whose content hash matches the
/// stored one. `force_full` ignores the cached hash and re-indexes everything
/// — used by `codegraph index`. `sync` calls this with `force_full = false`.
/// `no_gitignore=true` bypasses the built-in ignore list (`node_modules/`,
/// `target/`, `.git/`, `.codegraph*/`) so users can pull in vendored
/// dependencies — at the cost of a much larger index.
fn run_index(root: &Path, force_full: bool, no_gitignore: bool) -> Result<IndexStats> {
    let db = Database::open(db_path(root)).context("open db")?;
    // Wrap the whole walk in one SQLite transaction. Without this, each
    // `upsert_node` / `upsert_call_site` / `upsert_inheritance_ref` /
    // `upsert_file_record` was its own auto-commit — 50k+ fsyncs on a
    // fresh index. Batched commits give a 5–20× speedup on typical
    // hardware. v0.3.5 audit finding H.
    db.transaction(|db| {
        let mut stats = IndexStats::default();
        run_index_body(root, force_full, no_gitignore, db, &mut stats)?;
        Ok(stats)
    })
    .map_err(|e| anyhow::anyhow!("{e}"))
}

fn run_index_body(
    root: &Path,
    force_full: bool,
    no_gitignore: bool,
    db: &Database,
    stats: &mut IndexStats,
) -> codegraph_db::Result<()> {
    for entry in WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        // `.codegraph*/` is ALWAYS skipped — it's the DB's own data dir
        // and indexing it would create cycles. Only the dependency
        // ignores (node_modules / .git / target) are gated on
        // `--no-gitignore`.
        if path.components().any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some(".codegraph-rust") | Some(".codegraph")
            )
        }) {
            continue;
        }
        if !no_gitignore
            && path.components().any(|c| {
                matches!(
                    c.as_os_str().to_str(),
                    Some("node_modules") | Some(".git") | Some("target")
                )
            })
        {
            continue;
        }
        let Some(lang) = detect_language(path) else {
            continue;
        };
        let source = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let rel = path.strip_prefix(root).unwrap_or(path);
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let hash = content_hash(&source);
        let prior = db.file_hash(&rel_str)?;
        if !force_full && prior.as_deref() == Some(hash.as_str()) {
            stats.unchanged += 1;
            stats.touched += 1;
            continue;
        }
        if prior.is_some() {
            db.delete_nodes_in_file(&rel_str)?;
            // Drop stale call-sites from the previous extraction so we
            // don't double-emit Calls edges after `resolve_calls`.
            let _ = db.delete_call_sites_in_file(&rel_str);
            let _ = db.delete_inheritance_refs_in_file(&rel_str);
            stats.updated += 1;
        } else {
            stats.new += 1;
        }
        let result = match extract_source(ExtractInput {
            path: &rel_str,
            source: &source,
            language: lang,
        }) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skip {}: {}", rel_str, e);
                continue;
            }
        };
        for n in &result.nodes {
            db.upsert_node(n)?;
            stats.nodes += 1;
        }
        // Persist call-sites so `resolve_calls` can bind them.
        for cs in &result.call_sites {
            let _ = db.upsert_call_site(
                &cs.enclosing_id,
                &cs.name,
                &cs.file_path,
                &language_tag(lang),
                cs.start_line,
                cs.start_column,
            );
        }
        // Persist inheritance refs so `resolve_inheritance` can bind them.
        for ir in &result.inheritance_refs {
            let _ = db.upsert_inheritance_ref(
                &ir.from_node_id,
                &ir.name,
                ir.kind,
                &ir.file_path,
                &language_tag(lang),
                ir.start_line,
                ir.start_column,
            );
        }
        db.upsert_file_record(
            &rel_str,
            &hash,
            &language_tag(lang),
            source.len() as i64,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0),
            result.nodes.len() as i64,
        )?;
        stats.touched += 1;
    }
    Ok(())
}

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use codegraph_core::Language;
use codegraph_db::Database;
use codegraph_extract::{extract_source, ExtractInput};
use codegraph_installer::{registry, InstallOptions, Location};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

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
    Index,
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
    Resolve,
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
    let cli = Cli::parse();
    let cwd = std::env::current_dir()?;
    // One-shot migration of legacy `.codegraph/` from v0.1.x/v0.2.0 →
    // `.codegraph-rust/`. Safe to call on every invocation: bails immediately
    // if the new dir already exists or the legacy dir doesn't look like ours.
    migrate_legacy_data_dir(&cwd);
    match cli.command {
        Cmd::Init => cmd_init(&cwd),
        Cmd::Uninit => cmd_uninit(&cwd),
        Cmd::Index => cmd_index(&cwd),
        Cmd::Sync { watch } => cmd_sync(&cwd, watch),
        Cmd::Status => cmd_status(&cwd),
        Cmd::Query { query, limit } => cmd_query(&cwd, &query, limit),
        Cmd::Files => cmd_files(&cwd),
        Cmd::Context { task, limit } => cmd_context(&cwd, &task, limit),
        Cmd::Affected { target, depth } => cmd_affected(&cwd, &target, depth),
        Cmd::Resolve => cmd_resolve(&cwd),
        Cmd::Diff { other, snapshot } => cmd_diff(&cwd, &other, snapshot),
        Cmd::Serve { path } => cmd_serve(path.as_deref().unwrap_or(&cwd)),
        Cmd::Install { location } => cmd_install(location.into()),
        Cmd::Uninstall { location } => cmd_uninstall(location.into()),
    }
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
    println!("Status: ok");
    println!("  db path:    {}", p.display());
    println!("  backend:    rusqlite (bundled, FTS5)");
    println!("  files:      {}", files);
    println!("  nodes:      {}", nodes);
    println!("  edges:      {}", edges);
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
    let stats = run_index(root, false)?;
    println!(
        "Sync: {} touched ({} new, {} updated, {} unchanged), {} nodes",
        stats.touched, stats.new, stats.updated, stats.unchanged, stats.nodes
    );
    if !watch {
        return Ok(());
    }
    let (_w, rx) = codegraph_sync::Watcher::start(root, &[], std::time::Duration::from_millis(500))
        .context("start watcher")?;
    println!("Watching {} (Ctrl-C to stop)…", root.display());
    while let Ok(event) = rx.recv() {
        println!("change: {:?}", event);
        let s = run_index(root, false)?;
        println!(
            "  → {} touched, {} updated, {} nodes",
            s.touched, s.updated, s.nodes
        );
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

fn cmd_resolve(root: &Path) -> Result<()> {
    let db = Database::open(db_path(root)).context("open db")?;
    let import_edges = codegraph_resolve::resolve_imports(&db)?;
    println!("Imports resolved: {import_edges} new edges");
    let call_edges = codegraph_resolve::resolve_calls(&db)?;
    println!("Calls resolved: {call_edges} new edges");
    let frameworks = codegraph_resolve::frameworks::detect_frameworks(&db);
    if frameworks.is_empty() {
        println!("No frameworks detected.");
    } else {
        for fw in frameworks {
            let n = fw
                .resolve(&db)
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
    let server = codegraph_mcp::McpServer::open(db_path(root)).context("open db for serve")?;
    server.serve_stdio().context("serve stdio")?;
    Ok(())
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
        "pas" | "pp" | "dpr" => Language::Pascal,
        "svelte" => Language::Svelte,
        "vue" => Language::Vue,
        "liquid" => Language::Liquid,
        _ => return None,
    })
}

fn cmd_index(root: &Path) -> Result<()> {
    let stats = run_index(root, false)?;
    println!(
        "Indexed {} files ({} new, {} updated, {} unchanged), {} nodes",
        stats.touched, stats.new, stats.updated, stats.unchanged, stats.nodes
    );
    // Auto-resolve so `_callers` / `_callees` / `_impact` work
    // immediately after `index`. v0.2.3 left edges:0 unless the user
    // also ran `codegraph-rust resolve` manually — the graph traversal
    // tools looked broken to anyone who didn't read the docs.
    let db = Database::open(db_path(root)).context("open db for auto-resolve")?;
    let import_edges = codegraph_resolve::resolve_imports(&db).unwrap_or(0);
    let call_edges = codegraph_resolve::resolve_calls(&db).unwrap_or(0);
    let mut framework_edges = 0usize;
    let mut matched: Vec<&'static str> = Vec::new();
    for fw in codegraph_resolve::all_frameworks() {
        if fw.detect(&db) {
            if let Ok(n) = fw.resolve(&db) {
                framework_edges += n;
                matched.push(fw.name());
            }
        }
    }
    println!(
        "Resolved {import_edges} import edges, {call_edges} call edges, {framework_edges} framework edges ({} matched: {})",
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
fn run_index(root: &Path, force_full: bool) -> Result<IndexStats> {
    let db = Database::open(db_path(root)).context("open db")?;
    let mut stats = IndexStats::default();
    for entry in WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.components().any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some(".codegraph-rust")
                    | Some(".codegraph")
                    | Some("node_modules")
                    | Some(".git")
                    | Some("target")
            )
        }) {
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
    Ok(stats)
}

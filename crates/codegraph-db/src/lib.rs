//! SQLite + FTS5 persistence for CodeGraph.
//!
//! Schema source of truth: `schema.sql` (mirrors TS `src/db/schema.sql`).

use codegraph_core::{Edge, EdgeKind, Language, Node, NodeKind, Provenance, Visibility};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use thiserror::Error;

const SCHEMA_SQL: &str = include_str!("../schema.sql");

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serde: {0}")]
    Serde(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, DbError>;

pub struct Database {
    conn: Connection,
}

/// One row returned by [`Database::find_low_confidence_calls`]:
/// `(source_id, target_id, source_file_path, line, col)`. Used by the
/// v0.5.2 LSP-upgrade pass — extracted as an alias to keep the
/// function signature legible (clippy `type_complexity`).
pub type LowConfidenceCallRow = (String, String, String, u32, u32);

/// One pending call-site row from `unresolved_refs` (reference_kind = 'call').
#[derive(Debug, Clone)]
pub struct CallSiteRow {
    pub id: i64,
    pub from_node_id: String,
    pub name: String,
    pub line: u32,
    pub col: u32,
    pub file_path: String,
    pub language: String,
}

/// One pending inheritance row from `unresolved_refs` (reference_kind =
/// 'extends' or 'implements').
#[derive(Debug, Clone)]
pub struct InheritanceRefRow {
    pub id: i64,
    pub from_node_id: String,
    pub name: String,
    pub reference_kind: String, // "extends" or "implements"
    pub line: u32,
    pub col: u32,
    pub file_path: String,
    pub language: String,
}

impl Database {
    /// Open (or create) a database, running the bundled schema on first open.
    /// Idempotent — `CREATE TABLE IF NOT EXISTS` keeps re-opens cheap.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        conn.execute_batch(SCHEMA_SQL)?;
        Ok(Self { conn })
    }

    /// Run `closure` inside a single SQLite transaction. Wraps the
    /// closure in `BEGIN IMMEDIATE` / `COMMIT` (or `ROLLBACK` on error).
    /// Used by `cmd_index` to batch the 50k+ INSERTs of a fresh index
    /// into one fsync — gives a 5–20× speedup on hot SSDs, much more on
    /// spinning rust. v0.3.5 audit finding H.
    ///
    /// The closure receives `&self`, NOT a `&Transaction`, so callers
    /// can use the existing upsert/get/etc methods unchanged. The
    /// transaction is implicit at the SQLite connection level — every
    /// statement run by these methods participates in it. Nested
    /// calls would deadlock (`BEGIN IMMEDIATE` reserves the writer);
    /// don't.
    pub fn transaction<R>(&self, f: impl FnOnce(&Self) -> Result<R>) -> Result<R> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(v) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                // Best-effort rollback — if the rollback itself fails
                // (e.g. busy/locked) the connection's autocommit state
                // is whatever sqlite leaves it in. Propagating the
                // original error is more useful than the rollback one.
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Names of every table and virtual table in this DB. Used by smoke tests.
    pub fn table_names(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type IN ('table') ORDER BY name")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn upsert_node(&self, n: &Node) -> Result<()> {
        let decorators = serde_json::to_string(&n.decorators)?;
        let type_params = serde_json::to_string(&n.type_parameters)?;
        let kind = serde_json::to_value(n.kind)?
            .as_str()
            .unwrap_or_default()
            .to_string();
        let language = serde_json::to_value(n.language)?
            .as_str()
            .unwrap_or_default()
            .to_string();
        let visibility = n
            .visibility
            .map(|v| serde_json::to_value(v).map(|j| j.as_str().unwrap_or("").to_string()))
            .transpose()?;
        self.conn.execute(
            "INSERT OR REPLACE INTO nodes (
                id, kind, name, qualified_name, file_path, language,
                start_line, end_line, start_column, end_column,
                docstring, signature, visibility,
                is_exported, is_async, is_static, is_abstract,
                decorators, type_parameters, updated_at
            ) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![
                n.id,
                kind,
                n.name,
                n.qualified_name,
                n.file_path,
                language,
                n.start_line,
                n.end_line,
                n.start_column,
                n.end_column,
                n.docstring,
                n.signature,
                visibility,
                n.is_exported as i32,
                n.is_async as i32,
                n.is_static as i32,
                n.is_abstract as i32,
                decorators,
                type_params,
                n.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_node(&self, id: &str) -> Result<Option<Node>> {
        self.conn
            .query_row(
                "SELECT id, kind, name, qualified_name, file_path, language,
                        start_line, end_line, start_column, end_column,
                        docstring, signature, visibility,
                        is_exported, is_async, is_static, is_abstract,
                        decorators, type_parameters, updated_at
                 FROM nodes WHERE id = ?",
                [id],
                row_to_node,
            )
            .optional()
            .map_err(Into::into)
    }

    /// Look up nodes whose id starts with `prefix`. Used by the MCP
    /// `_get_node` tool so humans can type a short hex prefix instead
    /// of pasting the full 16-char id. The hard `limit` cap stops a
    /// 1-char prefix (`a`) from streaming half the DB. Caller is
    /// expected to error / disambiguate on `> 1` result.
    pub fn find_nodes_by_id_prefix(&self, prefix: &str, limit: usize) -> Result<Vec<Node>> {
        // Empty prefix would match everything — refuse early so a
        // typo doesn't accidentally dump 100k rows.
        if prefix.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!("{prefix}%");
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, name, qualified_name, file_path, language,
                    start_line, end_line, start_column, end_column,
                    docstring, signature, visibility,
                    is_exported, is_async, is_static, is_abstract,
                    decorators, type_parameters, updated_at
             FROM nodes WHERE id LIKE ?1 LIMIT ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![pattern, limit as i64], row_to_node)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn node_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0))?)
    }

    pub fn edge_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM edges", [], |r| r.get(0))?)
    }

    /// Break edge count out per `kind` (snake_case string stored in the
    /// `edges.kind` column). Returns an alphabetically-sorted list of
    /// `(kind, count)` pairs; kinds that have zero edges aren't listed.
    /// Used by `codegraph_status` to surface what kinds of edges are
    /// populated — `_callers` returning empty was historically confusing
    /// because `_status` only reported the total.
    pub fn edge_count_by_kind(&self) -> Result<Vec<(String, i64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT kind, COUNT(*) FROM edges GROUP BY kind ORDER BY kind")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Distinct file paths that have at least one node, alphabetically sorted.
    pub fn distinct_file_paths(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT file_path FROM nodes ORDER BY file_path")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Record (or update) a file's content hash + size. Used by incremental
    /// sync to skip files whose contents haven't changed since the last index.
    pub fn upsert_file_record(
        &self,
        path: &str,
        content_hash: &str,
        language: &str,
        size: i64,
        modified_at: i64,
        node_count: i64,
    ) -> Result<()> {
        let now = modified_at;
        self.conn.execute(
            "INSERT OR REPLACE INTO files
                (path, content_hash, language, size, modified_at, indexed_at, node_count, errors)
             VALUES (?, ?, ?, ?, ?, ?, ?, NULL)",
            params![
                path,
                content_hash,
                language,
                size,
                modified_at,
                now,
                node_count
            ],
        )?;
        Ok(())
    }

    /// Look up a previously-indexed file's hash; None if not recorded.
    pub fn file_hash(&self, path: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT content_hash FROM files WHERE path = ?",
                [path],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Drop every node whose `file_path` equals `path` (CASCADE removes edges).
    /// Used by incremental sync when a file's content changed.
    pub fn delete_nodes_in_file(&self, path: &str) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM nodes WHERE file_path = ?", [path])?)
    }

    /// All nodes whose `file_path` matches exactly.
    pub fn nodes_in_file(&self, file_path: &str) -> Result<Vec<Node>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, name, qualified_name, file_path, language,
                    start_line, end_line, start_column, end_column,
                    docstring, signature, visibility,
                    is_exported, is_async, is_static, is_abstract,
                    decorators, type_parameters, updated_at
             FROM nodes WHERE file_path = ? ORDER BY start_line",
        )?;
        let rows = stmt.query_map([file_path], row_to_node)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_edge(&self, e: &Edge) -> Result<()> {
        let kind = serde_json::to_value(e.kind)?
            .as_str()
            .unwrap_or_default()
            .to_string();
        let metadata = match &e.metadata {
            Some(v) => Some(serde_json::to_string(v)?),
            None => None,
        };
        let provenance = e
            .provenance
            .map(|p| serde_json::to_value(p).map(|j| j.as_str().unwrap_or("").to_string()))
            .transpose()?;
        self.conn.execute(
            "INSERT INTO edges (source, target, kind, metadata, line, col, provenance)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![e.source, e.target, kind, metadata, e.line, e.column, provenance],
        )?;
        Ok(())
    }

    /// Find every `Calls` edge whose source node has the given
    /// `language` and whose `metadata.confidence` is NOT `"high"` —
    /// i.e. anything the heuristic NameMatcher wasn't completely sure
    /// about (shared-prefix matches and name-anywhere matches both
    /// qualify). Used by the v0.5.2 LSP-upgrade pass. Skipping only
    /// `high` (= same-directory match) is the right tradeoff:
    /// same-dir is overwhelmingly correct, anything else is worth a
    /// second look.
    pub fn find_low_confidence_calls(&self, language: &str) -> Result<Vec<LowConfidenceCallRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.source, e.target, n.file_path, e.line, e.col
             FROM edges e
             JOIN nodes n ON n.id = e.source
             WHERE e.kind = 'calls'
               AND n.language = ?1
               AND e.metadata IS NOT NULL
               AND json_extract(e.metadata, '$.confidence') IS NOT NULL
               AND json_extract(e.metadata, '$.confidence') != 'high'
               AND json_extract(e.metadata, '$.confidence') != 'exact'",
        )?;
        let rows = stmt.query_map(params![language], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<u32>>(3)?.unwrap_or(0),
                r.get::<_, Option<u32>>(4)?.unwrap_or(0),
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Edges originating from `source_id`. Returned in insertion order.
    pub fn edges_from(&self, source_id: &str) -> Result<Vec<Edge>> {
        let mut stmt = self.conn.prepare(
            "SELECT source, target, kind, metadata, line, col, provenance
             FROM edges WHERE source = ? ORDER BY id",
        )?;
        let rows = stmt.query_map([source_id], row_to_edge)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Edges targeting `target_id`.
    pub fn edges_to(&self, target_id: &str) -> Result<Vec<Edge>> {
        let mut stmt = self.conn.prepare(
            "SELECT source, target, kind, metadata, line, col, provenance
             FROM edges WHERE target = ? ORDER BY id",
        )?;
        let rows = stmt.query_map([target_id], row_to_edge)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Persist a discovered call-site as an `unresolved_refs` row with
    /// `reference_kind = "call"`. Used by `codegraph-extract` to record
    /// callee identifiers that `codegraph-resolve::resolve_calls` will
    /// later bind to target Function/Method nodes.
    ///
    /// We piggy-back on the existing `unresolved_refs` table (already in
    /// the wire schema since v0.1) rather than adding a new `NodeKind` —
    /// the latter would break TS wire compatibility (see
    /// `codegraph-core/tests/node_kind.rs`).
    pub fn upsert_call_site(
        &self,
        from_node_id: &str,
        name: &str,
        file_path: &str,
        language: &str,
        line: u32,
        col: u32,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO unresolved_refs
                (from_node_id, reference_name, reference_kind, line, col, candidates, file_path, language)
             VALUES (?, ?, 'call', ?, ?, NULL, ?, ?)",
            params![from_node_id, name, line, col, file_path, language],
        )?;
        Ok(())
    }

    /// All pending call-sites (reference_kind = 'call'). Used by the
    /// `resolve_calls` pass.
    pub fn list_call_sites(&self) -> Result<Vec<CallSiteRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, from_node_id, reference_name, line, col, file_path, language
             FROM unresolved_refs
             WHERE reference_kind = 'call'
             ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CallSiteRow {
                id: r.get::<_, i64>(0)?,
                from_node_id: r.get(1)?,
                name: r.get(2)?,
                line: r.get(3)?,
                col: r.get(4)?,
                file_path: r.get(5)?,
                language: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Remove every call-site row for `file_path`. Called by incremental
    /// sync before re-extracting a changed file, so stale call-sites
    /// don't accumulate.
    pub fn delete_call_sites_in_file(&self, file_path: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM unresolved_refs WHERE reference_kind = 'call' AND file_path = ?",
            [file_path],
        )?)
    }

    /// Wipe every call-site row in the database. Used by `resolve_calls`
    /// after writing edges — call-sites are an extraction byproduct, not
    /// part of the queryable graph, so we don't want them piling up.
    pub fn clear_call_sites(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM unresolved_refs WHERE reference_kind = 'call'",
            [],
        )?)
    }

    /// Persist a discovered inheritance reference as an `unresolved_refs` row.
    /// `reference_kind` must be either `"extends"` or `"implements"`. Used by
    /// `codegraph-extract` to record parent-class / interface names that
    /// `codegraph-resolve::resolve_inheritance` will later bind to concrete
    /// target nodes.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_inheritance_ref(
        &self,
        from_node_id: &str,
        name: &str,
        reference_kind: &str,
        file_path: &str,
        language: &str,
        line: u32,
        col: u32,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO unresolved_refs
                (from_node_id, reference_name, reference_kind, line, col, candidates, file_path, language)
             VALUES (?, ?, ?, ?, ?, NULL, ?, ?)",
            params![from_node_id, name, reference_kind, line, col, file_path, language],
        )?;
        Ok(())
    }

    /// All pending inheritance refs (reference_kind = 'extends' or 'implements').
    /// Used by the `resolve_inheritance` pass.
    pub fn list_inheritance_refs(&self) -> Result<Vec<InheritanceRefRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, from_node_id, reference_name, reference_kind, line, col, file_path, language
             FROM unresolved_refs
             WHERE reference_kind IN ('extends', 'implements')
             ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(InheritanceRefRow {
                id: r.get::<_, i64>(0)?,
                from_node_id: r.get(1)?,
                name: r.get(2)?,
                reference_kind: r.get(3)?,
                line: r.get(4)?,
                col: r.get(5)?,
                file_path: r.get(6)?,
                language: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Remove every inheritance ref row for `file_path`. Called by incremental
    /// sync before re-extracting a changed file.
    pub fn delete_inheritance_refs_in_file(&self, file_path: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM unresolved_refs
             WHERE reference_kind IN ('extends', 'implements') AND file_path = ?",
            [file_path],
        )?)
    }

    /// Wipe every inheritance ref row in the database. Used by
    /// `resolve_inheritance` after writing edges.
    pub fn clear_inheritance_refs(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM unresolved_refs WHERE reference_kind IN ('extends', 'implements')",
            [],
        )?)
    }

    /// FTS5 search across nodes_fts (name + qualified_name + docstring + signature).
    pub fn search_nodes(&self, query: &str, limit: usize) -> Result<Vec<Node>> {
        self.search_nodes_filtered(query, None, None, limit)
    }

    /// FTS5 search with optional kind / language filters applied at the
    /// SQL layer. `kind` and `language` are the snake_case serde
    /// representations (`"class"`, `"method"`, `"ruby"`, `"tsx"`, …) —
    /// see `NodeKind` and `Language` in `codegraph-core`. Filtering
    /// happens inside SQLite so the result is correct even when an
    /// unfiltered FTS5 page would have been saturated by non-matching
    /// rows. This is the bug fix for [search-filter-postfilter-bug]:
    /// the previous implementation fetched `limit * 2` FTS5 hits, then
    /// post-filtered in memory, which silently starved `lang:tsx` /
    /// `lang:ts` queries on any project whose JS bundle out-ranked the
    /// TSX matches in FTS5.
    pub fn search_nodes_filtered(
        &self,
        query: &str,
        kind: Option<&str>,
        language: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Node>> {
        let mut sql = String::from(
            "SELECT n.id, n.kind, n.name, n.qualified_name, n.file_path, n.language,
                    n.start_line, n.end_line, n.start_column, n.end_column,
                    n.docstring, n.signature, n.visibility,
                    n.is_exported, n.is_async, n.is_static, n.is_abstract,
                    n.decorators, n.type_parameters, n.updated_at
             FROM nodes n
             JOIN nodes_fts f ON f.rowid = n.rowid
             WHERE nodes_fts MATCH ?",
        );
        if kind.is_some() {
            sql.push_str(" AND n.kind = ?");
        }
        if language.is_some() {
            sql.push_str(" AND n.language = ?");
        }
        sql.push_str(" LIMIT ?");

        let limit_i64 = limit as i64;
        let mut binds: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        binds.push(Box::new(query.to_string()));
        if let Some(k) = kind {
            binds.push(Box::new(k.to_string()));
        }
        if let Some(l) = language {
            binds.push(Box::new(l.to_string()));
        }
        binds.push(Box::new(limit_i64));

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            rusqlite::params_from_iter(binds.iter().map(|b| b.as_ref())),
            row_to_node,
        )?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Page-bounded FTS5 search. Returns one page of up to `page_size`
    /// nodes starting at `offset`. v0.4.0 — building block for
    /// [`Self::search_nodes_all`] so callers that need every match (the
    /// resolver passes' `list_*_nodes` helpers) don't have to keep a
    /// hard cap like the old `limit: 1_000_000`. Empty result signals
    /// "no more pages".
    pub fn search_nodes_paged(
        &self,
        query: &str,
        page_size: usize,
        offset: usize,
    ) -> Result<Vec<Node>> {
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.kind, n.name, n.qualified_name, n.file_path, n.language,
                    n.start_line, n.end_line, n.start_column, n.end_column,
                    n.docstring, n.signature, n.visibility,
                    n.is_exported, n.is_async, n.is_static, n.is_abstract,
                    n.decorators, n.type_parameters, n.updated_at
             FROM nodes n
             JOIN nodes_fts f ON f.rowid = n.rowid
             WHERE nodes_fts MATCH ?
             LIMIT ? OFFSET ?",
        )?;
        let rows = stmt.query_map(params![query, page_size as i64, offset as i64], row_to_node)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Fetch every node matching `query`, paging through 50k rows at a
    /// time so we never instantiate a single massive result set. Stops
    /// when a page comes back shorter than `page_size` (the SQLite
    /// convention for "end of stream"). Used by the resolver passes
    /// that historically capped at 1M; this removes the cap entirely
    /// while still bounding peak memory at one page.
    ///
    /// `hard_max` is a safety brake — defaults to `usize::MAX` if you
    /// pass `None`. Real callers usually want `Some(5_000_000)` or so
    /// to catch runaway queries.
    pub fn search_nodes_all(&self, query: &str, hard_max: Option<usize>) -> Result<Vec<Node>> {
        const PAGE: usize = 50_000;
        let cap = hard_max.unwrap_or(usize::MAX);
        let mut out: Vec<Node> = Vec::new();
        let mut offset = 0;
        loop {
            let take = PAGE.min(cap.saturating_sub(out.len()));
            if take == 0 {
                break;
            }
            let page = self.search_nodes_paged(query, take, offset)?;
            let n = page.len();
            out.extend(page);
            if n < take {
                break; // short page → exhausted
            }
            offset += n;
        }
        Ok(out)
    }
}

fn row_to_edge(r: &rusqlite::Row) -> rusqlite::Result<Edge> {
    let kind_str: String = r.get(2)?;
    let metadata_str: Option<String> = r.get(3)?;
    let provenance_str: Option<String> = r.get(6)?;
    let kind: EdgeKind =
        serde_json::from_value(serde_json::Value::String(kind_str)).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let metadata = metadata_str
        .map(|s| serde_json::from_str(&s))
        .transpose()
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let provenance: Option<Provenance> = provenance_str
        .map(|s| serde_json::from_value(serde_json::Value::String(s)))
        .transpose()
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
        })?;
    Ok(Edge {
        source: r.get(0)?,
        target: r.get(1)?,
        kind,
        metadata,
        line: r.get(4)?,
        column: r.get(5)?,
        provenance,
    })
}

fn row_to_node(r: &rusqlite::Row) -> rusqlite::Result<Node> {
    let kind: String = r.get(1)?;
    let lang: String = r.get(5)?;
    let visibility: Option<String> = r.get(12)?;
    let decorators_json: String = r.get(17)?;
    let tparams_json: String = r.get(18)?;

    let kind: NodeKind = serde_json::from_value(serde_json::Value::String(kind)).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let language: Language =
        serde_json::from_value(serde_json::Value::String(lang)).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let visibility: Option<Visibility> = match visibility {
        Some(s) => Some(
            serde_json::from_value(serde_json::Value::String(s)).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    12,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?,
        ),
        None => None,
    };
    let decorators: Vec<String> = serde_json::from_str(&decorators_json).unwrap_or_default();
    let type_parameters: Vec<String> = serde_json::from_str(&tparams_json).unwrap_or_default();

    Ok(Node {
        id: r.get(0)?,
        kind,
        name: r.get(2)?,
        qualified_name: r.get(3)?,
        file_path: r.get(4)?,
        language,
        start_line: r.get(6)?,
        end_line: r.get(7)?,
        start_column: r.get(8)?,
        end_column: r.get(9)?,
        docstring: r.get(10)?,
        signature: r.get(11)?,
        visibility,
        is_exported: r.get::<_, i32>(13)? != 0,
        is_async: r.get::<_, i32>(14)? != 0,
        is_static: r.get::<_, i32>(15)? != 0,
        is_abstract: r.get::<_, i32>(16)? != 0,
        decorators,
        type_parameters,
        updated_at: r.get(19)?,
    })
}

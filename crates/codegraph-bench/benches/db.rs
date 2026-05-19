//! Database write & query throughput.

use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::Database;
use criterion::{black_box, criterion_group, criterion_main, Criterion};
use tempfile::TempDir;

fn make_nodes(n: usize) -> Vec<Node> {
    (0..n)
        .map(|i| {
            Node::new(
                format!("id-{i}"),
                NodeKind::Function,
                format!("fn_{i}"),
                format!("a.ts::fn_{i}"),
                "a.ts".into(),
                Language::Typescript,
                (i as u32) + 1,
                (i as u32) + 5,
                0,
                10,
                1,
            )
        })
        .collect()
}

fn bench_db(c: &mut Criterion) {
    c.bench_function("upsert_1k_nodes", |b| {
        b.iter_with_setup(
            || {
                let dir = TempDir::new().unwrap();
                let db = Database::open(dir.path().join("g.db")).unwrap();
                (dir, db, make_nodes(1000))
            },
            |(dir, db, nodes)| {
                for n in &nodes {
                    db.upsert_node(black_box(n)).unwrap();
                }
                black_box(dir);
            },
        )
    });

    c.bench_function("fts5_search_10k_corpus", |b| {
        let dir = TempDir::new().unwrap();
        let db = Database::open(dir.path().join("g.db")).unwrap();
        for n in &make_nodes(10_000) {
            db.upsert_node(n).unwrap();
        }
        b.iter(|| {
            let hits = db.search_nodes("fn_42", 10).unwrap();
            black_box(hits);
        })
    });
}

criterion_group!(benches, bench_db);
criterion_main!(benches);

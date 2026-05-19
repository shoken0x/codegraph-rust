//! Graph traversal benchmarks.

use codegraph_core::{Edge, EdgeKind, Language, Node, NodeKind};
use codegraph_db::Database;
use codegraph_graph::GraphQuery;
use criterion::{black_box, criterion_group, criterion_main, Criterion};
use tempfile::TempDir;

fn seed_chain(db: &Database, len: usize) {
    for i in 0..len {
        let id = format!("n{i}");
        let n = Node::new(
            id.clone(),
            NodeKind::Function,
            format!("f{i}"),
            format!("a.ts::f{i}"),
            "a.ts".into(),
            Language::Typescript,
            1,
            2,
            0,
            1,
            1,
        );
        db.upsert_node(&n).unwrap();
        if i > 0 {
            db.upsert_edge(&Edge {
                source: format!("n{}", i - 1),
                target: id,
                kind: EdgeKind::Calls,
                metadata: None,
                line: None,
                column: None,
                provenance: None,
            })
            .unwrap();
        }
    }
}

fn bench_graph(c: &mut Criterion) {
    let dir = TempDir::new().unwrap();
    let db = Database::open(dir.path().join("g.db")).unwrap();
    seed_chain(&db, 1_000);
    let q = GraphQuery::new(&db);

    c.bench_function("impact_radius_depth_50_in_1k_chain", |b| {
        b.iter(|| {
            let r = q.impact_radius(black_box("n999"), 50).unwrap();
            black_box(r);
        })
    });

    c.bench_function("callers_direct", |b| {
        b.iter(|| {
            let r = q.callers(black_box("n500")).unwrap();
            black_box(r);
        })
    });
}

criterion_group!(benches, bench_graph);
criterion_main!(benches);

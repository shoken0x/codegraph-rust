//! Per-language parse throughput.

use codegraph_core::Language;
use codegraph_extract::{extract_source, ExtractInput};
use criterion::{black_box, criterion_group, criterion_main, Criterion};

const TS_SAMPLE: &str = r#"
export class Greeter {
    private name: string;
    constructor(name: string) { this.name = name; }
    greet(): string { return `Hello, ${this.name}`; }
    async fetch(): Promise<void> { return; }
}
export interface User { id: number; name: string; }
export function add(a: number, b: number): number { return a + b; }
"#;

const PY_SAMPLE: &str = r#"
class Greeter:
    def __init__(self, name):
        self.name = name
    def greet(self):
        return f"Hello, {self.name}"
    async def fetch(self):
        return None

def add(a, b):
    return a + b
"#;

fn bench_parse(c: &mut Criterion) {
    c.bench_function("parse_ts_small", |b| {
        b.iter(|| {
            let r = extract_source(ExtractInput {
                path: "a.ts",
                source: black_box(TS_SAMPLE),
                language: Language::Typescript,
            })
            .unwrap();
            black_box(r);
        })
    });

    c.bench_function("parse_py_small", |b| {
        b.iter(|| {
            let r = extract_source(ExtractInput {
                path: "a.py",
                source: black_box(PY_SAMPLE),
                language: Language::Python,
            })
            .unwrap();
            black_box(r);
        })
    });
}

criterion_group!(benches, bench_parse);
criterion_main!(benches);

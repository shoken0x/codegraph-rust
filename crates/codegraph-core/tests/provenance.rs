//! Wire-compatibility snapshot test for `Provenance`. Matches the 3
//! kebab-case string values in TS `codegraph/src/types.ts` (Provenance
//! union type). v0.3.5 added to lock the enum before R9 introduces a
//! new `Lsp` variant — without this, the future addition could break
//! `codegraph diff` against TS-produced DBs silently.

use codegraph_core::Provenance;

/// Canonical Provenance values, in TS declaration order.
///
/// **v0.4.0 note.** `lsp` was added as the seam for future
/// Language Server Protocol-backed resolution. The TS reference does
/// not ship it yet — until it does, no Rust resolver should emit edges
/// with `Provenance::Lsp` (otherwise `codegraph diff` will report
/// every such edge as a one-side mismatch). When TS adds it, the
/// listing here matches and cross-runtime diff stays green.
const TS_PROVENANCES: &[&str] = &["tree-sitter", "scip", "heuristic", "lsp"];

#[test]
fn all_provenance_values_round_trip_via_serde() {
    for s in TS_PROVENANCES {
        let json = format!("\"{s}\"");
        let parsed: Provenance =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("failed to parse {s:?}: {e}"));
        let back = serde_json::to_string(&parsed).unwrap();
        assert_eq!(back, json, "round-trip mismatch for {s:?}");
    }
}

#[test]
fn provenance_uses_kebab_case() {
    // tree-sitter has a hyphen, NOT an underscore. This is the
    // historical TS choice we mirror.
    assert_eq!(
        serde_json::to_string(&Provenance::TreeSitter).unwrap(),
        "\"tree-sitter\""
    );
}

#[test]
fn provenance_rejects_unknown_value() {
    // Guards the wire-compat pin: adding a new variant must be a
    // deliberate, TS-coordinated change. `lsp` was added in v0.4.0
    // as the R9 seam and is now accepted; arbitrary new strings must
    // still fail.
    assert!(serde_json::from_str::<Provenance>("\"manual\"").is_err());
    assert!(serde_json::from_str::<Provenance>("\"sumo\"").is_err());
}

//! Wire-compatibility snapshot test for `Visibility`. Matches the 4
//! lowercase string values in TS `codegraph/src/types.ts` (Visibility
//! union type). v0.3.5 added — without this, an accidental rename
//! (`Internal` → `Package`?) would silently break `codegraph diff`
//! against TS-produced DBs.

use codegraph_core::Visibility;

const TS_VISIBILITIES: &[&str] = &["public", "private", "protected", "internal"];

#[test]
fn all_visibility_values_round_trip_via_serde() {
    for s in TS_VISIBILITIES {
        let json = format!("\"{s}\"");
        let parsed: Visibility =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("failed to parse {s:?}: {e}"));
        let back = serde_json::to_string(&parsed).unwrap();
        assert_eq!(back, json, "round-trip mismatch for {s:?}");
    }
}

#[test]
fn visibility_uses_lowercase() {
    assert_eq!(
        serde_json::to_string(&Visibility::Public).unwrap(),
        "\"public\""
    );
    assert_eq!(
        serde_json::to_string(&Visibility::Protected).unwrap(),
        "\"protected\""
    );
}

#[test]
fn visibility_rejects_unknown_value() {
    // No "package" / "fileprivate" / "open" — those are language-specific
    // dialects (Java / Swift). They map to one of the 4 canonical
    // values during extraction, not into the Visibility enum.
    assert!(serde_json::from_str::<Visibility>("\"package\"").is_err());
    assert!(serde_json::from_str::<Visibility>("\"fileprivate\"").is_err());
}

//! Contract test: Language must match the 22 values in
//! `codegraph/src/types.ts` LANGUAGES const, in declaration order.

use codegraph_core::Language;

/// 22 canonical Language values from `codegraph/src/types.ts:66-89`.
const TS_LANGUAGES: &[&str] = &[
    "typescript",
    "javascript",
    "tsx",
    "jsx",
    "python",
    "go",
    "rust",
    "java",
    "c",
    "cpp",
    "csharp",
    "php",
    "ruby",
    "swift",
    "kotlin",
    "dart",
    "svelte",
    "vue",
    "liquid",
    "pascal",
    "scala",
    "unknown",
];

#[test]
fn all_languages_round_trip_via_serde() {
    for s in TS_LANGUAGES {
        let json = format!("\"{s}\"");
        let parsed: Language =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("parse {s:?}: {e}"));
        let back = serde_json::to_string(&parsed).unwrap();
        assert_eq!(back, json, "round-trip mismatch for {s:?}");
    }
}

#[test]
fn language_all_in_ts_declaration_order() {
    let serialized: Vec<String> = Language::all()
        .iter()
        .map(|k| {
            serde_json::to_string(k)
                .unwrap()
                .trim_matches('"')
                .to_string()
        })
        .collect();
    let expected: Vec<String> = TS_LANGUAGES.iter().map(|s| s.to_string()).collect();
    assert_eq!(serialized, expected);
}

#[test]
fn language_unknown_is_default_sentinel() {
    // TS uses 'unknown' as the catch-all; Default trait should agree.
    assert_eq!(Language::default(), Language::Unknown);
}

#[test]
fn language_rejects_unsupported_value() {
    assert!(serde_json::from_str::<Language>("\"haskell\"").is_err());
}

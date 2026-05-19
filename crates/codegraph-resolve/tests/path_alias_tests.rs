use codegraph_resolve::PathAliases;
use serde_json::json;

#[test]
fn resolves_star_alias() {
    let cfg = json!({
        "compilerOptions": {
            "paths": { "@/*": ["src/*"] }
        }
    });
    let aliases = PathAliases::from_tsconfig(&cfg);
    assert_eq!(aliases.apply("@/foo"), vec!["src/foo".to_string()]);
    assert_eq!(aliases.apply("@/foo/bar"), vec!["src/foo/bar".to_string()]);
}

#[test]
fn resolves_exact_alias() {
    let cfg = json!({
        "compilerOptions": {
            "paths": { "react": ["./vendor/react"] }
        }
    });
    let aliases = PathAliases::from_tsconfig(&cfg);
    assert_eq!(aliases.apply("react"), vec!["./vendor/react".to_string()]);
    // Literal alias must match exactly — `react-dom` is not `react`.
    assert!(aliases.apply("react-dom").is_empty());
}

#[test]
fn returns_none_for_unmatched() {
    let cfg = json!({
        "compilerOptions": {
            "paths": { "@/*": ["src/*"] }
        }
    });
    let aliases = PathAliases::from_tsconfig(&cfg);
    assert!(aliases.apply("lodash").is_empty());
    assert!(aliases.apply("./relative/path").is_empty());
}

#[test]
fn handles_missing_paths_field() {
    let cfg = json!({ "compilerOptions": { "baseUrl": "." } });
    let aliases = PathAliases::from_tsconfig(&cfg);
    assert!(aliases.is_empty());
    assert!(aliases.apply("anything").is_empty());

    let empty = serde_json::Value::Object(Default::default());
    assert!(PathAliases::from_tsconfig(&empty).is_empty());
}

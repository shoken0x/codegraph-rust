use serde::{Deserialize, Serialize};

/// A source language recognised by CodeGraph.
///
/// Wire-compatible with TS `Language` — see `tests/language.rs`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Typescript,
    Javascript,
    Tsx,
    Jsx,
    Python,
    Go,
    Rust,
    Java,
    C,
    Cpp,
    Csharp,
    Php,
    Ruby,
    Swift,
    Kotlin,
    Dart,
    Svelte,
    Vue,
    Liquid,
    Pascal,
    Scala,
    #[default]
    Unknown,
}

impl Language {
    pub const fn all() -> &'static [Language] {
        use Language::*;
        &[
            Typescript, Javascript, Tsx, Jsx, Python, Go, Rust, Java, C, Cpp, Csharp, Php, Ruby,
            Swift, Kotlin, Dart, Svelte, Vue, Liquid, Pascal, Scala, Unknown,
        ]
    }
}

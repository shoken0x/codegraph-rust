use serde::{Deserialize, Serialize};

/// A typed relationship between two nodes.
///
/// Wire-compatible with TS `EdgeKind` — see `tests/edge_kind.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Contains,
    Calls,
    Imports,
    Exports,
    Extends,
    Implements,
    References,
    TypeOf,
    Returns,
    Instantiates,
    Overrides,
    Decorates,
}

impl EdgeKind {
    pub const fn all() -> &'static [EdgeKind] {
        use EdgeKind::*;
        &[
            Contains,
            Calls,
            Imports,
            Exports,
            Extends,
            Implements,
            References,
            TypeOf,
            Returns,
            Instantiates,
            Overrides,
            Decorates,
        ]
    }
}

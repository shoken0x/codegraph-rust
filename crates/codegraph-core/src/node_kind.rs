use serde::{Deserialize, Serialize};

/// A node in the code knowledge graph.
///
/// String representations are wire-compatible with `codegraph/src/types.ts`
/// — see the contract test in `tests/node_kind.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    File,
    Module,
    Class,
    Struct,
    Interface,
    Trait,
    Protocol,
    Function,
    Method,
    Property,
    Field,
    Variable,
    Constant,
    Enum,
    EnumMember,
    TypeAlias,
    Namespace,
    Parameter,
    Import,
    Export,
    Route,
    Component,
}

impl NodeKind {
    /// Every variant in declaration order — must match TS `NODE_KINDS`.
    pub const fn all() -> &'static [NodeKind] {
        use NodeKind::*;
        &[
            File, Module, Class, Struct, Interface, Trait, Protocol, Function, Method, Property,
            Field, Variable, Constant, Enum, EnumMember, TypeAlias, Namespace, Parameter, Import,
            Export, Route, Component,
        ]
    }
}

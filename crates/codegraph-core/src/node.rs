use crate::{Language, NodeKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Public,
    Private,
    Protected,
    Internal,
}

/// A code symbol — wire-compatible with TS `Node` interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub name: String,
    pub qualified_name: String,
    pub file_path: String,
    pub language: Language,
    pub start_line: u32,
    pub end_line: u32,
    pub start_column: u32,
    pub end_column: u32,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub docstring: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub signature: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub visibility: Option<Visibility>,
    #[serde(default)]
    pub is_exported: bool,
    #[serde(default)]
    pub is_async: bool,
    #[serde(default)]
    pub is_static: bool,
    #[serde(default)]
    pub is_abstract: bool,
    #[serde(default)]
    pub decorators: Vec<String>,
    #[serde(default)]
    pub type_parameters: Vec<String>,
    pub updated_at: i64,
}

impl Node {
    /// Build a Node with sensible defaults for optional fields.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        kind: NodeKind,
        name: String,
        qualified_name: String,
        file_path: String,
        language: Language,
        start_line: u32,
        end_line: u32,
        start_column: u32,
        end_column: u32,
        updated_at: i64,
    ) -> Self {
        Self {
            id,
            kind,
            name,
            qualified_name,
            file_path,
            language,
            start_line,
            end_line,
            start_column,
            end_column,
            docstring: None,
            signature: None,
            visibility: None,
            is_exported: false,
            is_async: false,
            is_static: false,
            is_abstract: false,
            decorators: Vec::new(),
            type_parameters: Vec::new(),
            updated_at,
        }
    }
}

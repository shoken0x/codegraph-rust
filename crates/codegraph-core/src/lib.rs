//! codegraph-core: Shared types (NodeKind, EdgeKind, Language, Node, Edge) and errors.
//!
//! Wire format mirrors `codegraph/src/types.ts`. Contract tests in `tests/`
//! pin every enum string and struct field shape to the TS reference.

mod edge;
mod edge_kind;
mod error;
mod language;
mod node;
mod node_kind;

pub use edge::{Edge, Provenance};
pub use edge_kind::EdgeKind;
pub use error::{CoreError, Result};
pub use language::Language;
pub use node::{Node, Visibility};
pub use node_kind::NodeKind;

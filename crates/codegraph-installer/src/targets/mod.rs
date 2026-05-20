use crate::{AgentTarget, TargetId};

pub mod claude;
pub mod claude_desktop;
pub mod codex;
pub mod cursor;
pub mod opencode;

/// All registered agent targets, in stable display order.
pub fn registry() -> Vec<Box<dyn AgentTarget>> {
    vec![
        Box::new(claude::ClaudeTarget),
        Box::new(claude_desktop::ClaudeDesktopTarget::new()),
        Box::new(cursor::CursorTarget),
        Box::new(codex::CodexTarget::default()),
        Box::new(opencode::OpencodeTarget::default()),
    ]
}

pub fn find(id: TargetId) -> Option<Box<dyn AgentTarget>> {
    registry().into_iter().find(|t| t.id() == id)
}

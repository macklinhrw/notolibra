//! The app tools' protocol (docs/native-chat.md, D4 and D14): what a tool
//! is ([`ToolSpec`]), who answers calls ([`ToolHost`]) and how
//! ([`ToolReply`], [`ToolResult`]). The drivers (`chat_runtime::tools`,
//! which re-exports all of this) carry it to Codex and Claude; the app's
//! tools (`app_core::agent_tools`) are written against it. It is its own
//! crate so that `app_core`, and everything on it, doesn't rebuild when the
//! chat runtime changes.

use serde_json::{Value, json};

/// One tool: its name, what it does, and its JSON input schema.
#[derive(Clone, Debug)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    /// Codex loads it only when its tool search asks (`deferLoading`), so
    /// its schema doesn't ride every turn; Claude Code defers MCP tools by
    /// itself when they are many.
    pub defer: bool,
}

/// A picture in an answer: its MIME type and base64 data.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolImage {
    pub mime: String,
    pub data: String,
}

/// A call's answer: text for the agent, any pictures, and whether it worked.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolResult {
    pub success: bool,
    pub text: String,
    pub images: Vec<ToolImage>,
}

impl ToolResult {
    pub fn ok(text: impl Into<String>) -> ToolResult {
        ToolResult { success: true, text: text.into(), images: Vec::new() }
    }

    pub fn failed(text: impl Into<String>) -> ToolResult {
        ToolResult { success: false, text: text.into(), images: Vec::new() }
    }

    pub fn with_image(mut self, mime: impl Into<String>, data: impl Into<String>) -> ToolResult {
        self.images.push(ToolImage { mime: mime.into(), data: data.into() });
        self
    }

    /// MCP's `tools/call` result.
    pub fn mcp(&self) -> Value {
        let mut content = vec![json!({ "type": "text", "text": self.text })];
        content.extend(self.images.iter().map(|i| json!({ "type": "image", "data": i.data, "mimeType": i.mime })));
        json!({ "content": content, "isError": !self.success })
    }

    /// Codex's `item/tool/call` response.
    pub fn codex(&self) -> Value {
        let mut items = vec![json!({ "type": "inputText", "text": self.text })];
        items.extend(self.images.iter().map(|i| json!({ "type": "inputImage", "imageUrl": format!("data:{};base64,{}", i.mime, i.data) })));
        json!({ "contentItems": items, "success": self.success })
    }
}

/// Answers one call, once. Dropped without an answer (a cancelled task, a
/// path that forgot), it answers that the tool stopped, so the agent's call
/// never waits forever.
pub struct ToolReply(Option<Box<dyn FnOnce(ToolResult) + Send>>);

/// What a [`ToolReply`] dropped unanswered tells the agent.
pub const DROPPED_REPLY: &str = "The tool stopped without answering.";

impl ToolReply {
    pub fn new(answer: impl FnOnce(ToolResult) + Send + 'static) -> ToolReply {
        ToolReply(Some(Box::new(answer)))
    }

    pub fn send(mut self, result: ToolResult) {
        if let Some(answer) = self.0.take() {
            answer(result)
        }
    }
}

impl Drop for ToolReply {
    fn drop(&mut self) {
        if let Some(answer) = self.0.take() {
            answer(ToolResult::failed(DROPPED_REPLY));
        }
    }
}

/// Who is calling: the chat (`ThreadId`) whose session made the call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolContext {
    pub chat: String,
}

pub trait ToolHost: Send + Sync + 'static {
    /// The namespace's description (`chatToolDescription`).
    fn description(&self) -> &str;
    fn specs(&self) -> &[ToolSpec];
    fn call(&self, context: ToolContext, name: &str, args: Value, reply: ToolReply);
}

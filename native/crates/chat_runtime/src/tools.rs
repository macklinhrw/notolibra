//! The app tools' transport (docs/native-chat.md, D4 and D14): one
//! [`ToolHost`] answers both drivers, which are only transports. Codex is
//! offered the tools as `dynamicTools` and calls them through
//! `item/tool/call`; Claude reaches them as our MCP server in the control
//! channel (`tools/list`, `tools/call`), named `mcp__second-brain__<tool>`.
//!
//! Calls arrive on a session's reader thread; the host answers through the
//! [`ToolReply`] later, from any thread, so the reader never waits. A
//! session holds [`Tools`]: the host and the chat it serves.

pub use tool_protocol::*;

use serde_json::{Value, json};
use std::sync::{Arc, RwLock};

/// A session's tools: the host, if any, and the chat it serves.
#[derive(Clone, Default)]
pub struct Tools {
    host: Option<Arc<dyn ToolHost>>,
    context: ToolContext,
}

impl Tools {
    pub fn new(host: Option<Arc<dyn ToolHost>>, chat: impl Into<String>) -> Tools {
        Tools { host, context: ToolContext { chat: chat.into() } }
    }

    pub fn none() -> Tools {
        Tools::default()
    }

    pub fn is_empty(&self) -> bool {
        self.host.as_ref().is_none_or(|h| h.specs().is_empty())
    }

    /// Whether the host offers `name`.
    pub fn offers(&self, name: &str) -> bool {
        self.host.as_ref().is_some_and(|h| h.specs().iter().any(|spec| spec.name == name))
    }

    /// Calls `name`; a tool the host doesn't offer fails at once.
    pub fn call(&self, name: &str, args: Value, reply: ToolReply) {
        match &self.host {
            Some(host) if self.offers(name) => host.call(self.context.clone(), name, args, reply),
            _ => reply.send(ToolResult::failed(format!("Notolibra has no tool named {name}."))),
        }
    }

    /// Codex's `dynamicTools` on `thread/start`: one namespace of functions.
    pub fn codex_dynamic_tools(&self) -> Option<Value> {
        let host = self.host.as_ref().filter(|h| !h.specs().is_empty())?;
        let specs: Vec<Value> = host
            .specs()
            .iter()
            .map(|spec| {
                let mut tool =
                    json!({ "type": "function", "name": spec.name, "description": spec.description, "inputSchema": spec.input_schema });
                if spec.defer {
                    tool["deferLoading"] = Value::Bool(true);
                }
                tool
            })
            .collect();
        Some(
            json!([{ "type": "namespace", "name": chat_model::instructions::TOOL_NAMESPACE, "description": host.description(), "tools": specs }]),
        )
    }

    /// Our MCP server's `tools/list` result.
    pub fn mcp_tools(&self) -> Value {
        let specs: Vec<Value> = self
            .host
            .iter()
            .flat_map(|h| h.specs().iter())
            .map(|spec| json!({ "name": spec.name, "description": spec.description, "inputSchema": spec.input_schema }))
            .collect();
        json!({ "tools": specs })
    }
}

/// Work-log wording for a call: (tool, arguments, running) → title.
pub type Titles = Arc<dyn Fn(&str, &Value, bool) -> Option<String> + Send + Sync>;

static TITLES: RwLock<Option<Titles>> = RwLock::new(None);

/// Sets how the work log names the app's tool calls. The wording belongs to
/// each tool's definition (the app's registry), the same for every session.
pub fn set_titles(titles: Titles) {
    *TITLES.write().unwrap() = Some(titles);
}

/// A call's work-log title: the registry's wording, else the tool's name.
pub fn title(tool: &str, args: &Value, running: bool) -> String {
    TITLES.read().unwrap().as_ref().and_then(|titles| titles(tool, args, running)).unwrap_or_else(|| tool.to_owned())
}

/// The web page a call works on: (tool, arguments) → address.
pub type Sites = Arc<dyn Fn(&str, &Value) -> Option<String> + Send + Sync>;

static SITES: RwLock<Option<Sites>> = RwLock::new(None);

/// Sets how the work log finds the page an app tool call works on (its
/// row shows the site's icon); the app's browser tools know.
pub fn set_sites(sites: Sites) {
    *SITES.write().unwrap() = Some(sites);
}

/// The web page a call works on, if the registry says.
pub fn site(tool: &str, args: &Value) -> Option<String> {
    SITES.read().unwrap().as_ref().and_then(|sites| sites(tool, args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Echo(Vec<ToolSpec>);

    impl ToolHost for Echo {
        fn description(&self) -> &str {
            "Echo"
        }
        fn specs(&self) -> &[ToolSpec] {
            &self.0
        }
        fn call(&self, context: ToolContext, name: &str, args: Value, reply: ToolReply) {
            reply.send(ToolResult::ok(format!("{} {name} {args}", context.chat)));
        }
    }

    fn echo() -> Tools {
        Tools::new(
            Some(Arc::new(Echo(vec![ToolSpec {
                name: "tasks_find".into(),
                description: "Find".into(),
                input_schema: json!({ "type": "object" }),
                defer: false,
            }]))),
            "chat-1",
        )
    }

    #[test]
    fn specs_reach_both_providers_in_their_shapes() {
        let tools = echo();
        let codex = tools.codex_dynamic_tools().unwrap();
        assert_eq!(codex[0]["name"], "second_brain");
        assert_eq!(
            codex[0]["tools"][0],
            json!({ "type": "function", "name": "tasks_find", "description": "Find", "inputSchema": { "type": "object" } })
        );
        assert_eq!(tools.mcp_tools()["tools"][0]["name"], "tasks_find");
        assert_eq!(Tools::none().mcp_tools(), json!({ "tools": [] }));
        assert!(Tools::none().codex_dynamic_tools().is_none());
        assert!(tools.offers("tasks_find") && !tools.offers("other"));
    }

    #[test]
    fn a_reply_answers_once_from_any_thread_with_the_chat() {
        let got = Arc::new(Mutex::new(None));
        let slot = got.clone();
        let reply = ToolReply::new(move |result| *slot.lock().unwrap() = Some(result));
        std::thread::spawn(move || echo().call("tasks_find", json!({}), reply)).join().unwrap();
        assert_eq!(got.lock().unwrap().clone().unwrap().text, "chat-1 tasks_find {}");
    }

    #[test]
    fn a_reply_dropped_unanswered_says_the_tool_stopped() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let slot = got.clone();
        drop(ToolReply::new(move |result| slot.lock().unwrap().push(result)));
        assert_eq!(*got.lock().unwrap(), vec![ToolResult::failed(DROPPED_REPLY)]);
        // A reply sent is answered once, not again as it drops.
        let slot = got.clone();
        ToolReply::new(move |result| slot.lock().unwrap().push(result)).send(ToolResult::ok("done"));
        assert_eq!(got.lock().unwrap().len(), 2);
    }

    #[test]
    fn images_go_in_each_providers_shape() {
        let result = ToolResult::ok("page 3").with_image("image/png", "AAAA");
        assert_eq!(result.mcp()["content"][1], json!({ "type": "image", "data": "AAAA", "mimeType": "image/png" }));
        assert_eq!(result.codex()["contentItems"][1], json!({ "type": "inputImage", "imageUrl": "data:image/png;base64,AAAA" }));
        assert_eq!(ToolResult::failed("no").mcp()["isError"], true);
    }
}

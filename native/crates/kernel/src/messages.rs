//! Turning the kernel's iopub, shell and stdin messages into
//! [`KernelEvent`]s, with outputs shaped as nbformat 4 stores them.

use serde_json::{Map, Value, json};

use crate::{KernelEvent, KernelStatus};

/// The events for one message. `msg_type` is the header's, `content` the
/// message's content as JSON, `parent` the request's id (empty when the
/// message has no parent). Status messages are handled by the caller, which
/// knows whether the kernel is still starting.
pub(crate) fn events(msg_type: &str, content: &Value, parent: &str) -> Vec<KernelEvent> {
    let parent = parent.to_string();
    let text = |key: &str| content.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let count = || content.get("execution_count").and_then(Value::as_i64).filter(|count| *count > 0);
    match msg_type {
        "execute_input" => count().map(|execution_count| KernelEvent::ExecuteInput { parent, execution_count }).into_iter().collect(),
        "stream" => {
            vec![KernelEvent::Output { parent, output: json!({"output_type": "stream", "name": text("name"), "text": text("text")}) }]
        }
        "display_data" => {
            let mut output = display_output("display_data", content);
            if let Some(id) = display_id(content) {
                output.insert("transient".into(), json!({ "display_id": id }));
            }
            vec![KernelEvent::Output { parent, output: Value::Object(output) }]
        }
        "update_display_data" => match display_id(content) {
            Some(display_id) => {
                let mut output = display_output("display_data", content);
                output.insert("transient".into(), json!({ "display_id": display_id }));
                vec![KernelEvent::UpdateDisplay { display_id, output: Value::Object(output) }]
            }
            None => Vec::new(),
        },
        "execute_result" => {
            let mut output = display_output("execute_result", content);
            output.insert("execution_count".into(), count().map(Value::from).unwrap_or(Value::Null));
            if let Some(id) = display_id(content) {
                output.insert("transient".into(), json!({ "display_id": id }));
            }
            vec![KernelEvent::Output { parent, output: Value::Object(output) }]
        }
        "error" => {
            let traceback = content.get("traceback").cloned().filter(Value::is_array).unwrap_or_else(|| json!([]));
            vec![KernelEvent::Output {
                parent,
                output: json!({"output_type": "error", "ename": text("ename"), "evalue": text("evalue"), "traceback": traceback}),
            }]
        }
        "clear_output" => vec![KernelEvent::ClearOutput { parent, wait: content.get("wait").and_then(Value::as_bool).unwrap_or(false) }],
        "execute_reply" => {
            let status = content.get("status").and_then(Value::as_str).unwrap_or("ok").to_string();
            vec![KernelEvent::ExecuteReply { parent, status, execution_count: count() }]
        }
        "input_request" => vec![KernelEvent::InputRequest {
            parent,
            prompt: text("prompt"),
            password: content.get("password").and_then(Value::as_bool).unwrap_or(false),
        }],
        _ => Vec::new(),
    }
}

/// A comm message's event (ipywidgets and other comms), with its buffers.
pub(crate) fn comm(msg_type: &str, content: &Value, parent: &str, buffers: Vec<Vec<u8>>) -> Option<KernelEvent> {
    let comm_id = content.get("comm_id")?.as_str()?.to_string();
    let data = content.get("data").cloned().unwrap_or_else(|| json!({}));
    let parent = parent.to_string();
    match msg_type {
        "comm_open" => Some(KernelEvent::CommOpen {
            parent,
            comm_id,
            target_name: content.get("target_name").and_then(Value::as_str).unwrap_or_default().to_string(),
            data,
            buffers,
        }),
        "comm_msg" => Some(KernelEvent::CommMsg { parent, comm_id, data, buffers }),
        "comm_close" => Some(KernelEvent::CommClose { comm_id }),
        _ => None,
    }
}

/// An iopub `status` message's state.
pub(crate) fn status(content: &Value) -> Option<KernelStatus> {
    match content.get("execution_state")?.as_str()? {
        "starting" => Some(KernelStatus::Starting),
        "busy" => Some(KernelStatus::Busy),
        "idle" => Some(KernelStatus::Idle),
        _ => None,
    }
}

/// `{"output_type", "data", "metadata"}` from a display message.
fn display_output(output_type: &str, content: &Value) -> Map<String, Value> {
    let object = |key: &str| content.get(key).cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
    let mut output = Map::new();
    output.insert("output_type".into(), output_type.into());
    output.insert("data".into(), object("data"));
    output.insert("metadata".into(), object("metadata"));
    output
}

fn display_id(content: &Value) -> Option<String> {
    content.get("transient")?.get("display_id")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(events: Vec<KernelEvent>) -> Value {
        match events.as_slice() {
            [KernelEvent::Output { parent, output }] => {
                assert_eq!(parent, "p");
                output.clone()
            }
            other => panic!("expected one output, got {other:?}"),
        }
    }

    #[test]
    fn outputs_are_nbformat_objects() {
        assert_eq!(
            output(events("stream", &json!({"name": "stdout", "text": "hi\n"}), "p")),
            json!({"output_type": "stream", "name": "stdout", "text": "hi\n"})
        );
        assert_eq!(
            output(events("execute_result", &json!({"execution_count": 3, "data": {"text/plain": "2"}, "metadata": {}}), "p")),
            json!({"output_type": "execute_result", "execution_count": 3, "data": {"text/plain": "2"}, "metadata": {}})
        );
        assert_eq!(
            output(events(
                "display_data",
                &json!({"data": {"image/png": "iVBO"}, "metadata": {"image/png": {"width": 1}}, "transient": {}}),
                "p"
            )),
            json!({"output_type": "display_data", "data": {"image/png": "iVBO"}, "metadata": {"image/png": {"width": 1}}})
        );
        assert_eq!(
            output(events("display_data", &json!({"data": {"text/plain": "a"}, "metadata": {}, "transient": {"display_id": "d1"}}), "p")),
            json!({"output_type": "display_data", "data": {"text/plain": "a"}, "metadata": {}, "transient": {"display_id": "d1"}})
        );
        assert_eq!(
            output(events("error", &json!({"ename": "ZeroDivisionError", "evalue": "division by zero", "traceback": ["a", "b"]}), "p")),
            json!({"output_type": "error", "ename": "ZeroDivisionError", "evalue": "division by zero", "traceback": ["a", "b"]})
        );
    }

    #[test]
    fn other_messages() {
        assert_eq!(
            events("update_display_data", &json!({"data": {"text/plain": "b"}, "metadata": {}, "transient": {"display_id": "d1"}}), ""),
            [KernelEvent::UpdateDisplay {
                display_id: "d1".into(),
                output: json!({"output_type": "display_data", "data": {"text/plain": "b"}, "metadata": {}, "transient": {"display_id": "d1"}})
            }]
        );
        assert_eq!(
            events("execute_input", &json!({"code": "1", "execution_count": 4}), "p"),
            [KernelEvent::ExecuteInput { parent: "p".into(), execution_count: 4 }]
        );
        assert_eq!(events("clear_output", &json!({"wait": true}), "p"), [KernelEvent::ClearOutput { parent: "p".into(), wait: true }]);
        assert_eq!(
            events("execute_reply", &json!({"status": "aborted", "execution_count": 0}), "p"),
            [KernelEvent::ExecuteReply { parent: "p".into(), status: "aborted".into(), execution_count: None }]
        );
        assert_eq!(
            events("input_request", &json!({"prompt": "name? ", "password": false}), "p"),
            [KernelEvent::InputRequest { parent: "p".into(), prompt: "name? ".into(), password: false }]
        );
        assert_eq!(status(&json!({"execution_state": "busy"})), Some(KernelStatus::Busy));
        assert!(events("comm_open", &json!({}), "p").is_empty());
    }
}

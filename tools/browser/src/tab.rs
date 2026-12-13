use std::sync::Arc;

use serde_json::{Value, json};

use crate::connection::{Connection, Event, Listener, Pending};
use crate::error::{BrowserError, Outcome};

const WORKER_TARGET: &str = "worker";
const ATTACHED_EVENT: &str = "Target.attachedToTarget";

#[derive(Debug, Clone)]
pub struct Tab {
    connection: Arc<Connection>,
    target_id: String,
    session_id: String,
}

fn page_value(mut reply: Value) -> Outcome<Value> {
    if let Some(details) = reply.get("exceptionDetails") {
        let text = details.get("text").and_then(Value::as_str).unwrap_or_default();
        return Err(BrowserError::Evaluate(text.to_owned()));
    }
    Ok(reply.pointer_mut("/result/value").map_or(Value::Null, Value::take))
}

fn evaluation(expression: &str) -> Value {
    json!({ "expression": expression, "returnByValue": true, "awaitPromise": true })
}

fn resume_worker(connection: &Connection, worker: &str) -> Outcome<()> {
    connection.post("Network.enable", json!({}), Some(worker))?;
    connection.post("Runtime.runIfWaitingForDebugger", json!({}), Some(worker))
}

impl Tab {
    pub fn new(connection: Arc<Connection>, target_id: String, session_id: String) -> Self {
        Self { connection, target_id, session_id }
    }

    pub fn send(&self, method: &str, params: Value) -> Outcome<Value> {
        self.connection.send(method, params, Some(&self.session_id))
    }

    pub fn listen(&self, listener: Listener) {
        self.connection.listen(Some(&self.session_id), listener);
    }

    pub fn watch_workers(&self, listener: Listener) -> Outcome<()> {
        let connection = Arc::clone(&self.connection);
        self.listen(Arc::new(move |event: &Event| {
            if event.method != ATTACHED_EVENT {
                return;
            }
            let info_type = event.params.pointer("/targetInfo/type").and_then(Value::as_str);
            let Some(worker) = event.params.get("sessionId").and_then(Value::as_str) else { return };
            if info_type != Some(WORKER_TARGET) {
                return;
            }
            connection.listen(Some(worker), Arc::clone(&listener));
            let _ = resume_worker(&connection, worker);
        }));
        self.send(
            "Target.setAutoAttach",
            json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
        )
        .map(drop)
    }

    pub fn evaluate(&self, expression: &str) -> Outcome<Value> {
        self.start_evaluation(expression)?.wait()
    }

    pub fn start_evaluation(&self, expression: &str) -> Outcome<Pending> {
        self.connection.start_with(
            "Runtime.evaluate",
            evaluation(expression),
            Some(&self.session_id),
            Some(page_value),
        )
    }

    pub fn close(&self) -> Outcome<()> {
        self.connection.send("Target.closeTarget", json!({ "targetId": self.target_id }), None).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_what_the_page_returned() {
        let reply = json!({ "result": { "type": "number", "value": 7 } });
        assert_eq!(page_value(reply).unwrap(), json!(7));
    }

    #[test]
    fn an_undefined_result_is_null() {
        assert_eq!(page_value(json!({ "result": { "type": "undefined" } })).unwrap(), Value::Null);
    }

    #[test]
    fn an_exception_in_the_page_is_an_error_with_its_text() {
        let reply = json!({ "result": {}, "exceptionDetails": { "text": "Uncaught" } });
        let error = page_value(reply).unwrap_err();
        assert_eq!(error.to_string(), "the page could not evaluate: Uncaught");
    }
}

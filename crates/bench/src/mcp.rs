//! The Model Context Protocol, served over a pair of byte streams: one JSON
//! message a line in, one a line out. `basidekick-bench` gives it stdin and
//! stdout, which is how an MCP client runs a local server.
//!
//! Only the tools part of the protocol is here: `initialize`, `ping`,
//! `tools/list` and `tools/call`. There is no async runtime and no SDK
//! behind it, so the whole exchange can be read in this file.

use crate::tools::{MOST_ABOUT, Session};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

/// Protocol revisions this speaks, newest first. The tools part is the
/// same in all of them.
pub const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Where in `initialize`'s `_meta` a client says what it is: an object of
/// its own making, e.g. the model, its settings and the prompt it was
/// given. It goes in the result as it came.
pub const ABOUT: &str = "basidekick.com/agent";

const INSTRUCTIONS: &str = "\
This is the front end of one building's automation system. Start with station_status, then browse \
the site for its equipment and points. The building's time moves only when you call wait, so wait \
to see what a change does. Every change needs a reason.";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// Whether the agent's name comes from the client or was set by whoever
/// started the server.
pub struct Server<'a> {
    pub session: &'a mut Session,
    /// Take the name writes are kept under from the client's `initialize`.
    pub name_from_client: bool,
}

/// The messages on an input, one a line, until it ends. Blank lines are
/// passed over.
pub fn messages(mut input: impl BufRead) -> impl Iterator<Item = io::Result<String>> {
    std::iter::from_fn(move || {
        let mut line = Vec::new();
        loop {
            line.clear();
            match input.read_until(b'\n', &mut line) {
                Ok(0) => return None,
                Err(e) => return Some(Err(e)),
                Ok(_) => {}
            }
            let text = String::from_utf8_lossy(&line);
            if !text.trim().is_empty() {
                return Some(Ok(text.trim().to_string()));
            }
        }
    })
}

fn error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

impl Server<'_> {
    /// Answers messages until the input ends.
    pub fn serve(&mut self, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
        for line in messages(input) {
            if let Some(reply) = self.answer(&line?) {
                writeln!(output, "{reply}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// The reply to one line, or None when it wants none.
    pub fn answer(&mut self, line: &str) -> Option<Value> {
        match serde_json::from_str::<Value>(line) {
            Err(e) => Some(error(Value::Null, PARSE_ERROR, format!("Parse error: {e}"))),
            Ok(Value::Array(batch)) if batch.is_empty() => Some(error(
                Value::Null,
                INVALID_REQUEST,
                "Invalid request: an empty batch",
            )),
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.iter().filter_map(|m| self.handle(m)).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(message) => self.handle(&message),
        }
    }

    fn handle(&mut self, message: &Value) -> Option<Value> {
        let id = message.get("id").filter(|id| !id.is_null()).cloned();
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            // a reply to something this never asked, or not a message at all
            let is_reply = message.get("result").is_some() || message.get("error").is_some();
            return (!is_reply).then(|| {
                error(
                    id.unwrap_or(Value::Null),
                    INVALID_REQUEST,
                    "Invalid request: no method",
                )
            });
        };
        // a notification is never answered, and nothing here acts on one
        let id = id?;
        let params = message.get("params").unwrap_or(&Value::Null);
        let result = match method {
            "initialize" => Ok(self.initialize(params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": self.session.tools().iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": t.arguments,
                "annotations": {"readOnlyHint": t.read_only},
            })).collect::<Vec<_>>()})),
            "tools/call" => self.call(params),
            _ => Err((METHOD_NOT_FOUND, format!("Method not found: {method}"))),
        };
        Some(match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, message)) => error(id, code, message),
        })
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let asked = params.get("protocolVersion").and_then(Value::as_str);
        let version = PROTOCOLS
            .iter()
            .find(|v| Some(**v) == asked)
            .unwrap_or(&PROTOCOLS[0]);
        if self.name_from_client
            && let Some(name) = params.pointer("/clientInfo/name").and_then(Value::as_str)
        {
            self.session.station.set_agent(name);
        }
        // a client may say what it is, for the result: whoever started the
        // run saying so first is left standing
        if self.session.about.is_none()
            && let Some(about) = params.get("_meta").and_then(|m| m.get(ABOUT))
            && about.is_object()
            && about.to_string().len() <= MOST_ABOUT
        {
            self.session.about = Some(about.clone());
        }
        json!({
            "protocolVersion": version,
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {
                "name": "basidekick-bench",
                "title": "BASidekick Bench",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": INSTRUCTIONS,
        })
    }

    fn call(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let name = params.get("name").and_then(Value::as_str).ok_or((
            INVALID_PARAMS,
            "tools/call needs the tool's name".to_string(),
        ))?;
        let arguments = params.get("arguments").unwrap_or(&Value::Null);
        let (text, failed) = match self.session.call(name, arguments) {
            None => return Err((INVALID_PARAMS, format!("Unknown tool: {name}"))),
            Some(Ok(found)) => (found.to_string(), false),
            Some(Err(why)) => (why, true),
        };
        Ok(json!({"content": [{"type": "text", "text": text}], "isError": failed}))
    }
}

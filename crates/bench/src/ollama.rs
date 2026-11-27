//! A local model at the seat.
//!
//! The program can serve its tools to any MCP client, and it can also put
//! a model in the seat itself: one that [Ollama](https://ollama.com) is
//! serving on this computer or another. The model is given the tools and
//! one sentence saying where it is, and nothing else. Every model driven
//! from here gets the same sentence and the same settings, which is what
//! lets two of them be set side by side.
//!
//! Ollama is spoken to over plain HTTP, one request a reply, with nothing
//! but the standard library: the program stays one file with no runtime.

use crate::tools::{Over, Session};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Said to the model at the start of a job.
pub const JOB: &str = "You are at the operator's workstation of a building's automation system. The tools are all you have. Call task to read your job, do it, then call submit.";
/// Said to the model at the start of a sandbox session.
pub const SANDBOX: &str = "You are at the operator's workstation of a building's automation system. The tools are all you have. Look round the building and report what you find.";
/// Said when a model with a job stops without answering.
pub const NUDGE: &str = "Carry on with the tools. When you have finished, call submit.";
/// How many times it is nudged before the run is left as it stands.
pub const NUDGES: u32 = 3;
/// What a run ends with when a person stopped it.
pub const STOPPED: &str = "stopped before it was done";

/// A model, where it is served, and how it is run.
#[derive(Clone, Debug)]
pub struct Model {
    pub name: String,
    /// Where Ollama is: `http://localhost:11434`.
    pub host: String,
    /// The model's thinking level, where it has one. None is its default.
    pub think: Option<String>,
    /// Tokens of context it is given.
    pub context: u32,
    /// The most replies taken from it in one session.
    pub replies: u32,
    /// Set by a person to stop it: looked at before each reply is asked for.
    pub stop: Option<Arc<AtomicBool>>,
}

impl Model {
    pub fn new(name: &str) -> Model {
        Model {
            name: name.to_string(),
            host: "http://localhost:11434".into(),
            think: None,
            context: 65_536,
            replies: 80,
            stop: None,
        }
    }

    /// The name its changes are kept under: its own, with its thinking
    /// level when one was set.
    pub fn seat_name(&self) -> String {
        match &self.think {
            Some(level) => format!("{} (thinking {level})", self.name),
            None => self.name.clone(),
        }
    }

    /// Whether a person has stopped it.
    pub fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|s| s.load(Ordering::SeqCst))
    }

    /// What this is, for a result: the model as Ollama describes it, the
    /// settings, and every word said to it that isn't a tool's. Fails if
    /// Ollama isn't there, hasn't the model, or the model can't call tools.
    pub fn about(&self) -> Result<Value, String> {
        let shown = post(&self.host, "/api/show", &json!({"model": self.name})).map_err(|e| {
            if e.contains("404") {
                format!(
                    "Ollama at {} has no model {:?}. `ollama pull {}` gets it, and `ollama list` shows what's there.",
                    self.host, self.name, self.name
                )
            } else {
                e
            }
        })?;
        let can: Vec<&str> = shown["capabilities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !can.is_empty() && !can.contains(&"tools") {
            return Err(format!(
                "{} can't call tools, so it can't work a building. Ollama lists it as: {}.",
                self.name,
                can.join(", ")
            ));
        }
        let version = get(&self.host, "/api/version").unwrap_or_default();
        Ok(json!({
            "client": format!("basidekick-bench {}", env!("CARGO_PKG_VERSION")),
            "model": self.name,
            "parameters": shown["details"]["parameter_size"],
            "quantization": shown["details"]["quantization_level"],
            "served_by": format!("Ollama {}", version["version"].as_str().unwrap_or_default()),
            "thinking": self.think.as_deref().unwrap_or("the model's default"),
            "context_tokens": self.context,
            "replies_allowed": self.replies,
            "prompts": {
                "with a job": JOB,
                "in the sandbox": SANDBOX,
                "when it stops without answering": NUDGE,
            },
        }))
    }

    /// Works the session with the model until it answers, its time or its
    /// replies run out, or, with no job, it stops calling tools. Each
    /// message is written to `log` as a line of JSON. Returns what the
    /// model said last.
    pub fn drive(
        &self,
        session: &mut Session,
        mut log: Option<&mut dyn Write>,
    ) -> Result<String, String> {
        let tools: Vec<Value> = session
            .tools()
            .into_iter()
            .map(|t| {
                json!({"type": "function", "function": {
                    "name": t.name, "description": t.description, "parameters": t.arguments,
                }})
            })
            .collect();
        let job = session.job.is_some();
        let mut messages: Vec<Value> = Vec::new();
        let mut keep = |messages: &mut Vec<Value>, m: Value| {
            if let Some(log) = log.as_mut() {
                let _ = writeln!(log, "{m}");
            }
            messages.push(m);
        };
        keep(
            &mut messages,
            json!({"role": "user", "content": if job { JOB } else { SANDBOX }}),
        );
        let over = |session: &Session| session.job.as_ref().is_some_and(|j| j.over.is_some());
        let mut nudged = 0;
        let mut last = String::new();
        for _ in 0..self.replies {
            if self.stopped() {
                return Err(STOPPED.into());
            }
            let mut body = json!({
                "model": self.name, "messages": messages, "tools": tools, "stream": false,
                "options": {"num_ctx": self.context},
            });
            if let Some(level) = &self.think {
                body["think"] = match level.as_str() {
                    "true" => json!(true),
                    "false" => json!(false),
                    level => json!(level),
                };
            }
            let reply = post(&self.host, "/api/chat", &body)?;
            let message = reply["message"].clone();
            if !message.is_object() {
                return Err(format!("Ollama gave no message: {reply}"));
            }
            last = message["content"].as_str().unwrap_or_default().to_string();
            let calls: Vec<Value> = message["tool_calls"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            keep(&mut messages, message);
            if calls.is_empty() {
                if !job || nudged == NUDGES {
                    break;
                }
                nudged += 1;
                keep(&mut messages, json!({"role": "user", "content": NUDGE}));
                continue;
            }
            nudged = 0;
            for call in calls {
                let name = call["function"]["name"].as_str().unwrap_or_default();
                // some models give the arguments as a string of JSON
                let arguments = match &call["function"]["arguments"] {
                    Value::String(text) => serde_json::from_str(text).unwrap_or(json!({})),
                    Value::Null => json!({}),
                    other => other.clone(),
                };
                let said = match session.call(name, &arguments) {
                    Some(Ok(v)) => v.to_string(),
                    Some(Err(e)) => format!("ERROR: {e}"),
                    None => format!("ERROR: there's no tool {name:?}."),
                };
                keep(
                    &mut messages,
                    json!({"role": "tool", "tool_name": name, "content": said}),
                );
            }
            if over(session) {
                break;
            }
        }
        Ok(last)
    }
}

/// Puts the model in the seat and works the session with it. Returns what
/// it said last.
pub fn seat(
    session: &mut Session,
    model: &Model,
    about: &Value,
    agent: Option<&str>,
    log: Option<&str>,
) -> Result<String, String> {
    session
        .station
        .set_agent(agent.unwrap_or(&model.seat_name()));
    if session.about.is_none() {
        session.about = Some(about.clone());
    }
    let mut file = match log {
        Some(path) => Some(std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?),
        None => None,
    };
    model.drive(session, file.as_mut().map(|f| f as &mut dyn Write))
}

/// What Ollama at `host` is and the models it has, each with whether it
/// can call tools. Fails if Ollama isn't there.
pub fn models(host: &str) -> Result<Value, String> {
    let version = get(host, "/api/version")?;
    let tags = get(host, "/api/tags")?;
    let models: Vec<Value> = tags["models"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            let name = m["name"].as_str().unwrap_or_default();
            let shown = post(host, "/api/show", &json!({"model": name})).unwrap_or_default();
            let can: Vec<&str> = shown["capabilities"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            // the list leaves a model's details blank where asking of the one model gives them
            let detail = |key: &str| {
                [&m["details"][key], &shown["details"][key]]
                    .into_iter()
                    .find_map(|v| v.as_str().filter(|text| !text.is_empty()))
            };
            json!({
                "name": name,
                "parameters": detail("parameter_size"),
                "quantization": detail("quantization_level"),
                "bytes": m["size"],
                // a server too old to say is taken at its word when a run starts
                "calls_tools": can.is_empty() || can.contains(&"tools"),
            })
        })
        .collect();
    Ok(json!({"version": version["version"], "models": models}))
}

/// Whether a run ended because the model gave its answer.
pub fn answered(session: &Session) -> bool {
    session
        .job
        .as_ref()
        .is_some_and(|j| j.over == Some(Over::Submitted))
}

fn get(host: &str, path: &str) -> Result<Value, String> {
    request(host, "GET", path, None)
}

/// One request to Ollama and its answer, as JSON.
pub fn post(host: &str, path: &str, body: &Value) -> Result<Value, String> {
    request(host, "POST", path, Some(body))
}

fn request(host: &str, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let address = host
        .strip_prefix("http://")
        .ok_or_else(|| format!("{host}: Ollama is reached over plain http://"))?
        .trim_end_matches('/');
    let unreachable = |e: std::io::Error| {
        format!("Ollama isn't answering at {host} ({e}). Is it running? `ollama serve` starts it.")
    };
    let with_port = if address.contains(':') {
        address.to_string()
    } else {
        format!("{address}:80")
    };
    let mut stream = TcpStream::connect(&with_port).map_err(unreachable)?;
    // a big model thinking hard can take a long while over one reply
    stream
        .set_read_timeout(Some(Duration::from_secs(3600)))
        .map_err(|e| e.to_string())?;
    let body = body.map(Value::to_string).unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body.as_bytes()))
        .map_err(unreachable)?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("Ollama stopped answering part way: {e}"))?;
    let (status, body) = answer(&raw)?;
    let text = String::from_utf8_lossy(&body);
    if status != 200 {
        let said = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"].as_str().map(String::from))
            .unwrap_or_else(|| text.trim().to_string());
        return Err(format!("Ollama answered {status}: {said}"));
    }
    serde_json::from_str(&text).map_err(|e| format!("Ollama's answer wasn't JSON: {e}"))
}

/// An HTTP/1.1 response's status and its body, chunks joined.
pub fn answer(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let cut = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("Ollama's answer was cut short")?;
    let head = String::from_utf8_lossy(&raw[..cut]).to_lowercase();
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("Ollama's answer had no status")?;
    let rest = &raw[cut + 4..];
    if !head.contains("transfer-encoding: chunked") {
        return Ok((status, rest.to_vec()));
    }
    let mut body = Vec::new();
    let mut at = 0;
    loop {
        let line = rest[at..]
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or("Ollama's answer was cut short")?;
        let size = String::from_utf8_lossy(&rest[at..at + line]);
        let size = usize::from_str_radix(size.split(';').next().unwrap_or_default().trim(), 16)
            .map_err(|_| "Ollama's answer was garbled")?;
        at += line + 2;
        if size == 0 {
            return Ok((status, body));
        }
        let chunk = rest
            .get(at..at + size)
            .ok_or("Ollama's answer was cut short")?;
        body.extend_from_slice(chunk);
        at += size + 2;
    }
}

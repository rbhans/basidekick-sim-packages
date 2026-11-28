//! A model [Ollama](https://ollama.com) is serving, on this computer or
//! another.
//!
//! Ollama is spoken to in its own words and not the ones a hosted service
//! takes, though it takes those too: only its own let the program say how
//! much context a model is given, and ask what a model is.

use crate::http::{self, A_LOOK, A_REPLY};
use crate::model::{Call, Fault, Model, Reply, arguments};
use serde_json::{Value, json};
use std::time::Duration;

/// Where Ollama is unless it's said to be somewhere else.
pub const HOST: &str = "http://localhost:11434";

/// One question of Ollama and its answer, as JSON.
fn asked(host: &str, path: &str, body: Option<&Value>, patience: Duration) -> Result<Value, Fault> {
    let method = if body.is_some() { "POST" } else { "GET" };
    let got = http::request(method, &format!("{host}{path}"), None, body, patience).map_err(
        |e| Fault {
            status: None,
            said: format!(
                "Ollama isn't answering at {host} ({e}). Is it running? `ollama serve` starts it."
            ),
            wait: None,
        },
    )?;
    if got.status != 200 {
        return Err(Fault {
            status: Some(got.status),
            said: format!("Ollama answered {}: {}", got.status, got.complaint()),
            wait: None,
        });
    }
    serde_json::from_str(&got.text).map_err(|e| Fault {
        status: Some(got.status),
        said: format!("Ollama's answer wasn't JSON: {e}"),
        wait: None,
    })
}

/// The tools a model can be put to, as Ollama lists them.
fn can(shown: &Value) -> Vec<&str> {
    shown["capabilities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// What a model is, as Ollama describes it. Fails if Ollama isn't there,
/// hasn't the model, or the model can't call tools.
pub fn about(model: &Model) -> Result<Value, String> {
    let (host, name) = (&model.host, &model.name);
    let shown = asked(host, "/api/show", Some(&json!({"model": name})), A_LOOK).map_err(|e| {
        if e.status == Some(404) {
            format!(
                "Ollama at {host} has no model {name:?}. `ollama pull {name}` gets it, and `ollama list` shows what's there."
            )
        } else {
            e.said
        }
    })?;
    let can = can(&shown);
    if !can.is_empty() && !can.contains(&"tools") {
        return Err(format!(
            "{name} can't call tools, so it can't work a building. Ollama lists it as: {}.",
            can.join(", ")
        ));
    }
    let version = asked(host, "/api/version", None, A_LOOK).unwrap_or_default();
    Ok(json!({
        "parameters": shown["details"]["parameter_size"],
        "quantization": shown["details"]["quantization_level"],
        "served_by": format!("Ollama {}", version["version"].as_str().unwrap_or_default()),
        "context_tokens": model.context,
    }))
}

/// One reply of the model's to what has been said so far.
pub fn ask(model: &Model, messages: &[Value], tools: &[Value]) -> Result<Reply, Fault> {
    let mut body = json!({
        "model": model.name, "messages": messages, "tools": tools, "stream": false,
        "options": {"num_ctx": model.context},
    });
    if let Some(level) = &model.think {
        body["think"] = match level.as_str() {
            "true" => json!(true),
            "false" => json!(false),
            level => json!(level),
        };
    }
    let reply = asked(&model.host, "/api/chat", Some(&body), A_REPLY)?;
    let message = reply["message"].clone();
    if !message.is_object() {
        return Err(Fault {
            status: None,
            said: format!("Ollama gave no message: {reply}"),
            wait: None,
        });
    }
    Ok(Reply {
        said: message["content"].as_str().unwrap_or_default().to_string(),
        calls: message["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|call| Call {
                id: String::new(),
                name: call["function"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                arguments: arguments(&call["function"]["arguments"]),
            })
            .collect(),
        answered_as: None,
        tokens: (
            reply["prompt_eval_count"].as_u64().unwrap_or_default(),
            reply["eval_count"].as_u64().unwrap_or_default(),
        ),
        message,
    })
}

/// What a tool answered, as Ollama is told it.
pub fn answer_to(call: &Call, said: String) -> Value {
    json!({"role": "tool", "tool_name": call.name, "content": said})
}

/// What Ollama at `host` is and the models it has, each with whether it
/// can call tools. Fails if Ollama isn't there.
pub fn models(host: &str) -> Result<Value, String> {
    let version = asked(host, "/api/version", None, A_LOOK).map_err(|e| e.said)?;
    let tags = asked(host, "/api/tags", None, A_LOOK).map_err(|e| e.said)?;
    let models: Vec<Value> = tags["models"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            let name = m["name"].as_str().unwrap_or_default();
            let shown =
                asked(host, "/api/show", Some(&json!({"model": name})), A_LOOK).unwrap_or_default();
            let can = can(&shown);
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

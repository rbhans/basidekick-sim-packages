//! A model a hosted service is serving, or any other server that takes the
//! same requests.
//!
//! There is one way nearly every service can be spoken to: the chat
//! completions requests OpenAI's API takes. OpenAI, Anthropic, Google and
//! OpenRouter take them, and so do the servers people run on their own
//! computers (LM Studio, llama.cpp, Jan, vLLM, and Ollama too). So this is
//! one driver for all of them: a hosted service is an address and a key,
//! and a local server is an address.
//!
//! What is sent is the model's name, the tools and the talk so far, and
//! nothing else is set: no temperature, no limit on a reply. A model is
//! run as its service runs it.

use crate::http::{self, A_LOOK, A_REPLY, Got};
use crate::model::{Call, Fault, Key, Model, Reply, arguments};
use serde_json::{Value, json};
use std::time::Duration;

/// A service the program knows the address of.
pub struct Known {
    /// What it goes by on the command line.
    pub id: &'static str,
    pub name: &'static str,
    /// The address its requests go under.
    pub url: &'static str,
    /// The environment variable its key is usually kept in.
    pub key_in: &'static str,
    /// Where a person gets a key.
    pub keys_at: &'static str,
}

pub const KNOWN: [Known; 4] = [
    Known {
        id: "openai",
        name: "OpenAI",
        url: "https://api.openai.com/v1",
        key_in: "OPENAI_API_KEY",
        keys_at: "https://platform.openai.com/api-keys",
    },
    Known {
        id: "anthropic",
        name: "Anthropic",
        url: "https://api.anthropic.com/v1",
        key_in: "ANTHROPIC_API_KEY",
        keys_at: "https://platform.claude.com/settings/keys",
    },
    Known {
        id: "gemini",
        name: "Google Gemini",
        url: "https://generativelanguage.googleapis.com/v1beta/openai",
        key_in: "GEMINI_API_KEY",
        keys_at: "https://aistudio.google.com/apikey",
    },
    Known {
        id: "openrouter",
        name: "OpenRouter",
        url: "https://openrouter.ai/api/v1",
        key_in: "OPENROUTER_API_KEY",
        keys_at: "https://openrouter.ai/keys",
    },
];

/// A program that serves models on a person's own computer, and where it
/// usually listens. Each can be set to listen somewhere else, so the
/// address is a starting point and not a fact.
pub struct Local {
    /// What it goes by on the command line.
    pub id: &'static str,
    pub name: &'static str,
    /// The address its requests usually go under.
    pub url: &'static str,
    /// How its server is started, for whoever finds it isn't answering.
    pub start: &'static str,
}

pub const LOCAL: [Local; 4] = [
    Local {
        id: "lmstudio",
        name: "LM Studio",
        url: "http://localhost:1234/v1",
        start: "In LM Studio, open the Developer tab and switch on Start server, with a model loaded.",
    },
    Local {
        id: "llamacpp",
        name: "llama.cpp",
        url: "http://localhost:8080/v1",
        start: "Start llama-server with --jinja, which is what lets a model call tools.",
    },
    Local {
        id: "jan",
        name: "Jan",
        url: "http://localhost:1337/v1",
        start: "In Jan, open Settings, then Local API Server, and press Start Server, with a model loaded.",
    },
    Local {
        id: "vllm",
        name: "vLLM",
        url: "http://localhost:8000/v1",
        start: "Start vLLM with --enable-auto-tool-choice and the --tool-call-parser for the model, which is what lets it call tools.",
    },
];

/// A local server by the name it goes by, or by the address it usually has.
pub fn local(which: &str) -> Option<&'static Local> {
    let which = which.trim().trim_end_matches('/');
    LOCAL.iter().find(|l| l.id == which || l.url == which)
}

/// The environment variable a key is looked for in when the service isn't
/// one the program knows.
pub const KEY_IN: &str = "BENCH_API_KEY";

/// A service by the name it goes by, or by its address.
pub fn known(which: &str) -> Option<&'static Known> {
    let which = which.trim().trim_end_matches('/');
    KNOWN.iter().find(|k| k.id == which || k.url == which)
}

/// The address a service's requests go under, from what a person gave: one
/// of the names the program knows, or an address.
pub fn address(which: &str) -> Result<String, String> {
    let which = which.trim().trim_end_matches('/');
    if let Some(known) = known(which) {
        return Ok(known.url.to_string());
    }
    if let Some(local) = local(which) {
        return Ok(local.url.to_string());
    }
    if which.starts_with("http://") || which.starts_with("https://") {
        // the address requests go under, not the one a request goes to
        return Ok(which.trim_end_matches("/chat/completions").to_string());
    }
    Err(format!(
        "{which:?} isn't a service the program knows ({}), a local server it knows ({}), or an address starting with https:// or http://",
        KNOWN.map(|k| k.id).join(", "),
        LOCAL.map(|l| l.id).join(", ")
    ))
}

/// The environment variable a service's key is looked for in.
pub fn key_in(url: &str) -> &'static str {
    known(url).map_or(KEY_IN, |k| k.key_in)
}

/// The key kept in an environment variable, if one is.
pub fn key_from(variable: &str) -> Option<Key> {
    std::env::var(variable)
        .ok()
        .filter(|key| !key.trim().is_empty())
        .map(|key| Key::new(&key))
}

/// What a service is known by in what is said of it: the name of its
/// server, with its port when it is a person's own.
fn server(model: &Model) -> &str {
    if http::own_network(&model.host) {
        http::place(&model.host)
    } else {
        http::server(&model.host)
    }
}

/// What serves a model, for a result: a service's server, or a local
/// server's name where it is at its usual address, and where it is.
pub fn served_by(url: &str) -> String {
    match (http::own_network(url), local(url)) {
        (true, Some(known)) => format!("{} at {}", known.name, http::place(url)),
        (true, None) => http::place(url).to_string(),
        (false, _) => http::server(url).to_string(),
    }
}

/// A service's answer that wasn't a reply, in words a person can act on.
fn fault(model: &Model, got: &Got) -> Fault {
    let (server, said) = (server(model), got.complaint());
    let said = match got.status {
        _ if got.wants_a_key() => format!("{server} turned the key down ({}): {said}", got.status),
        404 => format!(
            "{server} has no model {:?}, or isn't a service that takes these requests at {} (404): {said}",
            model.name, model.host
        ),
        429 => format!(
            "{server} says it has been asked too much, or the account is out of credit (429): {said}"
        ),
        status => format!("{server} answered {status}: {said}"),
    };
    Fault {
        status: Some(got.status),
        said,
        wait: got.wait,
    }
}

/// What a model is, as far as a service says without being asked for a
/// reply: where it is served, and how it is spoken to.
pub fn about(model: &Model) -> Result<Value, String> {
    if model.name.trim().is_empty() {
        return Err("name the model, as its service names it".into());
    }
    // a key in the clear is anyone's who is on the way
    if model.key.is_some() && model.host.starts_with("http://") && !http::own_network(&model.host) {
        return Err(format!(
            "{} isn't https and isn't on your own network, so a key sent to it could be read on the way. Use its https:// address, or no key.",
            model.host
        ));
    }
    Ok(json!({
        "served_by": served_by(&model.host),
        "spoken_to_as": "OpenAI-compatible chat completions",
    }))
}

/// One reply of the model's to what has been said so far.
pub fn ask(model: &Model, messages: &[Value], tools: &[Value]) -> Result<Reply, Fault> {
    let mut body = json!({"model": model.name, "messages": messages, "tools": tools});
    if let Some(level) = &model.think {
        body["reasoning_effort"] = json!(level);
    }
    let url = format!("{}/chat/completions", model.host);
    let key = model.key.as_ref().map(Key::as_str);
    let got = http::request("POST", &url, key, Some(&body), A_REPLY).map_err(|e| Fault {
        status: None,
        said: format!("{} isn't answering ({e}).", server(model)),
        wait: None,
    })?;
    if got.status != 200 {
        return Err(fault(model, &got));
    }
    let reply = got.json();
    let message = reply["choices"][0]["message"].clone();
    if !message.is_object() {
        // a service can answer 200 and still have failed
        return Err(Fault {
            status: Some(200),
            said: format!("{} gave no message: {}", server(model), got.complaint()),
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
                id: call["id"].as_str().unwrap_or_default().to_string(),
                name: call["function"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                arguments: arguments(&call["function"]["arguments"]),
            })
            .collect(),
        answered_as: reply["model"].as_str().map(String::from),
        tokens: (
            reply["usage"]["prompt_tokens"].as_u64().unwrap_or_default(),
            reply["usage"]["completion_tokens"]
                .as_u64()
                .unwrap_or_default(),
        ),
        message,
    })
}

/// What a tool answered, as a service is told it.
pub fn answer_to(call: &Call, said: String) -> Value {
    json!({"role": "tool", "tool_call_id": call.id, "content": said})
}

/// The models a service lists, each with whether it can call tools where
/// the service says. Fails if the service isn't there or gives no list:
/// a model can still be named by hand.
pub fn models(url: &str, key: Option<&Key>) -> Result<Value, String> {
    models_within(url, key, A_LOOK)
}

/// The same, giving the server only so long to answer: for looking round
/// a computer to see which servers are there at all.
pub fn models_within(url: &str, key: Option<&Key>, patience: Duration) -> Result<Value, String> {
    let server = if http::own_network(url) {
        http::place(url)
    } else {
        http::server(url)
    };
    let got = http::request(
        "GET",
        &format!("{url}/models"),
        key.map(Key::as_str),
        None,
        patience,
    )
    .map_err(|e| format!("{server} isn't answering ({e})."))?;
    if got.status != 200 {
        return Err(match (got.wants_a_key(), key) {
            (true, None) => format!("{server} wants a key before it lists its models."),
            (true, Some(_)) => format!(
                "{server} turned the key down ({}): {}",
                got.status,
                got.complaint()
            ),
            (false, _) => format!(
                "{server} gave no list of models ({}). A model can still be named by hand.",
                got.status
            ),
        });
    }
    let listed = got.json();
    let mut models: Vec<Value> = listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let name = m["id"].as_str()?;
            // only OpenRouter says what a model can be asked for
            let takes = m["supported_parameters"].as_array();
            Some(json!({
                "name": name,
                "context": m["context_length"],
                "calls_tools": takes.is_none_or(|t| t.contains(&json!("tools"))),
            }))
        })
        .collect();
    models.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({"models": models}))
}

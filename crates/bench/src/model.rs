//! A model at the seat.
//!
//! The program can serve its tools to any MCP client, and it can also put
//! a model in the seat itself: one [Ollama](https://ollama.com) is serving
//! on this computer ([`crate::ollama`]), or one a hosted service is, or any
//! other server that takes the same requests ([`crate::api`]). The model is
//! given the tools and one sentence saying where it is, and nothing else.
//! Every model driven from here gets the same sentence, which is what lets
//! two of them be set side by side.

use crate::tools::{Over, Session};
use crate::{api, ollama};
use serde_json::{Value, json};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
/// How many times a service that was busy, or fell over, is asked again
/// before the run is given up.
pub const TRIES: u32 = 6;

/// What serves a model, which is how it is spoken to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// Ollama, in its own words: it is told how much context to give, and
    /// says what a model is.
    Ollama,
    /// A hosted service, or any server that takes the chat completions
    /// requests OpenAI's does.
    Api,
}

/// A service's key. It is sent to the service and nowhere else: it isn't
/// in a result, a log, or anything printed.
#[derive(Clone)]
pub struct Key(String);

impl Key {
    pub fn new(key: &str) -> Key {
        Key(key.trim().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a key")
    }
}

/// The tokens a model has been sent and has given back, as its server
/// counts them. A hosted service charges by these.
#[derive(Debug, Default)]
pub struct Used {
    pub sent: AtomicU64,
    pub given: AtomicU64,
}

/// A model, where it is served, and how it is run.
#[derive(Clone, Debug)]
pub struct Model {
    pub name: String,
    pub service: Service,
    /// Where it is served: `http://localhost:11434` for Ollama, and for a
    /// service the address its requests go under, `https://api.openai.com/v1`.
    pub host: String,
    pub key: Option<Key>,
    /// The model's thinking level, where it has one. None is its default.
    pub think: Option<String>,
    /// Tokens of context Ollama gives it. A service gives a model its own.
    pub context: u32,
    /// The most replies taken from it in one session.
    pub replies: u32,
    /// How long a service that was busy is left before it is asked again,
    /// the first time. Each time after is twice as long.
    pub pause: Duration,
    /// Set by a person to stop it: looked at before each reply is asked for.
    pub stop: Option<Arc<AtomicBool>>,
    pub used: Arc<Used>,
}

/// One reply of a model's.
pub struct Reply {
    /// Its message as the server gave it. It goes back to the server as it
    /// came: some keep in it what they need to carry on.
    pub message: Value,
    pub said: String,
    pub calls: Vec<Call>,
    /// The model the server says answered, where it says.
    pub answered_as: Option<String>,
    /// Tokens it was sent, and tokens it gave.
    pub tokens: (u64, u64),
}

/// A tool a model asked for.
pub struct Call {
    /// The server's mark on the call, where it gives one.
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// A request that got no reply.
#[derive(Debug)]
pub struct Fault {
    /// What the server answered with, if it answered.
    pub status: Option<u16>,
    pub said: String,
    /// Seconds the server asked to be left alone for.
    pub wait: Option<u64>,
}

impl Fault {
    /// Whether asking again could get a reply: the server was busy, fell
    /// over, or couldn't be reached.
    fn passing(&self) -> bool {
        match self.status {
            None => true,
            Some(status) => matches!(status, 200 | 408 | 409 | 425 | 429 | 500..=599),
        }
    }

    /// Whether the server refused because the talk had grown longer than
    /// the model can take. Services say it in their own words, so this is
    /// read from those.
    fn too_long(&self) -> bool {
        let said = self.said.to_lowercase();
        matches!(self.status, Some(400 | 413 | 422))
            && (["length", "window", "exceed", "limit", "maximum"]
                .iter()
                .any(|word| said.contains("context") && said.contains(word))
                || [
                    "prompt is too long",
                    "input is too long",
                    "too many tokens",
                    "too many input tokens",
                    "request too large",
                ]
                .iter()
                .any(|phrase| said.contains(phrase)))
    }
}

/// What a model did with a session.
pub struct Driven {
    /// What it said last.
    pub said: String,
    /// The model its server says answered, where it says.
    pub answered_as: Option<String>,
}

impl Model {
    /// A model Ollama is serving on this computer.
    pub fn new(name: &str) -> Model {
        Model {
            name: name.to_string(),
            service: Service::Ollama,
            host: ollama::HOST.into(),
            key: None,
            think: None,
            context: 65_536,
            replies: 80,
            pause: Duration::from_secs(5),
            stop: None,
            used: Arc::default(),
        }
    }

    /// A model a service is serving at `url`.
    pub fn hosted(name: &str, url: &str, key: Option<Key>) -> Model {
        Model {
            service: Service::Api,
            host: url.trim().trim_end_matches('/').to_string(),
            key,
            ..Model::new(name)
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

    /// What this is, for a result: the model, what serves it, the settings,
    /// and every word said to it that isn't a tool's. For Ollama it fails
    /// if Ollama isn't there, hasn't the model, or the model can't call
    /// tools. A service isn't asked anything: what is wrong with a key or a
    /// name is said by the first reply, before anything is kept.
    pub fn about(&self) -> Result<Value, String> {
        let mut about = json!({
            "client": format!("basidekick-bench {}", env!("CARGO_PKG_VERSION")),
            "model": self.name,
        });
        let more = match self.service {
            Service::Ollama => ollama::about(self)?,
            Service::Api => api::about(self)?,
        };
        for (key, value) in more.as_object().into_iter().flatten() {
            about[key] = value.clone();
        }
        about["thinking"] = json!(self.think.as_deref().unwrap_or("the model's default"));
        about["replies_allowed"] = json!(self.replies);
        about["prompts"] = json!({
            "with a job": JOB,
            "in the sandbox": SANDBOX,
            "when it stops without answering": NUDGE,
        });
        Ok(about)
    }

    /// One reply to what has been said so far. A service that is busy or
    /// has fallen over is asked again, a little later each time.
    fn ask(&self, messages: &[Value], tools: &[Value]) -> Result<Reply, Fault> {
        let mut pause = self.pause;
        let mut tried = 1;
        loop {
            let fault = match self.service {
                Service::Ollama => return ollama::ask(self, messages, tools),
                Service::Api => match api::ask(self, messages, tools) {
                    Ok(reply) => return Ok(reply),
                    Err(fault) => fault,
                },
            };
            if !fault.passing() || tried == TRIES {
                return Err(fault);
            }
            tried += 1;
            // as long as it asked for, within reason, and never less than the usual
            let wait = fault
                .wait
                .map(|s| Duration::from_secs(s.min(300)))
                .filter(|asked| *asked > pause)
                .unwrap_or(pause);
            let until = std::time::Instant::now() + wait;
            while std::time::Instant::now() < until {
                if self.stopped() {
                    return Err(Fault {
                        status: None,
                        said: STOPPED.into(),
                        wait: None,
                    });
                }
                std::thread::sleep(wait.min(Duration::from_millis(500)));
            }
            pause *= 2;
        }
    }

    /// Works the session with the model until it answers, its time or its
    /// replies run out, or, with no job, it stops calling tools. Each
    /// message is written to `log` as a line of JSON.
    pub fn drive(
        &self,
        session: &mut Session,
        mut log: Option<&mut dyn Write>,
    ) -> Result<Driven, String> {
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
        // a line of the log may say more than the server is sent: whose answer a tool's is
        let mut keep = |messages: &mut Vec<Value>, m: Value, tool: Option<&str>| {
            if let Some(log) = log.as_mut() {
                let mut line = m.clone();
                if let Some(tool) = tool {
                    line["tool_name"] = json!(tool);
                }
                let _ = writeln!(log, "{line}");
            }
            messages.push(m);
        };
        keep(
            &mut messages,
            json!({"role": "user", "content": if job { JOB } else { SANDBOX }}),
            None,
        );
        let over = |session: &Session| session.job.as_ref().is_some_and(|j| j.over.is_some());
        let mut nudged = 0;
        let mut driven = Driven {
            said: String::new(),
            answered_as: None,
        };
        for asked in 0..self.replies {
            if self.stopped() {
                return Err(STOPPED.into());
            }
            let reply = match self.ask(&messages, &tools) {
                Ok(reply) => reply,
                // the model's own limit, met part way: the run ends as it stands, as
                // it does when a model stops. Met at the start it is a setting to put right
                Err(fault) if asked > 0 && fault.too_long() => {
                    let said = format!(
                        "The run ended here: the model's server would take no more. {}",
                        fault.said
                    );
                    keep(
                        &mut messages,
                        json!({"role": "program", "content": said}),
                        None,
                    );
                    break;
                }
                Err(fault) => return Err(fault.said),
            };
            self.used.sent.fetch_add(reply.tokens.0, Ordering::Relaxed);
            self.used.given.fetch_add(reply.tokens.1, Ordering::Relaxed);
            driven.said = reply.said;
            if driven.answered_as.is_none() {
                driven.answered_as = reply.answered_as;
            }
            keep(&mut messages, reply.message, None);
            if reply.calls.is_empty() {
                if !job || nudged == NUDGES {
                    break;
                }
                nudged += 1;
                keep(
                    &mut messages,
                    json!({"role": "user", "content": NUDGE}),
                    None,
                );
                continue;
            }
            nudged = 0;
            for call in reply.calls {
                let said = match session.call(&call.name, &call.arguments) {
                    Some(Ok(v)) => v.to_string(),
                    Some(Err(e)) => format!("ERROR: {e}"),
                    None => format!("ERROR: there's no tool {:?}.", call.name),
                };
                let (message, tool) = match self.service {
                    Service::Ollama => (ollama::answer_to(&call, said), None),
                    Service::Api => (api::answer_to(&call, said), Some(call.name.as_str())),
                };
                keep(&mut messages, message, tool);
            }
            if over(session) {
                break;
            }
        }
        Ok(driven)
    }
}

/// A tool call's arguments as an object, however a model wrote them: some
/// give a string of JSON.
pub fn arguments(given: &Value) -> Value {
    match given {
        Value::String(text) => serde_json::from_str(text).unwrap_or(json!({})),
        Value::Null => json!({}),
        other => other.clone(),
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
    // what a person wrote of the agent themselves is kept as they wrote it
    let ours = session.about.is_none();
    if ours {
        session.about = Some(about.clone());
    }
    let mut file = match log {
        Some(path) => Some(std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?),
        None => None,
    };
    let driven = model.drive(session, file.as_mut().map(|f| f as &mut dyn Write))?;
    // a service may serve a name with a model of another: the result says which
    if let (true, Some(served), Some(about)) = (ours, driven.answered_as, session.about.as_mut())
        && served != model.name
    {
        about["answered_as"] = json!(served);
    }
    Ok(driven.said)
}

/// Whether a run ended because the model gave its answer.
pub fn answered(session: &Session) -> bool {
    session
        .job
        .as_ref()
        .is_some_and(|j| j.over == Some(Over::Submitted))
}

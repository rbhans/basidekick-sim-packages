//! One request to a model's server, and what it answered.
//!
//! Ollama on this computer is plain HTTP and a hosted service is HTTPS, and
//! both go through here. The program names itself to the server and sends
//! nothing else of its own: no account, no computer's name, no path.

use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

/// How long a server gets over one reply. A big model thinking hard can
/// take a long while.
pub const A_REPLY: Duration = Duration::from_secs(3600);
/// How long it gets over a question that should take no time: what it is,
/// and which models it has.
pub const A_LOOK: Duration = Duration::from_secs(20);

/// What a server answered.
pub struct Got {
    pub status: u16,
    pub text: String,
    /// How many seconds it asked to be left alone for, when it was busy.
    pub wait: Option<u64>,
}

impl Got {
    /// The answer as JSON. Null when it isn't.
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_default()
    }

    /// Whether the server turned a key down, or wanted one. Most answer 401;
    /// one answers 400 and says so in words.
    pub fn wants_a_key(&self) -> bool {
        matches!(self.status, 401 | 403)
            || (self.status == 400 && self.complaint().to_lowercase().contains("api key"))
    }

    /// What a server said was wrong, out of the ways servers say it.
    pub fn complaint(&self) -> String {
        // one service wraps what it says in a list
        let v = match self.json() {
            Value::Array(mut list) if !list.is_empty() => list.swap_remove(0),
            v => v,
        };
        [&v["error"]["message"], &v["error"], &v["message"]]
            .into_iter()
            .find_map(|m| m.as_str().filter(|m| !m.trim().is_empty()))
            .map(String::from)
            .unwrap_or_else(|| self.text.trim().chars().take(400).collect())
    }
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            // a status that isn't 200 is an answer, and is read as one
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .user_agent(concat!("basidekick-bench/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    })
}

/// One request and its answer. `key` goes as a bearer token. Fails only
/// when no answer came at all, with why.
pub fn request(
    method: &str,
    url: &str,
    key: Option<&str>,
    body: Option<&Value>,
    patience: Duration,
) -> Result<Got, String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err(format!(
            "{url} isn't an address: it starts with http:// or https://"
        ));
    }
    let bearer = key.map(|k| format!("Bearer {k}"));
    let sent = match body {
        Some(body) => {
            let mut to = agent()
                .post(url)
                .config()
                .timeout_global(Some(patience))
                .build()
                .header("Content-Type", "application/json");
            if let Some(bearer) = &bearer {
                to = to.header("Authorization", bearer);
            }
            to.send(body.to_string())
        }
        None => {
            let mut to = match method {
                "GET" => agent().get(url),
                _ => return Err(format!("{method} needs something to send")),
            }
            .config()
            .timeout_global(Some(patience))
            .build();
            if let Some(bearer) = &bearer {
                to = to.header("Authorization", bearer);
            }
            to.call()
        }
    };
    let mut answer = sent.map_err(|e| e.to_string())?;
    let wait = answer
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok());
    let status = answer.status().as_u16();
    let text = answer
        .body_mut()
        .with_config()
        .limit(64 << 20)
        .read_to_string()
        .map_err(|e| format!("the answer stopped part way: {e}"))?;
    Ok(Got { status, text, wait })
}

/// The name of the server in an address: `api.example.com`.
pub fn server(url: &str) -> &str {
    let rest = url
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let rest = rest.split(['/', '?']).next().unwrap_or_default();
    match rest.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => rest.split(':').next().unwrap_or_default(),
    }
}

/// The server in an address with its port, as a person would say where it
/// is: `localhost:1234`.
pub fn place(url: &str) -> &str {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split(['/', '?'])
        .next()
        .unwrap_or_default()
}

/// Whether an address is on this computer.
pub fn this_computer(url: &str) -> bool {
    ["localhost", "127.0.0.1", "::1"].contains(&server(url))
}

/// Whether an address is on this computer or the network it sits on, and
/// so a person's own: nobody bills for it, and what is sent stays put.
pub fn own_network(url: &str) -> bool {
    let name = server(url);
    let part = |n: usize| name.split('.').nth(n).and_then(|p| p.parse::<u8>().ok());
    this_computer(url)
        || name.ends_with(".local")
        || name.ends_with(".lan")
        // a bare name is a computer nearby, never one out on the internet
        || (!name.is_empty() && !name.contains('.') && !name.contains(':'))
        || name.split('.').count() == 4
            && matches!(
                (part(0), part(1)),
                (Some(10), Some(_)) | (Some(192), Some(168)) | (Some(172), Some(16..=31)) | (Some(169), Some(254))
            )
}

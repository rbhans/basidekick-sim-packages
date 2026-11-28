//! The Bench in a browser window.
//!
//! `basidekick-bench app` serves one page to this computer and nothing
//! else: a model picked and run from it, on this computer or at a hosted
//! service, the reports, and the settings for a person's own agent. The page is the same one `report --html` writes
//! out as a file, so there is one design and not two.
//!
//! It listens on this computer only, answers only a browser that asked for
//! it by this computer's name, and changes nothing unless the request came
//! from its own page. It is plain HTTP/1.1 over the standard library, one
//! request a connection: the program stays one file with no runtime.
//!
//! A service's key typed into the page is kept in the program's memory
//! until it is closed. It is sent to the service it was typed for and
//! nowhere else: not to the page again, and not to any file.

use crate::model::{Key, Model, Used};
use crate::report;
use crate::score::summary;
use crate::task::{BUILTIN, Plan, Wording};
use crate::trials::{self, SEEDS, Set, TRIALS};
use crate::{api, http, ollama};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The port it listens on unless another is asked for.
pub const PORT: u16 = 7411;
/// The header its own page sends with anything that changes something. A
/// page from anywhere else can't send it without the browser asking first,
/// and the program doesn't answer that question.
const OWN_PAGE: &str = "x-basidekick-bench";
/// The most lines of a job's progress that are kept.
const LINES: usize = 200;

pub struct Options {
    /// 0 takes any free port.
    pub port: u16,
    /// Where `trials/` and `bench-results/` are kept.
    pub folder: PathBuf,
    /// Where Ollama is, unless the page says otherwise.
    pub ollama: String,
}

/// The page's server, listening.
pub struct App {
    listener: TcpListener,
    state: Arc<State>,
}

struct State {
    folder: PathBuf,
    ollama: String,
    job: Mutex<Job>,
    /// The keys typed into the page, each under its service's address.
    keys: Mutex<HashMap<String, Key>>,
}

/// The one run or set the page has started. One goes at a time: two models
/// at once on one computer would each be slowed by the other.
#[derive(Clone, Default)]
struct Job {
    /// `trials` or `run`. Empty before anything has been started.
    what: String,
    model: String,
    /// What serves the model: `Ollama`, or a service's server.
    served_by: String,
    /// Whether the service charges for what it is sent.
    hosted: bool,
    task: String,
    /// Where its results go, as the reports name it: `trials/<name>`.
    set: String,
    n: usize,
    of: usize,
    lines: Vec<String>,
    running: bool,
    stopped: bool,
    error: Option<String>,
    stop: Arc<AtomicBool>,
    used: Arc<Used>,
}

impl Job {
    fn json(&self) -> Value {
        json!({
            "what": self.what, "model": self.model, "task": self.task, "set": self.set,
            "served_by": self.served_by, "hosted": self.hosted,
            "tokens": {
                "sent": self.used.sent.load(Ordering::Relaxed),
                "given": self.used.given.load(Ordering::Relaxed),
            },
            "n": self.n, "of": self.of, "lines": self.lines,
            "running": self.running, "stopped": self.stopped, "error": self.error,
            "stopping": self.running && self.stop.load(Ordering::SeqCst),
        })
    }
}

/// What a request is answered with.
struct Answer {
    status: u16,
    kind: &'static str,
    body: Vec<u8>,
    /// A name to save it under, for an answer that is a file to keep.
    save_as: Option<String>,
}

type Reply = Result<Answer, (u16, String)>;

/// A job's work, done off the page's own thread. It gives back whether a
/// person stopped it.
type Work = Box<dyn FnOnce(&State) -> Result<bool, String> + Send>;

fn data(v: Value) -> Reply {
    Ok(Answer {
        status: 200,
        kind: "application/json",
        body: v.to_string().into_bytes(),
        save_as: None,
    })
}

fn bad<T>(why: impl Into<String>) -> Result<T, (u16, String)> {
    Err((400, why.into()))
}

struct Request {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    /// The name the browser asked for, without the port.
    host: String,
    origin: Option<String>,
    from_own_page: bool,
    body: Vec<u8>,
}

impl Request {
    fn value(&self, key: &str) -> Result<&str, (u16, String)> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .ok_or((400, format!("the request needs {key}")))
    }
}

impl App {
    pub fn open(options: Options) -> Result<App, String> {
        let folder = std::path::absolute(&options.folder)
            .map_err(|e| format!("{}: {e}", options.folder.display()))?;
        // a folder asked for by name is made if it isn't there yet
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let listener = TcpListener::bind(("127.0.0.1", options.port)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                format!(
                    "port {0} is taken by another program. `--port <n>` picks another.",
                    options.port
                )
            } else {
                format!("can't listen on port {}: {e}", options.port)
            }
        })?;
        Ok(App {
            listener,
            state: Arc::new(State {
                folder,
                ollama: options.ollama,
                job: Mutex::default(),
                keys: Mutex::default(),
            }),
        })
    }

    /// Where a browser finds it.
    pub fn url(&self) -> String {
        let port = self.listener.local_addr().map(|a| a.port()).unwrap_or(PORT);
        format!("http://localhost:{port}")
    }

    /// Answers browsers until the program is closed.
    pub fn serve(self) {
        for stream in self.listener.incoming().flatten() {
            let state = self.state.clone();
            std::thread::spawn(move || {
                let _ = state.answer(stream);
            });
        }
    }
}

/// Where the Bench is open already on this computer, if it is: a second
/// one started on the same port has only to show the first.
pub fn open_already(port: u16) -> Option<String> {
    let url = format!("http://localhost:{port}");
    let home = http::request("GET", &format!("{url}/api/home"), None, None, http::A_LOOK).ok()?;
    home.json()["program"]
        .as_str()
        .is_some_and(|p| p.starts_with("basidekick-bench"))
        .then_some(url)
}

/// `%41` and `+` as a browser writes them in a query.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| {
            text.get(at..at + 2)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        };
        match bytes[i] {
            b'%' if hex(i + 1).is_some() => {
                out.push(hex(i + 1).unwrap_or_default());
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The name in a `Host` or `Origin`, without scheme or port.
fn name_of(host: &str) -> &str {
    let host = host
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    match host.strip_prefix('[') {
        // [::1]:7411
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    }
}

/// Whether a name is this computer's own. A page somewhere else that
/// points its own name at this computer is turned away by this.
fn this_computer(name: &str) -> bool {
    ["localhost", "127.0.0.1", "::1"].contains(&name)
}

fn read(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream.take(1 << 20));
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next()?.to_string(), parts.next()?);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut request = Request {
        method,
        path: path.to_string(),
        query: query
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                (decode(k), decode(v))
            })
            .collect(),
        host: String::new(),
        origin: None,
        from_own_page: false,
        body: Vec::new(),
    };
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 || line.trim().is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        match name.to_lowercase().as_str() {
            "host" => request.host = name_of(value).to_string(),
            "origin" => request.origin = Some(name_of(value).to_string()),
            "content-length" => length = value.trim().parse().ok()?,
            OWN_PAGE => request.from_own_page = true,
            _ => {}
        }
    }
    if length > 64_000 {
        return None;
    }
    request.body = vec![0; length];
    reader.read_exact(&mut request.body).ok()?;
    Some(request)
}

impl State {
    fn job(&self) -> MutexGuard<'_, Job> {
        // a run that fell over mustn't take the page with it
        self.job.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn answer(self: &Arc<Self>, mut stream: TcpStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let Some(request) = read(&stream) else {
            return Ok(());
        };
        let reply = if !this_computer(&request.host) {
            Err((403, "this page is for this computer only".to_string()))
        } else {
            self.route(&request)
        };
        let answer = reply.unwrap_or_else(|(status, why)| Answer {
            status,
            kind: "application/json",
            body: json!({"error": why}).to_string().into_bytes(),
            save_as: None,
        });
        let mut head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n",
            answer.status,
            if answer.status == 200 { "OK" } else { "Error" },
            answer.kind,
            answer.body.len()
        );
        if answer.kind == "text/html" {
            // the page runs its own script and asks only this program for anything
            head += "Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n";
        }
        if let Some(name) = &answer.save_as {
            head += &format!("Content-Disposition: attachment; filename=\"{name}\"\r\n");
        }
        stream.write_all(head.as_bytes())?;
        stream.write_all(b"\r\n")?;
        stream.write_all(&answer.body)
    }

    fn route(self: &Arc<Self>, request: &Request) -> Reply {
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") => Ok(Answer {
                status: 200,
                kind: "text/html",
                body: report::live_page().as_bytes().to_vec(),
                save_as: None,
            }),
            ("GET", "/api/home") => data(self.home()?),
            ("GET", "/api/models") => data(match request.value("service")? {
                "ollama" => {
                    let host = request.value("host")?.trim_end_matches('/');
                    ollama::models(host).unwrap_or_else(|e| json!({"error": e, "models": []}))
                }
                _ => {
                    let url = api::address(request.value("url")?).map_err(|e| (400, e))?;
                    let (key, from) = self.key(&url);
                    let mut listed = api::models(&url, key.as_ref())
                        .unwrap_or_else(|e| json!({"error": e, "models": []}));
                    listed["key"] = json!(from);
                    listed["key_in"] = json!(api::key_in(&url));
                    listed["server"] = json!(api::served_by(&url));
                    // a server out on the internet bills for what it is sent
                    listed["hosted"] = json!(!http::own_network(&url));
                    listed
                }
            }),
            ("GET", "/api/local") => data(json!({"servers": self.local()})),
            ("GET", "/api/sets") => data(json!({"sets": self.sets()})),
            ("GET", "/api/report") => {
                let set = request.value("set")?;
                let results = report::in_folder(&self.set(set)?).map_err(|e| (404, e))?;
                data(json!({"set": set, "report": report::add_up(&results)}))
            }
            ("GET", "/api/export") => {
                let set = request.value("set")?;
                let results = report::in_folder(&self.set(set)?).map_err(|e| (404, e))?;
                let name = set.rsplit('/').next().unwrap_or(set);
                Ok(Answer {
                    status: 200,
                    kind: "text/html",
                    body: report::page(&report::add_up(&results), &results).into_bytes(),
                    save_as: Some(format!("basidekick-bench-{name}.html")),
                })
            }
            ("GET", "/api/result") => {
                let path = self.file(request.value("set")?, request.value("file")?)?;
                let result = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .filter(report::is_result)
                    .ok_or((404, "there's no such result".to_string()))?;
                data(result)
            }
            ("GET", "/api/log") => {
                let path = self
                    .file(request.value("set")?, request.value("file")?)?
                    .with_extension("log");
                let text = std::fs::read_to_string(&path).map_err(|_| {
                    (404, "This run has no log of what was said: it wasn't made by a model the program put in the seat itself.".to_string())
                })?;
                let messages: Vec<Value> = text
                    .lines()
                    .filter_map(|line| serde_json::from_str(line).ok())
                    .collect();
                data(json!({"messages": messages}))
            }
            ("GET", "/api/job") => data(self.job().json()),
            ("POST", path) => {
                // only the program's own page may start or stop anything
                let own =
                    request.from_own_page && request.origin.as_deref().is_none_or(this_computer);
                if !own {
                    return Err((403, "only the Bench's own page may do that".into()));
                }
                let body: Value = serde_json::from_slice(&request.body)
                    .map_err(|e| (400, format!("the request wasn't JSON: {e}")))?;
                match path {
                    "/api/start" => data(self.start(&body)?),
                    "/api/key" => {
                        let text = |key: &str| body[key].as_str().unwrap_or_default().trim();
                        let url = api::address(text("url")).map_err(|e| (400, e))?;
                        let mut keys = self.keys.lock().unwrap_or_else(|e| e.into_inner());
                        match text("key") {
                            "" => keys.remove(&url),
                            key => keys.insert(url.clone(), Key::new(key)),
                        };
                        drop(keys);
                        data(json!({"key": self.key(&url).1}))
                    }
                    "/api/stop" => {
                        let job = self.job();
                        if job.running {
                            job.stop.store(true, Ordering::SeqCst);
                        }
                        data(job.json())
                    }
                    _ => Err((404, "there's nothing there".into())),
                }
            }
            _ => Err((404, "there's nothing there".into())),
        }
    }

    /// The key a service is sent, and where it is from: `typed` into the
    /// page, `kept` in the environment the program was started in, or `none`.
    fn key(&self, url: &str) -> (Option<Key>, &'static str) {
        let typed = self
            .keys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(url)
            .cloned();
        match typed {
            Some(key) => (Some(key), "typed"),
            None => match api::key_from(api::key_in(url)) {
                Some(key) => (Some(key), "kept"),
                None => (None, "none"),
            },
        }
    }

    /// The programs that serve models on this computer, and which of them
    /// are answering now: Ollama where the program was told it is, and the
    /// others at their usual addresses. Each is given a moment and no more.
    fn local(&self) -> Vec<Value> {
        let moment = Duration::from_millis(1500);
        let ollama = self.ollama.clone();
        let mut looking = vec![std::thread::spawn(move || {
            let found = ollama::models(&ollama).ok();
            json!({
                "id": "ollama", "name": "Ollama", "url": ollama,
                "answering": found.is_some(),
                "models": found.map_or(0, |f| f["models"].as_array().map_or(0, Vec::len)),
            })
        })];
        for server in &api::LOCAL {
            looking.push(std::thread::spawn(move || {
                let found = api::models_within(server.url, None, moment).ok();
                json!({
                    "id": server.id, "name": server.name, "url": server.url, "start": server.start,
                    "answering": found.is_some(),
                    "models": found.map_or(0, |f| f["models"].as_array().map_or(0, Vec::len)),
                })
            }));
        }
        looking
            .into_iter()
            .filter_map(|found| found.join().ok())
            .collect()
    }

    /// What the page needs to know before it shows anything.
    fn home(&self) -> Result<Value, (u16, String)> {
        let fault = |e: String| (500, e);
        let mut tasks = Vec::new();
        let mut cases = 0;
        for source in BUILTIN {
            let task = Plan::new(source, 0, Wording::default())
                .map_err(fault)?
                .task;
            cases += task.cases.len();
            tasks.push(json!({
                "id": task.id, "title": task.title, "building": task.building,
                "minutes": task.minutes, "names": task.names.id(),
                "cases": task.cases.iter().map(|c| json!({
                    "tier": c.tier, "family": c.family, "finding": c.finding,
                })).collect::<Vec<_>>(),
            }));
        }
        let buildings: Vec<Value> = crate::buildings()
            .iter()
            .map(|p| {
                json!({
                    "id": p.id, "name": p.name, "tagline": p.tagline,
                    "controllers": p.equipment.len(),
                    "equipment": p.equipment.iter().map(|e| e.common().id.clone()).collect::<Vec<_>>(),
                })
            })
            .collect();
        let usual = Model::new("");
        Ok(json!({
            "program": format!("basidekick-bench {}", env!("CARGO_PKG_VERSION")),
            "path": std::env::current_exe().map_err(|e| fault(e.to_string()))?,
            "folder": self.folder,
            "results": self.folder.join("bench-results"),
            "ollama": self.ollama,
            "services": api::KNOWN.iter().map(|k| json!({
                "id": k.id, "name": k.name, "url": k.url, "key_in": k.key_in, "keys_at": k.keys_at,
            })).collect::<Vec<_>>(),
            "procedure": {
                "seeds": SEEDS, "trials": TRIALS, "context": usual.context,
                "replies": usual.replies, "runs": cases * SEEDS.len() * TRIALS as usize,
            },
            "tasks": tasks,
            "buildings": buildings,
        }))
    }

    /// The folders that hold results, the newest first.
    fn sets(&self) -> Vec<Value> {
        let mut dirs: Vec<(String, PathBuf)> = std::fs::read_dir(self.folder.join("trials"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                Some((format!("trials/{name}"), entry.path()))
            })
            .collect();
        dirs.push(("bench-results".into(), self.folder.join("bench-results")));
        let mut sets: Vec<(std::time::SystemTime, Value)> = dirs
            .into_iter()
            .filter_map(|(set, dir)| {
                let files: Vec<std::fs::DirEntry> = std::fs::read_dir(&dir)
                    .ok()?
                    .flatten()
                    .filter(|entry| {
                        let name = entry.file_name();
                        let name = name.to_string_lossy();
                        name.ends_with(".json") && name != "report.json"
                    })
                    .collect();
                let newest = files
                    .iter()
                    .filter_map(|f| f.metadata().ok()?.modified().ok())
                    .max()?;
                Some((newest, json!({"set": set, "runs": files.len()})))
            })
            .collect();
        sets.sort_by_key(|set| std::cmp::Reverse(set.0));
        sets.into_iter().map(|(_, set)| set).collect()
    }

    /// The folder a set's results are in. A set is `bench-results` or
    /// `trials/<name>` and nothing else, so no request reaches any other
    /// part of the disk.
    fn set(&self, set: &str) -> Result<PathBuf, (u16, String)> {
        if set == "bench-results" {
            return Ok(self.folder.join(set));
        }
        match set.strip_prefix("trials/") {
            Some(name) if one_name(name) => Ok(self.folder.join("trials").join(name)),
            _ => bad(format!("there are no results called {set:?}")),
        }
    }

    /// One result file of a set.
    fn file(&self, set: &str, file: &str) -> Result<PathBuf, (u16, String)> {
        if !one_name(file) || !file.ends_with(".json") {
            return bad(format!("there's no result called {file:?}"));
        }
        Ok(self.set(set)?.join(file))
    }

    /// Starts what the page asked for, and says what was started. What is
    /// wrong with the request, or with the model, is said before anything
    /// is run.
    fn start(self: &Arc<Self>, body: &Value) -> Result<Value, (u16, String)> {
        let text = |key: &str| body[key].as_str().map(str::trim).filter(|v| !v.is_empty());
        let mut job = self.job();
        if job.running {
            return Err((
                409,
                "A run is going already. Stop it, or wait for it to end.".into(),
            ));
        }
        let name = text("model").ok_or((400, "pick a model".to_string()))?;
        let mut model = match text("service") {
            Some("api") => {
                let url = text("url").ok_or((400, "pick a service".to_string()))?;
                let url = api::address(url).map_err(|e| (400, e))?;
                let key = self.key(&url).0;
                if let (None, Some(known)) = (&key, api::known(&url)) {
                    return bad(format!(
                        "{} needs a key. Paste yours in above, or start the program with it in {}.",
                        known.name, known.key_in
                    ));
                }
                Model::hosted(name, &url, key)
            }
            _ => {
                let mut model = Model::new(name);
                model.host = text("host")
                    .unwrap_or(&self.ollama)
                    .trim_end_matches('/')
                    .to_string();
                model
            }
        };
        model.think = text("think").map(String::from);
        let stop = Arc::new(AtomicBool::new(false));
        model.stop = Some(stop.clone());
        let about = model.about().map_err(|e| (400, e))?;
        let name = model.seat_name();
        let used = model.used.clone();
        let hosted = model.service == crate::model::Service::Api && !http::own_network(&model.host);
        let served_by = about["served_by"].as_str().unwrap_or_default().to_string();
        let work: Work;
        *job = match text("what") {
            Some("trials") => {
                let mut set = Set::new(model, about);
                if let Some(list) = text("seeds") {
                    set.seeds = list
                        .split(',')
                        .map(|s| s.trim().parse::<u64>())
                        .collect::<Result<_, _>>()
                        .map_err(|_| (400, "seeds are whole numbers, e.g. 11,12".to_string()))?;
                }
                if let Some(times) = body["trials"].as_u64() {
                    set.times = times.clamp(1, 1000);
                }
                if let Some(only) = body["tasks"].as_array() {
                    set.only = Some(
                        only.iter()
                            .filter_map(|t| t.as_str().map(String::from))
                            .collect(),
                    );
                }
                let folder = set.folder();
                let dir = self.folder.join("trials").join(&folder);
                let of = set.runs().map_err(|e| (400, e))?;
                if of == 0 {
                    return bad("that leaves nothing to run");
                }
                work = Box::new(move |state| {
                    let ended = set.run(&dir, &mut |step| {
                        let mut job = state.job();
                        job.n = step.n;
                        if let Some(said) = step.said {
                            job.lines.push(format!(
                                "{} of {}  {} seed {} case {} trial {}: {said}",
                                step.n, step.of, step.task, step.seed, step.case, step.trial
                            ));
                            let extra = job.lines.len().saturating_sub(LINES);
                            job.lines.drain(..extra);
                        }
                    })?;
                    if !ended.stopped {
                        // the numbers, beside the runs they are of
                        let doc = report::add_up(&report::in_folder(&dir)?);
                        let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
                        let path = dir.join("report.json");
                        std::fs::write(&path, text + "\n")
                            .map_err(|e| format!("{}: {e}", path.display()))?;
                    }
                    Ok(ended.stopped)
                });
                Job {
                    what: "trials".into(),
                    set: format!("trials/{folder}"),
                    of,
                    ..Job::default()
                }
            }
            Some("run") => {
                let task = text("task")
                    .ok_or((400, "pick a task".to_string()))?
                    .to_string();
                // the page names a built-in task: nothing it sends is read as a path
                if task.ends_with(".toml") {
                    return bad("pick one of the built-in tasks");
                }
                let seed = body["seed"].as_u64().unwrap_or(1);
                let case = body["case"].as_u64().unwrap_or(0) as usize;
                let wording = match text("brief") {
                    None => Wording::default(),
                    Some(w) => Wording::named(w).ok_or((
                        400,
                        "the brief is complaint, work-order or structured".to_string(),
                    ))?,
                };
                let source = crate::task::source(&task).map_err(|e| (400, e))?;
                let cases = Plan::cases(&source).map_err(|e| (400, e))?;
                if case > cases {
                    return bad(format!("{task} has {cases} cases"));
                }
                let dir = self.folder.join("bench-results");
                let name = task.clone();
                work = Box::new(move |state| {
                    let made = trials::one(&model, &about, &name, seed, case, wording, &dir);
                    let stopped = model.stopped();
                    match made {
                        Ok((file, result)) => {
                            let mut job = state.job();
                            job.n = 1;
                            job.lines.extend(summary(&result).lines().map(String::from));
                            job.lines.push(format!("result: {}", file.display()));
                            Ok(false)
                        }
                        Err(_) if stopped => Ok(true),
                        Err(e) => Err(e),
                    }
                });
                Job {
                    what: "run".into(),
                    task,
                    set: "bench-results".into(),
                    of: 1,
                    ..Job::default()
                }
            }
            _ => return bad("what to run is trials or run"),
        };
        job.model = name;
        job.served_by = served_by;
        job.hosted = hosted;
        job.used = used;
        job.stop = stop;
        job.running = true;
        let started = job.json();
        drop(job);
        let state = self.clone();
        std::thread::spawn(move || {
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&state)));
            let mut job = state.job();
            job.running = false;
            match ended {
                Ok(Ok(stopped)) => job.stopped = stopped,
                Ok(Err(e)) => job.error = Some(e),
                Err(_) => {
                    job.error = Some(
                        "The program hit a fault of its own in that run. What was finished before it is kept.".into(),
                    )
                }
            }
        });
        Ok(started)
    }
}

/// Whether a name is one file or folder's and can't lead anywhere else.
fn one_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && Path::new(name).components().count() == 1
}

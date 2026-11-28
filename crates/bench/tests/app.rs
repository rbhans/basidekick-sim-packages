//! The Bench in a browser: what its page is served, what it may ask for,
//! and a run started from it and read back as a report.

use bask_bench::app::{App, Options};
use bask_bench::model::Model;
use bask_bench::trials::Set;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

mod common;
use common::fake_ollama;

/// The app serving a new, empty folder: its address and the folder.
fn open(name: &str) -> (String, PathBuf) {
    let folder = std::env::temp_dir().join(format!("bask-bench-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let app = App::open(Options {
        port: 0,
        folder: folder.clone(),
        ollama: "http://127.0.0.1:1".into(),
    })
    .unwrap();
    let at = app.url().replace("http://", "");
    std::thread::spawn(move || app.serve());
    (at, folder)
}

/// One request as a browser would send it, and the status, head and body
/// that came back.
fn send(at: &str, method: &str, path: &str, headers: &[&str], body: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(at).unwrap();
    let mut head = format!("{method} {path} HTTP/1.1\r\n");
    if !headers
        .iter()
        .any(|h| h.to_lowercase().starts_with("host:"))
    {
        head += &format!("Host: {at}\r\n");
    }
    for h in headers {
        head += &format!("{h}\r\n");
    }
    head += &format!("Content-Length: {}\r\n\r\n{body}", body.len());
    stream.write_all(head.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (status, head.to_string(), body.to_string())
}

fn get(at: &str, path: &str) -> Value {
    let (status, _, body) = send(at, "GET", path, &[], "");
    assert_eq!(status, 200, "{path}: {body}");
    serde_json::from_str(&body).unwrap()
}

const OWN: &str = "x-basidekick-bench: 1";

#[test]
fn the_page_is_for_this_computer_and_only_it_may_start_anything() {
    let (at, folder) = open("guard");
    // the page, with the brand on it and leave to load nothing from anywhere
    let (status, head, page) = send(&at, "GET", "/", &[], "");
    assert_eq!(status, 200);
    assert!(page.starts_with("<!doctype html>") && page.contains("idekick"));
    assert!(page.contains("const EMBEDDED = /*DATA*/null;"));
    assert!(head.contains("default-src 'none'") && head.contains("frame-ancestors 'none'"));

    // what the page needs before it shows anything
    let home = get(&at, "/api/home");
    assert_eq!(home["procedure"]["runs"], 450);
    assert_eq!(home["tasks"].as_array().unwrap().len(), 9);
    assert!(
        home["buildings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["id"] == "mid-rise-office")
    );
    assert_eq!(get(&at, "/api/sets")["sets"], json!([]));
    assert_eq!(get(&at, "/api/job")["running"], false);

    // a page somewhere else that points its own name here is turned away
    let (status, _, body) = send(&at, "GET", "/api/home", &["Host: evil.example"], "");
    assert_eq!(status, 403, "{body}");
    // and nothing is started by a request that isn't the page's own
    let start = r#"{"what":"run","model":"tiny","task":"tidy-up"}"#;
    for headers in [vec![], vec![OWN, "Origin: http://evil.example"]] {
        let (status, _, body) = send(&at, "POST", "/api/start", &headers, start);
        assert_eq!(status, 403, "{headers:?}: {body}");
    }
    // no request reaches a file that isn't a result in its folder
    for path in [
        "/api/report?set=..%2F..%2Fetc",
        "/api/report?set=trials%2F..",
        "/api/result?set=bench-results&file=..%2Fsecret.json",
        "/api/result?set=bench-results&file=%2Fetc%2Fpasswd",
        "/api/log?set=trials%2Fa%2Fb&file=x.json",
    ] {
        let (status, _, body) = send(&at, "GET", path, &[], "");
        assert_eq!(status, 400, "{path}: {body}");
    }
    // with no Ollama, the page is told so and nothing runs
    let (status, _, body) = send(&at, "POST", "/api/start", &[OWN], start);
    assert_eq!(status, 400);
    assert!(body.contains("Ollama isn't answering"), "{body}");
    assert_eq!(get(&at, "/api/job")["what"], "");
    // and the page is told the same when it asks what models there are, without a fault
    let none = get(&at, "/api/models?service=ollama&host=http://127.0.0.1:1");
    assert!(
        none["error"]
            .as_str()
            .unwrap()
            .contains("Ollama isn't answering")
    );
    assert_eq!(none["models"], json!([]));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A run started from the page: the model is asked of Ollama, the run is
/// made off to one side while the page watches, and the result is there to
/// read as a report, a run, its log and a page to keep.
#[test]
fn a_run_started_from_the_page_shows_in_its_reports() {
    let (at, folder) = open("run");
    let call = |name: &str, arguments: Value| json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": arguments}}]});
    let (host, served) = fake_ollama(
        true,
        vec![
            call("task", json!({})),
            call("submit", json!({"finding": "nothing-wrong"})),
        ],
    );
    let models = get(&at, &format!("/api/models?service=ollama&host={host}"));
    assert_eq!(models["version"], "0.0.0");
    assert_eq!(models["models"][0]["name"], "tiny");
    assert_eq!(models["models"][0]["calls_tools"], true);

    let start = json!({
        "what": "run", "model": "tiny", "think": "low", "host": host,
        "task": "tidy-up", "seed": 4, "case": 3, "brief": "work-order",
    })
    .to_string();
    let (status, _, body) = send(&at, "POST", "/api/start", &[OWN], &start);
    assert_eq!(status, 200, "{body}");
    let started: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(started["model"], "tiny (thinking low)");
    assert_eq!(started["set"], "bench-results");
    let mut job = started;
    for _ in 0..600 {
        if job["running"] == false {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        job = get(&at, "/api/job");
    }
    assert_eq!(job["running"], false, "{job}");
    assert_eq!(job["error"], Value::Null, "{job}");
    assert_eq!(job["n"], 1);
    assert_eq!(job["served_by"], "Ollama 0.0.0");
    assert_eq!(job["hosted"], false);
    assert_eq!(job["tokens"], json!({"sent": 100, "given": 10}));
    assert!(
        job["lines"][1].as_str().unwrap().contains("PASSED"),
        "{job}"
    );
    assert_eq!(served.join().unwrap().len(), 2);

    assert_eq!(
        get(&at, "/api/sets")["sets"],
        json!([{"set": "bench-results", "runs": 1}])
    );
    let report = get(&at, "/api/report?set=bench-results");
    let agent = &report["report"]["agents"][0];
    assert_eq!(agent["agent"], "tiny (thinking low)");
    assert_eq!(agent["got_it_right"], json!({"n": 1, "of": 1}));
    assert_eq!(agent["details"][0]["parameters"], "1B");
    let run = &agent["results"][0];
    assert_eq!(run["file"], "tidy-up-case3-seed4.json");
    assert_eq!(
        (&run["was"], &run["said"]),
        (&json!("nothing-wrong"), &json!("nothing-wrong"))
    );

    let file = "set=bench-results&file=tidy-up-case3-seed4.json";
    let result = get(&at, &format!("/api/result?{file}"));
    assert_eq!(result["outcome"], "right");
    assert_eq!(result["calls"].as_array().unwrap().len(), 2);
    let log = get(&at, &format!("/api/log?{file}"));
    assert_eq!(log["messages"].as_array().unwrap().len(), 5);
    assert_eq!(log["messages"][0]["role"], "user");

    // the same report as one page to keep, with the run inside it
    let (status, head, page) = send(&at, "GET", "/api/export?set=bench-results", &[], "");
    assert_eq!(status, 200);
    assert!(head.contains("attachment; filename=\"basidekick-bench-bench-results.html\""));
    assert!(page.contains("\"tidy-up-case3-seed4.json\":{") && !page.contains("/*DATA*/null"));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A set a person has stopped starts no more runs and says it was stopped,
/// and what it had finished is left where it was.
#[test]
fn a_stopped_set_starts_nothing_more() {
    let dir = std::env::temp_dir().join(format!("bask-bench-stopped-{}", std::process::id()));
    let mut model = Model::new("tiny");
    model.host = "http://127.0.0.1:1".into();
    model.stop = Some(Arc::new(AtomicBool::new(true)));
    let mut set = Set::new(model, json!({}));
    set.only = Some(vec!["tidy-up".into()]);
    assert!(!set.as_laid_down());
    assert_eq!(set.folder(), "tiny-not-the-procedure");
    assert_eq!(set.runs().unwrap(), 18);
    let mut steps = 0;
    let ended = set.run(&dir, &mut |_| steps += 1).unwrap();
    assert!(ended.stopped && ended.files.is_empty() && steps == 0);
    assert!(!dir.exists(), "a set that kept nothing leaves no folder");

    // and one that names a task there isn't runs nothing at all
    set.only = Some(vec!["no-such-task".into()]);
    assert!(set.run(&dir, &mut |_| {}).unwrap_err().contains("no task"));
    assert!(!dir.exists());
}

/// Opened by a double-click, the program is given `~/` for a folder on any
/// platform: it finds the home folder itself, and makes the folder.
#[test]
fn the_page_keeps_its_results_in_a_folder_of_the_home_folder() {
    use std::io::{BufRead, BufReader};
    let home = std::env::temp_dir().join(format!("bask-bench-home {}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let mut app = std::process::Command::new(env!("CARGO_BIN_EXE_basidekick-bench"))
        .args(["app", "--folder", "~/Kept Here", "--port", "0"])
        .args(["--browser", "no"])
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = BufReader::new(app.stderr.take().unwrap()).lines();
    let open = said.next().unwrap().unwrap();
    let kept = said.next().unwrap().unwrap();
    app.kill().unwrap();
    app.wait().unwrap();
    assert!(
        open.starts_with("BASidekick Bench is open at http://localhost:"),
        "{open}"
    );
    assert!(kept.contains("Kept Here"), "{kept}");
    assert!(home.join("Kept Here").is_dir());
    std::fs::remove_dir_all(&home).unwrap();
}

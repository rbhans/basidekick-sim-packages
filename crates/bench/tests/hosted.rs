//! A model a hosted service serves, driven by the program itself: what the
//! service is sent, what it isn't, and what becomes of a run when the
//! service is busy, refuses, or has had enough.

use bask_bench::app::{App, Options};
use bask_bench::model::{Key, Model};
use bask_bench::task::Wording;
use bask_bench::trials;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

mod common;
use common::{fake_service, reply};

const KEY: &str = "sk-test-not-a-real-key-4242";

/// A tool call as a service words one: marked, and its arguments a string.
fn call(id: &str, name: &str, arguments: Value) -> Value {
    json!({
        "role": "assistant", "content": null,
        // a field of the service's own, which it wants back as it sent it
        "extra_content": {"mark": id},
        "tool_calls": [{"id": id, "type": "function", "function": {"name": name, "arguments": arguments.to_string()}}],
    })
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bask-bench-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn model(url: &str) -> Model {
    let mut model = Model::hosted("small", url, Some(Key::new(KEY)));
    model.pause = Duration::from_millis(1);
    model
}

#[test]
fn a_hosted_model_is_run_and_its_key_goes_to_the_service_and_nowhere_else() {
    let dir = folder("hosted");
    let (url, served) = fake_service(vec![
        reply(call("call_1", "task", json!({}))),
        // a service that is busy, and one that fell over, are asked again
        (
            429,
            json!({"error": {"message": "Rate limit reached", "code": "rate_limit_exceeded"}}),
        ),
        (503, json!({"error": "overloaded"})),
        reply(call(
            "call_2",
            "submit",
            json!({"finding": "nothing-wrong"}),
        )),
    ]);
    let mut model = model(&url);
    model.think = Some("low".into());
    assert!(
        !format!("{model:?}").contains(KEY),
        "a key is never printed"
    );
    let about = model.about().unwrap();
    // a server on this computer is known by where it is, port and all
    let at = url.trim_start_matches("http://").trim_end_matches("/v1");
    assert_eq!(about["served_by"], at);
    assert_eq!(about["thinking"], "low");
    assert_eq!(
        about["context_tokens"],
        Value::Null,
        "a service gives a model its own context"
    );

    let (file, result) =
        trials::one(&model, &about, "tidy-up", 4, 3, Wording::default(), &dir).unwrap();
    assert_eq!(result["outcome"], "right", "{result}");
    assert_eq!(result["agent"], "small (thinking low)");
    // the result says which model the service said answered
    assert_eq!(result["agent_details"]["answered_as"], "small-2026-01");
    assert_eq!(result["agent_details"]["model"], "small");
    assert_eq!(
        (
            model.used.sent.load(std::sync::atomic::Ordering::Relaxed),
            model.used.given.load(std::sync::atomic::Ordering::Relaxed)
        ),
        (200, 14)
    );

    let asked = served.join().unwrap();
    assert_eq!(asked.len(), 4);
    for a in &asked {
        assert_eq!(a.path, "/v1/chat/completions");
        assert_eq!(a.key.as_deref(), Some(format!("Bearer {KEY}").as_str()));
        // the model's name, the tools and the talk so far, and the level asked for
        assert_eq!(a.body["model"], "small");
        assert_eq!(a.body["reasoning_effort"], "low");
        assert!(a.body["tools"].as_array().unwrap().len() > 5);
        let sent: Vec<&String> = a.body.as_object().unwrap().keys().collect();
        assert_eq!(
            sent,
            ["model", "messages", "tools", "reasoning_effort"],
            "nothing else is set"
        );
    }
    // the model's message goes back as the service sent it, and the tool's answer
    // is marked as the answer to that call
    let talk = asked[3].body["messages"].as_array().unwrap();
    assert_eq!(talk.len(), 3);
    assert_eq!(talk[0]["role"], "user");
    assert_eq!(talk[1], call("call_1", "task", json!({})));
    assert_eq!(talk[2]["role"], "tool");
    assert_eq!(talk[2]["tool_call_id"], "call_1");
    assert_eq!(
        talk[2].as_object().unwrap().len(),
        3,
        "role, tool_call_id and content: {}",
        talk[2]
    );

    // the key is in nothing that is kept
    let log = std::fs::read_to_string(file.with_extension("log")).unwrap();
    let kept = std::fs::read_to_string(&file).unwrap();
    assert!(!log.contains(KEY) && !kept.contains(KEY));
    // and the log says whose answer each tool's is, which the service isn't sent
    assert!(log.contains("\"tool_name\":\"task\""), "{log}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_service_that_refuses_is_said_plainly_and_nothing_is_kept() {
    let dir = folder("refused");
    for (status, said, expected) in [
        (401, "Incorrect API key provided", "turned the key down"),
        (404, "The model `small` does not exist", "has no model"),
        // a refusal at the start is a setting to put right, whatever it is about
        (400, "maximum context length is 8192 tokens", "answered 400"),
    ] {
        let (url, served) = fake_service(vec![(status, json!({"error": {"message": said}}))]);
        let model = model(&url);
        let about = model.about().unwrap();
        let e = trials::one(&model, &about, "tidy-up", 4, 3, Wording::default(), &dir).unwrap_err();
        assert!(e.contains(expected) && e.contains(said), "{e}");
        assert!(!e.contains(KEY));
        assert_eq!(served.join().unwrap().len(), 1, "it isn't asked again");
    }
    // a service that stays busy is given up on, after being asked several times
    let busy = (429, json!({"error": {"message": "slow down"}}));
    let (url, served) = fake_service(vec![busy; 6]);
    let model = model(&url);
    let e = trials::one(
        &model,
        &json!({}),
        "tidy-up",
        4,
        3,
        Wording::default(),
        &dir,
    )
    .unwrap_err();
    assert!(
        e.contains("asked too much") && e.contains("slow down"),
        "{e}"
    );
    assert_eq!(served.join().unwrap().len(), 6);
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        0,
        "no result and no log"
    );

    // a key isn't sent in the clear to another computer
    let far = Model::hosted("small", "http://203.0.113.9/v1", Some(Key::new(KEY)));
    assert!(far.about().unwrap_err().contains("isn't https"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_model_that_runs_out_of_context_part_way_ends_its_run_there() {
    let dir = folder("too-long");
    let (url, served) = fake_service(vec![
        reply(call("call_1", "task", json!({}))),
        (
            400,
            json!({"error": {"message": "This model's maximum context length is 8192 tokens. However, your messages resulted in 9001 tokens.", "code": "context_length_exceeded"}}),
        ),
    ]);
    let model = model(&url);
    let about = model.about().unwrap();
    let (file, result) =
        trials::one(&model, &about, "tidy-up", 4, 3, Wording::default(), &dir).unwrap();
    assert_eq!(served.join().unwrap().len(), 2);
    // it is a result like any other run that never answered
    assert_eq!(result["ended_by"], "left");
    assert_eq!(result["passed"], false);
    assert_eq!(result["answer"], Value::Null);
    let log = std::fs::read_to_string(file.with_extension("log")).unwrap();
    let last: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!(last["role"], "program");
    assert!(
        last["content"]
            .as_str()
            .unwrap()
            .contains("maximum context length"),
        "{last}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// One request as a browser would send it, and its status and body.
fn send(at: &str, method: &str, path: &str, own: bool, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(at).unwrap();
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {at}\r\n");
    if own {
        head += "x-basidekick-bench: 1\r\n";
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
    (status, body.to_string())
}

#[test]
fn the_page_keeps_a_key_in_memory_and_gives_it_only_to_its_service() {
    let dir = folder("page-key");
    let app = App::open(Options {
        port: 0,
        folder: dir.clone(),
        ollama: "http://127.0.0.1:1".into(),
    })
    .unwrap();
    let at = app.url().replace("http://", "");
    std::thread::spawn(move || app.serve());
    let get = |path: &str| -> Value {
        let (status, body) = send(&at, "GET", path, false, "");
        assert_eq!(status, 200, "{path}: {body}");
        serde_json::from_str(&body).unwrap()
    };

    // the services the program knows, each with where its key is usually kept
    let services = get("/api/home")["services"].clone();
    let ids: Vec<&str> = services
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["openai", "anthropic", "gemini", "openrouter"]);
    assert!(
        services
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["url"].as_str().unwrap().starts_with("https://"))
    );

    let (url, served) = fake_service(vec![
        reply(call("call_1", "task", json!({}))),
        reply(call(
            "call_2",
            "submit",
            json!({"finding": "nothing-wrong"}),
        )),
    ]);
    // its models, with the ones that can't call tools marked, and no key yet
    let listed = get(&format!("/api/models?service=api&url={url}"));
    assert_eq!(listed["key"], "none");
    assert_eq!(listed["key_in"], "BENCH_API_KEY");
    let here = url.trim_start_matches("http://").trim_end_matches("/v1");
    assert_eq!(listed["server"], here);
    assert_eq!(
        listed["hosted"], false,
        "a server on this computer bills nobody"
    );
    assert_eq!(
        listed["models"],
        json!([
            {"name": "a-talker", "context": null, "calls_tools": false},
            {"name": "small", "context": 32000, "calls_tools": true},
        ])
    );

    // only the page itself may give the program a key
    let key = json!({"url": url, "key": KEY}).to_string();
    assert_eq!(send(&at, "POST", "/api/key", false, &key).0, 403);
    let (status, body) = send(&at, "POST", "/api/key", true, &key);
    assert_eq!((status, body.as_str()), (200, r#"{"key":"typed"}"#));
    assert_eq!(
        get(&format!("/api/models?service=api&url={url}"))["key"],
        "typed"
    );

    // a service the program knows isn't started on without one
    let (status, body) = send(
        &at,
        "POST",
        "/api/start",
        true,
        r#"{"what":"run","service":"api","url":"anthropic","model":"m","task":"tidy-up"}"#,
    );
    if std::env::var("ANTHROPIC_API_KEY").is_err() {
        assert_eq!(status, 400, "{body}");
        assert!(
            body.contains("Anthropic needs a key") && body.contains("ANTHROPIC_API_KEY"),
            "{body}"
        );
    }

    let start = json!({
        "what": "run", "service": "api", "url": url, "model": "small",
        "task": "tidy-up", "seed": 4, "case": 3,
    })
    .to_string();
    let (status, body) = send(&at, "POST", "/api/start", true, &start);
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains(KEY));
    let mut job: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(job["served_by"], here);
    // a server on this computer bills nobody
    assert_eq!(job["hosted"], false);
    for _ in 0..600 {
        if job["running"] == false {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        job = get("/api/job");
    }
    assert_eq!(job["error"], Value::Null, "{job}");
    assert_eq!(job["tokens"], json!({"sent": 200, "given": 14}));
    let asked = served.join().unwrap();
    // the list of models twice, then the run: each with the key typed for this address
    assert_eq!(asked.len(), 4);
    assert_eq!(asked[0].key, None);
    for a in &asked[1..] {
        assert_eq!(a.key.as_deref(), Some(format!("Bearer {KEY}").as_str()));
    }

    // the key is in nothing the page can read back and nothing kept in the folder
    let report = get("/api/report?set=bench-results").to_string();
    let result = get("/api/result?set=bench-results&file=tidy-up-case3-seed4.json").to_string();
    let log = get("/api/log?set=bench-results&file=tidy-up-case3-seed4.json").to_string();
    assert!(
        report.contains(&format!("\"served_by\":\"{here}\"")),
        "{report}"
    );
    for kept in [&report, &result, &log, &get("/api/job").to_string()] {
        assert!(!kept.contains(KEY));
    }
    for entry in std::fs::read_dir(dir.join("bench-results")).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!text.contains(KEY));
    }
    // and it can be forgotten
    let forget = json!({"url": url, "key": ""}).to_string();
    assert_eq!(
        send(&at, "POST", "/api/key", true, &forget).1,
        r#"{"key":"none"}"#
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_command_line_takes_a_service_and_reads_its_key_from_the_environment() {
    let dir = folder("cli-hosted");
    let (url, served) = fake_service(vec![
        reply(call("call_1", "task", json!({}))),
        reply(call(
            "call_2",
            "submit",
            json!({"finding": "nothing-wrong"}),
        )),
    ]);
    let out = dir.join("result.json");
    let run = Command::new(env!("CARGO_BIN_EXE_basidekick-bench"))
        .args(["run", "tidy-up", "--seed", "4", "--case", "3"])
        .args(["--model", "small", "--api", &url])
        .args([
            "--key-env",
            "BENCH_TEST_KEY",
            "--out",
            out.to_str().unwrap(),
        ])
        .env("BENCH_TEST_KEY", KEY)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{said}");
    assert!(!said.contains(KEY) && !String::from_utf8_lossy(&run.stdout).contains(KEY));
    let asked = served.join().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(
        asked[0].key.as_deref(),
        Some(format!("Bearer {KEY}").as_str())
    );
    let result: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert!(
        result["agent_details"]["served_by"]
            .as_str()
            .unwrap()
            .starts_with("127.0.0.1:")
    );
    assert_eq!(result["outcome"], "right");

    // what is wrong with how a service was asked for is said before anything runs
    for (args, env, why) in [
        (
            vec!["--api", "openai"],
            None,
            "there is none in OPENAI_API_KEY",
        ),
        (
            vec!["--api", "openai", "--key-env", "BENCH_NO_SUCH_KEY"],
            None,
            "there is none in BENCH_NO_SUCH_KEY",
        ),
        (
            vec!["--api", "somewhere"],
            None,
            "isn't a service the program knows",
        ),
        (
            vec!["--api", "openrouter", "--context", "8000"],
            Some(("OPENROUTER_API_KEY", KEY)),
            "--context is for a model Ollama serves",
        ),
        (vec!["--key-env", "X"], None, "--key-env goes with --api"),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_basidekick-bench"));
        command
            .args(["run", "tidy-up", "--model", "small"])
            .args(&args)
            .env_remove("OPENAI_API_KEY");
        if let Some((name, value)) = env {
            command.env(name, value);
        }
        let out = command.output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains(why), "{args:?}: {said}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A model on a person's own computer has more ways to be served than one:
/// the servers the program knows by name, and any other by its address.
#[test]
fn a_local_server_is_an_address_and_ollama_is_only_one_of_them() {
    use bask_bench::api;
    // by the name it goes by, at the address it usually has
    assert_eq!(
        api::address("lmstudio").unwrap(),
        "http://localhost:1234/v1"
    );
    assert_eq!(
        api::address("llamacpp").unwrap(),
        "http://localhost:8080/v1"
    );
    assert_eq!(api::address("jan").unwrap(), "http://localhost:1337/v1");
    assert_eq!(api::address("vllm").unwrap(), "http://localhost:8000/v1");
    // a result says which it was, and where
    assert_eq!(
        api::served_by("http://localhost:1234/v1"),
        "LM Studio at localhost:1234"
    );
    assert_eq!(api::served_by("http://localhost:9000/v1"), "localhost:9000");
    assert_eq!(
        api::served_by("http://192.168.1.20:8080/v1"),
        "192.168.1.20:8080"
    );
    assert_eq!(
        api::served_by("http://workstation:8000/v1"),
        "workstation:8000"
    );
    assert_eq!(
        api::served_by("https://api.openai.com/v1"),
        "api.openai.com"
    );
    // none of them wants a key, and a key may go to one on a person's own network
    for id in ["lmstudio", "llamacpp", "jan", "vllm"] {
        assert!(api::known(id).is_none(), "{id} isn't a service that bills");
    }
    let near = Model::hosted("small", "http://192.168.1.20:8080/v1", Some(Key::new(KEY)));
    assert!(near.about().is_ok());

    // the page is told which are answering now, Ollama among them
    let dir = folder("local");
    let app = App::open(Options {
        port: 0,
        folder: dir.clone(),
        ollama: "http://127.0.0.1:1".into(),
    })
    .unwrap();
    let at = app.url().replace("http://", "");
    std::thread::spawn(move || app.serve());
    let (status, body) = send(&at, "GET", "/api/local", false, "");
    assert_eq!(status, 200, "{body}");
    let found: Value = serde_json::from_str(&body).unwrap();
    let servers = found["servers"].as_array().unwrap();
    let ids: Vec<&str> = servers.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["ollama", "lmstudio", "llamacpp", "jan", "vllm"]);
    assert_eq!(
        servers[0]["answering"], false,
        "there's no Ollama at that address"
    );
    assert!(servers.iter().all(|s| s["answering"].is_boolean()));
    assert!(
        servers[1]["start"]
            .as_str()
            .unwrap()
            .contains("Developer tab")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

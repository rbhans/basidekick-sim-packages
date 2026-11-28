//! What more than one file of tests needs.
#![allow(dead_code)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;

/// A request as a stand-in server got it.
pub struct Asked {
    pub path: String,
    /// Its `Authorization`, when it had one.
    pub key: Option<String>,
    pub body: Value,
}

fn read(stream: &TcpStream) -> Asked {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let (mut length, mut key) = (0, None);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let lower = line.to_lowercase();
        if let Some(n) = lower.strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        if lower.starts_with("authorization:") {
            key = Some(line["authorization:".len()..].trim().to_string());
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    Asked {
        path: first
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_string(),
        key,
        body: serde_json::from_slice(&body).unwrap_or_default(),
    }
}

/// An answer in chunks, as a real server sends one of any size.
fn answer(mut stream: TcpStream, status: u16, answer: &Value) {
    let text = answer.to_string();
    let (a, b) = text.split_at(text.len() / 2);
    let chunked = format!(
        "HTTP/1.1 {status} It\r\nContent-Type: application/json\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
        a.len(),
        b.len()
    );
    stream.write_all(chunked.as_bytes()).unwrap();
}

/// A stand-in for Ollama: answers what the program asks of it from a
/// script, and gives back every chat request it was sent.
pub fn fake_ollama(
    can_call_tools: bool,
    replies: Vec<Value>,
) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        let mut chats = Vec::new();
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let asked = read(&stream);
            let said = match asked.path.as_str() {
                "/api/show" => json!({
                    "details": {"parameter_size": "1B", "quantization_level": "Q4"},
                    "capabilities": if can_call_tools { json!(["completion", "tools"]) } else { json!(["completion"]) },
                }),
                "/api/version" => json!({"version": "0.0.0"}),
                "/api/tags" => json!({"models": [{
                    "name": "tiny", "size": 1000,
                    "details": {"parameter_size": "1B", "quantization_level": "Q4"},
                }]}),
                "/api/chat" => {
                    chats.push(asked.body);
                    match replies.next() {
                        Some(message) => json!({
                            "message": message, "prompt_eval_count": 50, "eval_count": 5,
                        }),
                        None => break,
                    }
                }
                _ => json!({"error": "no such path"}),
            };
            answer(stream, 200, &said);
            if asked.path == "/api/chat" && replies.len() == 0 {
                break;
            }
        }
        chats
    });
    (host, served)
}

/// A reply of a hosted model's, as a service wraps one.
pub fn reply(message: Value) -> (u16, Value) {
    (
        200,
        json!({
            "model": "small-2026-01",
            "choices": [{"index": 0, "message": message, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 100, "completion_tokens": 7},
        }),
    )
}

/// A stand-in for a hosted service: lists two models, answers each chat
/// request with the next of a script, and gives back every request it was
/// sent. Its address is the one requests go under.
pub fn fake_service(replies: Vec<(u16, Value)>) -> (String, std::thread::JoinHandle<Vec<Asked>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        let mut all = Vec::new();
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let asked = read(&stream);
            let path = asked.path.clone();
            let (status, said) = match path.as_str() {
                "/v1/models" => (
                    200,
                    json!({"object": "list", "data": [
                        {"id": "small", "context_length": 32000, "supported_parameters": ["tools", "temperature"]},
                        {"id": "a-talker", "supported_parameters": ["temperature"]},
                    ]}),
                ),
                "/v1/chat/completions" => match replies.next() {
                    Some(reply) => reply,
                    None => break,
                },
                _ => (404, json!({"error": {"message": "no such path"}})),
            };
            all.push(asked);
            answer(stream, status, &said);
            if path == "/v1/chat/completions" && replies.len() == 0 {
                break;
            }
        }
        all
    });
    (url, served)
}

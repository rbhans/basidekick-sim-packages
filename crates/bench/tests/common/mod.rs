//! What more than one file of tests needs.

use serde_json::{Value, json};

/// A stand-in for Ollama: answers what the program asks of it from a
/// script, and gives back every chat request it was sent.
pub fn fake_ollama(
    can_call_tools: bool,
    replies: Vec<Value>,
) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        let mut chats = Vec::new();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let path = first
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
            let answer = match path.as_str() {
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
                    chats.push(serde_json::from_slice::<Value>(&body).unwrap());
                    match replies.next() {
                        Some(message) => json!({"message": message}),
                        None => break,
                    }
                }
                _ => json!({"error": "no such path"}),
            };
            let text = answer.to_string();
            // in chunks, as a real server sends an answer of any size
            let (a, b) = text.split_at(text.len() / 2);
            let chunked = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
                a.len(),
                b.len()
            );
            stream.write_all(chunked.as_bytes()).unwrap();
            if path == "/api/chat" && replies.len() == 0 {
                break;
            }
        }
        chats
    });
    (host, served)
}

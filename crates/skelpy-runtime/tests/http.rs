//! A model and a service over HTTP (docs/design/outside.md), asked of a server on this machine that answers what each
//! test says and keeps what it was sent: the request each client makes, what it reads of the answer, which failures it
//! asks again, and the bounds of a path and an answer.

use skelpy_core::syntax::ast::{Secret, Source};
use skelpy_core::value::json::{Json, parse_json};
use skelpy_runtime::outside::http::{Client, path_of};
use skelpy_runtime::outside::{Asked, Outside};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// A request the server was sent: its method, path, headers in lower case, and body.
#[derive(Clone, Debug)]
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(held, _)| held == name).map(|(_, value)| value.as_str())
    }
}

/// A server that gives each request the next of its answers, a status and a body, and closes the connection.
struct Server {
    address: String,
    sent: Arc<Mutex<Vec<Request>>>,
}

fn serve(answers: Vec<(u16, String)>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let kept = sent.clone();
    std::thread::spawn(move || {
        for (status, body) in answers {
            let Ok((stream, _)) = listener.accept() else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let (method, path) = (parts.next().unwrap().to_string(), parts.next().unwrap().to_string());
            let mut headers = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                let (name, value) = line.split_once(':').unwrap();
                headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
            }
            let length =
                headers.iter().find(|(name, _)| name == "content-length").map_or(0, |(_, n)| n.parse().unwrap());
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            kept.lock().unwrap().push(Request { method, path, headers, body: String::from_utf8(bytes).unwrap() });
            let location = if (300..400).contains(&status) { "location: http://127.0.0.1:1/elsewhere\r\n" } else { "" };
            let mut stream = stream;
            let head =
                format!("HTTP/1.1 {status} X\r\n{location}content-length: {}\r\nconnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        }
    });
    Server { address, sent }
}

fn secret(source: Source, address: &str) -> Secret {
    Secret {
        name: "crm".into(),
        env: "CRM_TOKEN".into(),
        source,
        file: None,
        address: Some(address.into()),
        model: (source == Source::Model).then(|| "claude-test".to_string()),
        keeps_nothing: true,
        forget_path: None,
        was: None,
    }
}

#[test]
fn a_model_is_sent_the_prompt_with_its_key_and_answers_its_text_blocks() {
    let answer =
        r#"{"content":[{"type":"text","text":"Hello, "},{"type":"tool_use","id":"x"},{"type":"text","text":"Anna."}]}"#;
    let server = serve(vec![(200, answer.into())]);
    let address = format!("{}/v1/messages", server.address);
    let model = Client::new(&secret(Source::Model, &address), "key-1").unwrap();
    assert_eq!(model.answer(&Asked::Ask("Say hello".into())).unwrap(), "Hello, Anna.");
    let sent = server.sent.lock().unwrap()[0].clone();
    assert_eq!((sent.method.as_str(), sent.path.as_str()), ("POST", "/v1/messages"));
    assert_eq!(sent.header("x-api-key"), Some("key-1"));
    assert_eq!(sent.header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(sent.header("content-type"), Some("application/json"));
    assert_eq!(
        parse_json(&sent.body).unwrap(),
        parse_json(r#"{"model":"claude-test","max_tokens":2048,"messages":[{"role":"user","content":"Say hello"}]}"#)
            .unwrap()
    );
}

#[test]
fn a_model_that_refuses_says_only_its_status_and_is_not_asked_again() {
    let server = serve(vec![(401, r#"{"error":"the prompt was: secret"}"#.into())]);
    let model = Client::new(&secret(Source::Model, &server.address), "key").unwrap();
    let failed = model.answer(&Asked::Ask("secret".into())).unwrap_err();
    assert_eq!(failed.message, "the model answered 401");
    assert!(failed.answered && !failed.retry);
    assert_eq!(server.sent.lock().unwrap().len(), 1);
}

#[test]
fn a_path_read_is_asked_again_when_the_service_was_busy_and_a_post_is_not() {
    let server = serve(vec![(503, String::new()), (429, String::new()), (200, "fine".into()), (503, String::new())]);
    let crm = Client::new(&secret(Source::Http, &server.address), "token").unwrap();
    assert_eq!(crm.answer(&Asked::Get("/status".into())).unwrap(), "fine");
    assert_eq!(server.sent.lock().unwrap().len(), 3);
    let failed = crm.answer(&Asked::Post("/tickets".into(), Json::Object(Vec::new()))).unwrap_err();
    assert_eq!(failed.message, "the service answered 503");
    assert!(failed.retry);
    let sent = server.sent.lock().unwrap();
    assert_eq!(sent.len(), 4);
    assert_eq!((sent[3].method.as_str(), sent[3].body.as_str()), ("POST", "{}"));
    assert_eq!(sent[0].header("authorization"), Some("Bearer token"));
}

#[test]
fn a_redirect_is_not_followed_and_fails_the_call_with_its_status() {
    let server = serve(vec![(302, String::new())]);
    let crm = Client::new(&secret(Source::Http, &server.address), "token").unwrap();
    let failed = crm.answer(&Asked::Get("/status".into())).unwrap_err();
    assert_eq!(failed.message, "the service answered 302");
    assert!(!failed.retry);
    assert_eq!(server.sent.lock().unwrap().len(), 1);
}

#[test]
fn a_person_who_is_not_there_is_deleted_too() {
    let server = serve(vec![(404, "no such person".into())]);
    let crm = Client::new(&secret(Source::Http, &format!("{}/api/", server.address)), "token").unwrap();
    assert_eq!(crm.answer(&Asked::Delete("/people/7".into())).unwrap(), "");
    let sent = server.sent.lock().unwrap()[0].clone();
    assert_eq!((sent.method.as_str(), sent.path.as_str()), ("DELETE", "/api/people/7"));
}

#[test]
fn an_answer_over_the_bound_fails_the_call() {
    let server = serve(vec![(200, "x".repeat(64 * 1024 + 1)), (200, "x".repeat(64 * 1024))]);
    let crm = Client::new(&secret(Source::Http, &server.address), "token").unwrap();
    assert_eq!(crm.answer(&Asked::Get("/big".into())).unwrap_err().message, "the answer is over 65536 bytes");
    assert_eq!(crm.answer(&Asked::Get("/big".into())).unwrap().len(), 64 * 1024);
}

#[test]
fn a_system_that_cannot_be_reached_is_asked_again_and_then_fails() {
    // A port that was free a moment ago, where nothing listens.
    let address = format!("http://{}", TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap());
    let crm = Client::new(&secret(Source::Http, &address), "token").unwrap();
    let failed = crm.answer(&Asked::Delete("/people/7".into())).unwrap_err();
    assert!(!failed.answered && failed.retry && failed.again());
}

#[test]
fn a_key_that_is_not_set_is_said() {
    let Err(failed) = Client::new(&secret(Source::Http, "https://crm.example.com"), "") else { panic!() };
    assert_eq!(failed.message, "CRM_TOKEN is not set, so https://crm.example.com is not asked");
    // A forget asks it again, since the key may be set when the server starts again.
    assert!(failed.again());
}

#[test]
fn a_path_stays_under_the_service_address() {
    assert_eq!(path_of("https://crm.example.com/api", "/tickets/1").unwrap(), "https://crm.example.com/api/tickets/1");
    assert!(path_of("https://crm.example.com/api", "tickets").unwrap_err().contains("starts with /"));
    assert_eq!(
        path_of("https://crm.example.com/api", "/../admin").unwrap_err(),
        r#""/../admin" leaves https://crm.example.com/api"#
    );
    assert!(
        path_of("https://crm.example.com", "//evil.example.com/x").unwrap().starts_with("https://crm.example.com/")
    );
    assert!(path_of("https://crm.example.com", "/x#y").unwrap_err().contains("leaves"));
    assert!(path_of("https://crm.example.com/api", "/%2e%2e/admin").is_err());
}

#[test]
fn the_world_asks_a_stand_in_at_memory_and_a_client_elsewhere() {
    let mut outside = Outside::default();
    let stand_in = secret(Source::Http, "memory://crm");
    outside.answer(&stand_in, "", &Asked::Post("/a".into(), Json::Int(1))).unwrap();
    assert_eq!(outside.answer(&stand_in, "", &Asked::Get("/a".into())).unwrap(), "1");
    let server = serve(vec![(200, "first".into()), (200, "second".into())]);
    let mut real = secret(Source::Http, &server.address);
    real.name = "billing".into();
    assert_eq!(outside.answer(&real, "token", &Asked::Get("/a".into())).unwrap(), "first");
    // The client is made once, with the key it was first given.
    assert_eq!(outside.answer(&real, "", &Asked::Get("/b".into())).unwrap(), "second");
}

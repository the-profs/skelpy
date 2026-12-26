//! A model and a service over HTTP (docs/design/outside.md), asked of a server on this machine that answers what each
//! test says and keeps what it was sent: the request each client makes, what it reads of the answer, which failures it
//! asks again, and the bounds of a path and an answer.

#[path = "../../../conformance/runner/src/port.rs"]
mod port;
#[allow(dead_code, reason = "each test uses a part of it")]
#[path = "../../../conformance/runner/src/service.rs"]
mod service;

use service::{Answer, Request, service};
use skelpy_core::syntax::ast::{Secret, Source};
use skelpy_core::value::json::parse_json;
use skelpy_runtime::outside::http::{Client, path_of};
use skelpy_runtime::outside::{Again, Asked, Fault, Outside};
use std::sync::{Arc, Mutex};

/// A server that gives each request the next of its answers, a status and a body, and none after the last.
struct Server {
    address: String,
    sent: Arc<Mutex<Vec<Request>>>,
}

fn serve(answers: Vec<(u16, String)>) -> Server {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let kept = sent.clone();
    let port = service(move |request| {
        let mut kept = kept.lock().unwrap();
        let (status, body) = answers.get(kept.len())?;
        kept.push(request.clone());
        let header = (300..400).contains(status).then(|| ("location", "http://127.0.0.1:1/elsewhere".to_string()));
        Some(Answer { status: *status, header, body: body.clone().into() })
    });
    Server { address: format!("http://127.0.0.1:{port}"), sent }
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
        waits: None,
        once_by: None,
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
        parse_json(std::str::from_utf8(&sent.body).unwrap()).unwrap(),
        parse_json(r#"{"model":"claude-test","max_tokens":2048,"messages":[{"role":"user","content":"Say hello"}]}"#)
            .unwrap()
    );
}

#[test]
fn a_model_that_refuses_says_only_its_status_and_is_not_asked_again() {
    let server = serve(vec![(401, r#"{"error":"the prompt was: secret"}"#.into())]);
    let model = Client::new(&secret(Source::Model, &server.address), "key").unwrap();
    let failed = model.answer(&Asked::Ask("secret".into())).unwrap_err();
    assert_eq!(failed, Fault::for_good("the model answered 401"));
    assert_eq!(server.sent.lock().unwrap().len(), 1);
}

#[test]
fn a_path_read_is_asked_again_when_the_service_was_busy_and_a_post_it_may_have_done_is_not() {
    let server = serve(vec![(503, String::new()), (429, String::new()), (200, "fine".into()), (503, String::new())]);
    let crm = Client::new(&secret(Source::Http, &server.address), "token").unwrap();
    assert_eq!(crm.answer(&Asked::Get("/status".into())).unwrap(), "fine");
    assert_eq!(server.sent.lock().unwrap().len(), 3);
    let failed = crm.answer(&Asked::Post("/tickets".into(), "{}".into(), String::new())).unwrap_err();
    assert_eq!(failed, Fault { why: "the service answered 503".into(), again: Again::Repeats });
    let sent = server.sent.lock().unwrap();
    assert_eq!(sent.len(), 4);
    assert_eq!((sent[3].method.as_str(), sent[3].body.as_slice()), ("POST", b"{}".as_slice()));
    assert_eq!(sent[0].header("authorization"), Some("Bearer token"));
}

#[test]
fn a_post_the_service_did_not_take_may_be_sent_later() {
    let server = serve(vec![(429, String::new()), (422, String::new())]);
    let crm = Client::new(&secret(Source::Http, &server.address), "token").unwrap();
    let post = Asked::Post("/tickets".into(), "1".into(), String::new());
    assert_eq!(crm.answer(&post).unwrap_err(), Fault::for_now("the service answered 429"));
    assert_eq!(crm.answer(&post).unwrap_err(), Fault::for_good("the service answered 422"));
    assert_eq!(server.sent.lock().unwrap().len(), 2);
}

#[test]
fn a_post_a_service_knows_by_its_key_is_sent_again_with_it() {
    let server = serve(vec![(503, String::new()), (200, "taken".into())]);
    let secret = Secret { once_by: Some("Idempotency-Key".into()), ..secret(Source::Http, &server.address) };
    let crm = Client::new(&secret, "token").unwrap();
    let post = Asked::Post("/charges".into(), "5".into(), "k1".into());
    assert_eq!(crm.answer(&post).unwrap(), "taken");
    let sent = server.sent.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|request| request.header("idempotency-key") == Some("k1")));
}

#[test]
fn a_redirect_is_not_followed_and_fails_the_call_with_its_status() {
    let server = serve(vec![(302, String::new())]);
    let crm = Client::new(&secret(Source::Http, &server.address), "token").unwrap();
    let failed = crm.answer(&Asked::Get("/status".into())).unwrap_err();
    assert_eq!(failed, Fault::for_good("the service answered 302"));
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
    // An answer holds what an effect may commit at most, which an event keeps of it.
    let most = usize::try_from(skelpy_core::bounds::ANSWER_BYTES).unwrap();
    assert_eq!(most, 1 << 20);
    let server = serve(vec![(200, "x".repeat(most + 1)), (200, "x".repeat(most))]);
    let crm = Client::new(&secret(Source::Http, &server.address), "token").unwrap();
    assert_eq!(crm.answer(&Asked::Get("/big".into())).unwrap_err().why, format!("the answer is over {most} bytes"));
    assert_eq!(crm.answer(&Asked::Get("/big".into())).unwrap().len(), most);
}

#[test]
fn a_system_that_cannot_be_reached_is_asked_again_and_then_fails() {
    let address = format!("http://127.0.0.1:{}", port::free_port());
    let crm = Client::new(&secret(Source::Http, &address), "token").unwrap();
    let failed = crm.answer(&Asked::Delete("/people/7".into())).unwrap_err();
    assert_eq!(failed.again, Again::Helps);
    // Nothing was sent, so a post may be sent later too.
    let failed = crm.answer(&Asked::Post("/tickets".into(), "1".into(), String::new())).unwrap_err();
    assert_eq!(failed.again, Again::Helps);
}

#[test]
fn a_key_that_is_not_set_is_said() {
    let Err(failed) = Client::new(&secret(Source::Http, "https://crm.example.com"), "") else { panic!() };
    // A forget asks it again, since the key may be set when the server starts again.
    assert_eq!(failed, Fault::for_now("CRM_TOKEN is not set, so https://crm.example.com is not asked"));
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
    let mut answer = |secret, key, asked| outside.answers(secret, key).unwrap().answer(&asked).unwrap();
    answer(&stand_in, "", Asked::Post("/a".into(), "1".into(), String::new()));
    assert_eq!(answer(&stand_in, "", Asked::Get("/a".into())), "1");
    let server = serve(vec![(200, "first".into()), (200, "second".into())]);
    let mut real = secret(Source::Http, &server.address);
    real.name = "billing".into();
    assert_eq!(answer(&real, "token", Asked::Get("/a".into())), "first");
    // The client is made once, with the key it was first given.
    assert_eq!(answer(&real, "", Asked::Get("/b".into())), "second");
}

// A world whose program reaches a service on this machine, with the effects of the first build's tests of a service's
// answers. The key is `PATH`, which every system sets, so the world reads one; the service here takes any.
fn world_of_service(address: &str) -> skelpy_runtime::world::World {
    let source = format!(
        r#"record Shown {{
  title: Text
  count: Int
  price: Money[eur]
}}
record Item {{
  name: Text
  qty: Int
}}
record Order {{
  id: Id
  items: List[Item]
  note: Option[Text]
  total: Money[eur]
}}
secret crm = http("{address}", env("PATH")) keeps nothing
effect all(crm: secret) -> List[Shown] {{
  allow anyone
  crm.get[List[Shown]]("/tickets")
}}
effect status(crm: secret) -> Text {{
  allow anyone
  crm.get("/status")
}}
effect order(crm: secret) -> Order {{
  allow anyone
  crm.get[Order]("/orders/1")
}}
effect count(crm: secret) -> Int {{
  allow anyone
  crm.get[Int]("/count")
}}
"#
    );
    let source = skelpy_core::syntax::lexer::read_source(&source);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let mut world = skelpy_runtime::world::World::new(std::sync::Arc::new(prog), skelpy_runtime::world::Ids::Seeded(1));
    world.logs.echo = false;
    world
}

#[test]
fn a_service_answer_is_read_as_the_kind_the_call_names_and_a_failure_fails_the_call() {
    use skelpy_core::value::Value;
    use skelpy_runtime::world::Outcome;
    let id = "0123456789abcdef0123456789abcdef";
    let order = format!(
        r#"{{"id":"{id}","items":[{{"name":"pen","qty":2}},{{"name":"ink","qty":1}}],"note":null,"total":{{"amount":"4.20","currency":"EUR"}}}}"#
    );
    let server = serve(vec![
        (
            200,
            r#"[{"title":"A","count":1,"price":{"amount":"1","currency":"EUR"}},{"title":"B","count":true,"price":5}]"#
                .into(),
        ),
        (
            200,
            r#"[{"title":"A","count":1,"price":{"amount":"1","currency":"EUR"}},{"title":"B","count":2,"price":{"amount":"0.05","currency":"EUR"},"new":{"a":[1]}}]"#
                .into(),
        ),
        (503, String::new()),
        (503, String::new()),
        (503, String::new()),
        (200, order),
        (200, "3".into()),
        (200, format!(r#"{{"id":"{id}","items":[{{"name":"pen","qty":2}}],"total":5}}"#)),
    ]);
    let mut world = world_of_service(&server.address);
    let last = |world: &skelpy_runtime::world::World| world.logs.lines.last().cloned().unwrap_or_default();
    assert_eq!(world.call("all", "anna", Vec::new(), None), Outcome::Failed("unavailable".into()));
    assert!(last(&world).contains("crm: count of item 2 of the answer of crm is true or false"), "{}", last(&world));
    let Outcome::Done(Value::List(all)) = world.call("all", "anna", Vec::new(), None) else { panic!("it reads") };
    let shown: Vec<String> = all.iter().map(Value::show).collect();
    assert_eq!(shown, ["{ count: 1, price: EUR 1.00, title: A }", "{ count: 2, price: EUR 0.05, title: B }"]);
    // Busy three times: asked twice more, and then the call fails.
    assert_eq!(world.call("status", "anna", Vec::new(), None), Outcome::Failed("unavailable".into()));
    assert!(last(&world).contains("crm: the service answered 503"), "{}", last(&world));
    let Outcome::Done(read) = world.call("order", "anna", Vec::new(), None) else { panic!("it reads") };
    let shown = read.show();
    assert!(shown.contains("pen") && shown.contains("ink") && shown.contains("4.20"), "{shown}");
    assert_eq!(world.call("count", "anna", Vec::new(), None), Outcome::Done(Value::Int(3)));
    assert_eq!(world.call("order", "anna", Vec::new(), None), Outcome::Failed("unavailable".into()));
    assert!(
        last(&world).contains("crm: total of the answer of crm is a number, where Money[eur] is asked for, "),
        "{}",
        last(&world)
    );
    let sent = server.sent.lock().unwrap();
    assert_eq!(sent.len(), 8);
    assert!(sent.iter().all(|request| request.header("authorization").is_some_and(|key| key.starts_with("Bearer "))));
}

//! How a window of a Skelpy server speaks (docs/spec/protocols.md, "A window"): binary frames, each a record. It says
//! `hello` and is sent its screen whole, a `snap`, and then what changed, a `patch`; a call says the ids of the answers
//! the window heard since it last said so. The window comes through a proxy the server trusts, which says the address
//! of its device, so the windows of one machine are of as many addresses as people.

use crate::window::{Answer, Arg, Device, Place, Said, Screen, Speaks};
use skelpy_core::log::event::record;
use skelpy_core::value::json::{Json, Private, json_of};
use skelpy_core::value::{Value, codec};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request;

/// What a window keeps of what it says: its seed, which no other window shares and its calls are named by, since a
/// server answers once the calls of one person that say one id; and the answers it heard and has not said yet.
pub struct Heard {
    seed: u64,
    heard: Vec<Value>,
}

impl Heard {
    // Those of a new window: its seed is the moment the first was opened, and how many were since.
    fn new() -> Heard {
        static NEXT: OnceLock<AtomicU64> = OnceLock::new();
        let first = || {
            let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            AtomicU64::new(u64::try_from(since.as_micros()).unwrap_or(0))
        };
        Heard { seed: NEXT.get_or_init(first).fetch_add(1, Ordering::Relaxed), heard: Vec::new() }
    }

    // The id of a call of the window, by its number.
    fn id(&self, call: u64) -> Value {
        Value::text(format!("{:x}-{call}", self.seed).as_str())
    }
}

fn frame(fields: Vec<(&str, Value)>) -> Result<Message, String> {
    codec::encode(&record(fields)).map(|bytes| Message::Binary(bytes.into())).map_err(|_| "a frame too long".into())
}

/// The request that opens a window of a device, and what the window says first: its address, when it asks for a
/// screen of an organisation, as a browser opened there says it.
///
/// # Errors
/// A port or a device no request is written with.
pub fn opens(port: u16, device: &Device, place: Option<Place<'_>>) -> Result<(Request, Speaks, Vec<Message>), String> {
    let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().map_err(|err| err.to_string())?;
    let headers = [
        ("origin", format!("http://127.0.0.1:{port}")),
        ("cookie", format!("skelpy={}", device.token)),
        ("x-forwarded-for", device.address.clone()),
    ];
    for (name, value) in headers {
        request.headers_mut().insert(name, value.parse().map_err(|_| format!("{name}: {value}"))?);
    }
    let mut hello = vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))];
    if let Some(Place { of: Some(of), screen }) = place {
        hello.push(("path", Value::text(format!("/{of}/{screen}").as_str())));
    }
    Ok((request, Speaks::Skelpy(Heard::new()), vec![frame(hello)?]))
}

fn value_of(arg: &Arg) -> Result<Value, String> {
    match arg {
        Arg::Id(hex) => Value::id_of_hex(hex).ok_or_else(|| format!("{hex} is no Id")),
        Arg::Int(n) => Ok(Value::Int(*n)),
        Arg::Text(text) => Ok(Value::text(text.as_str())),
    }
}

/// The frame of a call.
///
/// # Errors
/// An argument that is no value of its kind.
pub fn calls(speaks: &mut Heard, id: u64, name: &str, args: &[(&str, Arg)]) -> Result<Message, String> {
    let args: Vec<Value> = args.iter().map(|(_, arg)| value_of(arg)).collect::<Result<_, _>>()?;
    frame(vec![
        ("k", Value::text("call")),
        ("name", Value::text(name)),
        ("args", Value::List(args.into())),
        ("id", speaks.id(id)),
        ("heard", Value::List(std::mem::take(&mut speaks.heard).into())),
    ])
}

/// The frame that takes a window to a screen.
///
/// # Errors
/// An organisation whose `Id` is none.
pub fn goes(place: Place<'_>) -> Result<Message, String> {
    let mut go =
        vec![("k", Value::text("go")), ("name", Value::text(place.screen)), ("args", Value::List(Vec::new().into()))];
    if let Some(of) = place.of {
        go.push(("in", Value::id_of_hex(of).ok_or_else(|| format!("{of} is no Id"))?));
    }
    frame(go)
}

/// The answer of a call was heard: the window says so with what it says next.
pub fn heard(speaks: &mut Heard, id: u64) {
    speaks.heard.push(speaks.id(id));
}

/// What a window says as it leaves: the answers it heard and did not say.
pub fn leaves(speaks: &mut Heard) -> Option<Message> {
    if speaks.heard.is_empty() {
        return None;
    }
    frame(vec![("k", Value::text("heard")), ("heard", Value::List(std::mem::take(&mut speaks.heard).into()))]).ok()
}

fn json(value: &Value) -> Json {
    json_of(value, &mut |_| Private::Open)
}

fn text<'v>(frame: &'v Value, name: &str) -> Option<&'v str> {
    match frame.field(name) {
        Some(Value::Text(text)) => Some(&**text),
        _ => None,
    }
}

// The rows a delta says, as JSON.
fn rows(delta: &Value, name: &str) -> Vec<Json> {
    match delta.field(name) {
        Some(Value::List(rows)) => rows.iter().map(json).collect(),
        _ => Vec::new(),
    }
}

/// A frame a window was sent, taken into its screen.
///
/// # Errors
/// Bytes that are no value.
pub fn hears(bytes: &[u8], screen: &mut Screen) -> Result<Said, String> {
    let frame = codec::decode(bytes).map_err(|_| "a frame that is no value".to_string())?;
    // The number of a call is what its id ends with.
    let answered = |frame: &Value| text(frame, "id").and_then(|id| id.rsplit_once('-')?.1.parse::<u64>().ok());
    match text(&frame, "k") {
        Some("snap") => {
            // The address of a screen of an organisation starts with the organisation's `Id`.
            let of = text(&frame, "path").and_then(|path| path.strip_prefix('/')?.split('/').next());
            screen
                .turn(of.filter(|of| of.len() == 32 && of.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_string));
            if let Some(Value::Rec(env)) = frame.field("env") {
                for (name, value) in env.fields() {
                    screen.set(&name, json(&value));
                }
            }
            Ok(Said::Page)
        }
        Some("stays") => Ok(Said::Closed),
        Some("patch") => {
            if let Some(Value::Rec(changed)) = frame.field("changed") {
                for (name, value) in changed.fields() {
                    if text(&value, "k") == Some("delta") {
                        screen.change(&name, &rows(&value, "drop"), rows(&value, "upsert"));
                    } else {
                        screen.set(&name, json(&value));
                    }
                }
            }
            Ok(Said::Screen)
        }
        Some("ok") => Ok(answered(&frame).map_or(Said::Other, |id| Said::Answer(id, Answer::Ok(None)))),
        Some("fail") => {
            let answer = match (frame.field("reject"), text(&frame, "failure")) {
                (Some(said), _) => Answer::Reject(said.show()),
                (None, Some(word)) => Answer::Failure(word.to_string()),
                (None, None) => Answer::Failure("err".into()),
            };
            Ok(answered(&frame).map_or(Said::Other, |id| Said::Answer(id, answer)))
        }
        _ => Ok(Said::Other),
    }
}

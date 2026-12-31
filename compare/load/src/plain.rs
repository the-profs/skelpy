//! How a window of the ports on Node.js and axum speaks: frames of text, each one object of JSON. The server says
//! `{"screen": …}` when the window opens and `{"patch": …}` when something its page shows changed; the window says
//! `{"id", "call", "args"}` and is answered `{"id", "ok"}`, `{"id", "reject"}`, or `{"id", "failure"}`. A device is the
//! cookie `device`, and the operator a window that says the key in `x-operator-key`. A window that asks for a screen
//! of an organisation opens `/live?in=<organisation>`, and the screen it is sent says `"in"` when its person is let
//! in, and is the first screen when not. A window that is open says `{"id", "go"}`, an organisation or null for the
//! first screen, and is sent the screen, or `{"id", "failure"}` when its person is not let in.

use crate::window::{Answer, Arg, Device, Place, Said, Screen, Speaks};
use skelpy_core::value::json::{Json, parse_json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request;

/// The request that opens a window of a device, the operator's when it says the key.
///
/// # Errors
/// A port or a device no request is written with.
pub fn opens(
    port: u16,
    device: &Device,
    key: Option<&str>,
    place: Option<Place<'_>>,
) -> Result<(Request, Speaks, Vec<Message>), String> {
    let within = place.and_then(|place| place.of).map_or(String::new(), |of| format!("?in={of}"));
    let mut request =
        format!("ws://127.0.0.1:{port}/live{within}").into_client_request().map_err(|err| err.to_string())?;
    let headers = [("cookie", Some(format!("device={}", device.token))), ("x-operator-key", key.map(String::from))];
    for (name, value) in headers {
        if let Some(value) = value {
            request.headers_mut().insert(name, value.parse().map_err(|_| format!("{name}: {value}"))?);
        }
    }
    Ok((request, Speaks::Plain, Vec::new()))
}

/// An argument as JSON.
pub fn json_of_arg(arg: &Arg) -> Json {
    match arg {
        Arg::Id(text) | Arg::Text(text) => Json::Text(text.clone()),
        Arg::Int(n) => Json::Int(*n),
    }
}

/// The frame of a call.
pub fn calls(id: u64, name: &str, args: &[(&str, Arg)]) -> Message {
    let said = Json::Object(vec![
        ("id".into(), Json::Int(i64::try_from(id).unwrap_or(i64::MAX))),
        ("call".into(), Json::Text(name.into())),
        ("args".into(), Json::List(args.iter().map(|(_, arg)| json_of_arg(arg)).collect())),
    ]);
    Message::Text(said.line().into())
}

/// The frame that takes a window to a screen.
pub fn goes(id: u64, place: Place<'_>) -> Message {
    let said = Json::Object(vec![
        ("id".into(), Json::Int(i64::try_from(id).unwrap_or(i64::MAX))),
        ("go".into(), place.of.map_or(Json::Null, |of| Json::Text(of.into()))),
    ]);
    Message::Text(said.line().into())
}

/// What a patch says, taken into a screen: a value whole, the rows of a flow whole, or `{"rows"}`, all of them, and
/// `{"drop", "upsert"}`, those that changed.
pub fn patches(patch: &Json, screen: &mut Screen) {
    let Json::Object(fields) = patch else { return };
    for (name, value) in fields {
        match value {
            Json::Object(_) => {
                if let Some(rows) = value.get("rows") {
                    screen.set(name, rows.clone());
                }
                let list = |name: &str| match value.get(name) {
                    Some(Json::List(rows)) => rows.clone(),
                    _ => Vec::new(),
                };
                screen.change(name, &list("drop"), list("upsert"));
            }
            _ => screen.set(name, value.clone()),
        }
    }
}

/// What an answer says, by what is beside its `id`.
pub fn answer(said: &Json) -> Answer {
    match (said.get("reject"), said.get("failure")) {
        (Some(Json::Text(text)), _) => Answer::Reject(text.clone()),
        (_, Some(Json::Text(word))) => Answer::Failure(word.clone()),
        // What a call gave: a text as it is, and a list or a record as it is written.
        _ => Answer::Ok(match said.get("ok") {
            Some(Json::Text(text)) => Some(text.clone()),
            None | Some(Json::Null) => None,
            Some(given) => Some(given.line()),
        }),
    }
}

/// A frame a window was sent, taken into its screen.
///
/// # Errors
/// Text that is no JSON.
pub fn hears(text: &str, screen: &mut Screen) -> Result<Said, String> {
    let said = parse_json(text).map_err(|_| format!("a frame that is no JSON: {text}"))?;
    if let Some(Json::Object(fields)) = said.get("screen") {
        screen.turn(match said.get("in") {
            Some(Json::Text(of)) => Some(of.clone()),
            _ => None,
        });
        for (name, value) in fields {
            screen.set(name, value.clone());
        }
        return Ok(Said::Page);
    }
    if let Some(patch) = said.get("patch") {
        patches(patch, screen);
        return Ok(Said::Screen);
    }
    Ok(match said.get("id") {
        Some(Json::Int(id)) => Said::Answer(u64::try_from(*id).unwrap_or(0), answer(&said)),
        _ => Said::Other,
    })
}

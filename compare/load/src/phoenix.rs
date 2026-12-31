//! How a window of the port on Phoenix speaks: a channel, `page`, over the socket of Phoenix, each frame the list
//! `[join, ref, topic, event, payload]` of its second serializer. The window joins and is answered its screen; it pushes
//! a call by its name with its arguments by theirs, and is replied `ok`, or `error` with `reject` or `failure`; and it
//! is pushed `patch` when something its page shows changed. A device is the `device` the socket is opened with, and
//! the operator a socket that says the key in `operator_key`. A socket says a heartbeat twice a minute. A screen of an
//! organisation is the channel `in:<organisation>`, whose join is refused to a person who is not let in: the window
//! then joins `page`, the first screen. A window that goes to another screen leaves its channel and joins that one.
//! Every join of a socket has its own number, which each frame of its channel says: a frame of a channel the window
//! left, which may come after the window joined that topic again, says another number and is not of its page.

use crate::plain;
use crate::window::{Answer, Arg, Device, Place, Said, Screen, Speaks};
use skelpy_core::value::json::{Json, parse_json};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request;

/// The channel of the first page, and what the channel of an organisation's starts with.
const FIRST: &str = "page";
const WITHIN: &str = "in:";
/// How long a socket says nothing before it says a heartbeat: the server lets go of one silent for a minute.
const BEAT: Duration = Duration::from_secs(25);

/// What a window keeps of its channel: its topic, the number of its join, how many joins its socket made, and when
/// it last said something.
pub struct Channel {
    topic: String,
    joined: String,
    joins: u64,
    said: Instant,
}

impl Channel {
    // The join of the channel of a topic, under a number no join of this socket had.
    fn joins(&mut self, topic: String) -> Message {
        self.joins += 1;
        self.joined = format!("join-{}", self.joins);
        self.topic = topic;
        self.said = Instant::now();
        frame(Some(&self.joined), &self.joined, &self.topic, "phx_join", Json::Object(Vec::new()))
    }
}

// The channel of a screen.
fn topic_of(place: Option<Place<'_>>) -> String {
    place.and_then(|place| place.of).map_or(FIRST.to_string(), |of| format!("{WITHIN}{of}"))
}

/// What takes a window to a screen: its channel left, and that of the screen joined.
pub fn goes(channel: &mut Channel, place: Place<'_>) -> Vec<Message> {
    let leave = frame(Some(&channel.joined), "leave", &channel.topic, "phx_leave", Json::Object(Vec::new()));
    vec![leave, channel.joins(topic_of(Some(place)))]
}

fn frame(join: Option<&str>, reference: &str, topic: &str, event: &str, payload: Json) -> Message {
    let said = Json::List(vec![
        join.map_or(Json::Null, |join| Json::Text(join.into())),
        Json::Text(reference.into()),
        Json::Text(topic.into()),
        Json::Text(event.into()),
        payload,
    ]);
    Message::Text(said.line().into())
}

/// The request that opens the socket of a device, the operator's when it says the key, and the join of the page.
///
/// # Errors
/// A port or a device no request is written with.
pub fn opens(
    port: u16,
    device: &Device,
    key: Option<&str>,
    place: Option<Place<'_>>,
) -> Result<(Request, Speaks, Vec<Message>), String> {
    let key = key.map_or(String::new(), |key| format!("&operator_key={key}"));
    let address = format!("ws://127.0.0.1:{port}/socket/websocket?vsn=2.0.0&device={}{key}", device.token);
    let request = address.into_client_request().map_err(|err| err.to_string())?;
    let mut channel = Channel { topic: String::new(), joined: String::new(), joins: 0, said: Instant::now() };
    let hello = vec![channel.joins(topic_of(place))];
    Ok((request, Speaks::Phoenix(channel), hello))
}

/// The join of the first page, which a window whose page was not opened asks for, and nothing of any other window.
pub fn first(speaks: &mut Speaks) -> Option<Message> {
    let Speaks::Phoenix(channel) = speaks else { return None };
    Some(channel.joins(FIRST.to_string()))
}

/// The heartbeat of a socket that said nothing for a while, and nothing of any other window.
pub fn beat(speaks: &mut Speaks) -> Option<Message> {
    let Speaks::Phoenix(channel) = speaks else { return None };
    if channel.said.elapsed() < BEAT {
        return None;
    }
    channel.said = Instant::now();
    Some(frame(None, "beat", "phoenix", "heartbeat", Json::Object(Vec::new())))
}

/// The frame of a call.
pub fn calls(channel: &mut Channel, id: u64, name: &str, args: &[(&str, Arg)]) -> Message {
    channel.said = Instant::now();
    let payload = args.iter().map(|(name, arg)| ((*name).to_string(), plain::json_of_arg(arg))).collect();
    frame(Some(&channel.joined), &id.to_string(), &channel.topic, name, Json::Object(payload))
}

/// A frame a window was sent, taken into its screen.
///
/// # Errors
/// Text that is no frame of a channel, and a join the server refused.
pub fn hears(channel: &Channel, text: &str, screen: &mut Screen) -> Result<Said, String> {
    let said = parse_json(text).map_err(|_| format!("a frame that is no JSON: {text}"))?;
    let Json::List(parts) = &said else { return Err(format!("a frame that is no list: {text}")) };
    let [joined, reference, Json::Text(topic), Json::Text(event), payload] = parts.as_slice() else {
        return Err(format!("a frame of other parts than five: {text}"));
    };
    // What is said to every window at a topic says no join, and is of this channel as what says its own is.
    let left = matches!(joined, Json::Text(joined) if *joined != channel.joined);
    if *topic != channel.topic || left {
        return Ok(Said::Other);
    }
    match (event.as_str(), reference) {
        ("patch", _) => {
            plain::patches(payload, screen);
            Ok(Said::Screen)
        }
        ("phx_reply", Json::Text(reference)) => {
            let ok = payload.get("status") == Some(&Json::Text("ok".into()));
            let response = payload.get("response").cloned().unwrap_or(Json::Null);
            if *reference == channel.joined {
                let within = topic.strip_prefix(WITHIN);
                if !ok && within.is_some() {
                    return Ok(Said::Closed);
                }
                let (true, Json::Object(fields)) = (ok, &response) else {
                    return Err(format!("the page was not joined: {text}"));
                };
                screen.turn(within.map(str::to_string));
                for (name, value) in fields {
                    screen.set(name, value.clone());
                }
                return Ok(Said::Page);
            }
            let answer = match plain::answer(&response) {
                Answer::Ok(_) if !ok => Answer::Failure("error".into()),
                answer => answer,
            };
            Ok(reference.parse().map_or(Said::Other, |id| Said::Answer(id, answer)))
        }
        ("phx_error" | "phx_close", _) => Err(format!("the channel closed: {text}")),
        _ => Ok(Said::Other),
    }
}

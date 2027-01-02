//! What holds the session of a compiled page (`crates/skelpy-front/js/session.js`) to the client's
//! (`crates/skelpy-client`): windows of the programs of `examples/` and `projects/`, each opened on a server of its
//! own that runs here, do things drawn with a seed, and what each did and was sent is kept. Then each is done again
//! otherwise, with messages left out, said twice, cut short, and said late, and with messages made here among them
//! that a server seldom says, each of what the window holds and said then; and what the client's session wrote and
//! held after each step is written beside it. `sessions.js` does the same with the session of a compiled page, which
//! is to write the same bytes and hold the same values. And lists, maps, and sets are written with deltas of them,
//! those a server makes and ones no server does, and what each leaves the client.

use crate::edges::{self, Draw};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value as Json, json};
use skelpy_client::session::{Draws, Happened, Session};
use skelpy_core::bounds::{MESSAGE_BYTES, WINDOW_VALUE_MOST};
use skelpy_core::check::program::Program;
use skelpy_core::log::event::record;
use skelpy_core::map::Map;
use skelpy_core::value::delta::{apply_delta, entry_delta, row_delta};
use skelpy_core::value::{Rec, Value, codec, hex, key};
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, serve};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// A thing a window did, or a message it was sent.
#[derive(Clone)]
enum Step {
    Opened(String, Vec<String>, Vec<String>),
    Closed,
    Visible(bool),
    Visit(String, Vec<String>, bool),
    Receive(Vec<u8>),
    Assign(String, Value),
    Call(String, Value, Option<String>),
    Go(String, Value, Option<Value>),
    Back,
    Move(String, i64),
    Heard,
}

fn text(said: &str) -> Value {
    Value::text(said)
}

fn list(items: Vec<Value>) -> Value {
    Value::List(items.into())
}

// A record of names made here, in their order.
fn named(fields: Vec<(String, Value)>) -> Value {
    Value::Rec(Rec::sorted(fields.into_iter().map(|(name, value)| (Arc::from(name.as_str()), value)).collect()))
}

fn text_in<'v>(frame: &'v Value, name: &str) -> &'v str {
    match frame.field(name) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

// A message of a server that is made here, and a patch with what it says.
fn frame(fields: Vec<(&str, Value)>) -> Step {
    Step::Receive(codec::encode(&record(fields)).unwrap_or_default())
}

fn patch(more: Vec<(&str, Value)>) -> Step {
    let mut fields = vec![("k", text("patch"))];
    fields.extend(more);
    frame(fields)
}

fn bytes_of(value: &Value) -> String {
    hex(&codec::encode(value).unwrap_or_default())
}

// FNV-1a of bytes, 32 bits, from the sum of those before them.
// A count as the whole number of a value, and as a byte: each count here is a small one, drawn or of a list made here.
fn int(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}
fn byte(count: usize) -> u8 {
    u8::try_from(count).unwrap_or(u8::MAX)
}

const FNV: u32 = 0x811c_9dc5;
fn fnv(sum: u32, bytes: impl IntoIterator<Item = u8>) -> u32 {
    bytes.into_iter().fold(sum, |sum, byte| (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193))
}

// Bytes as they are written beside a step: each of them, or of more than so many how many there are and one number
// of them all.
const LONG: usize = 4096;
fn brief(bytes: &[u8]) -> String {
    if bytes.len() <= LONG {
        return hex(bytes);
    }
    format!("{} bytes, {:08x}", bytes.len(), fnv(FNV, bytes.iter().copied()))
}

// A value as `sessions.js` reads it: its bytes, or, of a long text of one letter and of a list of one, how long it
// is.
fn carried(value: &Value) -> Json {
    let long = |value: &Value| match value {
        Value::Text(said) if said.len() > LONG && said.bytes().all(|byte| byte == b'a') => Some(said.len()),
        _ => None,
    };
    let inside: Vec<&Value> = value.items().iter().collect();
    match (long(value), &inside[..]) {
        (Some(many), _) => json!({ "a": many }),
        (None, [one]) if long(one).is_some() => json!({ "as": long(one) }),
        _ => json!(bytes_of(value)),
    }
}

// The messages of the servers, each written once: a window done again otherwise is sent most of those it was.
#[derive(Default)]
struct Frames {
    at: HashMap<Vec<u8>, usize>,
    all: Vec<String>,
}

impl Frames {
    fn of(&mut self, bytes: &[u8]) -> usize {
        if let Some(at) = self.at.get(bytes) {
            return *at;
        }
        self.all.push(hex(bytes));
        self.at.insert(bytes.to_vec(), self.all.len() - 1);
        self.all.len() - 1
    }
}

// A step as `sessions.js` reads it.
fn written(step: &Step, frames: &mut Frames) -> Json {
    match step {
        Step::Opened(path, trail, languages) => json!(["opened", path, trail, languages]),
        Step::Closed => json!(["closed"]),
        Step::Visible(shown) => json!(["visible", shown]),
        Step::Visit(path, trail, back) => json!(["visit", path, trail, back]),
        Step::Receive(bytes) => json!(["receive", frames.of(bytes)]),
        Step::Assign(name, value) => json!(["assign", name, carried(value)]),
        Step::Call(name, args, live) => json!(["call", name, carried(args), live]),
        Step::Go(name, args, place) => json!(["go", name, bytes_of(args), place.as_ref().map(bytes_of)]),
        Step::Back => json!(["back"]),
        Step::Move(flow, next) => json!(["move", flow, next]),
        Step::Heard => json!(["heard"]),
    }
}

// What a message did, but what only a console reads.
fn said(happened: &[Happened]) -> Vec<String> {
    let one = |happened: &Happened| {
        Some(match happened {
            Happened::Changed => "Changed".to_string(),
            Happened::Snapshot => "Snapshot".to_string(),
            Happened::Reload(bytes) => format!("Reload:{}", brief(bytes)),
            Happened::Arrived { path, how } => format!("Arrived:{path}:{how}"),
            Happened::Again => "Again".to_string(),
            Happened::Language(tag) => format!("Language:{tag}"),
            Happened::Mistake(text) => format!("Mistake:{text}"),
            Happened::Focus(arg) => format!("Focus:{arg}"),
            Happened::Scroll { bottom } => format!("Scroll:{bottom}"),
            Happened::Download { name, body } => format!("Download:{name}:{body}"),
            Happened::Answered { ok, .. } => format!("Answered:{ok}"),
            Happened::Heard => "Heard".to_string(),
            Happened::Log { level: "info", .. } => return None,
            Happened::Log { level, .. } => format!("Log:{level}"),
        })
    };
    happened.iter().filter_map(one).collect()
}

// A step done by the client's session: what it gives.
fn done(session: &mut Session, step: &Step) -> Json {
    match step {
        Step::Opened(path, trail, languages) => session.opened(path, trail, languages),
        Step::Closed => return json!(session.closed()),
        Step::Visible(shown) => session.visible(*shown),
        Step::Visit(path, trail, back) => session.visit(path, trail, *back),
        Step::Receive(bytes) => return json!(said(&session.receive(bytes))),
        Step::Assign(name, value) => session.assign(name, value.clone()),
        Step::Call(name, args, live) => return json!(session.call(name, args.clone(), live.as_deref(), None)),
        Step::Go(name, args, place) => session.go(name, args.clone(), place.clone()),
        Step::Back => session.back(),
        Step::Move(flow, next) => session.move_window(flow, *next),
        Step::Heard => session.say_heard(),
    }
    Json::Null
}

// The values a window holds, as one number: each name in its order with the bytes of its value (FNV-1a, 32 bits).
fn digest(session: &Session) -> u32 {
    let mut names: Vec<&String> = session.env.keys().collect();
    names.sort_by(|a, b| skelpy_core::text::order(a, b));
    names.into_iter().fold(FNV, |sum, name| {
        let held = session.env.get(name).and_then(|value| codec::encode(value).ok()).unwrap_or_default();
        fnv(fnv(fnv(fnv(sum, name.bytes()), [0]), held), [0xff])
    })
}

// The flows a step names: the one a window moves, and those a message says the place of.
fn flows_of(step: &Step, into: &mut BTreeSet<String>) {
    match step {
        Step::Move(flow, _) => {
            into.insert(flow.clone());
        }
        Step::Receive(bytes) => {
            let Ok(frame) = codec::decode(bytes) else { return };
            for name in ["scrolls", "starts"] {
                if let Some(Value::Rec(rows)) = frame.field(name) {
                    into.extend(rows.iter().map(|(flow, _)| flow.to_string()));
                }
            }
        }
        _ => {}
    }
}

// The client's session as the one of a page of compiled screens is: it has the modules of its screens, and says so.
fn of_a_page(kept: &[u8], seed: &str) -> Session {
    let mut session = Session::new(kept, seed);
    session.draws = Draws::Modules;
    session
}

// A window done again by the client's session, from what a page before it had set: each step with what the session
// gave, wrote, and held after it. It is written as one that reads the rows of a flow after what changed of them, and
// a map or a set, as the page of a program that shows one does (`rows`, `entries`): of a window that is not, that
// is said after.
fn window(name: &str, seed: &str, kept: &[u8], steps: &[Step], effects: &[String], frames: &mut Frames) -> Json {
    let mut session = of_a_page(kept, seed);
    let mut flows = BTreeSet::new();
    let steps: Vec<Json> = steps
        .iter()
        .map(|step| {
            let gave = done(&mut session, step);
            flows_of(step, &mut flows);
            let sent: Vec<String> = session.take_sent().iter().map(|bytes| brief(bytes)).collect();
            let waits: Vec<(&String, bool)> =
                effects.iter().map(|effect| (effect, session.calls.pending(effect, &[]))).collect();
            let places: BTreeMap<&String, (i64, bool)> =
                flows.iter().map(|flow| (flow, (session.offset(flow), session.ended(flow)))).collect();
            let after = json!({
                "env": digest(&session),
                "flags": [session.offline, session.arrived, session.told.forgotten, session.calling()],
                "flows": places,
                "gave": gave,
                "language": session.language,
                "sent": sent,
                "waits": waits,
            });
            json!([written(step, frames), after])
        })
        .collect();
    // What the page before had set: its bytes, or of a long text under `made` how long it is.
    let before = match codec::decode(kept).ok().as_ref().and_then(|kept| kept.field("made")).map(carried) {
        Some(long @ Json::Object(_)) => long,
        _ => json!(hex(kept)),
    };
    json!({ "name": name, "seed": seed, "kept": before, "steps": steps, "rows": true, "entries": true })
}

type Socket = WebSocketStream<TcpStream>;

// The socket of a window opened on a server here, as a new person's or as the person of a token: the two.
async fn socket(port: u16, token: Option<&str>) -> Result<(Socket, String), String> {
    let wrong = |what: &str| format!("a window of the server on {port}: {what}");
    let mut request =
        format!("ws://127.0.0.1:{port}/live").into_client_request().map_err(|err| wrong(&err.to_string()))?;
    let headers = request.headers_mut();
    let origin = format!("http://127.0.0.1:{port}").parse().map_err(|_| wrong("its origin"))?;
    headers.insert("origin", origin);
    if let Some(token) = token {
        headers.insert("cookie", format!("skelpy={token}").parse().map_err(|_| wrong("its cookie"))?);
    }
    let stream = TcpStream::connect(("127.0.0.1", port)).await.map_err(|err| wrong(&err.to_string()))?;
    let (ws, answer) = tokio_tungstenite::client_async(request, stream).await.map_err(|err| wrong(&err.to_string()))?;
    let cookie = answer.headers().get("set-cookie").and_then(|cookie| cookie.to_str().ok());
    let given = cookie.and_then(|cookie| {
        let after = &cookie[cookie.find("skelpy=")? + "skelpy=".len()..];
        Some(after.chars().take_while(char::is_ascii_hexdigit).collect::<String>())
    });
    let token = given.or_else(|| token.map(str::to_string)).ok_or_else(|| wrong("no token"))?;
    Ok((ws, token))
}

// A window on a server: its socket, while it has one, the client's session, and what it did and was sent.
struct Window {
    ws: Option<Socket>,
    token: String,
    session: Session,
    seed: String,
    steps: Vec<Step>,
    /// The address it is at, and those it was at.
    path: String,
    paths: Vec<String>,
    /// The names its screen keeps, as the last snapshot said them.
    keeps: Vec<String>,
}

impl Window {
    // A step, done by the session and kept, and what the session wrote sent on.
    async fn does(&mut self, step: Step) {
        let gave = done(&mut self.session, &step);
        if let Step::Receive(bytes) = &step
            && let Ok(frame) = codec::decode(bytes)
        {
            if frame.field("k") == Some(&Value::text("snap")) {
                let names = frame.field("keeps").map(Value::items).into_iter().flatten();
                self.keeps = names.map(Value::show).collect();
            }
            if let Some(Value::Text(path)) = frame.field("path") {
                self.path = path.to_string();
                if !self.paths.contains(&self.path) {
                    self.paths.push(self.path.clone());
                }
            }
        }
        let again = matches!(&gave, Json::Array(said) if said.iter().any(|one| one == "Again"));
        self.steps.push(step);
        self.flush().await;
        // The program was swapped under the connection: the window says hello again.
        if again {
            Box::pin(self.does(Step::Opened(self.path.clone(), Vec::new(), vec!["en".to_string()]))).await;
        }
    }

    async fn flush(&mut self) {
        let sent = self.session.take_sent();
        let Some(ws) = &mut self.ws else { return };
        for bytes in sent {
            if ws.send(Message::Binary(bytes.into())).await.is_err() {
                self.ws = None;
                return;
            }
        }
    }

    // The next message of the server, when one comes in time.
    async fn next(&mut self, within: Duration) -> Option<Vec<u8>> {
        let ws = self.ws.as_mut()?;
        loop {
            match tokio::time::timeout(within, ws.next()).await {
                Ok(Some(Ok(Message::Binary(bytes)))) => return Some(bytes.to_vec()),
                Ok(Some(Ok(Message::Close(_)) | Err(_)) | None) => {
                    self.ws = None;
                    return None;
                }
                Ok(Some(Ok(_))) => {}
                Err(_) => return None,
            }
        }
    }
}

// How long no window is sent anything before the next thing is done: longer than the server waits for what is typed.
const QUIET: Duration = Duration::from_millis(90);

// The windows read what the server sent them, all at once, each until it is sent nothing for a while.
async fn settle(windows: &mut [Window]) {
    let each = windows.iter_mut().map(|window| async move {
        while let Some(bytes) = window.next(QUIET).await {
            window.does(Step::Receive(bytes)).await;
        }
    });
    futures_util::future::join_all(each).await;
}

// The values a window holds, each with those inside it, for what it does next to be given.
fn held(value: &Value, into: &mut Vec<Value>) {
    if into.len() >= 400 {
        return;
    }
    match value {
        Value::List(items) => items.iter().take(40).for_each(|item| held(item, into)),
        Value::Rec(rec) => rec.iter().for_each(|(_, item)| held(item, into)),
        Value::Some(inner) => held(inner, into),
        Value::None => {}
        other => into.push(other.clone()),
    }
}

// A value of a kind: one the window holds that is of the kind of one of these, or one of these.
fn drawn(draw: &mut Draw, of_kind: &[Value], seen: &[Value]) -> Value {
    let alike: Vec<&Value> = seen
        .iter()
        .filter(|held| of_kind.iter().any(|one| std::mem::discriminant(one) == std::mem::discriminant(*held)))
        .collect();
    if !alike.is_empty() && draw.below(3) > 0 {
        return alike[draw.below(alike.len())].clone();
    }
    if of_kind.is_empty() { Value::None } else { of_kind[draw.below(of_kind.len())].clone() }
}

// What a window of a program does next, drawn: a call, a value set, a move to a screen or back, through the history,
// of the rows of a flow, its tab hidden or shown, its connection lost and found, or what it heard said.
fn next_step(draw: &mut Draw, prog: &Program, window: &Window) -> Vec<Step> {
    let mut seen = Vec::new();
    window.session.env.values().for_each(|value| held(value, &mut seen));
    let given = |draw: &mut Draw, params: &[skelpy_core::syntax::ast::Param]| {
        let args = params.iter().map(|param| drawn(draw, &edges::values(prog, &param.ty, 0), &seen));
        Value::List(args.collect::<Vec<_>>().into())
    };
    let effects: Vec<_> = prog.effects().collect();
    let screens: Vec<&str> = prog.screens.keys().collect();
    match draw.below(20) {
        0..=7 if !effects.is_empty() => {
            let effect = effects[draw.below(effects.len())];
            let live = (draw.below(6) == 0).then(|| format!("input-{}", 1 + draw.below(2)));
            vec![Step::Call(effect.name.clone(), given(draw, &effect.params), live)]
        }
        8..=10 if !window.keeps.is_empty() => {
            let name = window.keeps[draw.below(window.keeps.len())].clone();
            let now = window.session.env.get(&name).cloned().unwrap_or_else(|| Value::text(""));
            let texts = [Value::text("a"), Value::text("Lanterns"), Value::text(""), Value::Bool(true), Value::Int(3)];
            vec![Step::Assign(name, drawn(draw, &[now], &[&seen[..], &texts[..]].concat()))]
        }
        11..=12 if !screens.is_empty() => {
            let name = screens[draw.below(screens.len())];
            let params = prog.screen(name).map_or(&[][..], |screen| &screen.params[..]);
            vec![Step::Go(name.to_string(), given(draw, params), None)]
        }
        13 => vec![Step::Back],
        14 if !window.paths.is_empty() => {
            let path = window.paths[draw.below(window.paths.len())].clone();
            vec![Step::Visit(path, Vec::new(), draw.below(2) == 0)]
        }
        15..=16 => {
            let lists = window.session.env.iter().filter(|(_, value)| matches!(value, Value::List(_)));
            let flows: Vec<&String> = lists.map(|(name, _)| name).collect();
            if flows.is_empty() {
                return vec![Step::Heard];
            }
            let flow = flows[draw.below(flows.len())];
            let next = window.session.offset(flow) + int(draw.below(7)) - 2;
            vec![Step::Move(flow.clone(), next)]
        }
        17 => vec![Step::Visible(false), Step::Visible(true)],
        18 => vec![Step::Closed],
        _ => vec![Step::Heard],
    }
}

// The windows of a program on a server of its own, doing so many things drawn with the seed: each with what it did
// and was sent.
async fn recorded(
    prog: Arc<Program>,
    folder: &Path,
    seed: u32,
    things: usize,
) -> Result<Vec<(String, Vec<Step>)>, String> {
    std::fs::create_dir_all(folder).map_err(|err| format!("{}: {err}", folder.display()))?;
    let log = folder.join("app.sky.log");
    let mut world = World::open(&prog, &log, Ids::Random).map_err(|err| format!("{}: {err:?}", log.display()))?;
    world.logs.echo = false;
    world.start_clock(skelpy_runtime::world::serve::wall_clock);
    let opts = Options {
        hostname: Some("127.0.0.1".into()),
        operator_token: "t".into(),
        log: Some(log),
        embedded: true,
        ..Options::default()
    };
    let server = serve(vec![world], opts, None)?;
    let port = server.port;
    std::thread::spawn(move || server.wait());

    let mut draw = Draw::new(seed);
    let mut windows: Vec<Window> = Vec::new();
    for at in 0..3 {
        // The third window is the first one's person again, as a second tab.
        let token = if at == 2 { Some(windows[0].token.clone()) } else { None };
        let (ws, token) = socket(port, token.as_deref()).await?;
        let seed = format!("w{seed:08x}{at}");
        let session = of_a_page(&[], &seed);
        let mut window = Window {
            ws: Some(ws),
            token,
            session,
            seed,
            steps: Vec::new(),
            path: "/".into(),
            paths: Vec::new(),
            keeps: Vec::new(),
        };
        window.does(Step::Opened("/".into(), Vec::new(), vec!["en".to_string()])).await;
        windows.push(window);
    }
    settle(&mut windows).await;
    for _ in 0..things {
        let at = draw.below(windows.len());
        for step in next_step(&mut draw, &prog, &windows[at]) {
            let closed = matches!(step, Step::Closed);
            windows[at].does(step).await;
            if closed {
                // The connection lost, and found again as the same person.
                windows[at].ws = None;
                let (ws, _) = socket(port, Some(&windows[at].token.clone())).await?;
                windows[at].ws = Some(ws);
                let path = windows[at].path.clone();
                windows[at].does(Step::Opened(path, Vec::new(), vec!["en".to_string()])).await;
            } else if windows[at].ws.is_none() {
                // The server closed it, as one that set what its screen does not keep: it comes again.
                windows[at].does(Step::Closed).await;
                let (ws, _) = socket(port, Some(&windows[at].token.clone())).await?;
                windows[at].ws = Some(ws);
                let path = windows[at].path.clone();
                windows[at].does(Step::Opened(path, Vec::new(), vec!["en".to_string()])).await;
            }
        }
        settle(&mut windows).await;
    }
    Ok(windows.into_iter().map(|window| (window.seed, window.steps)).collect())
}

// Where a window is and what its screen keeps, as the last screen sent whole said it.
#[derive(Clone)]
struct Place {
    screen: String,
    path: String,
    keeps: Value,
    tells: Value,
}

// The place a message says, when it is a screen sent whole.
fn place_of(bytes: &[u8]) -> Option<Place> {
    let frame = codec::decode(bytes).ok()?;
    let names = |name: &str| frame.field(name).cloned().unwrap_or_else(|| list(Vec::new()));
    (text_in(&frame, "k") == "snap").then(|| Place {
        screen: text_in(&frame, "screen").to_string(),
        path: text_in(&frame, "path").to_string(),
        keeps: names("keeps"),
        tells: names("tells"),
    })
}

// A window done again otherwise. The client's session does each step as it is written here, so that a message made
// here is of what the window holds and said: the ids of its calls, the turns of its moves, the names of its values.
// And the client's session does what the window did as it was, which is what its server would send it whole.
struct Doing<'a> {
    effects: &'a [String],
    session: Session,
    truth: Session,
    out: Vec<Step>,
    /// Where the window written here is, and where the window was as it was.
    here: Option<Place>,
    there: Option<Place>,
    /// The ids of the calls it said, how many times it moved a flow, and how many values it last said it set.
    ids: Vec<String>,
    moves: i64,
    set: i64,
    /// It asked for its screen whole, and takes no patch until that comes.
    asked: bool,
    /// The number of the last message made here that says one.
    seq: i64,
}

// How many kinds of messages `Doing::scene` makes, and which of them are the long ones.
const SCENES: usize = 29;
const LONG_SCENE: usize = 25;
// A name the screen of a window made here keeps, which the window never sets.
const APART: &str = "apart";

impl<'a> Doing<'a> {
    fn new(effects: &'a [String], kept: &[u8], seed: &str) -> Doing<'a> {
        Doing {
            effects,
            session: of_a_page(kept, seed),
            truth: of_a_page(&[], seed),
            out: Vec::new(),
            here: None,
            there: None,
            ids: Vec::new(),
            moves: 0,
            set: 0,
            asked: false,
            seq: 0,
        }
    }

    // The number of the next message made here.
    fn next(&mut self) -> Value {
        self.seq += 1;
        Value::Int(self.seq)
    }

    // A step of the window written here.
    fn does(&mut self, step: Step) {
        if let Step::Move(flow, next) = &step
            && (*next).max(0) != self.session.offset(flow)
        {
            self.moves += 1;
        }
        done(&mut self.session, &step);
        for bytes in self.session.take_sent() {
            let Ok(said) = codec::decode(&bytes) else { continue };
            if let Some(Value::Int(set)) = said.field("set") {
                self.set = *set;
            }
            match text_in(&said, "k") {
                "call" => self.ids.push(text_in(&said, "id").to_string()),
                // A hello that does not say the window has a screen drawn asks for one whole.
                "hello" if said.field("base") != Some(&Value::Bool(true)) => self.asked = true,
                _ => {}
            }
        }
        if let Step::Receive(bytes) = &step
            && let Some(place) = place_of(bytes)
        {
            self.here = Some(place);
            self.asked = false;
        }
        self.out.push(step);
    }

    // A step of the window as it was.
    fn was(&mut self, step: &Step) {
        done(&mut self.truth, step);
        self.truth.take_sent();
        if let Step::Receive(bytes) = step
            && let Some(place) = place_of(bytes)
        {
            self.there = Some(place);
        }
    }

    fn path(&self) -> String {
        let path = self.here.as_ref().map_or("", |here| here.path.as_str());
        if path.is_empty() { "/".to_string() } else { path.to_string() }
    }

    // A screen sent whole: of a place, with these values, and what more it says.
    fn screen(place: &Place, env: &Map<String, Value>, more: Vec<(&str, Value)>) -> Step {
        let env = named(env.iter().map(|(name, value)| (name.clone(), value.clone())).collect());
        let mut fields = vec![
            ("k", text("snap")),
            ("screen", text(&place.screen)),
            ("path", text(&place.path)),
            ("nav", text("")),
            ("env", env),
            ("keeps", place.keeps.clone()),
            ("tells", place.tells.clone()),
        ];
        fields.extend(more);
        frame(fields)
    }

    // The screen of the window as it was, whole: what its server sends a window that asks for it.
    fn whole(&self) -> Option<Step> {
        Some(Doing::screen(self.there.as_ref()?, &self.truth.env, Vec::new()))
    }

    // The screen the window written here is at, whole, with what it holds.
    fn shown(&self, more: Vec<(&str, Value)>) -> Option<Step> {
        Some(Doing::screen(self.here.as_ref()?, &self.session.env, more))
    }

    // The names of the values the window holds, in their order: all of them, or those of lists.
    fn held(&self, lists: bool) -> Vec<String> {
        let held = self.session.env.iter().filter(|(_, value)| !lists || matches!(value, Value::List(_)));
        let mut names: Vec<String> = held.map(|(name, _)| name.clone()).collect();
        names.sort();
        names
    }

    // A name for a value: one the window's screen keeps, one the window holds, or one it does not.
    fn name(&self, draw: &mut Draw) -> String {
        let keeps = self.here.iter().flat_map(|here| here.keeps.items().iter().map(Value::show));
        let keeps: Vec<String> = keeps.filter(|name| name != APART).collect();
        let held = self.held(false);
        match draw.below(5) {
            0..=2 if !keeps.is_empty() => keeps[draw.below(keeps.len())].clone(),
            3 if !held.is_empty() => held[draw.below(held.len())].clone(),
            _ => "made".to_string(),
        }
    }

    // A thing the window does, drawn: a call, a value set, a move to a screen, back, or through the history, of the
    // rows of a flow, its tab hidden or shown, its connection lost or found, or what it heard said.
    fn act(&self, draw: &mut Draw) -> Step {
        let value = [text("a"), text(""), Value::Int(3), Value::Bool(true), list(Vec::new()), Value::None];
        let value = value[draw.below(value.len())].clone();
        match draw.below(17) {
            0..=3 => {
                let effect = match (self.effects.len(), draw.below(12)) {
                    (0, _) | (_, 0) => String::new(),
                    (many, _) => self.effects[draw.below(many)].clone(),
                };
                let live = (draw.below(3) == 0).then(|| format!("input-{}", 1 + draw.below(2)));
                Step::Call(effect, list(vec![value]), live)
            }
            4..=6 => Step::Assign(self.name(draw), value),
            7 => {
                let within = (draw.below(3) == 0).then(|| text("aside"));
                Step::Go(["Start", "Other"][draw.below(2)].to_string(), list(vec![value]), within)
            }
            8 => Step::Back,
            9 => Step::Visit(["/", "/other"][draw.below(2)].to_string(), vec!["/".to_string()], draw.below(2) == 0),
            10 | 11 => {
                let lists = self.held(true);
                let flow = match lists.len() {
                    many if many > 0 && draw.below(3) > 0 => lists[draw.below(many)].clone(),
                    _ => "made=f".to_string(),
                };
                let next = self.session.offset(&flow) + int(draw.below(6)) - 2;
                Step::Move(flow, next)
            }
            12 => Step::Visible(draw.below(2) == 0),
            13 => Step::Closed,
            14 => Step::Opened(self.path(), Vec::new(), vec!["en".to_string()]),
            // At no address, which a hello says too.
            15 => Step::Opened(String::new(), Vec::new(), vec!["en".to_string()]),
            _ => Step::Heard,
        }
    }

    // Messages made here, of one kind of the `SCENES` there are: those a server seldom says, or says of what these
    // windows seldom do, among the things a window does that they answer.
    fn scene(&mut self, which: usize, draw: &mut Draw) {
        // A window that waits for its screen whole takes no patch: mostly it is sent it first.
        if self.asked
            && draw.below(6) > 0
            && let Some(whole) = self.whole()
        {
            self.does(whole);
        }
        match which {
            0..=6 => self.told(which, draw),
            7..=10 => self.answered(which, draw),
            11 => self.heard_many(draw),
            12 => self.not_held(draw),
            13 | 14 => self.set_and_told(draw),
            15 | 16 => self.elsewhere(draw),
            17 | 18 => self.rows_drawn(draw),
            19 | 20 => self.flow_moved(draw),
            21 => {
                // The language of the window and its texts, with a patch or with its screen whole.
                let tag = ["it", "en", ""][draw.below(3)];
                let texts = named(vec![("t.made".to_string(), text(["Ciao", "Hello"][draw.below(2)]))]);
                let more = vec![("language", text(tag)), ("texts", texts)];
                let whole = if draw.below(3) == 0 { self.shown(more.clone()) } else { None };
                self.does(whole.unwrap_or_else(|| patch(more)));
            }
            22 => {
                // The effects whose messages this person sent are not all delivered, and then they are.
                let effect = match self.effects.len() {
                    0 => "made".to_string(),
                    many => self.effects[draw.below(many)].clone(),
                };
                self.does(patch(vec![("open", list(vec![text(&effect), Value::Int(3)]))]));
                // A frame that says nothing of them says that none is open.
                if draw.below(2) == 0 {
                    self.does(patch(Vec::new()));
                }
            }
            23 => {
                // The window's person was forgotten, and is not in a frame that says nothing of it.
                let more = vec![("slow", Value::Bool(true)), ("bytes", Value::Int(120))];
                self.does(patch([vec![("forgotten", Value::Bool(true))], more.clone()].concat()));
                if draw.below(2) == 0 {
                    self.does(patch(more));
                }
            }
            24 => self.presence(draw),
            LONG_SCENE => self.long(draw),
            26 => self.tables_changed(draw),
            27 => self.rows_changed(draw),
            _ => self.whole_unasked(draw),
        }
    }

    // What a server says that is of no value of the window: that the page is of another version, that the program
    // was swapped, a mistake of the program, that a call changes nothing, and what an effect tells the window.
    fn told(&mut self, which: usize, draw: &mut Draw) {
        match which {
            0 => self.does(frame(vec![("k", text("reload"))])),
            1 => {
                self.does(frame(vec![("k", text("again"))]));
                // The program was swapped under the connection: the window says hello again.
                if draw.below(3) > 0 {
                    self.does(Step::Opened(self.path(), Vec::new(), vec!["en".to_string()]));
                }
            }
            2 => {
                let said = ["line 3: a name that is none", ""][draw.below(2)];
                self.does(frame(vec![("k", text("mistake")), ("said", text(said))]));
                // And a message that is no record, one of no kind, and one cut short, which does not read.
                if draw.below(3) == 0 {
                    self.does(Step::Receive(codec::encode(&Value::Int(3)).unwrap_or_default()));
                    self.does(frame(vec![("k", text("made"))]));
                    let Step::Receive(bytes) = frame(vec![("k", text("stays"))]) else { return };
                    self.does(Step::Receive(bytes[..bytes.len() / 2].to_vec()));
                }
            }
            3 => self.does(frame(vec![("k", text("stays"))])),
            4 => self.does(frame(vec![("k", text("tell")), ("op", text("focus")), ("arg", text("q"))])),
            5 => {
                let arg = ["bottom", "top"][draw.below(2)];
                self.does(frame(vec![("k", text("tell")), ("op", text("scroll")), ("arg", text(arg))]));
            }
            _ => {
                // A file, with its name, with an empty one, and with none.
                let mut fields = vec![("k", text("tell")), ("op", text("download"))];
                fields.push(("args", list(vec![text("a,b\n1,2\n")])));
                match draw.below(3) {
                    0 => fields.push(("arg", text("rows.csv"))),
                    1 => fields.push(("arg", text(""))),
                    _ => {}
                }
                self.does(frame(fields));
            }
        }
    }

    // The answer of a call the window made, of one it did not, or of none.
    fn answered(&mut self, answer: usize, draw: &mut Draw) {
        let id = match draw.below(8) {
            0 => "none".to_string(),
            1 => String::new(),
            _ if self.ids.is_empty() => "none".to_string(),
            _ => self.ids[draw.below(self.ids.len())].clone(),
        };
        let mut fields = vec![("k", text(if answer == 7 { "ok" } else { "fail" })), ("id", text(&id))];
        match answer {
            8 => fields.push(("failure", text("busy"))),
            9 => fields.push(("reject", text("No more of these."))),
            10 => fields.push(("err", Value::Tag("Full".into()))),
            _ => {}
        }
        self.does(frame(fields));
    }

    // Its screen whole, which the window did not ask for: as it was; as the window holds it, with nothing said of the
    // names the screen keeps, which stay as the window holds them; or with a value the program set while the window
    // was not told, which a page loaded next is given.
    fn whole_unasked(&mut self, draw: &mut Draw) {
        let whole = match draw.below(3) {
            0 => self.whole(),
            1 => self.unsaid(),
            _ => self.here.as_ref().map(|here| {
                let mut env = self.session.env.clone();
                env.insert(APART.to_string(), Value::Int(int(self.out.len())));
                Doing::screen(here, &env, Vec::new())
            }),
        };
        if let Some(whole) = whole {
            self.does(whole);
            self.does(frame(vec![("k", text("reload"))]));
        }
    }

    // The screen the window is at, whole, with what it holds but the values its screen keeps.
    fn unsaid(&self) -> Option<Step> {
        let here = self.here.as_ref()?;
        let keeps: Vec<String> = here.keeps.items().iter().map(Value::show).collect();
        let mut env = self.session.env.clone();
        env.retain(|name, _| !keeps.contains(name));
        Some(Doing::screen(here, &env, Vec::new()))
    }

    // The answer of a call: that it was done, or one of the ways it was not.
    fn answer(&mut self, id: &str, draw: &mut Draw) {
        let mut fields = vec![("k", text("fail")), ("id", text(id))];
        match draw.below(5) {
            0 => fields.push(("failure", text("busy"))),
            1 => fields.push(("reject", text("No more of these."))),
            2 => fields.push(("err", Value::Tag("Full".into()))),
            _ => fields[0] = ("k", text("ok")),
        }
        self.does(frame(fields));
    }

    // More answers than a window says it heard at once, said when a moment passed, and again to a new connection.
    fn heard_many(&mut self, draw: &mut Draw) {
        let many = 58 + draw.below(20);
        for nth in 0..many {
            self.does(frame(vec![("k", text("ok")), ("id", text(&format!("made-{nth}")))]));
        }
        let again = Step::Opened(self.path(), Vec::new(), vec!["en".to_string()]);
        match draw.below(3) {
            0 => self.does(Step::Heard),
            1 => {
                self.does(Step::Heard);
                self.does(Step::Closed);
                self.does(again);
            }
            _ => {
                // With no connection, what the window says carries none of them.
                self.does(Step::Closed);
                self.does(Step::Assign("made".to_string(), Value::Int(int(self.out.len()))));
                self.does(again);
            }
        }
    }

    // A patch of another screen, or one that is not of what the window holds: it asks for its screen whole, and
    // takes no patch that comes before that.
    fn not_held(&mut self, draw: &mut Draw) {
        let gone = record(vec![("k", text("delta")), ("drop", list(vec![Value::Int(-77)]))]);
        let lists = self.held(true);
        let name = if lists.is_empty() { "rows".to_string() } else { lists[draw.below(lists.len())].clone() };
        let screen = if draw.below(2) == 0 { "Nowhere" } else { "" };
        self.does(patch(vec![
            ("screen", text(screen)),
            ("changed", named(vec![(name, gone)])),
            ("set", Value::Int(2)),
        ]));
        if draw.below(2) == 0 {
            self.does(patch(vec![("changed", named(vec![("made".to_string(), Value::Int(1))]))]));
        }
        // The connection is lost before its screen comes whole: its next hello says that it holds none.
        if self.moves % 2 == 0 {
            self.does(Step::Closed);
            self.does(Step::Opened(self.path(), Vec::new(), vec!["en".to_string()]));
        }
    }

    // A value the window set, and what a server says of it before and after it answers that: what it says before is
    // older and is not taken, of the value or of the presence the window holds.
    fn set_and_told(&mut self, draw: &mut Draw) {
        let name = self.name(draw);
        let theirs = [Value::Int(7), text("theirs"), Value::Bool(true)][draw.below(3)].clone();
        self.does(Step::Assign(name.clone(), text("set here")));
        let told = || named(vec![(name.clone(), theirs.clone())]);
        match draw.below(3) {
            0 => self.does(patch(vec![("changed", told())])),
            1 => self.does(patch(vec![("own", told())])),
            _ => self.does(patch(vec![("changed", told()), ("own", told())])),
        }
        // The window sets what the server said: it says so unless that is what it holds.
        if draw.below(2) == 0 {
            self.does(Step::Assign(name.clone(), theirs.clone()));
        }
        // The server answers the sets up to one, and what it says with that is newer than those.
        let set = [self.set - 1, self.set, self.set + 1, 0, 1000][draw.below(5)];
        let newer = named(vec![(name.clone(), Value::Int(8))]);
        let seq = self.next();
        self.does(patch(vec![("changed", newer), ("set", Value::Int(set)), ("seq", seq)]));
        if draw.below(2) == 0 {
            self.does(Step::Assign(name, Value::Int(8)));
        }
    }

    // The window comes to another place, where its values start again and what it set before is not its own. Then it
    // is back where it was.
    fn elsewhere(&mut self, draw: &mut Draw) {
        let name = self.name(draw);
        self.does(Step::Assign(name.clone(), text("set before it left")));
        // A move the server has not answered is of the place before.
        let moved = draw.below(2) == 0;
        if moved {
            self.does(Step::Move("made=f".to_string(), 2 + int(draw.below(3))));
        }
        // The screen there keeps the names this one holds, and says the value of none of them.
        let mut keeps: Vec<Value> = self.held(false).iter().map(|held| text(held)).collect();
        keeps.push(text("made"));
        let path = ["/made", ""][draw.below(2)];
        let nav = ["push", "back", "restore", ""][draw.below(4)];
        let seq = self.next();
        self.does(frame(vec![
            ("k", text("snap")),
            ("screen", text("Made")),
            ("path", text(path)),
            ("nav", text(nav)),
            ("env", named(vec![("made there".to_string(), Value::Int(1))])),
            ("keeps", list(keeps)),
            ("tells", list(vec![text(&name)])),
            ("drawn", text(["d-made", ""][draw.below(2)])),
            ("page", text(["p-made", ""][draw.below(2)])),
            ("seq", seq),
        ]));
        let there = named(vec![(name.clone(), Value::Int(9))]);
        self.does(patch(vec![("screen", text("Made")), ("changed", there)]));
        if draw.below(2) == 0 {
            self.does(Step::Assign(name, text("set there")));
        }
        if moved && draw.below(2) == 0 {
            self.does(Step::Closed);
            self.does(Step::Opened(self.path(), Vec::new(), vec!["en".to_string()]));
        }
        if let Some(whole) = self.whole() {
            self.does(whole);
        }
    }

    // A map or a set of the state: said whole, and then by what changed of it, which a window reads with what the
    // page of a program that shows one gives its session.
    fn tables_changed(&mut self, draw: &mut Draw) {
        let keys = |from: usize| (from..from + 3).filter_map(|at| key::Key::of(Value::Int(int(at))));
        let map = |from: usize| Value::Map(key::map_of(keys(from).map(|key| (key, text("held"))).collect()));
        let set = |from: usize| Value::Set(key::set_of(keys(from).collect()));
        let moved = 1 + draw.below(2);
        let (name, before, after) =
            if draw.below(2) == 0 { ("made map", map(0), map(moved)) } else { ("made set", set(0), set(moved)) };
        self.does(patch(vec![("changed", named(vec![(name.to_string(), before.clone())]))]));
        if let Some(delta) = entry_delta(&before, &after) {
            self.does(patch(vec![("changed", named(vec![(name.to_string(), delta)]))]));
        }
    }

    // The rows of a flow: said whole, and then by what changed of them, a row that came, one that went, or one said
    // again, which a window reads with what the page of a program that shows rows gives its session.
    fn rows_changed(&mut self, draw: &mut Draw) {
        let row = |at: usize, said: &str| record(vec![("id", Value::Int(int(at))), ("said", text(said))]);
        let held = |from: usize, to: usize| list((from..to).map(|at| row(at, "held")).collect());
        let before = held(0, 4);
        let after = match draw.below(3) {
            0 => held(0, 5),
            1 => held(1, 4),
            _ => list((0..4).map(|at| row(at, if at == 2 { "said again" } else { "held" })).collect()),
        };
        let delta = row_delta(Some(&before), &after);
        self.does(patch(vec![("changed", named(vec![("made rows".to_string(), before)]))]));
        self.does(patch(vec![("changed", named(vec![("made rows".to_string(), delta)]))]));
    }

    // The rows of draws: said, said whole so that the others are drawn no more, and drawn no more one by one.
    fn rows_drawn(&mut self, draw: &mut Draw) {
        let row = |at: usize| record(vec![("id", Value::Int(int(at))), ("said", text("row"))]);
        let rows = |many: usize| list((0..many).map(row).collect());
        let of = |name: &str, value: Value| (name.to_string(), value);
        let first = named(vec![
            of("made", rows(1)),
            of("made=a", rows(2)),
            of("made=b", rows(3)),
            of("made2=a", rows(1)),
            of("=loose", rows(1)),
        ]);
        let starts = named(vec![of("made=a", Value::Int(4)), of("made2=a", Value::Int(1))]);
        let scrolls = named(vec![of("made=b", Value::Int(2))]);
        self.does(patch(vec![("changed", first), ("starts", starts), ("scrolls", scrolls.clone())]));
        // The person moves the window of rows that are then drawn no more.
        if draw.below(2) == 0 {
            let flow = ["made=a", "made=b", "made2=a"][draw.below(3)];
            self.does(Step::Move(flow.to_string(), 3 + int(draw.below(3))));
        }
        let whole = match draw.below(3) {
            0 => list(vec![text("made")]),
            1 => list(vec![text(""), Value::Int(1)]),
            _ => list(vec![text("made"), text("made2")]),
        };
        let said = if draw.below(2) == 0 { vec![of("made=b", rows(1))] } else { Vec::new() };
        let scrolls = if draw.below(2) == 0 { scrolls } else { named(Vec::new()) };
        self.does(patch(vec![("whole", whole), ("changed", named(said)), ("scrolls", scrolls)]));
        let gone = named(vec![of("made=b", Value::None), of("made2=a", Value::None), of("made", Value::None)]);
        self.does(patch(vec![("changed", gone)]));
    }

    // The window of a flow: where a server says it starts, where the person moves it, and what the server answers
    // that move, by its turn.
    fn flow_moved(&mut self, draw: &mut Draw) {
        let lists = self.held(true);
        let flow = match lists.len() {
            many if many > 0 && draw.below(3) > 0 => lists[draw.below(many)].clone(),
            _ => "made=f".to_string(),
        };
        let at = |place: i64| named(vec![(flow.clone(), Value::Int(place))]);
        if draw.below(8) == 0 {
            // A place that is no number is none.
            let nowhere = || named(vec![(flow.clone(), text("nowhere"))]);
            self.does(patch(vec![("starts", nowhere()), ("scrolls", nowhere())]));
        }
        if draw.below(2) == 0 {
            self.does(patch(vec![("starts", at(int(draw.below(6))))]));
            // A patch that says nothing of it: it starts where it did.
            self.does(patch(vec![("starts", named(Vec::new()))]));
        }
        let next = self.session.offset(&flow) + int(draw.below(5)) - 1;
        self.does(Step::Move(flow.clone(), next));
        let turn = Value::Int(self.moves);
        // Where the server put it: before where it was asked to be, there, or after.
        let put = next.max(0) + int(draw.below(3)) - 1;
        match draw.below(5) {
            0 => self.does(patch(vec![("turn", turn), ("scrolls", at(put))])),
            1 => self.does(patch(vec![("turn", turn), ("starts", at(put))])),
            2 => self.does(patch(vec![("turn", turn)])),
            3 => self.does(patch(vec![("turn", Value::Int(self.moves + 1)), ("scrolls", at(put))])),
            _ => self.does(patch(vec![("scrolls", at(put))])),
        }
        // Rows of it come, with where it is or with nothing of that.
        if draw.below(2) == 0 {
            let rows = named(vec![(flow.clone(), list(vec![text("a row")]))]);
            let seq = self.next();
            let place = if draw.below(2) == 0 { at(put) } else { named(Vec::new()) };
            self.does(patch(vec![("changed", rows), ("scrolls", place), ("seq", seq)]));
        }
        // Then it says nothing of where the flow is.
        if draw.below(2) == 0 {
            self.does(patch(vec![("scrolls", named(Vec::new()))]));
        }
        // And the person moves it once more, to where the server then puts it: that is not the end of its rows.
        let there = self.session.offset(&flow).max(0) + 1;
        self.does(Step::Move(flow.clone(), there));
        self.does(patch(vec![("turn", Value::Int(self.moves)), ("scrolls", at(there))]));
    }

    // The screen whole says what this window holds of a presence: setting that is nothing new, until the server says
    // another value of the name.
    fn presence(&mut self, draw: &mut Draw) {
        let name = self.name(draw);
        let own = named(vec![(name.clone(), Value::Bool(false))]);
        // By its screen whole, or by a patch that answers all it set.
        let whole = if draw.below(2) == 0 { self.shown(vec![("own", own.clone())]) } else { None };
        let set = ("set", Value::Int(1000));
        self.does(whole.unwrap_or_else(|| patch(vec![("own", own), set])));
        self.does(Step::Assign(name.clone(), Value::Bool(false)));
        match draw.below(4) {
            0 => {
                self.does(patch(vec![("changed", named(vec![(name.clone(), Value::Bool(true))]))]));
                self.does(Step::Assign(name, Value::Bool(false)));
            }
            2 => {
                // A screen whole that says nothing of what the window holds leaves it holding none: the name reads
                // as the screen says, so setting it is said.
                let whole = self.here.as_ref().map(|here| {
                    let mut env = self.session.env.clone();
                    env.insert(name.clone(), Value::Bool(true));
                    Doing::screen(here, &env, Vec::new())
                });
                if let Some(whole) = whole {
                    self.does(whole);
                    self.does(Step::Assign(name, Value::Bool(false)));
                }
            }
            1 => {
                // What the window sets is what it holds of it from then on.
                self.does(Step::Assign(name.clone(), Value::Bool(true)));
                self.does(Step::Assign(name, Value::Bool(true)));
            }
            _ => {}
        }
    }

    // A call whose message is more than a server reads, which does not go, and ones that are not; and values set
    // that are together more than a window says it had set.
    fn long(&mut self, draw: &mut Draw) {
        let long = |many: usize| text(&"a".repeat(many));
        for many in [MESSAGE_BYTES, MESSAGE_BYTES - 4096, MESSAGE_BYTES - 40 - draw.below(120)] {
            let made = self.ids.len();
            self.does(Step::Call("made".to_string(), list(vec![long(many)]), None));
            // One that went is answered, so it is not sent again.
            if let Some(id) = self.ids.get(made).cloned() {
                self.does(frame(vec![("k", text("ok")), ("id", text(&id))]));
            }
        }
        for name in ["made", "made too", "made last"] {
            self.does(Step::Assign(name.to_string(), long(600_000 + draw.below(9))));
        }
        self.does(frame(vec![("k", text("reload"))]));
        for name in ["made", "made too", "made last"] {
            self.does(Step::Assign(name.to_string(), Value::Int(0)));
        }
    }
}

// What a window did and was sent, done again otherwise: messages left out, said twice, cut short, and said late, its
// connection lost and found, its tab hidden, and among them the messages of `Doing::scene`. It may start with what a
// page loaded before it had set.
fn otherwise(draw: &mut Draw, seed: &str, kept: &[u8], steps: &[Step], effects: &[String]) -> Vec<Step> {
    let mut doing = Doing::new(effects, kept, seed);
    // What the page before had set, set again before the screen is there.
    if !kept.is_empty() && draw.below(3) > 0 {
        doing.does(Step::Assign("made".to_string(), Value::Int(8)));
    }
    let mut late: Option<Step> = None;
    for step in steps {
        doing.was(step);
        let received = matches!(step, Step::Receive(_));
        match draw.below(40) {
            0..=2 if received => continue,
            3 if received => doing.does(step.clone()),
            4 => {
                doing.does(Step::Closed);
                let languages = vec!["it".to_string(), "en".to_string()];
                doing.does(Step::Opened("/".into(), vec!["/before".to_string()], languages));
            }
            5 => doing.does(Step::Visible(draw.below(2) == 0)),
            6..=8 => {
                // The long ones seldom.
                let which = match draw.below(SCENES) {
                    LONG_SCENE if draw.below(6) > 0 => SCENES - 1,
                    which => which,
                };
                doing.scene(which, draw);
            }
            9 if received => {
                // A message cut short, which does not read.
                let Step::Receive(bytes) = step else { continue };
                doing.does(Step::Receive(bytes[..bytes.len() / 2].to_vec()));
                continue;
            }
            10 => doing.does(Step::Heard),
            _ => {}
        }
        // A message said after the one that follows it.
        match late.take() {
            Some(before) => {
                doing.does(step.clone());
                doing.does(before);
            }
            None if draw.below(25) == 0 => late = Some(step.clone()),
            None => doing.does(step.clone()),
        }
        // A window that asked for its screen whole is sent it, soon.
        if doing.asked
            && draw.below(3) > 0
            && let Some(whole) = doing.whole()
        {
            doing.does(whole);
        }
    }
    if let Some(last) = late {
        doing.does(last);
    }
    doing.out
}

// A window of no server: it does things drawn with the seed, and each kind of message of `Doing::scene` is said to
// it, so many times over. What it holds a session to is the same each time it is made, whatever the servers of the
// other windows answer them. It may start with what a page loaded before it had set, and set that again before its
// screen is there.
fn made(draw: &mut Draw, seed: &str, kept: &[u8], set: bool, times: usize) -> Vec<Step> {
    let effects = ["add".to_string(), "clear".to_string()];
    let mut doing = Doing::new(&effects, kept, seed);
    // What the page before had set, set again before the screen is there: to a long text where that was one.
    if set {
        let again = if kept.len() > LONG { text(&"a".repeat(kept.len())) } else { Value::Int(8) };
        doing.does(Step::Assign("made".to_string(), again));
    }
    let row = |id: i64| record(vec![("id", Value::Int(id)), ("said", text("a row"))]);
    // The screen starts with what the page before had set, as its server was given that.
    let before = codec::decode(kept).ok().and_then(|kept| kept.field("made").cloned());
    let env = record(vec![
        ("q", text("")),
        ("count", Value::Int(1)),
        ("here", Value::Bool(false)),
        ("rows", list((0..5).map(row).collect())),
        ("made", before.unwrap_or(Value::Int(0))),
        (APART, Value::Int(0)),
    ]);
    let first = [
        Step::Opened("/".into(), Vec::new(), vec!["en".to_string()]),
        frame(vec![
            ("k", text("snap")),
            ("screen", text("Start")),
            ("path", text("/")),
            ("nav", text("")),
            ("env", env),
            ("keeps", list(vec![text("q"), text("here"), text("note"), text("made"), text(APART)])),
            ("tells", list(vec![text("q"), text("here")])),
            ("drawn", text("d-start")),
            ("page", text("p-start")),
            ("seq", Value::Int(1)),
        ]),
    ];
    for step in first {
        doing.was(&step);
        doing.does(step);
    }
    doing.seq = 1;
    for _ in 0..times {
        for which in 0..SCENES {
            // What a window does, between the messages.
            for _ in 0..draw.below(3) {
                let step = doing.act(draw);
                let calls = doing.ids.len();
                doing.was(&step);
                doing.does(step);
                // A call that went is mostly answered before the next thing: one typed into an input less often,
                // so that the next typed there overtakes it.
                let typed = matches!(doing.out.last(), Some(Step::Call(_, _, Some(_))));
                if let Some(id) = doing.ids.get(calls).cloned()
                    && draw.below(4) > if typed { 2 } else { 0 }
                {
                    doing.answer(&id, draw);
                }
            }
            doing.scene(which, draw);
            if doing.asked
                && draw.below(3) > 0
                && let Some(whole) = doing.whole()
            {
                doing.does(whole);
            }
        }
    }
    doing.out
}

// What a page loaded before had set of the names the first screen of a window keeps, as the page loaded next is
// given it.
fn kept_before(steps: &[Step]) -> Vec<u8> {
    let first = steps.iter().find_map(|step| match step {
        Step::Receive(bytes) => place_of(bytes),
        _ => None,
    });
    let mut names: Vec<String> = first.iter().flat_map(|place| place.keeps.items().iter().map(Value::show)).collect();
    if !names.iter().any(|name| name == "made") {
        names.push("made".to_string());
    }
    let kept = named(names.into_iter().map(|name| (name, text("kept before"))).collect());
    codec::encode(&kept).unwrap_or_default()
}

// A row of a list, by its id.
fn row_of(id: Value, said: &str) -> Value {
    record(vec![("id", id), ("said", text(said))])
}

// The id of a row. A text and a number that read alike are two keys.
fn row_id(draw: &mut Draw) -> Value {
    match draw.below(6) {
        0 => Value::Int(int(draw.below(9))),
        1 => text(["a", "b", "é", "\u{10000}", "\u{e000}", "", "3", "7"][draw.below(8)]),
        2 => Value::Id([byte(draw.below(4)); 16]),
        3 => Value::None,
        4 => Value::Bool(draw.below(2) == 0),
        _ => Value::Tuple(vec![Value::Int(int(draw.below(3))), text(["x", "y"][draw.below(2)])].into()),
    }
}

// A few rows, some of them no row.
fn few_rows(draw: &mut Draw) -> Value {
    let many = draw.below(9);
    let made = (0..many).map(|_| {
        if draw.below(7) == 0 {
            text(["loose", "row"][draw.below(2)])
        } else {
            row_of(row_id(draw), ["one", "two", "three"][draw.below(3)])
        }
    });
    Value::List(made.collect::<Vec<_>>().into())
}

// A key of a map or of a set, of one kind of value.
fn entry_key(draw: &mut Draw, kind: usize) -> Value {
    match kind {
        0 => Value::Int(int(draw.below(12)) - 4),
        1 => text(["a", "B", "é", "\u{10000}", "\u{e000}", "", "ab"][draw.below(7)]),
        2 => Value::Id([byte(draw.below(5)); 16]),
        3 => Value::Bool(draw.below(2) == 0),
        4 => Value::Tag(["Low", "High", "Mid"][draw.below(3)].into()),
        5 => {
            // Mostly of two values, and of one or of three.
            let mut parts = vec![Value::Int(int(draw.below(3))), text(["x", "y", ""][draw.below(3)])];
            match draw.below(6) {
                0 => parts.truncate(1),
                1 => parts.push(Value::Bool(true)),
                _ => {}
            }
            Value::Tuple(parts.into())
        }
        6 => Value::Time(int(draw.below(5)) * 1000 - 2000),
        7 => Value::Duration(int(draw.below(5)) - 2),
        _ => Value::Money {
            amount: int(draw.below(7)) - 3,
            currency: skelpy_core::value::Currency::of(["EUR", "USD"][draw.below(2)]).expect("a currency"),
        },
    }
}

// A map or a set of a few keys of one kind.
fn entries(draw: &mut Draw, kind: usize, map: bool) -> Value {
    let many = draw.below(8);
    if map {
        let made =
            (0..many).filter_map(|_| Some((key::Key::of(entry_key(draw, kind))?, Value::Int(int(draw.below(3))))));
        Value::Map(key::map_of(made.collect()))
    } else {
        let made = (0..many).filter_map(|_| key::Key::of(entry_key(draw, kind)));
        Value::Set(key::set_of(made.collect()))
    }
}

// So many rows that a delta of a few of them is taken row by row, most with an id of their own.
fn many_rows(draw: &mut Draw) -> Vec<Value> {
    let made = (0..16 + draw.below(40)).map(|at| {
        let id = if draw.below(12) == 0 { draw.below(8) } else { at };
        row_of(Value::Int(int(id)), "held")
    });
    made.collect()
}

// A few of them changed: one gone, one said again, two in the place of each other, one more.
fn changed(draw: &mut Draw, rows: &[Value]) -> Vec<Value> {
    let mut rows = rows.to_vec();
    for _ in 0..=draw.below(2) {
        let at = draw.below(rows.len());
        match draw.below(4) {
            0 => drop(rows.remove(at)),
            1 => rows[at] = row_of(rows[at].field("id").cloned().unwrap_or(Value::None), "said again"),
            2 => {
                let other = draw.below(rows.len());
                rows.swap(at, other);
            }
            _ => rows.push(row_of(Value::Int(100 + int(draw.below(9))), "one more")),
        }
    }
    rows
}

// A delta made here, of rows: what each of its fields may say, of keys that are held and of keys that are not.
fn bent(draw: &mut Draw, held: &Value) -> Value {
    let keys: Vec<Value> = held
        .items()
        .iter()
        .map(|row| match row.field("id") {
            Some(id) if *id != Value::None => id.clone(),
            _ => row.clone(),
        })
        .collect();
    let key = |draw: &mut Draw| {
        if keys.is_empty() || draw.below(4) == 0 { row_id(draw) } else { keys[draw.below(keys.len())].clone() }
    };
    let mut fields = vec![("k", text("delta"))];
    if draw.below(3) == 0 {
        fields.push(("drop", list((0..draw.below(3)).map(|_| key(draw)).collect())));
    }
    if draw.below(3) == 0 {
        fields.push(("upsert", list((0..draw.below(3)).map(|_| row_of(key(draw), "new")).collect())));
    }
    match draw.below(4) {
        0 | 1 => {
            let places = draw.below(4);
            let place: Vec<Value> = (0..places).map(|_| key(draw)).collect();
            let mut at: Vec<Value> = (0..places).map(|_| Value::Int(int(draw.below(keys.len() + 3)) - 1)).collect();
            // One place too few, and a place that is no number.
            match draw.below(8) {
                0 => drop(at.pop()),
                1 if places > 0 => at[0] = text("first"),
                _ => {}
            }
            fields.push(("place", list(place)));
            fields.push(("at", list(at)));
        }
        2 => fields.push(("order", list((0..draw.below(keys.len() + 2)).map(|_| key(draw)).collect()))),
        _ => {}
    }
    record(fields)
}

// So many rows, each of a key of its own, that a delta of a few of them is taken row by row: the keys of a list are
// numbers, texts, ids, or pairs.
fn long_rows(draw: &mut Draw) -> Vec<Value> {
    let kind = draw.below(4);
    let made = (0..32 + draw.below(40)).map(|at| {
        let id = match kind {
            0 => Value::Int(int(at)),
            1 => text(&format!("row {at}")),
            2 => Value::Id([byte(at); 16]),
            _ => Value::Tuple(vec![Value::Int(int(at)), text("x")].into()),
        };
        row_of(id, "held")
    });
    made.collect()
}

// A delta of a few rows of a long list, made here: a key dropped twice, a row dropped and sent, a row sent twice,
// rows placed from the last place to the first, a row placed twice, two rows at one place, a place at the end of
// the rows, past it, and before the first, and a row that comes and is placed.
fn few_bent(draw: &mut Draw, held: &Value) -> Value {
    let rows: Vec<&Value> = held.items().iter().collect();
    let key = |draw: &mut Draw| match rows.get(draw.below(rows.len().max(1))) {
        Some(row) => row.field("id").filter(|id| **id != Value::None).unwrap_or(row).clone(),
        None => Value::None,
    };
    let (one, other) = (key(draw), key(draw));
    let last = int(rows.len()) - 1;
    let placed = |keys: Vec<Value>, at: Vec<i64>| {
        vec![("place", list(keys)), ("at", list(at.into_iter().map(Value::Int).collect()))]
    };
    let mut fields = vec![("k", text("delta"))];
    fields.extend(match draw.below(9) {
        0 => vec![("drop", list(vec![one.clone(), one]))],
        1 => vec![("drop", list(vec![one.clone()])), ("upsert", list(vec![row_of(one, "back")]))],
        2 => vec![("upsert", list(vec![row_of(one.clone(), "first"), row_of(one, "second")]))],
        3 => placed(vec![one, other], vec![last, 0]),
        4 => placed(vec![one.clone(), one], vec![1, 2]),
        5 => placed(vec![one, other], vec![2, 2]),
        6 => placed(vec![one], vec![[last, last + 1, -1][draw.below(3)]]),
        7 => {
            let new = Value::Int(1000 + int(draw.below(50)));
            let mut fields = vec![("upsert", list(vec![row_of(new.clone(), "new")]))];
            fields.extend(placed(vec![new], vec![int(draw.below(rows.len().max(1)))]));
            fields
        }
        _ => {
            let mut fields = vec![("drop", list(vec![one]))];
            fields.extend(placed(vec![other], vec![0]));
            fields
        }
    });
    record(fields)
}

// Long lists of rows, each with deltas taken one after the other, each into what the one before it left the client:
// the delta a server says of a few rows changed, and deltas no server says. A delta that is not of what is held
// leaves the rows as they were for the next.
fn chains(draw: &mut Draw, most: usize) -> Vec<Json> {
    let chain = |draw: &mut Draw| {
        let mut held = list(if draw.below(6) == 0 { many_rows(draw) } else { long_rows(draw) });
        let first = bytes_of(&held);
        let mut steps = Vec::new();
        for _ in 0..4 + draw.below(8) {
            let rows: Vec<Value> = held.items().iter().cloned().collect();
            let delta = match draw.below(5) {
                0 | 1 if !rows.is_empty() => row_delta(Some(&held), &list(changed(draw, &rows))),
                2 => bent(draw, &held),
                _ => few_bent(draw, &held),
            };
            let left = apply_delta(&held, &delta);
            steps.push(json!([bytes_of(&delta), left.as_ref().map(bytes_of)]));
            held = left.unwrap_or(held);
        }
        json!([first, steps])
    };
    (0..most).map(|_| chain(draw)).collect()
}

// Lists of rows, maps, and sets, each with a delta of it and what that leaves the client: the delta a server says
// of one made of the other, that delta of others and of what is no rows at all, and deltas no server says, of keys
// that are not held or said twice, of places that are none, said twice, or past the rows, and of entries that are
// none.
fn deltas(draw: &mut Draw, most: usize) -> Vec<Json> {
    let mut out = Vec::new();
    let mut keep = |held: &Value, delta: &Value| {
        let left = apply_delta(held, delta).map(|left| bytes_of(&left));
        out.push(json!([bytes_of(held), bytes_of(delta), left]));
    };
    for nth in 0..most {
        let (before, after) = (few_rows(draw), few_rows(draw));
        let delta = row_delta(Some(&before), &after);
        keep(&before, &delta);
        // The same delta of other rows, which it may not be of, and of a text, a record, or nothing, which it never is.
        keep(&few_rows(draw), &delta);
        let no_rows = [text("rows"), named(vec![("id".to_string(), Value::Int(1))]), Value::None];
        keep(&no_rows[nth % 3], &delta);
        keep(&before, &bent(draw, &before));
        if nth % 8 == 0 {
            let before = many_rows(draw);
            let after = list(changed(draw, &before));
            let before = list(before);
            keep(&before, &row_delta(Some(&before), &after));
            keep(&before, &bent(draw, &before));
        }
        let kind = draw.below(9);
        let map = draw.below(2) == 0;
        let (before, after) = (entries(draw, kind, map), entries(draw, kind, map));
        if let Some(delta) = entry_delta(&before, &after) {
            keep(&before, &delta);
            keep(&entries(draw, kind, map), &delta);
        }
        // And of a map or a set, one whose entry is no pair, or of more or fewer than two, or no key.
        let key = entry_key(draw, kind);
        let odd = match draw.below(6) {
            0 => Value::Tuple(vec![key].into()),
            1 => Value::Tuple(vec![key, Value::Int(1), Value::Int(2)].into()),
            2 => Value::Tuple(vec![key, Value::Int(5)].into()),
            3 => list(vec![key]),
            4 => Value::None,
            _ => key,
        };
        let said = ["upsert", "drop"][draw.below(2)];
        keep(&before, &record(vec![("k", text("delta")), (said, list(vec![odd]))]));
    }
    out
}

// A value drawn, so many values deep. Its `flip`th value, counted down, is another than the one drawn, so two values
// drawn alike are apart in that one place.
fn any(draw: &mut Draw, deep: usize, flip: &mut i64) -> Value {
    use skelpy_core::value::number::Float;
    use skelpy_core::value::{Currency, Held};
    *flip -= 1;
    let other = *flip == 0;
    let n = draw.below(5) + usize::from(other);
    let inside = |draw: &mut Draw, flip: &mut i64| -> Vec<Value> {
        (0..draw.below(3)).map(|_| any(draw, deep - 1, flip)).collect()
    };
    match draw.below(if deep == 0 { 11 } else { 20 }) {
        0 if other => Value::Bool(false),
        0 => Value::None,
        1 => Value::Bool(n.is_multiple_of(2)),
        2 => Value::Int(int(n)),
        3 => text(["", "a", "b", "é", "ab", "abc"][n]),
        4 => Value::Id([byte(n); 16]),
        5 => Value::Tag(["Low", "High", "Mid", "Top", "End", "Last"][n].into()),
        6 => {
            let currency = Currency::of(["EUR", "USD"][n % 2]).expect("a currency");
            Value::Money { amount: int(draw.below(3)), currency }
        }
        7 => Value::Time(int(n) * 1000),
        8 => Value::Duration(int(n)),
        9 => Value::Float(Float::of(f64::from(byte(n)) / 2.0).expect("a finite number")),
        10 => Value::Bytes(vec![byte(n); draw.below(3)].into()),
        11 => Value::Some(Arc::new(any(draw, deep - 1, flip))),
        12 => Value::Ok(Arc::new(any(draw, deep - 1, flip))),
        13 => Value::Err(Arc::new(any(draw, deep - 1, flip))),
        14 => Value::Tuple(inside(draw, flip).into()),
        15 => list(inside(draw, flip)),
        16 => {
            // A record of no kind: of one more name where it is another.
            let mut fields = vec![("a".to_string(), any(draw, deep - 1, flip))];
            fields.push(("b".to_string(), any(draw, deep - 1, flip)));
            if other {
                fields.push(("c".to_string(), Value::None));
            }
            named(fields)
        }
        17 => {
            let fields = vec![(Arc::from("a"), any(draw, deep - 1, flip))];
            let (kind, version) = [("Stone", 1), ("Stone", 2), ("Tile", 1)][n % 3];
            Value::Rec(Rec::sorted_as(fields, Some((Arc::from(kind), version))))
        }
        18 => Value::Held(Held::new(Arc::from(["Low", "High"][n % 2]), inside(draw, flip).into_iter())),
        _ => {
            let keys = (0..draw.below(4)).filter_map(|at| key::Key::of(Value::Int(int(at + n))));
            if draw.below(2) == 0 {
                Value::Set(key::set_of(keys.collect()))
            } else {
                Value::Map(key::map_of(keys.map(|key| (key, Value::Int(1))).collect()))
            }
        }
    }
}

// Two values, and whether they are the same value to the client: one drawn twice, one and itself but in one place,
// and two drawn apart.
fn pairs(seed: u32, most: usize) -> Vec<Json> {
    let pair = |nth: usize| {
        let from = seed.wrapping_add(u32::try_from(nth).unwrap_or(0));
        let one = any(&mut Draw::new(from), 3, &mut 0);
        let other = match nth % 3 {
            0 => any(&mut Draw::new(from), 3, &mut 0),
            1 => any(&mut Draw::new(from), 3, &mut (1 + int(nth / 3 % 3))),
            _ => any(&mut Draw::new(from ^ 0x55), 3, &mut 0),
        };
        json!([bytes_of(&one), bytes_of(&other), one == other])
    };
    // And values that are alike and are not the same.
    let stone = |version: i64| {
        Value::Rec(Rec::sorted_as(vec![(Arc::from("a"), Value::Int(1))], Some((Arc::from("Stone"), version))))
    };
    let plain = named(vec![("a".to_string(), Value::Int(1))]);
    let some = |value: Value| Value::Some(Arc::new(value));
    let apart = [
        (Value::Map(key::map_of(Vec::new())), Value::Set(key::set_of(Vec::new()))),
        (Value::Time(5), Value::Duration(5)),
        (Value::Time(5), Value::Int(5)),
        (some(Value::Int(1)), Value::Ok(Arc::new(Value::Int(1)))),
        (some(Value::Int(1)), Value::Int(1)),
        (text("1"), Value::Int(1)),
        (Value::Tuple(vec![Value::Int(1)].into()), list(vec![Value::Int(1)])),
        (plain.clone(), stone(1)),
        (stone(1), stone(2)),
        (Value::None, Value::Bool(false)),
        (list(Vec::new()), Value::None),
        (Value::Bytes(vec![1].into()), Value::Bytes(vec![1, 0].into())),
        (plain.clone(), named(vec![("b".to_string(), Value::Int(1))])),
        (stone(2), stone(2)),
        (plain.clone(), plain),
    ];
    let by_hand = apart.iter().map(|(one, other)| json!([bytes_of(one), bytes_of(other), one == other]));
    (0..most).map(pair).chain(by_hand).collect()
}

// Texts of so many letters, around the most a window may keep, and whether it may keep each.
fn sizes() -> Vec<Json> {
    let may = |many: usize| json!([many, Session::keepable(&text(&"a".repeat(many)))]);
    (WINDOW_VALUE_MOST - 12..WINDOW_VALUE_MOST + 4).map(may).collect()
}

/// The windows of the programs of the folders given, and deltas, as `sessions.js` reads them, and how many windows
/// and steps there are.
///
/// # Errors
///
/// When a program does not compile, or its server does not start or is not reached.
pub(crate) fn sessions(root: &Path, scratch: &Path, seed: u32) -> Result<(Json, usize, usize), String> {
    use skelpy_core::package::read::resolve_program;
    use skelpy_core::syntax::lexer::read_source;
    use skelpy_runtime::disk::DiskTree;

    let mut programs: Vec<(String, Arc<Program>)> = Vec::new();
    for folder in ["examples", "projects"] {
        let Ok(inside) = std::fs::read_dir(root.join(folder)) else { continue };
        let mut names: Vec<String> =
            inside.filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names {
            let dir = root.join(folder).join(&name);
            let entry = format!("{name}.sky");
            let Ok(source) = std::fs::read_to_string(dir.join(&entry)) else { continue };
            let Ok(prog) = resolve_program(&read_source(&source), &DiskTree::new(&dir), &entry, false).0 else {
                return Err(format!("{folder}/{name}/{entry} does not compile"));
            };
            programs.push((format!("{folder}/{name}"), Arc::new(prog)));
        }
    }
    // Each program on a server of its own, all at once: what a window does waits for its server to be quiet.
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|err| err.to_string())?;
    let folders: Vec<PathBuf> = (0..programs.len()).map(|at| scratch.join(format!("server-{at}"))).collect();
    let all = programs.iter().zip(&folders).enumerate().map(|(at, ((_, prog), folder))| {
        recorded(prog.clone(), folder, seed.wrapping_add(u32::try_from(at).unwrap_or(0)), 60)
    });
    let recordings = runtime.block_on(futures_util::future::join_all(all));
    let mut frames = Frames::default();
    let mut windows = Vec::new();
    let mut steps = 0;
    // The windows of no server, which are the same each time: one in two starts with what a page before it had set.
    let mut draw = Draw::new(seed ^ 0x0a0d_e5e5);
    for nth in 0..8 {
        let window_seed = format!("m{seed:08x}{nth}");
        // The last with a value more than half of what a window says it had set.
        let kept = match nth {
            7 => codec::encode(&record(vec![("made", text(&"a".repeat(600_000)))])).unwrap_or_default(),
            _ if nth % 2 == 1 => kept_before(&[]),
            _ => Vec::new(),
        };
        let did = made(&mut draw, &window_seed, &kept, nth % 4 == 3, 3);
        steps += did.len();
        let effects = ["add".to_string(), "clear".to_string()];
        let mut written = window(&format!("made, window {nth}"), &window_seed, &kept, &did, &effects, &mut frames);
        written["made"] = json!(true);
        windows.push(written);
    }
    let mut draw = Draw::new(seed ^ 0x5e55_1075);
    for ((name, prog), recorded) in programs.iter().zip(recordings) {
        let effects: Vec<String> = prog.effects().map(|effect| effect.name.clone()).collect();
        for (nth, (window_seed, did)) in recorded?.iter().enumerate() {
            steps += did.len();
            // What a server sent, and nothing made here among it: the page of the program is given what reads the
            // rows of a flow, and what reads a map or a set, only if the program shows one, and so is the window
            // that does this again. Its server then sent it what changed of none, or the two are apart.
            let mut written = window(&format!("{name}, window {nth}"), window_seed, &[], did, &effects, &mut frames);
            written["rows"] = json!(prog.shows_rows());
            written["entries"] = json!(prog.shows_a_table());
            windows.push(written);
            for other in 0..4 {
                // The last starts with what a page loaded before it had set.
                let kept = if other == 3 { kept_before(did) } else { Vec::new() };
                let did = otherwise(&mut draw, window_seed, &kept, did, &effects);
                steps += did.len();
                let name = format!("{name}, window {nth}, otherwise {other}");
                windows.push(window(&name, window_seed, &kept, &did, &effects, &mut frames));
            }
        }
    }
    let count = windows.len();
    let deltas = deltas(&mut Draw::new(seed ^ 0x0de1_7a5e), 1200);
    let chains = chains(&mut Draw::new(seed ^ 0x0c4a_1125), 300);
    let (pairs, sizes) = (pairs(seed ^ 0x0a11_ce55, 1500), sizes());
    let written = json!({
        "frames": frames.all, "windows": windows, "deltas": deltas, "chains": chains, "pairs": pairs, "sizes": sizes
    });
    Ok((written, count, steps))
}

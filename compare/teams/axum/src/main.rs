//! Projects of companies, each company's kept apart, as projects/teams/teams.sky says them, on axum with SQLite.
//! A window is a WebSocket at the first page, a person's companies, or at the page of one company, which only a
//! member is let into: it is sent the page whole when it comes there, and then what changed of what it shows.
//! A call is answered once SQLite has it on disk: the journal is a WAL, made durable at each commit. SQLite takes one
//! write at a time, so one connection writes, on a thread of its own, and the calls that wait for it are made
//! together: one transaction, made durable once, with each call under a savepoint, so one that is refused takes
//! nothing of the others. What each changed is then sent to the windows, in the order the calls were made, and each
//! is answered.
//! Every statement that reads or writes a company's rows names the company the window is in, which is how one
//! company's rows are kept from another's.

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::serve::ListenerExt;
use futures_util::{SinkExt, StreamExt};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};
use tokio::task::spawn_blocking;

/// How many projects the page of a company shows, the first by their titles.
const SHOWN: i64 = 100;

/// How many calls are made in one transaction at most.
const TOGETHER: usize = 64;

/// What a window is sent, as the text of its frame.
type Frame = Arc<str>;

/// Where a window is: at the first page of its person, or at the page of a company.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Place {
    Start(String),
    Within(String),
}

/// The windows that are open, by the page they are at: each is sent what changes of what its page shows.
#[derive(Default)]
struct Windows {
    next: u64,
    at: HashMap<Place, HashMap<u64, mpsc::UnboundedSender<Frame>>>,
}

impl Windows {
    // A window comes to a page: what the page is sent from now on, it is sent.
    fn comes(&mut self, place: Place) -> (u64, mpsc::UnboundedReceiver<Frame>) {
        let (sender, sent) = mpsc::unbounded_channel();
        self.next += 1;
        self.at.entry(place).or_default().insert(self.next, sender);
        (self.next, sent)
    }

    fn leaves(&mut self, place: &Place, id: u64) {
        if let Some(there) = self.at.get_mut(place) {
            there.remove(&id);
            if there.is_empty() {
                self.at.remove(place);
            }
        }
    }

    fn to(&self, place: &Place, patch: &Value) {
        let frame: Frame = json!({ "patch": patch }).to_string().into();
        for window in self.at.get(place).into_iter().flat_map(HashMap::values) {
            let _ = window.send(Arc::clone(&frame));
        }
    }
}

/// A call while it is made: the transaction it is made in, with the calls that waited with it, and what the windows
/// of a page are sent of it once it is on the disk.
struct Turn<'t> {
    db: &'t Connection,
    sends: Vec<(Place, Value)>,
}

/// What a call does in the transaction, and what it gives.
type Call = Box<dyn FnOnce(&mut Turn<'_>) -> Result<Value, Refused> + Send>;

/// A call that waits for the connection that writes, and where what it came to goes.
struct Asked {
    call: Call,
    done: oneshot::Sender<Result<Value, Refused>>,
}

struct App {
    path: String,
    /// The calls that wait for the one connection that writes.
    asked: mpsc::UnboundedSender<Asked>,
    /// Connections that read, which a write does not hold up.
    reads: Mutex<Vec<Connection>>,
    windows: Mutex<Windows>,
}

/// Why a call was not done.
enum Refused {
    /// What the program says to the person.
    Reject(&'static str),
    /// A call the caller may not make.
    Forbidden,
    /// A call no window of the program sends.
    Malformed,
    /// The database did not take it, and why.
    Unavailable(String),
}

impl From<rusqlite::Error> for Refused {
    fn from(err: rusqlite::Error) -> Refused {
        Refused::Unavailable(err.to_string())
    }
}

fn open(path: &str) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "FULL")?;
    db.pragma_update(None, "foreign_keys", "ON")?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(db)
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

// Whether a text is an id as the program writes one, and a person's number: 32 small hex digits.
fn is_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn project_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({ "id": row.get::<_, String>(0)?, "title": row.get::<_, String>(1)?, "done": row.get::<_, bool>(2)? }))
}

// What the pages of a company are sent of a project that was written: the row, when it is among those they show,
// and the row that is no longer one of them, when the company has more than they show.
fn shows(tx: &Connection, company: &str, project: &Value, held: i64) -> rusqlite::Result<Option<Value>> {
    if held <= SHOWN {
        return Ok(Some(json!({ "upsert": [project] })));
    }
    // The last project the pages show and the one after it, and whether the one written comes after the last.
    let last: Vec<(String, bool)> = tx
        .prepare_cached(
            "select id, (title, id) < (?3, ?4) from projects where company = ?1 order by title, id limit 2 offset ?2",
        )?
        .query_map(params![company, SHOWN - 1, project["title"].as_str(), project["id"].as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(match last.as_slice() {
        [(_, true), ..] => None,
        [_, (next, _)] => Some(json!({ "drop": [next], "upsert": [project] })),
        _ => Some(json!({ "upsert": [project] })),
    })
}

// The calls that waited, made in one transaction, each under a savepoint: what each came to and what the windows are
// sent of it, once the transaction is on the disk. A call that is refused leaves nothing of what it wrote.
type Made = Vec<(Result<Value, Refused>, Vec<(Place, Value)>)>;

fn together(db: &mut Connection, calls: Vec<Call>) -> rusqlite::Result<Made> {
    let mut tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut made = Vec::with_capacity(calls.len());
    for call in calls {
        let point = tx.savepoint()?;
        let mut turn = Turn { db: &point, sends: Vec::new() };
        let came = call(&mut turn);
        let sends = turn.sends;
        if came.is_ok() {
            point.commit()?;
            made.push((came, sends));
        } else {
            drop(point);
            made.push((came, Vec::new()));
        }
    }
    tx.commit()?;
    Ok(made)
}

// The connection that writes, on its thread: it takes the calls that wait, as many as there are, makes them together,
// and then, in their order, sends the windows what each changed and answers it.
fn writer(app: &App, mut db: Connection, mut asked: mpsc::UnboundedReceiver<Asked>) {
    while let Some(first) = asked.blocking_recv() {
        let mut waiting = vec![first];
        while waiting.len() < TOGETHER {
            let Ok(next) = asked.try_recv() else { break };
            waiting.push(next);
        }
        let (calls, dones): (Vec<Call>, Vec<_>) = waiting.into_iter().map(|asked| (asked.call, asked.done)).unzip();
        match together(&mut db, calls) {
            Ok(made) => {
                let windows = app.windows();
                for ((came, sends), done) in made.into_iter().zip(dones) {
                    sends.iter().for_each(|(place, patch)| windows.to(place, patch));
                    let _ = done.send(came);
                }
            }
            Err(err) => {
                for done in dones {
                    let _ = done.send(Err(Refused::Unavailable(err.to_string())));
                }
            }
        }
    }
}

impl App {
    // What a connection that reads gives: one is taken, and put back.
    fn read<T>(&self, read: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> rusqlite::Result<T> {
        let taken = self.reads.lock().expect("the readers").pop();
        let db = match taken {
            Some(db) => db,
            None => open(&self.path)?,
        };
        let given = read(&db);
        self.reads.lock().expect("the readers").push(db);
        given
    }

    fn windows(&self) -> std::sync::MutexGuard<'_, Windows> {
        self.windows.lock().expect("the windows")
    }

    // The first page of a person: their number, and the companies they are in.
    fn start(&self, person: &str) -> rusqlite::Result<Value> {
        self.read(|db| {
            let mine: Vec<Value> = db
                .prepare_cached(
                    "select m.id, m.company, c.name from members m join companies c on c.id = m.company \
                     where m.person = ?1 order by m.id limit 50",
                )?
                .query_map([person], |row| {
                    Ok(json!({
                        "id": row.get::<_, String>(0)?,
                        "company": row.get::<_, String>(1)?,
                        "company_name": row.get::<_, String>(2)?,
                    }))
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(json!({ "caller": person, "mine": mine }))
        })
    }

    // The page of a company, for a member: its name, its first projects by their titles, and how many members it
    // has. Nothing of it is read for a person who is no member.
    fn page(&self, person: &str, company: &str) -> rusqlite::Result<Option<Value>> {
        self.read(|db| {
            let member = db
                .prepare_cached("select 1 from members where company = ?1 and person = ?2")?
                .query_row([company, person], |_| Ok(()))
                .optional()?;
            if member.is_none() {
                return Ok(None);
            }
            let (name, members): (String, i64) = db
                .prepare_cached("select name, members from companies where id = ?1")?
                .query_row([company], |row| Ok((row.get(0)?, row.get(1)?)))?;
            let projects: Vec<Value> = db
                .prepare_cached("select id, title, done from projects where company = ?1 order by title, id limit ?2")?
                .query_map(params![company, SHOWN], project_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Some(json!({ "here": [{ "id": company, "name": name }], "all_projects": projects, "members": members })))
        })
    }

    // A call given to the connection that writes, and what it came to once it is on the disk.
    async fn write(
        &self,
        call: impl FnOnce(&mut Turn<'_>) -> Result<Value, Refused> + Send + 'static,
    ) -> Result<Value, Refused> {
        let (done, came) = oneshot::channel();
        let stopped = || Refused::Unavailable("the writer stopped".into());
        self.asked.send(Asked { call: Box::new(call), done }).map_err(|_| stopped())?;
        came.await.unwrap_or_else(|_| Err(stopped()))
    }

    // The person of a device, by the hash of its cookie: made the first time it comes.
    async fn person_of(self: &Arc<Self>, token: &str) -> Result<String, Refused> {
        let device = Sha256::digest(token.as_bytes()).to_vec();
        let (reads, known) = (Arc::clone(self), device.clone());
        let read = move || {
            reads.read(|db| {
                db.prepare_cached("select id from people where device = ?1")?
                    .query_row([&known], |row| row.get::<_, String>(0))
                    .optional()
            })
        };
        if let Some(id) = spawn_blocking(read).await.map_err(|err| Refused::Unavailable(err.to_string()))?? {
            return Ok(id);
        }
        let made = self.write(move |turn| {
            turn.db
                .prepare_cached("insert into people (id, device) values (?1, ?2) on conflict (device) do nothing")?
                .execute(params![new_id(), device])?;
            let id: String = turn
                .db
                .prepare_cached("select id from people where device = ?1")?
                .query_row([&device], |row| row.get(0))?;
            Ok(json!(id))
        });
        Ok(made.await?.as_str().unwrap_or_default().to_string())
    }

    // A call of a window, and the frame that answers it: none of what no window of the program sends. A call of a
    // company is made from the page of one, which only a member is at.
    async fn answer(&self, place: &Place, said: &Value) -> Option<String> {
        let (id, call, args) = (&said["id"], said["call"].as_str()?.to_string(), said["args"].as_array()?.clone());
        if !matches!(call.as_str(), "open_company" | "add_member" | "add_project" | "finish") {
            return None;
        }
        let at = place.clone();
        let done = self.write(move |turn| match (call.as_str(), &at) {
            ("open_company", Place::Start(person)) => turn.open_company(person, &args),
            ("add_member", Place::Within(company)) => turn.add_member(company, &args),
            ("add_project", Place::Within(company)) => turn.add_project(company, &args),
            ("finish", Place::Within(company)) => turn.finish(company, &args),
            _ => Err(Refused::Forbidden),
        });
        let answer = match done.await {
            Ok(ok) => json!({ "id": id, "ok": ok }),
            Err(Refused::Reject(why)) => json!({ "id": id, "reject": why }),
            Err(Refused::Forbidden) => json!({ "id": id, "failure": "forbidden" }),
            Err(Refused::Malformed) => return None,
            Err(Refused::Unavailable(err)) => {
                eprintln!("{err}");
                json!({ "id": id, "failure": "unavailable" })
            }
        };
        Some(answer.to_string())
    }
}

impl Turn<'_> {
    fn to(&mut self, place: Place, patch: Value) {
        self.sends.push((place, patch));
    }

    // A person makes a company, and is its first member.
    fn open_company(&mut self, person: &str, args: &[Value]) -> Result<Value, Refused> {
        let [Value::String(name)] = args else { return Err(Refused::Malformed) };
        if name.is_empty() {
            return Err(Refused::Reject("write the company's name"));
        }
        let (company, member) = (new_id(), new_id());
        self.db
            .prepare_cached("insert into companies (id, name, members) values (?1, ?2, 1)")?
            .execute(params![company, name])?;
        self.db
            .prepare_cached("insert into members (id, company, person) values (?1, ?2, ?3)")?
            .execute(params![member, company, person])?;
        let made = json!({ "id": member, "company": company, "company_name": name });
        self.to(Place::Start(person.to_string()), json!({ "mine": { "upsert": [made] } }));
        Ok(json!(company))
    }

    // A member adds a person by their number. The pair of a company and a person is one row, so a person two members
    // add at once is made a member once, and the company's count moves with it.
    fn add_member(&mut self, company: &str, args: &[Value]) -> Result<Value, Refused> {
        let [Value::String(number)] = args else { return Err(Refused::Malformed) };
        if !is_id(number) {
            return Err(Refused::Reject("a number is 32 letters and digits"));
        }
        let member = new_id();
        let added = self
            .db
            .prepare_cached(
                "insert into members (id, company, person) values (?1, ?2, ?3) on conflict (company, person) do nothing",
            )?
            .execute(params![member, company, number])?;
        if added == 0 {
            return Err(Refused::Reject("already a member"));
        }
        let (name, members): (String, i64) = self
            .db
            .prepare_cached("update companies set members = members + 1 where id = ?1 returning name, members")?
            .query_row([company], |row| Ok((row.get(0)?, row.get(1)?)))?;
        self.to(Place::Within(company.to_string()), json!({ "members": members }));
        let made = json!({ "id": member, "company": company, "company_name": name });
        self.to(Place::Start(number.clone()), json!({ "mine": { "upsert": [made] } }));
        Ok(Value::Null)
    }

    // A member adds a project to the company their window is in.
    fn add_project(&mut self, company: &str, args: &[Value]) -> Result<Value, Refused> {
        let [Value::String(title)] = args else { return Err(Refused::Malformed) };
        if title.is_empty() {
            return Err(Refused::Reject("write the project's title"));
        }
        let id = new_id();
        let held: i64 = self
            .db
            .prepare_cached("update companies set projects = projects + 1 where id = ?1 returning projects")?
            .query_row([company], |row| row.get(0))?;
        self.db
            .prepare_cached("insert into projects (id, company, title) values (?1, ?2, ?3)")?
            .execute(params![id, company, title])?;
        let patch = shows(self.db, company, &json!({ "id": id, "title": title, "done": false }), held)?;
        if let Some(patch) = patch {
            self.to(Place::Within(company.to_string()), json!({ "all_projects": patch }));
        }
        Ok(json!(id))
    }

    // A member finishes a project of the company their window is in: one of another company is none here.
    fn finish(&mut self, company: &str, args: &[Value]) -> Result<Value, Refused> {
        let [Value::String(id)] = args else { return Err(Refused::Malformed) };
        let project = self
            .db
            .prepare_cached("update projects set done = 1 where id = ?1 and company = ?2 returning id, title, done")?
            .query_row([id.as_str(), company], project_row)
            .optional()?;
        let Some(project) = project else { return Err(Refused::Reject("no such project")) };
        let held: i64 = self
            .db
            .prepare_cached("select projects from companies where id = ?1")?
            .query_row([company], |row| row.get(0))?;
        if shows(self.db, company, &project, held)?.is_some() {
            self.to(Place::Within(company.to_string()), json!({ "all_projects": { "upsert": [project] } }));
        }
        Ok(Value::Null)
    }
}

// The token of a device, in its cookie: 32 small hex digits.
fn device(headers: &HeaderMap) -> Option<String> {
    let cookies = headers.get("cookie")?.to_str().ok()?;
    let token = cookies.split(';').find_map(|cookie| cookie.trim().strip_prefix("device="))?;
    is_id(token).then(|| token.to_string())
}

async fn live(
    State(app): State<Arc<App>>,
    Query(asked): Query<HashMap<String, String>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Some(token) = device(&headers) else { return StatusCode::BAD_REQUEST.into_response() };
    let within = asked.get("in").cloned();
    if within.as_deref().is_some_and(|company| !is_id(company)) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let person = match app.person_of(&token).await {
        Ok(person) => person,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    upgrade.on_upgrade(move |socket| window(app, socket, person, within))
}

/// A window at a page: its place among the windows, and what it is sent there.
struct At {
    id: u64,
    place: Place,
    sent: mpsc::UnboundedReceiver<Frame>,
}

// A window taken to the page of a company, or to the first page, and the frame of that page: it is among the windows
// of the page before the page is read, so it misses no change after it, and one committed while the page was read
// is then on it either way. None for a person who is not let in.
async fn goes(app: &Arc<App>, person: &str, company: Option<String>) -> Option<(At, String)> {
    let place = company.clone().map_or_else(|| Place::Start(person.to_string()), Place::Within);
    let (id, sent) = app.windows().comes(place.clone());
    let (reads, whose) = (Arc::clone(app), person.to_string());
    let page = spawn_blocking(move || match &company {
        Some(company) => {
            reads.page(&whose, company).map(|page| page.map(|page| json!({ "screen": page, "in": company })))
        }
        None => reads.start(&whose).map(|page| Some(json!({ "screen": page }))),
    });
    match page.await {
        Ok(Ok(Some(page))) => Some((At { id, place, sent }, page.to_string())),
        failed => {
            if !matches!(failed, Ok(Ok(None))) {
                eprintln!("{failed:?}");
            }
            app.windows().leaves(&place, id);
            None
        }
    }
}

async fn window(app: Arc<App>, socket: WebSocket, person: String, within: Option<String>) {
    let (mut to, mut from) = socket.split();
    // A person at the address of a company they are no member of is at their own companies.
    let mut first = if within.is_some() { goes(&app, &person, within).await } else { None };
    if first.is_none() {
        first = goes(&app, &person, None).await;
    }
    let Some((mut at, page)) = first else { return };
    let mut open = to.send(Message::Text(page.into())).await.is_ok();
    while open {
        tokio::select! {
            Some(frame) = at.sent.recv() => open = to.send(Message::Text(frame.as_ref().into())).await.is_ok(),
            message = from.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    let Ok(said) = serde_json::from_str::<Value>(text.as_str()) else { break };
                    let answer = if let Some(go) = said.get("go") {
                        let company = go.as_str().map(String::from);
                        if !(go.is_null() || company.as_deref().is_some_and(is_id)) {
                            break;
                        }
                        // The window leaves the page it was at once it is let into the other.
                        match goes(&app, &person, company).await {
                            Some((there, page)) => {
                                app.windows().leaves(&at.place, at.id);
                                at = there;
                                Some(page)
                            }
                            None => Some(json!({ "id": said["id"], "failure": "forbidden" }).to_string()),
                        }
                    } else {
                        let answer = app.answer(&at.place, &said).await;
                        // What the call changed was sent to this window before it was answered: it goes out first.
                        while let Ok(frame) = at.sent.try_recv() {
                            open = open && to.send(Message::Text(frame.as_ref().into())).await.is_ok();
                        }
                        answer
                    };
                    open = match answer {
                        Some(answer) => open && to.send(Message::Text(answer.into())).await.is_ok(),
                        None => false,
                    };
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => open = false,
                Some(Ok(_)) => {}
            },
        }
    }
    app.windows().leaves(&at.place, at.id);
}

#[tokio::main]
async fn main() {
    let path = std::env::var("DATABASE").unwrap_or_else(|_| "teams.db".into());
    let port = std::env::var("PORT").ok().and_then(|port| port.parse::<u16>().ok()).unwrap_or(4000);
    let db = open(&path).expect("the database opens");
    db.execute_batch(include_str!("../schema.sql")).expect("the tables are made");
    let (asked, waiting) = mpsc::unbounded_channel();
    let app = Arc::new(App { path, asked, reads: Mutex::new(Vec::new()), windows: Mutex::new(Windows::default()) });
    let writes = Arc::clone(&app);
    std::thread::spawn(move || writer(&writes, db, waiting));
    let routes = Router::new().route("/live", get(live)).with_state(app);
    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into());
    // A frame goes out when it is written, and does not wait for the one before it to be acknowledged.
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await.expect("the port is free");
    let listener = listener.tap_io(|stream| {
        let _ = stream.set_nodelay(true);
    });
    println!("teams on axum, port {port}");
    axum::serve(listener, routes).await.expect("it serves");
}

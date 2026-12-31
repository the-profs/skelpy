//! Evening bookings for one restaurant, as projects/booking/booking.sky says them, on axum with SQLite.
//! A window is a WebSocket: it is sent the page whole when it opens, and then what changed of what it shows.
//! A call is answered once SQLite has it on disk: the journal is a WAL, made durable at each commit. SQLite takes one
//! write at a time, so one connection writes, on a thread of its own, and the calls that wait for it are made
//! together: one transaction, made durable once, with each call under a savepoint, so one that is refused takes
//! nothing of the others. What each changed is then sent to the windows, in the order the calls were made, and each
//! is answered.

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::serve::ListenerExt;
use futures_util::{SinkExt, StreamExt};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};
use tokio::task::spawn_blocking;

/// The first twelve slots by their label, which every window shows.
const SLOTS_SHOWN: &str = "select id, label, seats_left from slots order by label, id limit 12";

/// How many calls are made in one transaction at most.
const TOGETHER: usize = 64;

/// What a window is sent, as the text of its frame.
type Frame = Arc<str>;

/// The windows that are open: each is sent what changes of the slots, and those of a person what changes of their
/// booking.
#[derive(Default)]
struct Windows {
    next: u64,
    all: HashMap<u64, mpsc::UnboundedSender<Frame>>,
    of: HashMap<String, Vec<u64>>,
}

impl Windows {
    fn send(&self, sent: &Sent) {
        match sent {
            Sent::All(patch) => {
                let frame: Frame = json!({ "patch": patch }).to_string().into();
                for window in self.all.values() {
                    let _ = window.send(Arc::clone(&frame));
                }
            }
            Sent::Person(person, patch) => {
                let frame: Frame = json!({ "patch": patch }).to_string().into();
                for window in self.of.get(person).into_iter().flatten().filter_map(|id| self.all.get(id)) {
                    let _ = window.send(Arc::clone(&frame));
                }
            }
        }
    }
}

/// What a call changed of what windows show: sent once the call is on the disk.
enum Sent {
    /// To every window.
    All(Value),
    /// To the windows of a person.
    Person(String, Value),
}

/// A call while it is made: the transaction it is made in, with the calls that waited with it, the slots every window
/// shows, which change with it, and what the windows are sent of it.
struct Turn<'t> {
    db: &'t Connection,
    shown: &'t mut HashSet<String>,
    sends: Vec<Sent>,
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
    operator_key: String,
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

fn slot_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(
        json!({ "id": row.get::<_, String>(0)?, "label": row.get::<_, String>(1)?, "seats_left": row.get::<_, i64>(2)? }),
    )
}

fn booking_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "party": row.get::<_, i64>(1)?,
        "state": row.get::<_, String>(2)?,
        "name": row.get::<_, Option<String>>(3)?,
    }))
}

fn slots_shown(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    db.prepare_cached(SLOTS_SHOWN)?.query_map([], slot_row)?.collect()
}

fn ids_shown(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    Ok(slots_shown(db)?.iter().filter_map(|slot| slot["id"].as_str().map(String::from)).collect())
}

// The calls that waited, made in one transaction, each under a savepoint: what each came to and what the windows are
// sent of it, once the transaction is on the disk. A call that is refused leaves nothing of what it wrote.
type Made = Vec<(Result<Value, Refused>, Vec<Sent>)>;

fn together(db: &mut Connection, shown: &mut HashSet<String>, calls: Vec<Call>) -> rusqlite::Result<Made> {
    let mut tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut made = Vec::with_capacity(calls.len());
    for call in calls {
        let point = tx.savepoint()?;
        let mut turn = Turn { db: &point, shown, sends: Vec::new() };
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
    let mut shown = ids_shown(&db).expect("the slots are read");
    while let Some(first) = asked.blocking_recv() {
        let mut waiting = vec![first];
        while waiting.len() < TOGETHER {
            let Ok(next) = asked.try_recv() else { break };
            waiting.push(next);
        }
        let (calls, dones): (Vec<Call>, Vec<_>) = waiting.into_iter().map(|asked| (asked.call, asked.done)).unzip();
        match together(&mut db, &mut shown, calls) {
            Ok(made) => {
                let windows = app.windows.lock().expect("the windows");
                for ((came, sends), done) in made.into_iter().zip(dones) {
                    sends.iter().for_each(|sent| windows.send(sent));
                    let _ = done.send(came);
                }
            }
            // Nothing of the transaction is kept, so what the calls made of the slots shown is read again.
            Err(err) => {
                shown = ids_shown(&db).unwrap_or_default();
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

    // The page whole, as its window may see it.
    fn screen(&self, person: &str) -> rusqlite::Result<Value> {
        self.read(|db| {
            let quoted: i64 = db
                .prepare_cached("select cents from amounts where name = 'quoted'")?
                .query_row([], |row| row.get(0))?;
            let mine: Vec<Value> = db
                .prepare_cached("select id, party, state, name from bookings where id = ?1")?
                .query_map([person], booking_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(json!({ "quoted": quoted, "open_slots": slots_shown(db)?, "mine": mine }))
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

    // A call of a window, and the frame that answers it: none of what no window of the program sends.
    async fn answer(&self, person: &str, operator: bool, text: &str) -> Option<String> {
        let said: Value = serde_json::from_str(text).ok()?;
        let (id, args) = (said["id"].clone(), said["args"].as_array()?.clone());
        let (call, person) = (said["call"].as_str()?.to_string(), person.to_string());
        if !matches!(
            call.as_str(),
            "open_slot" | "set_deposit" | "publish_deposit" | "request" | "cancel" | "forget_me"
        ) {
            return None;
        }
        let done = self.write(move |turn| match call.as_str() {
            "open_slot" => turn.open_slot(operator, &args),
            "set_deposit" => turn.set_deposit(operator, &args),
            "publish_deposit" => turn.publish_deposit(operator),
            "request" => turn.request(&person, &args),
            "cancel" => turn.cancel(&person),
            _ => turn.forget_me(&person),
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
    fn to_all(&mut self, patch: Value) {
        self.sends.push(Sent::All(patch));
    }

    fn to_person(&mut self, person: &str, patch: Value) {
        self.sends.push(Sent::Person(person.to_string(), patch));
    }

    // The host opens a slot with a number of seats.
    fn open_slot(&mut self, operator: bool, args: &[Value]) -> Result<Value, Refused> {
        if !operator {
            return Err(Refused::Forbidden);
        }
        let [Value::String(label), seats] = args else { return Err(Refused::Malformed) };
        let seats = seats.as_i64().ok_or(Refused::Malformed)?;
        if seats < 1 {
            return Err(Refused::Reject("a slot needs seats"));
        }
        let id = new_id();
        self.db
            .prepare_cached("insert into slots (id, label, seats_left) values (?1, ?2, ?3)")?
            .execute(params![id, label, seats])?;
        let first = slots_shown(self.db)?;
        *self.shown = first.iter().filter_map(|slot| slot["id"].as_str().map(String::from)).collect();
        if self.shown.contains(&id) {
            self.to_all(json!({ "open_slots": { "rows": first } }));
        }
        Ok(json!(id))
    }

    // The host changes the deposit. Guests keep seeing the quoted one until it is published.
    fn set_deposit(&mut self, operator: bool, args: &[Value]) -> Result<Value, Refused> {
        if !operator {
            return Err(Refused::Forbidden);
        }
        let cents = args.first().and_then(Value::as_i64).ok_or(Refused::Malformed)?;
        self.db.prepare_cached("update amounts set cents = ?1 where name = 'deposit'")?.execute([cents])?;
        Ok(Value::Null)
    }

    fn publish_deposit(&mut self, operator: bool) -> Result<Value, Refused> {
        if !operator {
            return Err(Refused::Forbidden);
        }
        let quoted: i64 = self
            .db
            .prepare_cached(
                "update amounts set cents = (select cents from amounts where name = 'deposit') where name = 'quoted' \
                 returning cents",
            )?
            .query_row([], |row| row.get(0))?;
        self.to_all(json!({ "quoted": quoted }));
        Ok(Value::Null)
    }

    // A guest asks for a slot. The booking is written first: a guest who has one is refused. The seats are taken when
    // the slot has them, and the booking says so.
    fn request(&mut self, person: &str, args: &[Value]) -> Result<Value, Refused> {
        let [Value::String(slot), party, Value::String(name), Value::String(phone)] = args else {
            return Err(Refused::Malformed);
        };
        let party = party.as_i64().ok_or(Refused::Malformed)?;
        if !(1..=8).contains(&party) {
            return Err(Refused::Reject("a table seats one to eight"));
        }
        let asked = self
            .db
            .prepare_cached(
                "insert into bookings (id, slot, party, state, name, phone) values (?1, ?2, ?3, 'Pending', ?4, ?5) \
                 on conflict (id) do update set slot = excluded.slot, party = excluded.party, state = excluded.state, \
                 name = excluded.name, phone = excluded.phone where bookings.state not in ('Pending', 'Confirmed') \
                 returning id",
            )?
            .query_row(params![person, slot, party, name, phone], |row| row.get::<_, String>(0))
            .optional()?;
        if asked.is_none() {
            return Err(Refused::Reject("you already have a booking"));
        }
        let took = self
            .db
            .prepare_cached(
                "update slots set seats_left = seats_left - ?2 where id = ?1 and seats_left >= ?2 \
                 returning id, label, seats_left",
            )?
            .query_row(params![slot, party], slot_row)
            .optional()?;
        let booking = self
            .db
            .prepare_cached("update bookings set state = ?2 where id = ?1 returning id, party, state, name")?
            .query_row(params![person, if took.is_some() { "Confirmed" } else { "Declined" }], booking_row)?;
        if let Some(slot) = took.filter(|slot| slot["id"].as_str().is_some_and(|id| self.shown.contains(id))) {
            self.to_all(json!({ "open_slots": { "upsert": [slot] } }));
        }
        self.to_person(person, json!({ "mine": [booking] }));
        Ok(Value::Null)
    }

    // The guest cancels. The seats go back to the slot.
    fn cancel(&mut self, person: &str) -> Result<Value, Refused> {
        let cancelled = self
            .db
            .prepare_cached(
                "update bookings set state = 'Cancelled' where id = ?1 and state = 'Confirmed' \
                 returning id, party, state, name, slot",
            )?
            .query_row([person], |row| Ok((booking_row(row)?, row.get::<_, String>(4)?)))
            .optional()?;
        let Some((booking, slot)) = cancelled else { return Err(Refused::Reject("nothing to cancel")) };
        let slot = self
            .db
            .prepare_cached(
                "update slots set seats_left = seats_left + ?2 where id = ?1 returning id, label, seats_left",
            )?
            .query_row(params![slot, booking["party"].as_i64()], slot_row)
            .optional()?;
        if let Some(slot) = slot.filter(|slot| slot["id"].as_str().is_some_and(|id| self.shown.contains(id))) {
            self.to_all(json!({ "open_slots": { "upsert": [slot] } }));
        }
        self.to_person(person, json!({ "mine": [booking] }));
        Ok(Value::Null)
    }

    // The guest asks to be forgotten. The name and the phone go. The seats stay taken.
    fn forget_me(&mut self, person: &str) -> Result<Value, Refused> {
        let booking = self
            .db
            .prepare_cached(
                "update bookings set name = null, phone = null where id = ?1 returning id, party, state, name",
            )?
            .query_row([person], booking_row)
            .optional()?;
        if let Some(booking) = booking {
            self.to_person(person, json!({ "mine": [booking] }));
        }
        Ok(Value::Null)
    }
}

// The token of a device, in its cookie: 32 small hex digits.
fn device(headers: &HeaderMap) -> Option<String> {
    let cookies = headers.get("cookie")?.to_str().ok()?;
    let token = cookies.split(';').find_map(|cookie| cookie.trim().strip_prefix("device="))?;
    let hex = token.len() == 32 && token.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    hex.then(|| token.to_string())
}

// Whether two keys are the same, in a time that does not say where they differ.
fn same(given: &[u8], key: &[u8]) -> bool {
    given.len() == key.len() && given.iter().zip(key).fold(0, |differ, (a, b)| differ | (a ^ b)) == 0
}

async fn live(State(app): State<Arc<App>>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    let Some(token) = device(&headers) else { return StatusCode::BAD_REQUEST.into_response() };
    let key = headers.get("x-operator-key").map_or(&[][..], |key| key.as_bytes());
    let operator = !app.operator_key.is_empty() && same(key, app.operator_key.as_bytes());
    let person = match app.person_of(&token).await {
        Ok(person) => person,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    upgrade.on_upgrade(move |socket| window(app, socket, person, operator))
}

async fn window(app: Arc<App>, socket: WebSocket, person: String, operator: bool) {
    let (mut to, mut from) = socket.split();
    // The window is among those a change is sent to before its page is read, so it misses none after it: a change
    // committed while the page was read is then on it either way, and one sent twice says the same.
    let (sender, mut sent) = mpsc::unbounded_channel::<Frame>();
    let id = {
        let mut windows = app.windows.lock().expect("the windows");
        windows.next += 1;
        let id = windows.next;
        windows.all.insert(id, sender);
        windows.of.entry(person.clone()).or_default().push(id);
        id
    };
    let (reads, whose) = (Arc::clone(&app), person.clone());
    let page = spawn_blocking(move || reads.screen(&whose)).await;
    let mut open = match page {
        Ok(Ok(page)) => to.send(Message::Text(json!({ "screen": page }).to_string().into())).await.is_ok(),
        failed => {
            eprintln!("{failed:?}");
            false
        }
    };
    while open {
        tokio::select! {
            Some(frame) = sent.recv() => open = to.send(Message::Text(frame.as_ref().into())).await.is_ok(),
            message = from.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    let answer = app.answer(&person, operator, text.as_str()).await;
                    // What the call changed was sent to this window before it was answered: it goes out first.
                    while let Ok(frame) = sent.try_recv() {
                        open = open && to.send(Message::Text(frame.as_ref().into())).await.is_ok();
                    }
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
    let mut windows = app.windows.lock().expect("the windows");
    windows.all.remove(&id);
    if let Some(of) = windows.of.get_mut(&person) {
        of.retain(|window| *window != id);
        if of.is_empty() {
            windows.of.remove(&person);
        }
    }
}

#[tokio::main]
async fn main() {
    let path = std::env::var("DATABASE").unwrap_or_else(|_| "booking.db".into());
    let port = std::env::var("PORT").ok().and_then(|port| port.parse::<u16>().ok()).unwrap_or(4000);
    let db = open(&path).expect("the database opens");
    db.execute_batch(include_str!("../schema.sql")).expect("the tables are made");
    let (asked, waiting) = mpsc::unbounded_channel();
    let app = Arc::new(App {
        path,
        operator_key: std::env::var("OPERATOR_KEY").unwrap_or_default(),
        asked,
        reads: Mutex::new(Vec::new()),
        windows: Mutex::new(Windows::default()),
    });
    let writes = Arc::clone(&app);
    std::thread::spawn(move || writer(&writes, db, waiting));
    let routes = Router::new().route("/live", get(live)).with_state(app);
    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into());
    // A frame goes out when it is written, and does not wait for the one before it to be acknowledged.
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await.expect("the port is free");
    let listener = listener.tap_io(|stream| {
        let _ = stream.set_nodelay(true);
    });
    println!("booking on axum, port {port}");
    axum::serve(listener, routes).await.expect("it serves");
}

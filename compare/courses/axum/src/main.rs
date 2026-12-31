//! Evening courses of a language school, as projects/courses says them, on axum with SQLite.
//! A window is a WebSocket: it is sent the page whole when it opens, and then what changed of what it shows.
//! A call is answered once SQLite has it on disk: the journal is a WAL, made durable at each commit. SQLite takes one
//! write at a time, so one connection writes, on a thread of its own, and the calls that wait for it are made
//! together: one transaction, made durable once, with each call under a savepoint, so one that is refused takes
//! nothing of the others. What each changed is then sent to the windows, in the order the calls were made, and each
//! is answered.
//! The registry is a database of its own: a transaction says what it is to be told, and a thread tells it after.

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
use std::sync::{Arc, Mutex, mpsc as threads};
use tokio::sync::{mpsc, oneshot};
use tokio::task::spawn_blocking;

/// The first fifty courses by their titles, which every window shows.
const COURSES_SHOWN: &str = "select id, title from courses order by title, id limit 50";
/// The seats of the first fifty courses that were given seats, which every window shows.
const SEATS_SHOWN: &str = "select s.course, s.\"left\", c.title from seats s left join courses c on c.id = s.course \
                           order by s.since limit 50";
const SEATED: usize = 50;
/// What is read of a place.
const PLACE: &str = "id, turn, course, teacher, student, state, name, mark";
/// The lists of places a window shows, its student's and its teacher's, and how many of each: the first by turn.
const LISTS: [&str; 2] = ["mine", "my_class"];
const SHOWN: [usize; 2] = [20, 100];
const MINE: usize = 0;
const CLASS: usize = 1;

/// How many calls are made in one transaction at most.
const TOGETHER: usize = 64;

/// What a window is sent, as the text of its frame.
type Frame = Arc<str>;

/// A student's place in a course.
#[derive(Clone)]
struct Place {
    id: String,
    turn: i64,
    course: String,
    teacher: String,
    student: String,
    state: String,
    name: Option<String>,
    mark: Option<i64>,
}

impl Place {
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Place> {
        Ok(Place {
            id: row.get(0)?,
            turn: row.get(1)?,
            course: row.get(2)?,
            teacher: row.get(3)?,
            student: row.get(4)?,
            state: row.get(5)?,
            name: row.get(6)?,
            mark: row.get(7)?,
        })
    }

    // What a list says of the place: the student's page, and the teacher's, which says its turn too.
    fn view(&self, list: usize) -> Value {
        let mut view =
            json!({ "id": self.id, "course": self.course, "state": self.state, "name": self.name, "mark": self.mark });
        if list == CLASS {
            view["turn"] = json!(self.turn);
        }
        view
    }
}

/// A window that is open.
struct Window {
    to: mpsc::UnboundedSender<Frame>,
    /// The places it shows of each list, by their turn: none while its page is read, when what comes is kept.
    shown: Option<[HashMap<String, i64>; 2]>,
    kept: Vec<(usize, Place)>,
}

impl Window {
    // A place that changed, told to a window that shows it. A window shows the first places of a list by their turn:
    // one it shows is told again, one that comes while it has room is added, and one that comes before the last it
    // shows takes its place.
    fn tell(&mut self, list: usize, place: &Place) {
        let Some(shown) = &mut self.shown else {
            self.kept.push((list, place.clone()));
            return;
        };
        let held = &mut shown[list];
        let mut change = json!({ "upsert": [place.view(list)] });
        if !held.contains_key(&place.id) {
            if held.len() >= SHOWN[list] {
                let last = held.iter().max_by_key(|(_, turn)| **turn).map(|(id, turn)| (id.clone(), *turn));
                let Some((last, _)) = last.filter(|(_, turn)| place.turn < *turn) else { return };
                held.remove(&last);
                change["drop"] = json!([last]);
            }
            held.insert(place.id.clone(), place.turn);
        }
        let _ = self.to.send(json!({ "patch": { LISTS[list]: change } }).to_string().into());
    }
}

/// The windows that are open: each is sent what changes of the courses and of their seats, and those of a person what
/// changes of their places and of their class.
#[derive(Default)]
struct Windows {
    next: u64,
    all: HashMap<u64, Window>,
    of: HashMap<String, Vec<u64>>,
}

impl Windows {
    fn to_all(&self, patch: &Value) {
        let frame: Frame = json!({ "patch": patch }).to_string().into();
        for window in self.all.values() {
            let _ = window.to.send(Arc::clone(&frame));
        }
    }

    fn send(&mut self, sent: &Sent) {
        match sent {
            Sent::All(patch) => self.to_all(patch),
            Sent::Changed(place) => self.changed(place),
        }
    }

    // A place that changed, told to its student's windows and to its teacher's.
    fn changed(&mut self, place: &Place) {
        for (list, person) in [(MINE, &place.student), (CLASS, &place.teacher)] {
            for id in self.of.get(person).into_iter().flatten() {
                if let Some(window) = self.all.get_mut(id) {
                    window.tell(list, place);
                }
            }
        }
    }
}

/// What a call changed of what windows show: sent once the call is on the disk.
enum Sent {
    /// To every window.
    All(Value),
    /// A place, to the windows of its student and of its teacher.
    Changed(Place),
}

/// A call while it is made: the transaction it is made in, with the calls that waited with it, the courses whose
/// seats every window shows, which change with it, what the windows are sent of it, and whether it left something
/// for the registry.
struct Turn<'t> {
    db: &'t Connection,
    seated: &'t mut HashSet<String>,
    sends: Vec<Sent>,
    tells: bool,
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
    registry: String,
    operator_key: String,
    /// The calls that wait for the one connection that writes.
    asked: mpsc::UnboundedSender<Asked>,
    /// Connections that read, which a write does not hold up.
    reads: Mutex<Vec<Connection>>,
    windows: Mutex<Windows>,
    /// Says that the outbox holds something for the registry.
    told: threads::Sender<()>,
}

/// Why a call was not done.
#[derive(Debug)]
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

// An id a window says, as it is kept: 32 small hex digits, which a window may say with hyphens.
fn id_of(said: &Value) -> Option<String> {
    let id: String = said.as_str()?.chars().filter(|c| *c != '-').collect();
    let hex = id.len() == 32 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    hex.then_some(id)
}

fn courses_shown(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    let course =
        |row: &rusqlite::Row<'_>| Ok(json!({ "id": row.get::<_, String>(0)?, "title": row.get::<_, String>(1)? }));
    db.prepare_cached(COURSES_SHOWN)?.query_map([], course)?.collect()
}

fn seats_shown(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    let seats = |row: &rusqlite::Row<'_>| {
        Ok(
            json!({ "id": row.get::<_, String>(0)?, "left": row.get::<_, i64>(1)?, "title": row.get::<_, Option<String>>(2)? }),
        )
    };
    db.prepare_cached(SEATS_SHOWN)?.query_map([], seats)?.collect()
}

fn ids_seated(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    Ok(seats_shown(db)?.iter().filter_map(|seats| seats["id"].as_str().map(String::from)).collect())
}

fn place(db: &Connection, id: &str) -> rusqlite::Result<Option<Place>> {
    db.prepare_cached(&format!("select {PLACE} from enrolments where id = ?1"))?.query_row([id], Place::read).optional()
}

fn title(db: &Connection, course: &str) -> rusqlite::Result<Option<String>> {
    db.prepare_cached("select title from courses where id = ?1")?.query_row([course], |row| row.get(0)).optional()
}

// The calls that waited, made in one transaction, each under a savepoint: what each came to, what the windows are
// sent of it, and whether it left something for the registry, once the transaction is on the disk. A call that is
// refused leaves nothing of what it wrote.
type Made = Vec<(Result<Value, Refused>, Vec<Sent>, bool)>;

fn together(db: &mut Connection, seated: &mut HashSet<String>, calls: Vec<Call>) -> rusqlite::Result<Made> {
    let mut tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut made = Vec::with_capacity(calls.len());
    for call in calls {
        let point = tx.savepoint()?;
        let mut turn = Turn { db: &point, seated, sends: Vec::new(), tells: false };
        let came = call(&mut turn);
        let (sends, tells) = (turn.sends, turn.tells);
        if came.is_ok() {
            point.commit()?;
            made.push((came, sends, tells));
        } else {
            drop(point);
            made.push((came, Vec::new(), false));
        }
    }
    tx.commit()?;
    Ok(made)
}

// The connection that writes, on its thread: it takes the calls that wait, as many as there are, makes them together,
// and then, in their order, sends the windows what each changed and answers it. The thread of the registry is told
// when one of them left something for it.
fn writer(app: &App, mut db: Connection, mut asked: mpsc::UnboundedReceiver<Asked>) {
    let mut seated = ids_seated(&db).expect("the seats are read");
    while let Some(first) = asked.blocking_recv() {
        let mut waiting = vec![first];
        while waiting.len() < TOGETHER {
            let Ok(next) = asked.try_recv() else { break };
            waiting.push(next);
        }
        let (calls, dones): (Vec<Call>, Vec<_>) = waiting.into_iter().map(|asked| (asked.call, asked.done)).unzip();
        match together(&mut db, &mut seated, calls) {
            Ok(made) => {
                let tells = made.iter().any(|(_, _, tells)| *tells);
                let mut windows = app.windows.lock().expect("the windows");
                for ((came, sends, _), done) in made.into_iter().zip(dones) {
                    sends.iter().for_each(|sent| windows.send(sent));
                    let _ = done.send(came);
                }
                if tells {
                    let _ = app.told.send(());
                }
            }
            // Nothing of the transaction is kept, so what the calls made of the courses seated is read again.
            Err(err) => {
                seated = ids_seated(&db).unwrap_or_default();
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

    // The page whole, as its window may see it, and the places it shows of each list.
    fn screen(&self, person: &str) -> rusqlite::Result<(Value, [HashMap<String, i64>; 2])> {
        self.read(|db| {
            let places = |by: &str, list: usize| -> rusqlite::Result<Vec<Place>> {
                let asks =
                    format!("select {PLACE} from enrolments where {by} = ?1 order by turn limit {}", SHOWN[list]);
                db.prepare_cached(&asks)?.query_map([person], Place::read)?.collect()
            };
            let (mine, class) = (places("student", MINE)?, places("teacher", CLASS)?);
            let turns = |places: &[Place]| places.iter().map(|place| (place.id.clone(), place.turn)).collect();
            let views = |places: &[Place], list: usize| places.iter().map(|place| place.view(list)).collect::<Vec<_>>();
            let page = json!({
                "caller": person,
                "all_courses": courses_shown(db)?,
                "seats_left": seats_shown(db)?,
                "mine": views(&mine, MINE),
                "my_class": views(&class, CLASS),
            });
            Ok((page, [turns(&mine), turns(&class)]))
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

    // What the registry holds for a course, for the office.
    fn registrations(&self, operator: bool, args: &[Value]) -> Result<Value, Refused> {
        if !operator {
            return Err(Refused::Forbidden);
        }
        let course = args.first().and_then(id_of).ok_or(Refused::Malformed)?;
        let registry = open(&self.registry)?;
        let held: Vec<Value> = registry
            .prepare("select enrolment, course, student from registrations where course = ?1 order by enrolment")?
            .query_map([&course], |row| {
                Ok(json!({
                    "enrolment": row.get::<_, String>(0)?,
                    "course": row.get::<_, String>(1)?,
                    "student": row.get::<_, String>(2)?,
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(json!(held))
    }

    // The registry told what the outbox holds, in the order it was written, as long as it holds any: the registry is
    // written first, and then the outbox says it was, in a transaction of the connection that writes. What stops
    // between the two is done again, and says the same.
    fn register(&self, registry: &mut Connection) -> Result<(), Refused> {
        loop {
            type Told = (i64, String, Option<String>, Option<String>, bool);
            let batch: Vec<Told> = self.read(|db| {
                db.prepare_cached("select n, enrolment, course, student, adds from outbox order by n limit 500")?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?
                    .collect()
            })?;
            let Some(last) = batch.last().map(|told| told.0) else { return Ok(()) };
            let tx = registry.transaction_with_behavior(TransactionBehavior::Immediate)?;
            for (_, enrolment, course, student, adds) in &batch {
                if *adds {
                    tx.prepare_cached(
                        "insert into registrations (enrolment, course, student) values (?1, ?2, ?3) \
                         on conflict (enrolment) do nothing",
                    )?
                    .execute(params![enrolment, course, student])?;
                } else {
                    tx.prepare_cached("delete from registrations where enrolment = ?1")?.execute([enrolment])?;
                }
            }
            tx.commit()?;
            let added: Vec<String> = batch.into_iter().filter(|told| told.4).map(|told| told.1).collect();
            let call: Call = Box::new(move |turn| {
                for enrolment in &added {
                    turn.db
                        .prepare_cached("update enrolments set registered = 1 where id = ?1")?
                        .execute([enrolment])?;
                }
                turn.db.prepare_cached("delete from outbox where n <= ?1")?.execute([last])?;
                Ok(Value::Null)
            });
            let (done, came) = oneshot::channel();
            let stopped = || Refused::Unavailable("the writer stopped".into());
            self.asked.send(Asked { call, done }).map_err(|_| stopped())?;
            came.blocking_recv().unwrap_or_else(|_| Err(stopped()))?;
        }
    }

    // A call of a window, and the frame that answers it: none of what no window of the program sends.
    async fn answer(self: &Arc<Self>, person: &str, operator: bool, text: &str) -> Option<String> {
        let said: Value = serde_json::from_str(text).ok()?;
        let (id, args) = (said["id"].clone(), said["args"].as_array()?.clone());
        let (call, person) = (said["call"].as_str()?.to_string(), person.to_string());
        let done = match call.as_str() {
            "registrations" => {
                let reads = Arc::clone(self);
                let read = spawn_blocking(move || reads.registrations(operator, &args)).await;
                read.unwrap_or_else(|err| Err(Refused::Unavailable(err.to_string())))
            }
            "open_course" | "add_seats" | "enrol" | "withdraw" | "mark" | "forget_me" => {
                let made = self.write(move |turn| match call.as_str() {
                    "open_course" => turn.open_course(operator, &args),
                    "add_seats" => turn.add_seats(operator, &args),
                    "enrol" => turn.enrol(&person, &args),
                    "withdraw" => turn.withdraw(&person, &args),
                    "mark" => turn.mark(&person, &args),
                    _ => turn.forget_me(&person),
                });
                made.await
            }
            _ => return None,
        };
        let answer = match done {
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
    // The seats of a course that changed, told to every window when the course is one of those they show.
    fn seats_changed(&mut self, course: &str, left: i64) -> rusqlite::Result<()> {
        if self.seated.contains(course) {
            let seats = json!({ "id": course, "left": left, "title": title(self.db, course)? });
            self.sends.push(Sent::All(json!({ "seats_left": { "upsert": [seats] } })));
        }
        Ok(())
    }

    // The office opens a course with its teacher.
    fn open_course(&mut self, operator: bool, args: &[Value]) -> Result<Value, Refused> {
        if !operator {
            return Err(Refused::Forbidden);
        }
        let [Value::String(title), teacher] = args else { return Err(Refused::Malformed) };
        let teacher = id_of(teacher).ok_or(Refused::Malformed)?;
        if title.is_empty() {
            return Err(Refused::Reject("a course needs a title"));
        }
        let id = new_id();
        self.db
            .prepare_cached("insert into courses (id, title, teacher) values (?1, ?2, ?3)")?
            .execute(params![id, title, teacher])?;
        let first = courses_shown(self.db)?;
        if first.iter().any(|course| course["id"].as_str() == Some(&id)) {
            self.sends.push(Sent::All(json!({ "all_courses": { "rows": first } })));
        }
        Ok(json!(id))
    }

    // The office adds seats to a course.
    fn add_seats(&mut self, operator: bool, args: &[Value]) -> Result<Value, Refused> {
        if !operator {
            return Err(Refused::Forbidden);
        }
        let [course, n] = args else { return Err(Refused::Malformed) };
        let (course, n) = (id_of(course).ok_or(Refused::Malformed)?, n.as_i64().ok_or(Refused::Malformed)?);
        if n < 1 {
            return Err(Refused::Reject("add at least one seat"));
        }
        let left: i64 = self
            .db
            .prepare_cached(
                "insert into seats (course, \"left\") values (?1, ?2) \
                 on conflict (course) do update set \"left\" = \"left\" + excluded.\"left\" returning \"left\"",
            )?
            .query_row(params![course, n], |row| row.get(0))?;
        if self.seated.len() < SEATED {
            self.seated.insert(course.clone());
        }
        self.seats_changed(&course, left)?;
        Ok(Value::Null)
    }

    // A student asks for a place in a course: a seat is taken, or the student waits. One who holds a place in the
    // course already is given no other, and is not told so.
    fn enrol(&mut self, person: &str, args: &[Value]) -> Result<Value, Refused> {
        let [course, Value::String(name)] = args else { return Err(Refused::Malformed) };
        let course = id_of(course).ok_or(Refused::Malformed)?;
        if name.is_empty() {
            return Err(Refused::Reject("write your name"));
        }
        let teacher: Option<String> = self
            .db
            .prepare_cached("select teacher from courses where id = ?1")?
            .query_row([&course], |row| row.get(0))
            .optional()?;
        let Some(teacher) = teacher else { return Err(Refused::Reject("no such course")) };
        let held = self
            .db
            .prepare_cached("select 1 from enrolments where course = ?1 and student = ?2 and state <> 'Withdrawn'")?
            .exists(params![course, person])?;
        if held {
            return Ok(Value::Null);
        }
        let left: Option<i64> = self
            .db
            .prepare_cached(
                "update seats set \"left\" = \"left\" - 1 where course = ?1 and \"left\" > 0 returning \"left\"",
            )?
            .query_row([&course], |row| row.get(0))
            .optional()?;
        let state = if left.is_some() { "Admitted" } else { "Waiting" };
        let id = new_id();
        let asked = self
            .db
            .prepare_cached(&format!(
                "insert into enrolments (id, course, teacher, student, state, name) values (?1, ?2, ?3, ?4, ?5, ?6) \
                 returning {PLACE}"
            ))?
            .query_row(params![id, course, teacher, person, state, name], Place::read)?;
        if left.is_some() {
            self.db
                .prepare_cached("insert into outbox (enrolment, course, student, adds) values (?1, ?2, ?3, 1)")?
                .execute(params![id, course, person])?;
        }
        self.sends.push(Sent::Changed(asked));
        if let Some(left) = left {
            self.seats_changed(&course, left)?;
            self.tells = true;
        }
        Ok(Value::Null)
    }

    // A student withdraws. A seat held passes to the first who waits for the course, or back to the course.
    fn withdraw(&mut self, person: &str, args: &[Value]) -> Result<Value, Refused> {
        let id = args.first().and_then(id_of).ok_or(Refused::Malformed)?;
        let Some(held) = place(self.db, &id)?.filter(|held| held.student == person) else {
            return Err(Refused::Forbidden);
        };
        if held.state == "Withdrawn" {
            return Err(Refused::Reject("already withdrawn"));
        }
        let seated = held.state == "Admitted";
        self.db.prepare_cached("update enrolments set state = 'Withdrawn' where id = ?1")?.execute([&id])?;
        let (mut promoted, mut left) = (None, None);
        if seated {
            self.db.prepare_cached("insert into outbox (enrolment, adds) values (?1, 0)")?.execute([&id])?;
            promoted = self
                .db
                .prepare_cached(&format!(
                    "update enrolments set state = 'Admitted' where turn = \
                     (select turn from enrolments where course = ?1 and state = 'Waiting' order by turn limit 1) \
                     returning {PLACE}"
                ))?
                .query_row([&held.course], Place::read)
                .optional()?;
            match &promoted {
                Some(next) => {
                    self.db
                        .prepare_cached("insert into outbox (enrolment, course, student, adds) values (?1, ?2, ?3, 1)")?
                        .execute(params![next.id, next.course, next.student])?;
                }
                None => {
                    left = self
                        .db
                        .prepare_cached(
                            "update seats set \"left\" = \"left\" + 1 where course = ?1 returning \"left\"",
                        )?
                        .query_row([&held.course], |row| row.get::<_, i64>(0))
                        .optional()?;
                }
            }
        }
        self.sends.push(Sent::Changed(Place { state: "Withdrawn".into(), ..held.clone() }));
        if let Some(next) = promoted {
            self.sends.push(Sent::Changed(next));
        }
        if let Some(left) = left {
            self.seats_changed(&held.course, left)?;
        }
        self.tells |= seated;
        Ok(Value::Null)
    }

    // The teacher of the course marks a student admitted to it, from 1 to 10.
    fn mark(&mut self, person: &str, args: &[Value]) -> Result<Value, Refused> {
        let [id, grade] = args else { return Err(Refused::Malformed) };
        let (id, grade) = (id_of(id).ok_or(Refused::Malformed)?, grade.as_i64().ok_or(Refused::Malformed)?);
        let Some(held) = place(self.db, &id)?.filter(|held| held.teacher == person) else {
            return Err(Refused::Forbidden);
        };
        if !(1..=10).contains(&grade) {
            return Err(Refused::Reject("a mark is from 1 to 10"));
        }
        if held.state != "Admitted" {
            return Err(Refused::Reject("only a student admitted is marked"));
        }
        self.db.prepare_cached("update enrolments set mark = ?2 where id = ?1")?.execute(params![id, grade])?;
        self.sends.push(Sent::Changed(Place { mark: Some(grade), ..held }));
        Ok(Value::Null)
    }

    // A student asks to be forgotten: the name and the marks go, and the place in the course stays.
    fn forget_me(&mut self, person: &str) -> Result<Value, Refused> {
        let cleared: Vec<Place> = self
            .db
            .prepare_cached(&format!(
                "update enrolments set name = null, mark = null \
                 where student = ?1 and (name is not null or mark is not null) returning {PLACE}"
            ))?
            .query_map([person], Place::read)?
            .collect::<rusqlite::Result<_>>()?;
        self.sends.extend(cleared.into_iter().map(Sent::Changed));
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
        windows.all.insert(id, Window { to: sender, shown: None, kept: Vec::new() });
        windows.of.entry(person.clone()).or_default().push(id);
        id
    };
    let (reads, whose) = (Arc::clone(&app), person.clone());
    let page = spawn_blocking(move || reads.screen(&whose)).await;
    let mut open = match page {
        Ok(Ok((page, shown))) => {
            // The places that changed while the page was read are told after it, to a window that knows what it shows.
            if let Some(window) = app.windows.lock().expect("the windows").all.get_mut(&id) {
                window.shown = Some(shown);
                for (list, place) in std::mem::take(&mut window.kept) {
                    window.tell(list, &place);
                }
            }
            to.send(Message::Text(json!({ "screen": page }).to_string().into())).await.is_ok()
        }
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
    let path = std::env::var("DATABASE").unwrap_or_else(|_| "courses.db".into());
    let registry = std::env::var("REGISTRY").unwrap_or_else(|_| "registry.db".into());
    let port = std::env::var("PORT").ok().and_then(|port| port.parse::<u16>().ok()).unwrap_or(4000);
    let db = open(&path).expect("the database opens");
    db.execute_batch(include_str!("../schema.sql")).expect("the tables are made");
    let mut office = open(&registry).expect("the registry opens");
    office.execute_batch(include_str!("../registry.sql")).expect("the registry is made");
    let (told, tells) = threads::channel();
    let (asked, waiting) = mpsc::unbounded_channel();
    let app = Arc::new(App {
        path,
        registry,
        operator_key: std::env::var("OPERATOR_KEY").unwrap_or_default(),
        asked,
        reads: Mutex::new(Vec::new()),
        windows: Mutex::new(Windows::default()),
        told: told.clone(),
    });
    let writes = Arc::clone(&app);
    std::thread::spawn(move || writer(&writes, db, waiting));
    // What a server that stopped left for the registry is told it now, and then what each commit says.
    let _ = told.send(());
    let registers = Arc::clone(&app);
    std::thread::spawn(move || {
        while tells.recv().is_ok() {
            while tells.try_recv().is_ok() {}
            if let Err(err) = registers.register(&mut office) {
                eprintln!("{err:?}");
                std::thread::sleep(std::time::Duration::from_secs(1));
                let _ = registers.told.send(());
            }
        }
    });
    let routes = Router::new().route("/live", get(live)).with_state(app);
    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into());
    // A frame goes out when it is written, and does not wait for the one before it to be acknowledged.
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await.expect("the port is free");
    let listener = listener.tap_io(|stream| {
        let _ = stream.set_nodelay(true);
    });
    println!("courses on axum, port {port}");
    axum::serve(listener, routes).await.expect("it serves");
}

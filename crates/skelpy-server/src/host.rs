//! The thread that holds the world (docs/design/foundation.md, "The parts"): every request and every frame of a
//! window that reads or changes the program is a job sent here, run one after another on the world, so nothing of it
//! is shared or locked. A job answers whoever sent it; what a window is sent goes on the window's own channel, and a
//! task of the network writes it out. Between jobs the thread waits for the next, or for what falls due on the clock.

use crate::Options;
use crate::page::{self, Sheet, digest};
use skelpy_core::check::program::Program;
use skelpy_core::log::event::record;
use skelpy_core::map::Map;
use skelpy_core::value::{Value, base64, codec};
use skelpy_runtime::world::operator::Stamp;
use skelpy_runtime::world::serve::wall_clock;
use skelpy_runtime::world::{Outcome, Thrown, World};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

/// A job for the world.
pub(crate) type Job = Box<dyn FnOnce(&mut Host) + Send>;

/// What a window's socket is told to do.
pub(crate) enum Out {
    /// Send a frame.
    Frame(Vec<u8>),
    /// Close, with this code and this reason.
    Close(u16, &'static str),
}

/// The way to the world's thread, which every task of the network holds a copy of.
#[derive(Clone)]
pub(crate) struct Handle(Sender<Job>);

impl Handle {
    /// A job run on the world, and what it gave: none once the world's thread has ended.
    pub(crate) async fn ask<R: Send + 'static>(&self, job: impl FnOnce(&mut Host) -> R + Send + 'static) -> Option<R> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        self.0
            .send(Box::new(move |host: &mut Host| {
                let _ = answer.send(job(host));
            }))
            .ok()?;
        answered.await.ok()
    }

    /// A job run on the world, whose end no one waits for.
    pub(crate) fn tell(&self, job: impl FnOnce(&mut Host) + Send + 'static) {
        let _ = self.0.send(Box::new(job));
    }
}

/// A window's socket, as the world's thread holds it: where its frames go, and the device and address it came from.
struct Window {
    out: UnboundedSender<Out>,
    token: String,
    address: String,
}

/// The world, with the windows of the server and what it works out once for each version of the program.
pub(crate) struct Host {
    pub(crate) world: World,
    pub(crate) opts: Arc<Options>,
    /// The windows open, in the order they opened.
    windows: Map<Arc<str>, Window>,
    order: Vec<Arc<str>>,
    opened: u64,
    /// The version of the page and of the program's screens a window was drawn with, for the program they were
    /// worked out for.
    versions: Option<(Arc<Program>, String, String)>,
    /// The operator's calls that wait behind another, each answered when it runs, by the id it was given.
    operator_waits: Map<String, Answered>,
    operator_calls: u64,
    /// While the log is handed to a new version, the frames the windows send, held until this server takes it back.
    held: Option<Vec<(Arc<str>, Vec<u8>)>>,
}

/// How an operator's call ended, and the services a forget asked to delete the person that have not said they did.
pub(crate) type Ended = (Outcome, Vec<String>);
type Answered = tokio::sync::oneshot::Sender<Ended>;

/// The world's thread started: it runs each job sent to the handle it gives, and what falls due on the clock, until
/// every handle is gone.
pub(crate) fn start(world: World, opts: Arc<Options>) -> Handle {
    let (jobs, queue) = std::sync::mpsc::channel::<Job>();
    let host = Host {
        world,
        opts,
        windows: Map::default(),
        order: Vec::new(),
        opened: 0,
        versions: None,
        operator_waits: Map::default(),
        operator_calls: 0,
        held: None,
    };
    std::thread::Builder::new()
        .name("skelpy-world".into())
        .spawn(move || run(host, &queue))
        .expect("a thread for the world");
    Handle(jobs)
}

fn run(mut host: Host, queue: &Receiver<Job>) {
    loop {
        // What falls due on the clock is run when it does, between jobs.
        let job = match host.due_in() {
            Some(0) => {
                host.tick();
                continue;
            }
            Some(wait) => match queue.recv_timeout(Duration::from_millis(wait)) {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => {
                    host.tick();
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match queue.recv() {
                Ok(job) => job,
                Err(_) => return,
            },
        };
        job(&mut host);
        // The jobs that came meanwhile, one after another, before the clock is looked at again.
        while let Ok(job) = queue.try_recv() {
            job(&mut host);
        }
    }
}

impl Host {
    // How long until the next thing falls due on the clock, in milliseconds: none when nothing will.
    fn due_in(&self) -> Option<u64> {
        // A world shown as it was at an instant is not running, and one that let go of its log commits nothing.
        if self.opts.at.is_some() || self.held.is_some() {
            return None;
        }
        let due = self.world.next_due()?;
        Some(u64::try_from(due - wall_clock()).unwrap_or(0))
    }

    // The clock catches up, and the windows are told what changed.
    fn tick(&mut self) {
        let before = self.world.seq();
        if let Err(thrown) = self.world.tick() {
            self.thrown(&thrown);
        }
        if self.world.seq() != before {
            self.broadcast(false, None);
        }
        self.answer_woken();
    }

    /// What stopped, in the server's log.
    pub(crate) fn thrown(&mut self, thrown: &Thrown) {
        self.world.server_log(format!("error: {}", thrown.said()));
    }

    /// The stylesheets the page loads: the program's own `app.css`, read as it is now, so `dev` serves a style as it
    /// is edited, and the style of each package it uses.
    pub(crate) fn sheets(&self) -> Vec<Sheet> {
        let mut out = Vec::new();
        if let Ok(text) = std::fs::read_to_string(self.opts.dir.join("app.css")) {
            out.push(Sheet { href: page::SHEET.into(), text });
        }
        for (name, text) in self.world.program().styles.iter() {
            out.push(Sheet {
                href: format!("{}/{}", page::STYLES, skelpy_core::url::encode_component(name)),
                text: text.clone(),
            });
        }
        out
    }

    /// The page every window opens.
    pub(crate) fn page_html(&self) -> String {
        let prog = self.world.program();
        page::page_html(&self.sheets(), &prog.sheets, &prog.fonts)
    }

    // The version of the page a window loaded, its runtime and its look, and of the program's screens as it draws them.
    fn versions(&mut self) -> (String, String) {
        let prog = self.world.shared_program().clone();
        let page = digest(&format!(
            "{}\0{}\0{}",
            skelpy_core::VERSION,
            if self.opts.embedded { self.opts.runtime.as_str() } else { "" },
            self.page_html()
        ));
        if let Some((held, held_page, drawn)) = &self.versions
            && Arc::ptr_eq(held, &prog)
            && *held_page == page
        {
            return (page, drawn.clone());
        }
        let prog_ref = self.world.program();
        let mut names: Vec<&str> = prog_ref.screens.keys().collect();
        names.sort_unstable();
        let screens: Vec<String> = names
            .iter()
            .map(|name| base64(&codec::encode(&self.world.screen_payload(name)).unwrap_or_default()))
            .collect();
        let drawn = digest(&screens.join("\0"));
        self.versions = Some((prog, page.clone(), drawn.clone()));
        (page, drawn)
    }

    /// A window opened on a socket of a device: its name, bound to the device's person.
    pub(crate) fn open(&mut self, out: UnboundedSender<Out>, token: String, address: String) -> Arc<str> {
        self.opened += 1;
        let name: Arc<str> = format!("window-{}", self.opened).into();
        self.world.bind(&name, &token);
        self.world.seen(&token);
        self.windows.insert(name.clone(), Window { out, token, address });
        self.order.push(name.clone());
        name
    }

    /// A window's socket closed: it leaves its screen, and the windows there see it go.
    pub(crate) fn close(&mut self, name: &str) {
        let Some(window) = self.windows.remove(name) else { return };
        self.order.retain(|held| &**held != name);
        let screen: Arc<str> = self.world.screen_name(name).into();
        self.world.close(name);
        self.world.leave(&window.address, &window.token);
        if self.world.shows_presence(&screen) {
            self.world.presence_moved(std::slice::from_ref(&screen));
            self.broadcast(false, Some(&screen));
        }
    }

    /// A frame of a window's socket.
    pub(crate) fn receive(&mut self, name: &Arc<str>, bytes: &[u8]) {
        if !self.windows.contains_key(name) {
            return;
        }
        if let Some(held) = &mut self.held {
            held.push((name.clone(), bytes.to_vec()));
            return;
        }
        let Ok(msg) = codec::decode(bytes) else {
            // A frame that is not a value is not from a window of this program.
            self.close_window(name, 1003);
            return;
        };
        if !matches!(msg, Value::Rec(_)) {
            return;
        }
        if let Err(thrown) = self.frame(name, &msg) {
            self.thrown(&thrown);
        }
    }

    fn frame(&mut self, name: &Arc<str>, msg: &Value) -> Result<(), Thrown> {
        match text(msg, "k") {
            "hello" => self.hello(name, msg)?,
            "suspend" => {
                self.world.suspend(name);
                let screen = self.world.screen_name(name);
                self.broadcast(false, Some(&screen));
            }
            "resume" => {
                let resumed = self.world.resume(name)?;
                self.send(name, &resumed);
                // A window that wakes is there again for the others on its screen.
                self.arrived(name);
            }
            "go" => {
                let (from, place) = (self.world.screen_name(name), self.world.place_of(name));
                // The organisation a screen of one opens in, when the window's go names it; the server checks the
                // window's person belongs to it.
                let into = msg.field("in").filter(|into| matches!(into, Value::Id(_))).cloned();
                let moved = self.world.go(name, text(msg, "name"), list(msg, "args"), true, into)?;
                let snapshot = self.world.snapshot(name, moved)?;
                self.send(name, &if moved { navigated(snapshot, "push") } else { snapshot });
                self.moved_from(name, &from, &place);
            }
            "visit" => {
                // The browser's back or forward, to an address the window was at: checked as a link is.
                let (from, place) = (self.world.screen_name(name), self.world.place_of(name));
                let back = flag(msg, "back");
                let opened = self.world.visit(name, text(msg, "path"), &texts(msg, "trail"), back)?;
                // Refused, the window stays, and the browser is put back where it was: forward again after a back.
                let snapshot = self.world.snapshot(name, true)?;
                self.send(name, &navigated(snapshot, if !opened && back { "restore" } else { "replace" }));
                self.moved_from(name, &from, &place);
            }
            "back" => {
                let (from, place) = (self.world.screen_name(name), self.world.place_of(name));
                self.world.back(name)?;
                // A back that closed a layer leaves the window where it is; one to the screen before is the browser's.
                let how = if self.world.place_of(name) == place { "replace" } else { "back" };
                let snapshot = self.world.snapshot(name, true)?;
                self.send(name, &navigated(snapshot, how));
                self.moved_from(name, &from, &place);
            }
            "audit" => {
                let screen = self.world.screen_name(name);
                self.world.audit(&screen, &texts(msg, "lines"));
            }
            "scroll" => {
                self.world.set_scroll(name, text(msg, "flow"), int(msg, "offset"))?;
                let snapshot = self.world.snapshot(name, false)?;
                self.send(name, &snapshot);
            }
            "call" => self.call(name, msg)?,
            "assign" => {
                let field = text(msg, "name");
                let value = msg.field("value").cloned().unwrap_or(Value::None);
                if let Some(wrong) = self.world.window_value_error(name, field, &value) {
                    // A window of this program sets only what its screen keeps, so this one is not one of them.
                    self.world.server_log(format!("refused a window: {wrong}"));
                    self.close_window(name, 1003);
                    return Ok(());
                }
                self.world.set_local(name, field, value)?;
                if self.world.has_presence(name, field) {
                    let screen = self.world.screen_name(name);
                    self.broadcast(false, Some(&screen));
                } else {
                    let snapshot = self.world.snapshot(name, false)?;
                    self.send(name, &snapshot);
                }
            }
            _ => {}
        }
        Ok(())
    }

    // A window says it is here: a page of another version is loaded again, keeping what it had set for the new one
    // (docs/design/updates.md); else it opens where its address says, if it may, with what it had set there, and is
    // sent its screen whole, or what changed since it last drew it when that was this version of the program.
    fn hello(&mut self, name: &Arc<str>, msg: &Value) -> Result<(), Thrown> {
        let (page, drawn) = self.versions();
        let said = text(msg, "page");
        if !said.is_empty() && said != page {
            self.send(name, &record(vec![("k", Value::text("reload"))]));
            return Ok(());
        }
        let cursor = int(msg, "seq");
        let base = flag(msg, "base");
        self.world.arrive(name, cursor);
        if let Some(Value::List(languages)) = msg.field("languages") {
            let languages: Vec<String> = languages
                .iter()
                .filter_map(|one| match one {
                    Value::Text(text) => Some(text.to_string()),
                    _ => None,
                })
                .collect();
            self.world.speaks(name, &languages);
        }
        // The address the window is at, as after a reload or a link: it opens there if it may, and at the first
        // screen if not, and then has nothing on screen to bring up to date.
        let opened = match msg.field("path") {
            Some(Value::Text(path)) => self.world.visit(name, path, &texts(msg, "trail"), false)?,
            _ => true,
        };
        // What the window had set there, when it opens where it was: it connects again, and its inputs still hold it.
        // A value its screen does not keep, or not of its kind, is left out.
        if opened && let Some(Value::Rec(kept)) = msg.field("kept") {
            for (local, value) in &kept.fields {
                if self.world.window_value_error(name, local, value).is_none() {
                    self.world.set_local(name, local, value.clone())?;
                }
            }
        }
        let said_drawn = text(msg, "drawn");
        let same = said_drawn.is_empty() || said_drawn == drawn;
        let first = if base && cursor > 0 && opened && same {
            self.world.reconnect(name, cursor)?
        } else {
            let snapshot = navigated(self.world.snapshot(name, true)?, "replace");
            with(with(snapshot, "page", Value::text(page.as_str())), "drawn", Value::text(drawn.as_str()))
        };
        self.send(name, &first);
        self.world.mark_caught_up(name);
        self.flush_tells();
        self.arrived(name);
        Ok(())
    }

    // A call of a window: answered when it ends, after what it committed is sent to the windows; one that waits behind
    // another is answered when it runs.
    fn call(&mut self, name: &Arc<str>, msg: &Value) -> Result<(), Thrown> {
        let (screen, place) = (self.world.screen_name(name), self.world.place_of(name));
        let before = self.world.seq();
        let id = text(msg, "id");
        let (outcome, kept) =
            self.world.window_call(text(msg, "name"), name, list(msg, "args"), (!id.is_empty()).then_some(id));
        if matches!(outcome, Outcome::Waiting) {
            return Ok(());
        }
        let ok = outcome.ok();
        self.finish(name, id, &outcome, before, &screen, &place)?;
        if ok {
            // What the call held of its queue is given back once its answer is sent, and the calls that waited run.
            let before = self.world.seq();
            self.world.unlock(kept);
            if self.world.seq() != before {
                self.broadcast(false, None);
            }
            self.answer_woken();
        }
        Ok(())
    }

    // A call's answer, after what it committed went to the windows, and after the window that made it is sent where it
    // went.
    fn finish(
        &mut self,
        name: &Arc<str>,
        id: &str,
        outcome: &Outcome,
        before: i64,
        screen: &str,
        place: &str,
    ) -> Result<(), Thrown> {
        if self.world.seq() != before {
            self.broadcast(false, None);
        }
        if self.windows.contains_key(name) && self.world.place_of(name) != place {
            let snapshot = navigated(self.world.snapshot(name, true)?, "push");
            self.send(name, &snapshot);
            self.moved_from(name, screen, place);
        }
        let failure = match outcome {
            Outcome::Failed(said) | Outcome::Rejected(said) => said.as_str(),
            Outcome::Done(_) | Outcome::Waiting => "",
        };
        let answer = record(vec![
            ("k", Value::text(if outcome.ok() { "ok" } else { "fail" })),
            ("id", Value::text(id)),
            ("failure", Value::text(failure)),
        ]);
        self.send(name, &answer);
        self.flush_tells();
        Ok(())
    }

    /// A call of the operator: answered when it ends, after what it committed is sent to the windows; one that waits
    /// behind another is answered when it runs.
    pub(crate) fn operator_call(
        &mut self,
        effect: &str,
        args: Vec<Value>,
        place: Option<&Value>,
        stamp: Option<&Stamp>,
    ) -> tokio::sync::oneshot::Receiver<Ended> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        self.operator_calls += 1;
        let id = format!("operator-{}", self.operator_calls);
        let before = self.world.seq();
        let forgets = (effect == "forget").then(|| args.first().cloned()).flatten();
        let outcome = self.world.operator_call(effect, args, place, stamp, Some(&id));
        if matches!(outcome, Outcome::Waiting) {
            self.operator_waits.insert(id, answer);
            return answered;
        }
        if self.world.seq() != before {
            self.broadcast(false, None);
        }
        let erasing = match &forgets {
            Some(person) if outcome.ok() => self.world.erasing(person),
            _ => Vec::new(),
        };
        let _ = answer.send((outcome, erasing));
        answered
    }

    /// The calls of windows and of the operator that waited behind another and have run since, each answered.
    pub(crate) fn answer_woken(&mut self) {
        for woken in self.world.take_woken() {
            if &*woken.window == "operator" {
                if let Some(answer) = self.operator_waits.remove(&woken.id) {
                    let _ = answer.send((woken.outcome, Vec::new()));
                }
                continue;
            }
            let window = woken.window.clone();
            if !self.windows.contains_key(&window) {
                continue;
            }
            let (screen, place) = (self.world.screen_name(&window), self.world.place_of(&window));
            let seq = self.world.seq();
            if let Err(thrown) = self.finish(&window, &woken.id, &woken.outcome, seq, &screen, &place) {
                self.thrown(&thrown);
            }
        }
    }

    // A window arrived: the others on its screen see it in their `presence`.
    fn arrived(&mut self, name: &str) {
        let screen: Arc<str> = self.world.screen_name(name).into();
        if !self.world.shows_presence(&screen) {
            return;
        }
        self.world.presence_moved(std::slice::from_ref(&screen));
        self.broadcast(false, Some(&screen));
    }

    // A window went from one place to another: the windows it left and the ones it joined see it go and come.
    fn moved_from(&mut self, name: &str, from: &str, place: &str) {
        if self.world.place_of(name) == place {
            return;
        }
        let to = self.world.screen_name(name);
        let mut told: Vec<Arc<str>> = vec![from.into()];
        if to != from {
            told.push(to.into());
        }
        told.retain(|screen| self.world.shows_presence(screen));
        if told.is_empty() {
            return;
        }
        self.world.presence_moved(&told);
        for screen in &told {
            self.broadcast(false, Some(screen));
        }
    }

    /// What changed, sent to each window that is awake, or only to those on a screen.
    pub(crate) fn broadcast(&mut self, full: bool, only: Option<&str>) {
        let Host { world, windows, order, opts, .. } = self;
        let slow = opts.slow;
        world.fanout(|world| {
            for name in order.iter() {
                if !world.is_awake(name) || only.is_some_and(|screen| world.screen_name(name) != screen) {
                    continue;
                }
                match world.snapshot(name, full) {
                    Ok(snapshot) => {
                        if let Some(window) = windows.get(name) {
                            put(window, world, &snapshot, slow);
                        }
                    }
                    Err(thrown) => world.server_log(format!("error: {}", thrown.said())),
                }
            }
        });
    }

    // A tell goes to the window of the session it was said to, and to no other: a download, a focus, or a move meant for
    // one person never reaches the next window that happens to be flushed. One whose window is gone is dropped.
    fn flush_tells(&mut self) {
        for tell in self.world.take_tells() {
            let told = record(vec![
                ("k", Value::text("tell")),
                ("op", Value::text(tell.op.as_str())),
                ("arg", Value::text(tell.arg.as_str())),
                ("args", Value::List(tell.args.into())),
            ]);
            self.send(&tell.who, &told);
        }
    }

    /// The log let go of, for a new version: what was committed is on disk, the clock stops, and what the windows send
    /// is held.
    pub(crate) fn let_go(&mut self) {
        self.held = Some(Vec::new());
        self.world.close_log();
    }

    /// The log taken back, when the new version could not open it: this server goes on, with its clock and what the
    /// windows sent meanwhile.
    pub(crate) fn resume(&mut self, log: &std::path::Path, holder: &str) -> Result<(), String> {
        self.world.reopen_log(log).map_err(|why| why.join("\n"))?;
        self.world.announce(holder)?;
        for (name, bytes) in self.held.take().unwrap_or_default() {
            self.receive(&name, &bytes);
        }
        Ok(())
    }

    /// Every window closed, to connect again to the new version that took the log.
    pub(crate) fn close_all(&mut self) {
        for window in self.windows.values() {
            let _ = window.out.send(Out::Close(1012, "the server restarts"));
        }
    }

    /// A frame to one window.
    pub(crate) fn send(&self, name: &str, value: &Value) {
        if let Some(window) = self.windows.get(name) {
            put(window, &self.world, value, self.opts.slow);
        }
    }

    /// A window's socket closed by the server, with a code.
    pub(crate) fn close_window(&self, name: &str, code: u16) {
        if let Some(window) = self.windows.get(name) {
            let _ = window.out.send(Out::Close(code, ""));
        }
    }

    /// The windows of devices that are not their person any more: closed, and they come back as strangers.
    pub(crate) fn close_signed_out(&self) {
        for (name, window) in &self.windows {
            if self.world.signed_out(&window.token) {
                self.close_window(name, 1000);
            }
        }
    }
}

// A frame on a window's channel: under `--slow`, what changed of the others' presence is left out of a frame larger
// than the slow link carries at once.
fn put(window: &Window, world: &World, value: &Value, slow: bool) {
    let thinned;
    let value = if slow {
        thinned = crate::live::thin(world, value);
        &thinned
    } else {
        value
    };
    match codec::encode(value) {
        Ok(bytes) => {
            let _ = window.out.send(Out::Frame(bytes));
        }
        Err(_) => {
            let _ = window.out.send(Out::Close(1009, ""));
        }
    }
}

// A snapshot with how the window moved, for its browser's history: `push` an address after the one it is at, `back`
// to the one before, `restore` the one it left by a back that was refused, or `replace` the one it is at.
fn navigated(snapshot: Value, how: &str) -> Value {
    if matches!(snapshot.field("k"), Some(Value::Text(_))) { with(snapshot, "nav", Value::text(how)) } else { snapshot }
}

// A record with a field set.
fn with(value: Value, name: &str, set: Value) -> Value {
    match value {
        Value::Rec(rec) => {
            let mut fields: Vec<(Arc<str>, Value)> =
                rec.fields.iter().filter(|(held, _)| &**held != name).cloned().collect();
            fields.push((name.into(), set));
            Value::Rec(Arc::new(skelpy_core::value::Rec::sorted(fields)))
        }
        other => other,
    }
}

fn text<'v>(msg: &'v Value, name: &str) -> &'v str {
    match msg.field(name) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

fn int(msg: &Value, name: &str) -> i64 {
    match msg.field(name) {
        Some(Value::Int(n)) => *n,
        _ => 0,
    }
}

fn flag(msg: &Value, name: &str) -> bool {
    matches!(msg.field(name), Some(Value::Bool(true)))
}

fn list(msg: &Value, name: &str) -> Vec<Value> {
    match msg.field(name) {
        Some(Value::List(items)) => items.iter().cloned().collect(),
        _ => Vec::new(),
    }
}

fn texts(msg: &Value, name: &str) -> Vec<String> {
    list(msg, name)
        .into_iter()
        .filter_map(|item| match item {
            Value::Text(text) => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

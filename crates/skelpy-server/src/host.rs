//! The thread that holds the world (docs/design/foundation.md, "The parts"): every request and every frame of a
//! window that reads or changes the program is a job sent here, run one after another on the world, so nothing of it
//! is shared or locked. A job answers whoever sent it; what a window is sent goes on the window's own channel, and a
//! task of the network writes it out. Between jobs the thread waits for the next, or for what falls due on the clock.

use crate::Options;
use crate::cluster::Link;
use crate::compiled::{Compiled, Packed};
use crate::live::{Line, Out, Received};
use crate::page::{self, Sheet, digest};
use skelpy_core::bounds::{HEARD_AT_ONCE, HEARD_AWAY_MOST};
use skelpy_core::check::program::Program;
use skelpy_core::log::event::record;
use skelpy_core::map::Map;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::log::lock::{Handing, Lock};
use skelpy_runtime::outside::{Answer, Ask, Fault};
use skelpy_runtime::world::operator::Stamp;
use skelpy_runtime::world::serve::{Delivered, GateAway, wall_clock};
use skelpy_runtime::world::window::Visit;
use skelpy_runtime::world::{Elsewhere, Outcome, Tell, Thrown, UpTo, World};
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tokio::sync::OwnedSemaphorePermit;

/// A job for the world, and whether it is done though the log is let go of, as what hands it over is; any other waits
/// then until the log is taken back, or goes with this server, unanswered, when a new version took it.
pub(crate) struct Job {
    run: Box<dyn FnOnce(&mut Host) + Send>,
    always: bool,
}

impl Job {
    fn new(run: impl FnOnce(&mut Host) + Send + 'static) -> Job {
        Job { run: Box::new(run), always: false }
    }
}

/// How long a turn takes jobs before it ends, and what it committed is written, sent, and answered: four times as long
/// as the last turn's write took, within these, so a server whose disk is slow spends most of its time on calls and one
/// whose disk is fast answers soon. A turn ends before when no job waits, or when it made this much for the windows.
const TURN_LEAST: Duration = Duration::from_millis(10);
const TURN_MOST: Duration = Duration::from_millis(100);
const TURN_BYTES: usize = 16 << 20;

/// How long a window types before the call of an input that calls as it is typed runs, and under `--slow`.
const LIVE_PAUSE: Duration = Duration::from_millis(40);
const LIVE_SLOW: Duration = Duration::from_millis(350);

/// The way to the world's thread, which every task of the network holds a copy of.
#[derive(Clone)]
pub(crate) struct Handle(pub(crate) Sender<Job>);

impl Handle {
    /// A job run on the world, and what it gave: none when it was not run, as the server gave its log to a new version.
    pub(crate) async fn ask<R: Send + 'static>(&self, job: impl FnOnce(&mut Host) -> R + Send + 'static) -> Option<R> {
        self.asked(job, false).await
    }

    /// A job run on the world though its log is let go of, and what it gave.
    pub(crate) async fn ask_always<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Host) -> R + Send + 'static,
    ) -> Option<R> {
        self.asked(job, true).await
    }

    async fn asked<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Host) -> R + Send + 'static,
        always: bool,
    ) -> Option<R> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        let run = move |host: &mut Host| {
            let answered = job(host);
            // Answered once what the turn committed is on disk.
            host.later(move || {
                let _ = answer.send(answered);
            });
        };
        self.0.send(Job { always, ..Job::new(run) }).ok()?;
        answered.await.ok()
    }

    /// A job run on the world, whose end no one waits for.
    pub(crate) fn tell(&self, job: impl FnOnce(&mut Host) + Send + 'static) {
        let _ = self.0.send(Job::new(job));
    }

    /// A job run on the world though its log is let go of, whose end no one waits for.
    pub(crate) fn tell_always(&self, job: impl FnOnce(&mut Host) + Send + 'static) {
        let _ = self.0.send(Job { always: true, ..Job::new(job) });
    }
}

/// A window's socket, as the world's thread holds it: where its frames go, the device and address it came from, and
/// whether it said `hello` to the program that runs. Until it does, on a new socket or after the program was swapped
/// under it, it is sent nothing of its screen, and what it sends is not read: it is of the program before, and the
/// window sends again what was not answered.
struct Window {
    line: Line,
    token: String,
    address: String,
    /// While it does not take what it is sent: whether a patch was not sent it, which its screen whole then makes good,
    /// and the frames it sent, run once it does.
    missed: bool,
    waiting: VecDeque<Received>,
    greeted: bool,
    /// The version of its page, when its socket said it in its address, as a page of compiled screens does: such a
    /// window is not told the version, and says none in its hello.
    page: Option<String>,
    /// Where its browser is: the address of the screen it was last sent whole, and how many were behind it.
    at: (String, usize),
    /// The calls of its that ran on other nodes, by their ids, each with its node and who made it, until the window says
    /// it heard the answer and that node is told: `HEARD_AWAY_MOST` of them, and none of a server that is no node.
    away: Map<String, (String, Value)>,
}

/// The page every window opens, as it was worked out for a program.
pub(crate) struct Page {
    of: Arc<Program>,
    /// The stylesheets it loads, each its address and its text.
    pub(crate) sheets: Vec<(String, Packed)>,
    /// What the browser is given.
    pub(crate) html: Packed,
    /// The page asked at the address of a screen, by the screen's name, where it is another: one of compiled screens
    /// asks for the module of that screen beside its own.
    at: Vec<(String, Packed)>,
    /// The compiled screens of the program, when the page is of them.
    pub(crate) compiled: Option<Compiled>,
    /// What says a window loaded this page: its runtime and its look, with the stylesheets served at an address that
    /// does not change with them.
    pub(crate) version: String,
}

impl Page {
    /// What the browser is given at an address of the program: the page, which asks for the module of the screen the
    /// address names when its screens are compiled.
    pub(crate) fn html_at(&self, screen: Option<&str>) -> &Packed {
        let at = screen.and_then(|screen| self.at.iter().find(|(name, _)| name == screen));
        at.map_or(&self.html, |(_, html)| html)
    }
}

/// The world, with the windows of the server and what it works out once for each version of the program.
pub(crate) struct Host {
    pub(crate) world: World,
    pub(crate) opts: Arc<Options>,
    /// Which of the nodes its server hosts this is, and where its log is, when it keeps one.
    at: usize,
    log: Option<PathBuf>,
    /// What this server says of itself in the log's holder.
    holder: String,
    /// The way back to this thread, for what is done off it, and where that is done.
    jobs: Sender<Job>,
    net: tokio::runtime::Handle,
    /// The windows open, in the order they opened.
    windows: Map<Arc<str>, Window>,
    order: Vec<Arc<str>>,
    opened: u64,
    /// The hash of what the program decides of what a window holds, for the program it was worked out for.
    decided: Option<(Arc<Program>, String)>,
    /// The page of a built server, for the program it was worked out for.
    page: Option<Arc<Page>>,
    /// The calls of the operator and of the gates that wait, behind another call or off the world for another system,
    /// each answered when it ends, by the number it was given here, which is of this process alone; and the last given.
    waits: Map<u64, Answered>,
    asked: u64,
    /// The calls of inputs that call as they are typed, by the window and the input: the last turn typed, and its call
    /// while it waits for the typing to pause.
    live: Map<(Arc<str>, String), (i64, Option<Value>)>,
    /// Where the server stands in preparing to let go of its log; and how many asks of calls are with other systems,
    /// which it waits for.
    leaving: Leaving,
    asking: usize,
    /// While the log is let go of for a new version, the jobs that came, held until this server takes it back.
    held: Option<Vec<Job>>,
    /// What the turn sends the windows, and the answers it gives, held until what it committed is on disk; the bytes of
    /// it, and how long a turn is now.
    out: Vec<(Line, Out)>,
    replies: Vec<Reply>,
    made: usize,
    turn: Duration,
    /// For a server that says no cause, as a built one, the commits of a turn go to the windows as one patch: where
    /// the log stood when the turn began, and what each window is told of its calls after that patch.
    merging: bool,
    turn_from: Option<i64>,
    after: Vec<(Line, Out)>,
    /// The windows a call of the turn moved to another screen: each is sent that screen whole at the end of the turn,
    /// with all the turn changed, and nothing of it before.
    moved: Vec<Arc<str>>,
    /// On a node hosted beside others, how far it was when it last gave them what it holds; and whether the turn took
    /// what another gave, which the windows are told of at its end.
    given_at: Option<UpTo>,
    took: bool,
    /// On a node of a cluster, the way to the others, and for each window, the calls it sends to the nodes of their
    /// domains, one after another, each once the one before it is answered, so they run in the order it made them.
    cluster: Option<Arc<Link>>,
    forwarding: Map<Arc<str>, Away>,
    /// The room of the frame now run, which a call sent to another node keeps until it is answered.
    room: Option<OwnedSemaphorePermit>,
    /// Under `skelpy dev`, what is wrong with the program as it is written now, or nothing.
    mistake: String,
    /// While the disk refuses the log: when it is asked again.
    again: Option<Instant>,
    /// When it last refused a commit, and how long it is left alone since.
    refused: Option<(Instant, Duration)>,
}

/// How long a disk that refused a commit is left alone before it is asked again, from the least to the most: twice as
/// long as the time before when that was a moment ago, since the log is read again each time.
const AGAIN_LEAST: Duration = Duration::from_millis(500);
const AGAIN_MOST: Duration = Duration::from_secs(30);

/// A call of a window sent to the node of its domain.
struct Forwarded {
    effect: String,
    away: Elsewhere,
    args: Vec<Value>,
    id: String,
    /// The room its frame takes, so a window sends another node no more at once than it sends this one.
    taken: Option<OwnedSemaphorePermit>,
}

// A call sent to a node hosted beside this one, until that node answers it. A node may let go of the answer instead,
// as one whose disk refused the turn the call ran in and that read its log again does: the node that sent the call is
// told then, and tells its window that the call failed, as of a node that does not answer, so that the window's next
// calls for other nodes go.
struct Unanswered {
    by: Handle,
    window: Arc<str>,
    id: String,
    said: String,
    answered: bool,
}

impl Drop for Unanswered {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        let (window, id, said) = (self.window.clone(), std::mem::take(&mut self.id), std::mem::take(&mut self.said));
        self.by.tell(move |host| {
            host.world.server_log(said);
            host.forwarded(&window, &id, &Outcome::Failed("unavailable".into()), Vec::new());
        });
    }
}

/// The calls of a window that are for other nodes: whether one is there, the room it keeps until it is answered, and
/// those that wait for its answer.
#[derive(Default)]
struct Away {
    there: bool,
    taken: Option<OwnedSemaphorePermit>,
    waiting: VecDeque<Forwarded>,
}

/// Where a server stands in preparing to let go of its log for a new version.
enum Leaving {
    /// It does not.
    No,
    /// It prepares to: who is told once no call waits for another system.
    Preparing(Ready),
    /// It may let go of it, and said so.
    Ready,
}

/// Who is told that a server may let go of its log.
type Ready = Box<dyn FnOnce() + Send>;

/// An answer the turn gives once what it committed is on disk.
type Reply = Box<dyn FnOnce() + Send>;

/// How a call of the operator, of a gate, or of another node ended: its outcome, how far this server's log was when it
/// did, which another node waits for its copy to hold, and what it tells the window of that node that made it.
pub(crate) struct Ended {
    pub(crate) outcome: Outcome,
    pub(crate) up_to: UpTo,
    pub(crate) told: Vec<Tell>,
}
/// Who is given how a call ended.
pub(crate) type Answered = Box<dyn FnOnce(Ended) + Send>;

/// One who is given how a call ended, and where that is waited for.
pub(crate) fn answering() -> (Answered, Answering<Ended>) {
    let (answer, answered) = tokio::sync::oneshot::channel();
    let answer = Box::new(move |ended: Ended| {
        let _ = answer.send(ended);
    });
    (answer, answered)
}

/// How a gate's message ended: whether it was taken before by its key, and what its sender is told of one that says
/// nothing a gate runs.
pub(crate) type GateEnded = (Ended, bool, Option<String>);
/// Where an answer given later is waited for.
type Answering<T> = tokio::sync::oneshot::Receiver<T>;

/// The thread of the world of a node the server hosts started, by which of them it is: it runs each job sent to the
/// handle it gives, and what falls due on the clock, until every handle is gone.
pub(crate) fn start(
    mut world: World,
    opts: Arc<Options>,
    holder: String,
    net: tokio::runtime::Handle,
    cluster: Option<Arc<Link>>,
    at: usize,
) -> Handle {
    let (jobs, queue) = std::sync::mpsc::channel::<Job>();
    // The commits of a turn share one wait for the disk, and nothing of them goes out before; what is asked of other
    // systems is asked off this thread, and a checkpoint is written off it.
    world.hold_commits();
    world.ask_off_world();
    world.log_off_world();
    let merging = !world.dev.causes;
    let log = opts.log_of(at);
    let host = Host {
        world,
        opts,
        at,
        log,
        holder,
        jobs: jobs.clone(),
        net,
        windows: Map::default(),
        order: Vec::new(),
        opened: 0,
        decided: None,
        page: None,
        waits: Map::default(),
        asked: 0,
        leaving: Leaving::No,
        asking: 0,
        held: None,
        live: Map::default(),
        out: Vec::new(),
        replies: Vec::new(),
        made: 0,
        turn: TURN_LEAST,
        merging,
        given_at: None,
        took: false,
        turn_from: None,
        after: Vec::new(),
        moved: Vec::new(),
        cluster,
        forwarding: Map::default(),
        room: None,
        mistake: String::new(),
        again: None,
        refused: None,
    };
    std::thread::Builder::new()
        .name("skelpy-world".into())
        .stack_size(skelpy_runtime::THREAD_STACK)
        .spawn(move || run(host, &queue))
        .expect("a thread for the world");
    Handle(jobs)
}

// Turn after turn: what fell due on the clock, then the jobs that wait, in the order they came, until none does or the
// turn has run as long as one does; then what those made fall due at once, as the `after 0.ms` of a call, which is of
// the turn that asked for it; and then its end. So neither the clock nor a window that sends without end holds up the
// answers of the others, nor what the turn made for them, and a window is told what a call and what it had the clock
// do changed together.
fn run(mut host: Host, queue: &Receiver<Job>) {
    loop {
        let (first, due) = match host.due_in() {
            Some(0) => (queue.try_recv().ok(), true),
            Some(wait) => match queue.recv_timeout(Duration::from_millis(wait)) {
                Ok(job) => (Some(job), false),
                Err(RecvTimeoutError::Timeout) => (None, true),
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match queue.recv() {
                Ok(job) => (Some(job), false),
                Err(_) => return,
            },
        };
        let began = Instant::now();
        host.begin();
        if due {
            host.tick();
        }
        let mut next = first;
        let ran = next.is_some();
        while let Some(job) = next {
            host.run(job);
            next = if host.turn_over(began) { None } else { queue.try_recv().ok() };
        }
        if ran && host.due_in() == Some(0) && !host.turn_over(began) {
            host.tick();
        }
        host.settle();
    }
}

impl Host {
    fn run(&mut self, job: Job) {
        match &mut self.held {
            Some(held) if !job.always => held.push(job),
            _ => (job.run)(self),
        }
    }

    // How long until the next thing falls due on the clock, in milliseconds: none when nothing will.
    fn due_in(&self) -> Option<u64> {
        // A world shown as it was at an instant is not running, and one that let go of its log commits nothing.
        if self.opts.at.is_some() || self.held.is_some() {
            return None;
        }
        // Nothing falls due while the disk refuses the log, but asking it again.
        if let Some(again) = self.again {
            let wait = again.saturating_duration_since(Instant::now());
            return Some(u64::try_from(wait.as_micros().div_ceil(1000)).unwrap_or(u64::MAX));
        }
        let due = self.world.next_due()?;
        Some(u64::try_from(due - wall_clock()).unwrap_or(0))
    }

    // Whether the turn that began then ends now.
    fn turn_over(&self, began: Instant) -> bool {
        self.made >= TURN_BYTES || began.elapsed() >= self.turn
    }

    /// The end of a turn: what it committed on disk with one wait, what that sent delivered, and then what the turn
    /// sends the windows and the answers it gives go out; what its calls asked of other systems is asked. A turn whose
    /// commits the disk refused answers none of it, and its log is read again, so nobody is shown what it does not hold.
    fn settle(&mut self) {
        let mut before = self.world.seq();
        self.made = 0;
        let writing = Instant::now();
        if self.world.write_held().is_err() {
            self.out.clear();
            self.after.clear();
            self.replies.clear();
            self.moved.clear();
            if !self.read_again() {
                self.close_all(1011, "the log could not be written");
                for (to, out) in self.out.drain(..) {
                    to.send(out);
                }
                return;
            }
            before = self.world.seq();
        }
        self.turn = (writing.elapsed() * 4).clamp(TURN_LEAST, TURN_MOST);
        // What was delivered once the turn was on disk committed too, and the windows are told.
        if self.world.seq() != before {
            self.committed();
            self.answer_woken();
        }
        // What the node holds now is given to the nodes hosted beside it, before a call one of them sent is answered,
        // and what they hold is taken with it, as its windows read it from now.
        if self.give() {
            self.take_beside();
        }
        // A turn's commits as one patch, with what it took of the nodes hosted beside this one, before what each
        // window is told of its own calls.
        let committed = self.turn_from.take().filter(|from| self.world.seq() != *from);
        if let Some(from) = committed {
            self.world.changed_since(from);
        }
        self.arrive();
        if committed.is_some() || std::mem::take(&mut self.took) {
            self.broadcast(None);
        }
        // Who is on each screen and what they set there, in one patch for each window that was not told by then.
        for screen in self.world.take_presences() {
            self.world.presence_told(&screen);
            self.broadcast(Some(&screen));
        }
        for (to, out) in self.out.drain(..).chain(self.after.drain(..)) {
            to.send(out);
        }
        for reply in self.replies.drain(..) {
            reply();
        }
        self.dispatch();
        self.may_leave();
    }

    // The one that asked for the log told that the server may let go of it, once it prepared to: when no call waits for
    // what it asked, nor holds an answer and has not ended. It may from then on, since a call that asked nothing by
    // then asks nothing while the server prepares to leave.
    fn may_leave(&mut self) {
        if self.asking > 0 || self.world.between_answers() {
            return;
        }
        match std::mem::replace(&mut self.leaving, Leaving::No) {
            Leaving::Preparing(ready) => {
                self.leaving = Leaving::Ready;
                ready();
            }
            other => self.leaving = other,
        }
    }

    /// The log let go of, by a server that said it may: what was committed is on disk, the clock stops, and what comes
    /// is held.
    ///
    /// # Errors
    /// When the server did not say so, keeps no log, or its disk refused: it goes on with the log.
    pub(crate) fn let_go(&mut self) -> Result<Handing, String> {
        if !matches!(self.leaving, Leaving::Ready) {
            return Err("the server did not prepare to let go of its log".into());
        }
        let Some(lock) = self.world.close_log() else { return Err("the server keeps no log".into()) };
        self.leaving = Leaving::No;
        self.held = Some(Vec::new());
        lock.hand().map_err(|(lock, why)| {
            // It holds the log still, and goes on with it.
            Handle(self.jobs.clone()).tell_always(move |host| {
                if let Err(why) = host.resume(lock) {
                    crate::hand::stop(&why);
                }
            });
            why.to_string()
        })
    }

    // A turn begins: where the log stands, for the one patch of its commits.
    fn begin(&mut self) {
        if self.merging && self.turn_from.is_none() {
            self.turn_from = Some(self.world.seq());
        }
    }

    /// What a commit changed goes to the windows: at once under `skelpy dev`, whose patches say each one's cause, and
    /// as one patch at the end of the turn for a server that says none.
    pub(crate) fn committed(&mut self) {
        if !self.merging {
            self.broadcast(None);
        }
        // On a node of a cluster, what the commit sends the others goes at once.
        if let Some(link) = &self.cluster {
            link.kick.notify_one();
        }
    }

    /// The node goes on among those hosted beside it, once they are all known: it gives them all it holds, whatever
    /// it gave while it knew none of them, when a first turn of its own came before, and takes what they gave by then.
    pub(crate) fn meet(&mut self) {
        self.given_at = None;
        if self.give() {
            self.take_beside();
        }
    }

    /// All of what this node holds given to the nodes hosted beside it, when it committed since it last did: whether
    /// it was.
    pub(crate) fn give(&mut self) -> bool {
        let Some(link) = &self.cluster else { return false };
        let up_to = self.world.up_to();
        if self.given_at == Some(up_to) {
            return false;
        }
        let Some(whole) = self.world.whole() else { return false };
        self.given_at = Some(up_to);
        link.give(whole);
        true
    }

    /// What the nodes hosted beside this one hold taken as this node's copies of them: its windows are told what
    /// changed at the end of the turn, with what the turn committed.
    pub(crate) fn take_beside(&mut self) {
        let Some(link) = self.cluster.clone() else { return };
        if link.shown().is_some_and(|shown| self.world.take_shown(&shown)) {
            link.copied();
            if self.merging {
                self.took = true;
            } else {
                self.broadcast(None);
            }
        }
    }

    /// An answer given once what the turn committed is on disk.
    pub(crate) fn later(&mut self, reply: impl FnOnce() + Send + 'static) {
        self.replies.push(Box::new(reply));
    }

    // What the calls that wait asked of other systems, each done off this thread, and its answer given back to the world
    // here, which runs the call again with it.
    fn dispatch(&mut self) {
        for (ticket, ask) in self.world.take_asks() {
            // A write is done once by its key, by this server or the next, so it is not waited for.
            let of_call = matches!(ask, Ask::Read { .. } | Ask::Answer { .. });
            self.asking += usize::from(of_call);
            let handle = Handle(self.jobs.clone());
            self.net.spawn_blocking(move || {
                let answer = ask.perform();
                handle.tell(move |host| {
                    host.asking -= usize::from(of_call);
                    host.answered(ticket, answer);
                });
            });
        }
    }

    // What another system answered a call that waits: the call runs again, and what it committed is sent, and it is
    // answered when it ends.
    fn answered(&mut self, ticket: u64, answer: Result<Answer, Fault>) {
        let before = self.world.seq();
        self.world.answered(ticket, answer);
        if self.world.seq() != before {
            self.committed();
        }
        self.answer_woken();
    }

    // The log read again once the disk refused a commit, by the program that runs: the windows stay, are told where the
    // log stands, and send again what was not answered, which is refused until the disk takes the log. False when it
    // does not read, or was read a moment ago: then the world holds what the log does not, and is shown to nobody.
    fn read_again(&mut self) -> bool {
        if self.again.is_some_and(|again| Instant::now() < again) {
            return false;
        }
        let now = Instant::now();
        let wait = match self.refused {
            Some((last, wait)) if now.duration_since(last) < AGAIN_MOST * 2 => (wait * 2).min(AGAIN_MOST),
            _ => AGAIN_LEAST,
        };
        self.refused = Some((now, wait));
        self.again = Some(now + wait);
        let Some(open) = self.opts.open.clone() else { return false };
        match (open.0)(self.world.shared_program(), self.world.lock(), self.at) {
            Ok(world) => {
                self.goes_on(world);
                true
            }
            Err(why) => {
                self.world.server_log(format!("the log could not be read again: {why}"));
                false
            }
        }
    }

    // The clock catches up, and the windows are told what changed; while the disk refuses the log, it is asked whether
    // it takes it now.
    fn tick(&mut self) {
        let before = self.world.seq();
        if self.world.unwritten().is_none() {
            self.again = None;
            if let Err(thrown) = self.world.tick() {
                self.thrown(&thrown);
            }
        } else if self.world.write_again() {
            self.again = None;
        } else if !self.world.to_read_again() {
            self.again = Some(Instant::now() + self.refused.map_or(AGAIN_LEAST, |(_, wait)| wait));
        }
        if self.world.seq() != before {
            self.committed();
        }
        self.answer_woken();
    }

    /// What stopped, in the server's log.
    pub(crate) fn thrown(&mut self, thrown: &Thrown) {
        self.world.server_log(format!("error: {}", thrown.said()));
    }

    // The stylesheets the page loads: the program's own `app.css`, and the style of each package it uses.
    fn sheets(&self) -> Vec<Sheet> {
        let mut out = Vec::new();
        if let Ok(Some(text)) = self.opts.files.0.read("app.css") {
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

    /// The page every window opens, with its stylesheets and its version. `dev` reads the files as they are now, so it
    /// serves a style as it is edited; a built server carries its files, which are what they were while it runs, so it
    /// works its page out once for a program, and not for every window that opens, and compresses it once. The page of
    /// a built server is of compiled screens when every screen of its program is compiled (`crate::compiled`), and
    /// else the window of today: its version is then of the module of the page too, which its address in the page
    /// says, and not of the modules of the screens, which a window is sent anew without loading its page again.
    pub(crate) fn page(&mut self) -> Arc<Page> {
        let prog = self.world.shared_program();
        if let Some(page) = self.page.as_ref().filter(|page| Arc::ptr_eq(&page.of, prog)) {
            return page.clone();
        }
        let built = self.opts.embedded;
        let sheets = self.sheets();
        let compiled = if built { Compiled::of(prog) } else { None };
        // The version of a page of compiled screens is of the page before its version is written in it.
        let html = match &compiled {
            Some(compiled) => compiled.html(prog, &sheets, None, ""),
            None => page::page_html(prog, &sheets),
        };
        let styles: Vec<&str> = sheets.iter().map(|sheet| sheet.text.as_str()).collect();
        let version = digest(&format!(
            "{}\0{}\0{html}\0{}",
            skelpy_core::VERSION,
            if built && compiled.is_none() { std::str::from_utf8(page::RUNTIME_JS.plain).unwrap_or("") } else { "" },
            styles.join("\0")
        ));
        let packed = |text: String| if built { Packed::of(text.as_bytes()) } else { Packed::plain(text) };
        // A page of compiled screens says its version with its socket, and is kept by the browser, which asks about
        // it with a tag of its bytes.
        let (html, at) = match &compiled {
            Some(compiled) => {
                let kept = |screen| packed(compiled.html(prog, &sheets, screen, &version)).tagged();
                let at = prog.screens.keys().map(|screen| (screen.to_string(), kept(Some(screen)))).collect();
                (kept(None), at)
            }
            None => (packed(html), Vec::new()),
        };
        let page = Arc::new(Page {
            of: prog.clone(),
            html,
            at,
            compiled,
            version,
            sheets: sheets.into_iter().map(|sheet| (sheet.href, packed(sheet.text))).collect(),
        });
        if built {
            self.page = Some(page.clone());
        }
        page
    }

    // What a window's screen and its values were worked out by: what the program decides of them, the log its commits
    // are numbered in, and its person. What a window holds is good only for a server that says the same.
    fn drawn_by(&mut self, name: &str) -> String {
        let prog = self.world.shared_program();
        let decided = match &self.decided {
            Some((held, decided)) if Arc::ptr_eq(held, prog) => decided.clone(),
            _ => {
                let decided = digest(&skelpy_core::check::decided::decided(prog));
                self.decided = Some((prog.clone(), decided.clone()));
                decided
            }
        };
        digest(&format!("{decided}\0{}\0{}", self.world.log_name(), self.world.session(name, None).key()))
    }

    /// A window opened on a socket of a device: its name, bound to the device's person.
    pub(crate) fn open(&mut self, line: Line, token: String, address: String, page: Option<String>) -> Arc<str> {
        self.opened += 1;
        let name: Arc<str> = format!("window-{}", self.opened).into();
        self.world.bind(&name, &token);
        self.world.seen(&token);
        let window = Window {
            line,
            token,
            address,
            missed: false,
            waiting: VecDeque::new(),
            greeted: false,
            page,
            at: Default::default(),
            away: Map::default(),
        };
        self.windows.insert(name.clone(), window);
        self.order.push(name.clone());
        name
    }

    /// A window gone, by its socket or by the server: it leaves its screen, and the windows there see it go.
    pub(crate) fn close(&mut self, name: &str) {
        let Some(window) = self.windows.remove(name) else { return };
        self.order.retain(|held| &**held != name);
        self.live.retain(|(held, _), _| &**held != name);
        // The calls it made for other nodes that wait behind one that is there still go, each in its turn, as the
        // calls it made for this node ran when they came.
        if self.forwarding.get(name).is_some_and(|sent| !sent.there) {
            self.forwarding.remove(name);
        }
        let screen: Option<Arc<str>> = self.world.is_awake(name).then(|| self.world.screen_name(name).into());
        self.world.close(name);
        self.world.leave(&window.address, &window.token);
        if let Some(screen) = screen {
            self.world.presence_moved(&[screen]);
        }
    }

    /// A frame of a window's socket. One of a window that does not take what it is sent waits until it does, so what it
    /// is answered is bounded too.
    pub(crate) fn receive(&mut self, name: &Arc<str>, received: Received) {
        let Some(window) = self.windows.get_mut(name) else { return };
        if window.missed || !window.waiting.is_empty() || window.line.full() {
            window.waiting.push_back(received);
            return;
        }
        self.run_frame(name, received);
    }

    fn run_frame(&mut self, name: &Arc<str>, received: Received) {
        let Ok(msg) = codec::decode(&received.bytes) else {
            // A frame that is not a value is not from a window of this program.
            self.close_window(name, 1003, "");
            return;
        };
        if !matches!(msg, Value::Rec(_)) {
            return;
        }
        if let Some(window) = self.windows.get_mut(name)
            && !window.greeted
        {
            if text(&msg, "k") != "hello" {
                return;
            }
            window.greeted = true;
        }
        self.room = Some(received.taken);
        if let Err(thrown) = self.frame(name, &msg) {
            self.thrown(&thrown);
        }
        self.room = None;
    }

    /// A window that did not take what it was sent has taken half of it: it is sent its screen whole, as it is now, when
    /// a patch was not sent it, and the frames it sent meanwhile are run, until as much waits for it again.
    pub(crate) fn took(&mut self, name: &Arc<str>) {
        let Some(window) = self.windows.get_mut(name) else { return };
        if window.line.full() {
            return;
        }
        // One that is hidden, or has not said where it is, is sent what it missed when it wakes or does.
        if std::mem::take(&mut window.missed) && self.world.is_awake(name) {
            match self.world.snapshot(name, true) {
                Ok(snapshot) => self.send(name, &snapshot),
                Err(thrown) => self.thrown(&thrown),
            }
        }
        while let Some(window) = self.windows.get_mut(name)
            && !window.waiting.is_empty()
            && !window.line.full()
            && let Some(received) = window.waiting.pop_front()
        {
            self.run_frame(name, received);
        }
    }

    fn frame(&mut self, name: &Arc<str>, msg: &Value) -> Result<(), Thrown> {
        let kind = text(msg, "k");
        // What the program sets of a value the window keeps, in answer to this, is newer than what the window set before
        // it, and older than what it sets meanwhile.
        if let Some(Value::Int(set)) = msg.field("set") {
            self.world.taken(name, *set, &list(msg, "untold"), kind == "assign");
        }
        // The answers the window heard since it last said so, with anything it says or by themselves, `heard`: it sends
        // none of those calls again. Read before what the message asks, which may make the window another person.
        if let Some(heard) = msg.field("heard") {
            self.heard(name, heard);
        }
        match kind {
            "hello" => self.hello(name, msg)?,
            "suspend" => self.world.suspend(name),
            "resume" => {
                // A window that wakes is there again for the others on its screen.
                self.world.presence_moved(&[self.world.screen_name(name).into()]);
                if let Some(resumed) = self.world.resume(name)? {
                    self.send(name, &resumed);
                }
            }
            "go" => {
                // The organisation a screen of one opens in, when the window's go names it; the server checks the
                // window's person belongs to it.
                let into = msg.field("in").filter(|into| matches!(into, Value::Id(_))).cloned();
                let moved = self.world.opens(name, text(msg, "name"), list(msg, "args"), into)?;
                let sent = if moved { self.world.snapshot(name, true)? } else { self.world.own_patch(name)? };
                self.send(name, &sent);
                if !moved {
                    self.stays(name);
                }
            }
            "visit" => {
                // The browser's back or forward, to an address the window was at: checked as a link is.
                let back = flag(msg, "back");
                let visit = self.world.visit(name, text(msg, "path"), &texts(msg, "trail"), back)?;
                // Refused, the window stays, and the browser is put back where it was: forward again after a back.
                let snapshot = self.world.snapshot(name, true)?;
                self.send(
                    name,
                    &navigated(snapshot, if visit != Visit::Opened && back { "restore" } else { "replace" }),
                );
                if visit == Visit::Refused {
                    self.stays(name);
                }
            }
            "back" => {
                let went = self.world.back(name)?;
                let snapshot = self.world.snapshot(name, true)?;
                self.send(name, &snapshot);
                if !went {
                    self.stays(name);
                }
            }
            "audit" => {
                let screen = self.world.screen_name(name);
                self.world.audit(&screen, &texts(msg, "lines"));
            }
            "scroll" => {
                if !self.is_at(name, msg) {
                    return Ok(());
                }
                self.world.set_scroll(name, text(msg, "flow"), int(msg, "offset"))?;
                let mut patch = self.world.own_patch(name)?;
                // The window knows its move by the turn it said, as it may have moved again since.
                if let Some(turn @ Value::Int(_)) = msg.field("turn") {
                    patch = with(patch, "turn", turn.clone());
                }
                self.send(name, &patch);
            }
            "call" => {
                let field = text(msg, "field");
                if field.is_empty() {
                    self.call(name, msg)?;
                } else {
                    self.live_call(name, field, int(msg, "gen"), msg.clone());
                }
            }
            "assign" => {
                // Set at a place the window was sent away from meanwhile, it is of nothing the window keeps now.
                if !self.is_at(name, msg) {
                    return Ok(());
                }
                let field = text(msg, "name");
                let value =
                    match self.world.window_value(name, field, msg.field("value").cloned().unwrap_or(Value::None)) {
                        Ok(value) => value,
                        Err(wrong) => {
                            // A window of this program sets only what its screen keeps, so this one is not one of them.
                            self.world.server_log(format!("refused a window: {wrong}"));
                            self.close_window(name, 1003, "");
                            return Ok(());
                        }
                    };
                self.world.set_local(name, field, value);
                // A presence goes to every window on the screen at the end of the turn, to this one with them.
                if !self.world.has_presence(name, field) {
                    let patch = self.world.own_patch(name)?;
                    self.send(name, &patch);
                }
            }
            _ => {}
        }
        Ok(())
    }

    // The answers a window says it heard: the ids of those calls are let go of, here and on the node each ran on, so a
    // server holds the ids of the calls whose answers are on their way, and not of every call of thirty days.
    fn heard(&mut self, name: &Arc<str>, heard: &Value) {
        let Some(window) = self.windows.get_mut(name) else { return };
        let (mut here, mut away) = (Vec::new(), Vec::new());
        for id in heard.items().iter().take(HEARD_AT_ONCE) {
            let Value::Text(id) = id else { continue };
            match window.away.remove(&**id) {
                Some((node, caller)) => away.push((node, caller, id.to_string())),
                None => here.push(&**id),
            }
        }
        self.world.heard(name, here);
        if let Some(link) = &self.cluster
            && !away.is_empty()
        {
            link.say_heard(&self.net, away);
        }
    }

    // Whether a window is where it was when it sent a message, by the address the message says.
    fn is_at(&self, name: &str, msg: &Value) -> bool {
        let at = text(msg, "at");
        at.is_empty() || at == self.world.place_of(name)
    }

    // A window says it is here: a page of another version is loaded again, keeping what it had set for the new one
    // (docs/design/updates.md); else it opens where its address says, if it may, with what it had set there, and is
    // sent its screen whole, or what changed since the commit it was last sent when what it holds is of this program,
    // this log, and this person. One whose tab is hidden is not there for the others.
    //
    // Which version its page is, a window says in its hello once it was told, with its first screen; and the socket
    // of a page that holds its version said it in its address, before the window was told anything, so a page a
    // browser kept from before this version is loaded again too.
    fn hello(&mut self, name: &Arc<str>, msg: &Value) -> Result<(), Thrown> {
        let page = self.page();
        let page = page.version.as_str();
        let held = self.windows.get(&**name).and_then(|window| window.page.clone());
        let said = match text(msg, "page") {
            "" => held.as_deref().unwrap_or(""),
            said => said,
        };
        if !said.is_empty() && said != page {
            self.send(name, &record(vec![("k", Value::text("reload"))]));
            return Ok(());
        }
        let cursor = int(msg, "seq");
        let base = flag(msg, "base");
        let drawn = self.drawn_by(name);
        self.world.arrive(name, flag(msg, "hidden"));
        if flag(msg, "modules") {
            self.world.has_modules(name);
        }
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
            Some(Value::Text(path)) => self.world.visit(name, path, &texts(msg, "trail"), false)? == Visit::Opened,
            _ => true,
        };
        // What the window had set there, when it opens where it was: it connects again, and its inputs still hold it.
        // A value its screen does not keep, or not of its kind, is left out.
        if opened && let Some(Value::Rec(kept)) = msg.field("kept") {
            for (local, value) in kept.iter() {
                if let Ok(value) = self.world.window_value(name, local, value.clone()) {
                    self.world.set_local(name, local, value);
                }
            }
        }
        if opened && let Some(Value::Rec(places)) = msg.field("scrolls") {
            let places: Vec<(Arc<str>, i64)> = places
                .iter()
                .filter_map(|(flow, at)| if let Value::Int(at) = at { Some((flow.clone(), *at)) } else { None })
                .collect();
            self.world.scrolled_to(name, &places);
        }
        // Its browser is there: where it said, or where it is put right to.
        if let Some(window) = self.windows.get_mut(name) {
            window.at = (self.world.place_of(name), self.world.behind(name));
        }
        // The others on its screen see it come.
        self.world.presence_moved(&[self.world.screen_name(name).into()]);
        let first = if base && opened && text(msg, "drawn") == drawn {
            self.world.reconnect(name, cursor)?
        } else {
            let snapshot = self.world.snapshot(name, true)?;
            let snapshot = if held.is_some() { snapshot } else { with(snapshot, "page", Value::text(page)) };
            with(snapshot, "drawn", Value::text(drawn.as_str()))
        };
        self.send(name, &first);
        if !opened {
            self.stays(name);
        }
        if !self.mistake.is_empty() {
            self.send(name, &mistaken(&self.mistake));
        }
        self.flush_tells();
        Ok(())
    }

    // A call of a window: answered when it ends, after what it committed is sent to the windows; one that waits behind
    // another is answered when it runs.
    fn call(&mut self, name: &Arc<str>, msg: &Value) -> Result<(), Thrown> {
        let (effect, args, id) = (text(msg, "name"), list(msg, "args"), text(msg, "id"));
        // On a node of a cluster, a call of a domain another node holds runs there, as this person.
        if let Some(link) = &self.cluster
            && let Some(away) = self.world.route_of(effect, name, &args, None)
        {
            let link = link.clone();
            // Where it runs is kept until the window says it heard the answer, which that node is told then.
            if !id.is_empty()
                && let Some(window) = self.windows.get_mut(name)
                && window.away.len() < HEARD_AWAY_MOST
            {
                window.away.insert(id.to_string(), (away.node.clone(), away.caller.clone()));
            }
            let forwarded =
                Forwarded { effect: effect.to_string(), away, args, id: id.to_string(), taken: self.room.take() };
            let sent = self.forwarding.entry(name.clone()).or_default();
            if sent.there {
                sent.waiting.push_back(forwarded);
            } else {
                self.forward(&link, name, forwarded);
            }
            return Ok(());
        }
        let before = self.world.seq();
        let (outcome, kept) = self.world.window_call(effect, name, args, (!id.is_empty()).then_some(id));
        if matches!(outcome, Outcome::Waiting) {
            return Ok(());
        }
        let ok = outcome.ok();
        self.finish(name, id, &outcome, before)?;
        if ok {
            // What the call held of its queue is given back once its answer is sent, and the calls that waited run.
            let before = self.world.seq();
            self.world.unlock(kept);
            if self.world.seq() != before {
                self.committed();
            }
            self.answer_woken();
        }
        Ok(())
    }

    // A call of a window sent to the node of its domain, once the ones the window sent before it are answered; answered
    // here once it is answered there, and this node's copy holds what it committed. To a node hosted beside this one
    // it is a job of that node's world, answered by a job of this one; to another it goes over the network.
    fn forward(&mut self, link: &Arc<Link>, name: &Arc<str>, call: Forwarded) {
        if let Some(sent) = self.forwarding.get_mut(name) {
            (sent.there, sent.taken) = (true, call.taken);
        }
        let (origin, name, id) = (Handle(self.jobs.clone()), name.clone(), call.id);
        if let Some(beside) = link.beside(&call.away.node) {
            let said = format!(
                "node {}, where {} runs, did not answer, and may have run it: it let go of the call, as a node whose log could not be written does",
                call.away.node, call.effect
            );
            let lost = Unanswered { by: origin, window: name, id: id.clone(), said, answered: false };
            let answer: Answered = Box::new(move |ended: Ended| {
                let mut lost = lost;
                lost.answered = true;
                let (name, asked) = (lost.window.clone(), std::mem::take(&mut lost.id));
                lost.by.tell(move |host| {
                    // What that node committed is in what it gave before it answered.
                    host.take_beside();
                    host.forwarded(&name, &asked, &ended.outcome, ended.told);
                });
            });
            beside.tell(move |host| {
                let id = Some(id.as_str()).filter(|id| !id.is_empty());
                host.node_call(&call.effect, call.away.caller, call.args, id, call.away.tenant.as_ref(), answer);
            });
            return;
        }
        let link = link.clone();
        self.net.spawn(async move {
            let (outcome, told) = link.forward(&origin, &call.effect, call.away, call.args, &id).await;
            origin.tell(move |host| host.forwarded(&name, &id, &outcome, told));
        });
    }

    // What the node of a call's domain answered: the window that made it is told, with what the call told it, and the
    // next of its calls for another node goes.
    fn forwarded(&mut self, name: &Arc<str>, id: &str, outcome: &Outcome, told: Vec<Tell>) {
        if let Some(sent) = self.forwarding.get_mut(name) {
            (sent.there, sent.taken) = (false, None);
            match (sent.waiting.pop_front(), self.cluster.clone()) {
                (Some(next), Some(link)) => self.forward(&link, name, next),
                // The last call of a window that is gone was answered.
                _ if !self.windows.contains_key(name) => {
                    self.forwarding.remove(name);
                }
                _ => {}
            }
        }
        if !self.windows.contains_key(name) {
            return;
        }
        self.world.told_from(name, told);
        if let Err(thrown) = self.finish(name, id, outcome, self.world.seq()) {
            self.thrown(&thrown);
        }
    }

    // The call of an input that calls as it is typed: it runs once the typing pauses, and only the last of what was
    // typed runs; one from before is answered at once, as done with nothing, so the window does not wait for it.
    fn live_call(&mut self, name: &Arc<str>, field: &str, typed: i64, msg: Value) {
        let key = (name.clone(), field.to_string());
        if self.live.get(&key).is_some_and(|(current, _)| typed < *current) {
            self.answer_live(name, text(&msg, "id"));
            return;
        }
        if let Some((_, Some(earlier))) = self.live.insert(key, (typed, Some(msg))) {
            self.answer_live(name, text(&earlier, "id"));
        }
        let (handle, name, field) = (Handle(self.jobs.clone()), name.clone(), field.to_string());
        let pause = if self.opts.slow { LIVE_SLOW } else { LIVE_PAUSE };
        self.net.spawn(async move {
            tokio::time::sleep(pause).await;
            handle.tell(move |host| host.land(&name, &field, typed));
        });
    }

    // The typing paused: the input's last call runs, if nothing typed since made it stale.
    fn land(&mut self, name: &Arc<str>, field: &str, typed: i64) {
        let key = (name.clone(), field.to_string());
        let Some((current, held)) = self.live.get_mut(&key) else { return };
        if *current != typed {
            return;
        }
        let Some(msg) = held.take() else { return };
        if let Err(thrown) = self.call(name, &msg) {
            self.thrown(&thrown);
        }
    }

    // The window asked for a page it cannot open, and is told so.
    fn stays(&mut self, name: &Arc<str>) {
        self.send(name, &record(vec![("k", Value::text("stays"))]));
    }

    fn answer_live(&mut self, name: &Arc<str>, id: &str) {
        let answer = record(vec![("k", Value::text("ok")), ("id", Value::text(id))]);
        self.send(name, &answer);
    }

    // A call's answer, after what it committed went to the windows. A window the call moved is sent where it went at
    // the end of the turn, whole and once, with what the call had the clock do at once, and its answer after that.
    fn finish(&mut self, name: &Arc<str>, id: &str, outcome: &Outcome, before: i64) -> Result<(), Thrown> {
        let moved = self.windows.get(name).is_some_and(|window| window.at.0 != self.world.place_of(name));
        if moved && !self.moved.contains(name) {
            self.moved.push(name.clone());
        }
        if self.world.seq() != before {
            self.committed();
        }
        if !moved && self.world.has_own(name) && !(self.merging && self.turn_from != Some(self.world.seq())) {
            // What the call set of the window alone, when no commit of the turn is still to tell it.
            let patch = self.world.own_patch(name)?;
            self.send(name, &patch);
        }
        // What a program says when it refuses is for the person, what a call fails with is a word the window says, and
        // what an effect gives as its `err` is a value the page reads.
        let why = match outcome {
            Outcome::Failed(failure) => Some(("failure", Value::text(failure.as_str()))),
            Outcome::Rejected(reject) => Some(("reject", Value::text(reject.as_str()))),
            Outcome::Done(Value::Err(err)) => Some(("err", (**err).clone())),
            Outcome::Done(_) | Outcome::Waiting => None,
        };
        let k = Value::text(if outcome.ok() && why.is_none() { "ok" } else { "fail" });
        let answer = record([("k", k), ("id", Value::text(id))].into_iter().chain(why).collect());
        // When the turn's commits go as one patch at its end, the window is told of its call after it, as one that was
        // moved is after its screen.
        let telling = (self.merging || moved).then_some(self.out.len());
        self.send(name, &answer);
        self.flush_tells();
        if let Some(at) = telling {
            let told: Vec<_> = self.out.drain(at..).collect();
            self.after.extend(told);
        }
        Ok(())
    }

    // The number of one who waits for an answer.
    fn next_reply(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// A call of the operator: answered when it ends, after what it committed is sent to the windows; one that waits
    /// behind another is answered when it runs.
    pub(crate) fn operator_call(
        &mut self,
        effect: &str,
        args: Vec<Value>,
        place: Option<&Value>,
        stamp: Option<&Stamp>,
    ) -> Answering<Ended> {
        let (answer, answered) = answering();
        let reply = self.next_reply();
        let before = self.world.seq();
        let outcome = self.world.operator_call(effect, args, place, stamp, Some(reply));
        if matches!(outcome, Outcome::Waiting) {
            self.waits.insert(reply, answer);
            return answered;
        }
        if self.world.seq() != before {
            self.committed();
        }
        let up_to = self.world.up_to();
        self.later(move || answer(Ended { outcome, up_to, told: Vec::new() }));
        answered
    }

    /// A call another node sent here, its domain's: run as the person who made it, in the organisation it was made in,
    /// and answered, `answer`, when it ends and what it committed is on disk, with the number of the last commit, which
    /// the other node waits for its copy to hold.
    pub(crate) fn node_call(
        &mut self,
        effect: &str,
        caller: Value,
        args: Vec<Value>,
        id: Option<&str>,
        tenant: Option<&Value>,
        answer: Answered,
    ) {
        let reply = self.next_reply();
        let before = self.world.seq();
        let (outcome, told) = self.world.call_from(effect, caller, args, id, tenant, Some(reply));
        if self.world.seq() != before {
            self.committed();
        }
        if matches!(outcome, Outcome::Waiting) {
            self.waits.insert(reply, answer);
            return;
        }
        let up_to = self.world.up_to();
        self.later(move || answer(Ended { outcome, up_to, told }));
    }

    /// A message of another system through a gate: answered when its call ends, after what it committed is sent to the
    /// windows; one whose call waits off the world for another system is answered then. Whether it was taken before by
    /// its key, and what its sender is told of a message that says nothing a gate runs, come with it. On a node of a
    /// cluster, one whose effect's domain another node holds is not run here, and says where it goes.
    pub(crate) fn deliver(
        &mut self,
        gate: &str,
        body: &str,
        signature: &str,
    ) -> Result<Answering<GateEnded>, GateAway> {
        let reply = self.next_reply();
        let before = self.world.seq();
        let delivered = self.world.deliver_as(gate, body, signature, Some(reply));
        if let Some(away) = delivered.away {
            return Err(away);
        }
        Ok(self.delivered(reply, before, delivered))
    }

    /// A gate's message another node took, whose effect's domain this node holds: run here once for its key, and
    /// answered as `deliver` answers.
    pub(crate) fn gate_from(&mut self, away: GateAway) -> Answering<GateEnded> {
        let reply = self.next_reply();
        let before = self.world.seq();
        let delivered = self.world.take_gate(&away.gate, &away.effect, away.args, &away.key, Some(reply));
        self.delivered(reply, before, delivered)
    }

    // A gate's message taken here: answered when its call ends, by the number it was given.
    fn delivered(&mut self, reply: u64, before: i64, delivered: Delivered) -> Answering<GateEnded> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        if self.world.seq() != before {
            self.committed();
        }
        if matches!(delivered.outcome, Outcome::Waiting) {
            // Answered by the outcome its call ends with, through the same wait as the operator's.
            self.waits.insert(
                reply,
                Box::new(move |ended| {
                    let _ = answer.send((ended, false, None));
                }),
            );
            return answered;
        }
        let up_to = self.world.up_to();
        self.later(move || {
            let ended = Ended { outcome: delivered.outcome, up_to, told: Vec::new() };
            let _ = answer.send((ended, delivered.duplicate, delivered.why));
        });
        answered
    }

    /// The calls of windows, of the operator, and of the gates that waited and have run since, each answered.
    pub(crate) fn answer_woken(&mut self) {
        for woken in self.world.take_woken() {
            for reply in &woken.replies {
                let Some(answer) = self.waits.remove(reply) else { continue };
                let (outcome, up_to, told) = (woken.outcome.clone(), self.world.up_to(), woken.told.clone());
                self.later(move || answer(Ended { outcome, up_to, told }));
            }
            if !self.windows.contains_key(&woken.window) {
                continue;
            }
            if let Err(thrown) = self.finish(&woken.window, &woken.id, &woken.outcome, self.world.seq()) {
                self.thrown(&thrown);
            }
        }
    }

    // The windows the calls of the turn moved, each sent the screen it is at, whole: once, at the end of the turn, so with
    // all the turn changed. One that was sent a screen since, as it asked for one itself, is where it is.
    fn arrive(&mut self) {
        for name in std::mem::take(&mut self.moved) {
            if self.windows.get(&name).is_some_and(|window| window.at.0 != self.world.place_of(&name)) {
                match self.world.snapshot(&name, true) {
                    Ok(snapshot) => self.send(&name, &snapshot),
                    Err(thrown) => self.thrown(&thrown),
                }
            }
        }
    }

    /// What changed, sent to each window that is awake and was not told of it yet, or only to those on a screen. One a
    /// call of the turn moved is told nothing until the end of the turn, when it is sent its screen.
    pub(crate) fn broadcast(&mut self, only: Option<&str>) {
        let Host { world, windows, order, opts, out, made, moved, .. } = self;
        let slow = opts.slow;
        let mut too_large = Vec::new();
        world.fanout(|world| {
            for name in order.iter() {
                if !world.is_awake(name)
                    || only.is_some_and(|screen| !world.is_on(name, screen))
                    || !world.has_untold(name)
                    || moved.contains(name)
                {
                    continue;
                }
                let Some(window) = windows.get_mut(name) else { continue };
                // One that does not take what it is sent is sent its screen whole once it does.
                if window.missed || window.line.full() {
                    window.missed = true;
                    continue;
                }
                match world.news(name) {
                    Ok(None) => {}
                    Ok(Some(sent)) => {
                        let sent = window.arrives(world, name, &sent).unwrap_or(sent);
                        match framed(world, &sent, slow) {
                            Some(bytes) => {
                                window.line.count(bytes.len());
                                *made += bytes.len();
                                out.push((window.line.clone(), Out::Frame(bytes)));
                            }
                            None => too_large.push(name.clone()),
                        }
                    }
                    Err(thrown) => world.server_log(format!("error: {}", thrown.said())),
                }
            }
        });
        for name in too_large {
            self.close_window(&name, 1009, "");
        }
    }

    // A tell goes to the window of the session it was said to, and to no other: a download, a focus, or a move meant for
    // one person never reaches the next window that happens to be flushed. One whose window is gone is dropped.
    fn flush_tells(&mut self) {
        for tell in self.world.take_tells() {
            if tell.op == "stays" {
                self.stays(&tell.who);
                continue;
            }
            let told = record(vec![
                ("k", Value::text("tell")),
                ("op", Value::text(tell.op.as_str())),
                ("arg", Value::text(tell.arg.as_str())),
                ("args", Value::List(tell.args.into())),
            ]);
            self.send(&tell.who, &told);
        }
    }

    /// The server prepares to let go of its log for a new version, and says when it may, `ready`: the calls that wait
    /// for what they asked of another system end first, since run again by the new version they would ask it twice,
    /// and the calls that asked nothing yet wait for the new version to run them. Everything else goes on meanwhile,
    /// and after it said so, until it is told to let go: a server that hosts several nodes has them let go together.
    /// False when it prepares already, or has let go.
    pub(crate) fn prepare_to_leave(&mut self, ready: Ready) -> bool {
        if self.is_leaving() || self.held.is_some() {
            return false;
        }
        self.world.server_log("a new version asks for the log: it is given once the calls that ask other systems end");
        self.leaving = Leaving::Preparing(ready);
        self.world.prepare_to_leave(true);
        true
    }

    /// The server prepares no more to let go of its log, as the one that asked for it went away.
    pub(crate) fn stay(&mut self) {
        if self.is_leaving() {
            self.leaving = Leaving::No;
            self.world.server_log("the new version went away before it had the log, and this server goes on");
            self.world.prepare_to_leave(false);
        }
    }

    fn is_leaving(&self) -> bool {
        !matches!(self.leaving, Leaving::No)
    }

    /// The log taken back, with its lock, when the new version could not open it, or ended before it said it had: this
    /// server goes on, with its clock and what came meanwhile.
    pub(crate) fn resume(&mut self, lock: Arc<Lock>) -> Result<(), String> {
        let before = self.world.seq();
        self.world.prepare_to_leave(self.is_leaving());
        // Taking the log back runs the calls that other systems answered meanwhile.
        let log = self.log.clone().unwrap_or_default();
        self.world.reopen_log(&log, lock).map_err(|why| why.join("\n"))?;
        self.world.announce(&self.holder)?;
        if self.world.seq() != before {
            self.committed();
        }
        self.answer_woken();
        for job in self.held.take().unwrap_or_default() {
            self.run(job);
        }
        Ok(())
    }

    /// Under `skelpy dev`, the program swapped for another, on the same log and with the windows as they are: this world
    /// closes the log and `open` opens it with the new one, under the same lock, so no other process has it between the
    /// two and what the lock says of this server holds; and each window says again where it is and what it holds, as
    /// when it connects. The calls that wait for other systems go on in the new program, with what those answer, and so
    /// does the giving of the log to a new version that waits for them. When `open` fails, this program goes on.
    pub(crate) fn swap(&mut self, open: impl FnOnce(Option<Arc<Lock>>) -> Result<World, String>) -> Result<(), String> {
        let lock = self.world.close_log();
        let world = match open(lock.clone()) {
            Ok(world) => world,
            Err(why) => {
                if let Some(lock) = lock {
                    self.resume(lock)?;
                }
                return Err(why);
            }
        };
        if !self.mistake.is_empty() {
            self.mistaken(String::new());
        }
        self.goes_on(world);
        Ok(())
    }

    // This server goes on with another world of its log, with the windows and the calls that wait as they are.
    fn goes_on(&mut self, mut world: World) {
        world.hold_commits();
        world.ask_off_world();
        world.log_off_world();
        world.prepare_to_leave(self.is_leaving());
        world.carry_over(&mut self.world);
        self.world = world;
        // What was typed and not called yet is of the world before: a window sends it again.
        self.live.clear();
        self.turn_from = None;
        for name in self.order.clone() {
            if let Some(window) = self.windows.get_mut(&name) {
                window.greeted = false;
                window.missed = false;
                let token = window.token.clone();
                self.world.bind(&name, &token);
            }
        }
        let before = self.world.seq();
        self.world.take_up();
        if self.world.seq() != before {
            self.committed();
        }
        self.answer_woken();
        self.say_again();
    }

    /// Each window asked to say again where it is, as when it connects, which has it load a page that changed.
    pub(crate) fn say_again(&mut self) {
        self.send_all(&record(vec![("k", Value::text("again"))]));
    }

    /// Under `skelpy dev`, what is wrong with the program as it is written now, shown in every window until it is
    /// mended, which nothing says.
    pub(crate) fn mistaken(&mut self, said: String) {
        self.mistake = said;
        self.send_all(&mistaken(&self.mistake));
    }

    fn send_all(&mut self, value: &Value) {
        for name in self.order.clone() {
            self.send(&name, value);
        }
    }

    /// The log is a new version's: every window closes, to connect to it, and what was held is let go of.
    pub(crate) fn done(&mut self) {
        self.held = Some(Vec::new());
        self.waits.clear();
        self.close_all(1012, "the server restarts");
    }

    /// Every window closed, with a code and why.
    pub(crate) fn close_all(&mut self, code: u16, reason: &'static str) {
        for name in std::mem::take(&mut self.order) {
            self.close_window(&name, code, reason);
        }
    }

    /// A frame to one window. One too large to send closes it.
    pub(crate) fn send(&mut self, name: &str, value: &Value) {
        // A screen sent whole to a page of compiled screens says the version of its module, which the page asks for
        // by it, when it has it not.
        let view = if self.opts.embedded && text(value, "k") == "snap" {
            let page = self.page();
            page.compiled.as_ref().and_then(|compiled| compiled.view(text(value, "screen"))).map(Value::text)
        } else {
            None
        };
        let Some(window) = self.windows.get_mut(name) else { return };
        let arrives = window.arrives(&self.world, name, value);
        let viewed = view.map(|view| with(arrives.as_ref().unwrap_or(value).clone(), "view", view));
        let Some(bytes) = framed(&self.world, viewed.as_ref().or(arrives.as_ref()).unwrap_or(value), self.opts.slow)
        else {
            self.close_window(name, 1009, "");
            return;
        };
        window.line.count(bytes.len());
        self.made += bytes.len();
        self.out.push((window.line.clone(), Out::Frame(bytes)));
    }

    /// A window closed by the server, with a code: it is gone from the world at once, so nothing it sends after is run,
    /// whether or not its client heeds the close.
    pub(crate) fn close_window(&mut self, name: &str, code: u16, reason: &'static str) {
        if let Some(window) = self.windows.get(name) {
            self.out.push((window.line.clone(), Out::Close(code, reason)));
            self.close(name);
        }
    }

    /// The windows of devices that are not their person any more: closed, and they come back as strangers.
    pub(crate) fn close_signed_out(&mut self) {
        let gone: Vec<Arc<str>> = self
            .windows
            .iter()
            .filter(|(_, window)| self.world.signed_out(&window.token))
            .map(|(name, _)| name.clone())
            .collect();
        for name in gone {
            self.close_window(&name, 1000, "");
        }
    }
}

// A frame for a window's channel: under `--slow`, what changed of the others' presence is left out of a frame larger
// than the slow link carries at once; none of a value too large to send.
fn framed(world: &World, value: &Value, slow: bool) -> Option<Vec<u8>> {
    let thinned;
    let value = if slow {
        thinned = crate::live::thin(world, value);
        &thinned
    } else {
        value
    };
    codec::encode(value).ok()
}

fn mistaken(said: &str) -> Value {
    record(vec![("k", Value::text("mistake")), ("said", Value::text(said))])
}

// A screen sent whole with how the window moved, for its browser's history: `push` an address after the one it is at,
// `back` to the one before, `restore` the one it left by a back that was refused, or `replace` the one it is at.
fn navigated(snapshot: Value, how: &str) -> Value {
    with(snapshot, "nav", Value::text(how))
}

impl Window {
    // A screen a window is sent whole, with how its browser goes to it when that is not said: as the program moved the
    // window since it was last sent one, by how many screens are behind each. None of a patch, which moves nothing.
    fn arrives(&mut self, world: &World, name: &str, sent: &Value) -> Option<Value> {
        if text(sent, "k") != "snap" {
            return None;
        }
        let at = (world.place_of(name), world.behind(name));
        let how = match at.1.cmp(&self.at.1) {
            Ordering::Greater => "push",
            Ordering::Less => "back",
            Ordering::Equal => "replace",
        };
        self.at = at;
        sent.field("nav").is_none().then(|| navigated(sent.clone(), how))
    }
}

// A record with a field set.
fn with(value: Value, name: &str, set: Value) -> Value {
    match value {
        Value::Rec(rec) => {
            let mut fields: Vec<(Arc<str>, Value)> = rec
                .iter()
                .filter(|(held, _)| &***held != name)
                .map(|(held, value)| (held.clone(), value.clone()))
                .collect();
            fields.push((name.into(), set));
            Value::Rec(skelpy_core::value::Rec::sorted(fields))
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

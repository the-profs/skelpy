//! A window's socket (docs/spec/protocols.md, "A window"): each frame it sends goes to the world's thread, as many at
//! once as `ROOM` holds, and what the world sends it is written out by a task of its own, as fast as the socket takes
//! it or, under `--slow`, as a slow network would carry it. A window that does not take what it is sent is sent no
//! more than `OUT_BYTES` of it and is not read either; one whose network is gone is found by a ping; and one the
//! server closes is not read again.

use crate::host::{Handle, Host};
use futures_util::{SinkExt, Stream, StreamExt};
use hyper::body::Bytes;
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use skelpy_core::bounds::MESSAGE_BYTES;
use skelpy_core::syntax::ast::StmtKind;
use skelpy_core::value::{Rec, Value, codec};
use skelpy_runtime::world::World;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::{Error, Message};

/// How a slow network carries frames, `--slow`: each arrives this long after it was sent, and this many bytes go at
/// each tick.
const LATENCY: Duration = Duration::from_millis(300);
const BAND_BYTES: usize = 256;
const TICK: Duration = Duration::from_millis(250);

/// The frames of a window read and not run yet: the next is read once there is room for it, so a window that sends
/// faster than the server runs waits in its own network, and not in the server's memory. A frame takes its size of the
/// room, and at least a sixteenth, so sixteen small ones are on their way at once and a call is not held up by the way
/// to the world and back.
const ROOM: usize = MESSAGE_BYTES;
const FRAME_ROOM: usize = ROOM / 16;

/// The bytes a window may have waiting for it: past them it is sent no patch, and its frames wait, until it has taken
/// half of them; it is then sent its screen whole, as it is by then. One frame goes over, so a screen of any size is
/// sent.
const OUT_BYTES: usize = 1 << 20;

/// How long a window says nothing before it is asked whether it is there, by a ping, which a browser answers by itself,
/// and how long it has to answer.
const SILENCE: Duration = Duration::from_secs(30);

/// How long a window the server closed has to take what was sent it before, with the reason, and to close too, before
/// its connection is cut.
const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// How many windows' sockets are open: a server that hands its log over ends once each has answered its close, so the
/// close reaches the window and not a connection cut under it.
pub(crate) static OPEN: AtomicUsize = AtomicUsize::new(0);

// One socket counted among the open, until it is let go of.
struct Counted;

impl Counted {
    fn new() -> Counted {
        OPEN.fetch_add(1, Ordering::SeqCst);
        Counted
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a window's socket is told to do.
pub(crate) enum Out {
    /// Send a frame.
    Frame(Vec<u8>),
    /// Close, with this code and this reason.
    Close(u16, &'static str),
}

/// The way to a window's socket, as the world's thread holds it. It counts the bytes that wait for the window, from
/// when the world makes them until the socket took them.
#[derive(Clone)]
pub(crate) struct Line {
    out: UnboundedSender<Out>,
    state: Arc<LineState>,
}

// What the world, the task that writes, and the one that reads know together of a socket.
struct LineState {
    // The bytes that wait for the window, and whether the world waits for it to take them.
    waiting: AtomicUsize,
    behind: AtomicBool,
    // The server closed it: it is not read again.
    closed: Notify,
    // The writer is asked to send a ping; and when it sent the one not answered yet.
    ping: Notify,
    pinged: Mutex<Option<Instant>>,
}

impl Line {
    fn new() -> (Line, UnboundedReceiver<Out>) {
        let (out, frames) = tokio::sync::mpsc::unbounded_channel();
        let state = LineState {
            waiting: AtomicUsize::new(0),
            behind: AtomicBool::new(false),
            closed: Notify::new(),
            ping: Notify::new(),
            pinged: Mutex::new(None),
        };
        (Line { out, state: Arc::new(state) }, frames)
    }

    /// A frame counted among what waits for the window, as the world makes it.
    pub(crate) fn count(&self, bytes: usize) {
        self.state.waiting.fetch_add(bytes, Ordering::SeqCst);
    }

    /// What was counted, sent.
    pub(crate) fn send(&self, out: Out) {
        let closes = matches!(out, Out::Close(..));
        let _ = self.out.send(out);
        if closes {
            self.state.closed.notify_one();
        }
    }

    /// Whether as much waits for the window as may: the world is then told when it has taken half of it
    /// (`Host::took`).
    pub(crate) fn full(&self) -> bool {
        self.state.waiting.load(Ordering::SeqCst) >= OUT_BYTES && {
            self.state.behind.store(true, Ordering::SeqCst);
            // What the window took meanwhile, before it was known to be waited for, is seen here.
            !self.state.took()
        }
    }
}

impl LineState {
    // Whether the world waited for the window to take what it was sent, and it has.
    fn took(&self) -> bool {
        self.waiting.load(Ordering::SeqCst) < OUT_BYTES / 2 && self.behind.swap(false, Ordering::SeqCst)
    }

    fn pinged(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
        self.pinged.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A frame a window sent, with the room it takes until it is run: the next is read once it is let go of.
pub(crate) struct Received {
    pub(crate) bytes: Bytes,
    pub(crate) taken: OwnedSemaphorePermit,
}

type Sink = futures_util::stream::SplitSink<WebSocketStream<TokioIo<Upgraded>>, Message>;

/// A window's socket, from its upgrade until it closes.
pub(crate) async fn run(
    ws: WebSocketStream<TokioIo<Upgraded>>,
    handle: Handle,
    token: String,
    address: String,
    page: Option<String>,
    slow: bool,
) {
    let _counted = Counted::new();
    let (sink, mut stream) = ws.split();
    let (line, frames) = Line::new();
    let state = line.state.clone();
    let Some(name) = handle.ask(move |host| host.open(line, token, address, page)).await else { return };
    let writer = Writer { sink, state: state.clone(), handle: handle.clone(), name: name.clone() };
    let mut writing =
        tokio::spawn(async move { if slow { writer.write_slowly(frames).await } else { writer.write(frames).await } });
    // Until the window goes or falls silent, the server closes it, or its socket takes no more.
    tokio::select! {
        () = read(&mut stream, &state, &handle, &name) => {}
        () = state.closed.notified() => {}
        _ = &mut writing => {}
    }
    handle.tell(move |host| host.close(&name));
    // The writer ends once the world lets go of the window's line, having sent what it held, a close last; and the
    // window closes too. What it sends meanwhile is not read as a window's.
    let ending = async {
        if !writing.is_finished() {
            let _ = (&mut writing).await;
        }
        while let Some(Ok(_)) = stream.next().await {}
    };
    let _ = tokio::time::timeout(CLOSE_WAIT, ending).await;
    writing.abort();
}

// The frames of a window, each handed to the world once there is room for it; until its socket closes, or it does not
// say it is there.
async fn read<S>(stream: &mut S, state: &LineState, handle: &Handle, name: &Arc<str>)
where
    S: Stream<Item = Result<Message, Error>> + Unpin,
{
    let room = Arc::new(Semaphore::new(ROOM));
    loop {
        let Ok(message) = tokio::time::timeout(SILENCE, stream.next()).await else {
            // Nothing for a while: asked, and gone when it was asked as long ago. One that has not been sent the ping
            // yet, as it still takes a large screen, is waited for.
            let asked = *state.pinged();
            match asked {
                Some(at) if at.elapsed() >= SILENCE => return,
                Some(_) => {}
                None => state.ping.notify_one(),
            }
            continue;
        };
        *state.pinged() = None;
        match message {
            Some(Ok(Message::Binary(bytes))) => {
                let size = u32::try_from(bytes.len().clamp(FRAME_ROOM, ROOM)).unwrap_or(u32::MAX);
                let Ok(taken) = room.clone().acquire_many_owned(size).await else { return };
                let name = name.clone();
                handle.tell(move |host| host.receive(&name, Received { bytes, taken }));
            }
            // A frame larger than a window sends is not from a window of this program, as one that is no value is not.
            Some(Err(Error::Capacity(_))) => {
                let name = name.clone();
                handle.tell(move |host| host.close_window(&name, 1003, ""));
                return;
            }
            Some(Ok(Message::Close(_)) | Err(_)) | None => return,
            Some(Ok(_)) => {}
        }
    }
}

// What the world sends a window, written to its socket.
struct Writer {
    sink: Sink,
    state: Arc<LineState>,
    handle: Handle,
    name: Arc<str>,
}

impl Writer {
    async fn write(mut self, mut frames: UnboundedReceiver<Out>) {
        loop {
            let done = tokio::select! {
                out = frames.recv() => match out {
                    Some(Out::Frame(bytes)) => self.frame(bytes).await,
                    Some(Out::Close(code, reason)) => return self.close(code, reason).await,
                    None => return,
                },
                () = self.state.ping.notified() => self.ping().await,
            };
            if done.is_none() {
                return;
            }
        }
    }

    // A frame sent, and the world told when it waited for the window to take it: none once the socket failed.
    async fn frame(&mut self, bytes: Vec<u8>) -> Option<()> {
        let size = bytes.len();
        self.sink.send(Message::Binary(bytes.into())).await.ok()?;
        self.state.waiting.fetch_sub(size, Ordering::SeqCst);
        if self.state.took() {
            let name = self.name.clone();
            self.handle.tell(move |host: &mut Host| host.took(&name));
        }
        Some(())
    }

    async fn ping(&mut self) -> Option<()> {
        self.sink.send(Message::Ping(Vec::new().into())).await.ok()?;
        *self.state.pinged() = Some(Instant::now());
        Some(())
    }

    async fn close(mut self, code: u16, reason: &'static str) {
        let _ = self.sink.send(Message::Close(Some(CloseFrame { code: code.into(), reason: reason.into() }))).await;
    }

    // Under `--slow`, the frames wait for the link to be ready, and go a band of bytes at each tick; a frame larger than
    // a band goes alone.
    async fn write_slowly(mut self, mut frames: UnboundedReceiver<Out>) {
        let mut lane: VecDeque<Vec<u8>> = VecDeque::new();
        let mut ready_at: Option<Instant> = None;
        let mut ticks = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                out = frames.recv() => match out {
                    Some(Out::Frame(bytes)) => {
                        ready_at.get_or_insert_with(|| Instant::now() + LATENCY);
                        lane.push_back(bytes);
                    }
                    Some(Out::Close(code, reason)) => return self.close(code, reason).await,
                    None => return,
                },
                () = self.state.ping.notified() => {
                    if self.ping().await.is_none() {
                        return;
                    }
                }
                _ = ticks.tick() => {
                    if ready_at.is_none_or(|at| Instant::now() < at) {
                        continue;
                    }
                    let mut budget = BAND_BYTES;
                    while lane.front().is_some_and(|chunk| chunk.len() <= budget || budget == BAND_BYTES) {
                        let chunk = lane.pop_front().unwrap_or_default();
                        budget = budget.saturating_sub(chunk.len());
                        if self.frame(chunk).await.is_none() {
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// Under `--slow`, what changed of the windows' presence is left out of a frame larger than a band, so a slow link
/// carries what the program changed first.
pub(crate) fn thin(world: &World, value: &Value) -> Value {
    if codec::size_within(value, BAND_BYTES).is_some() {
        return value.clone();
    }
    let Value::Rec(rec) = value else { return value.clone() };
    let Some(Value::Rec(changed)) = rec.get("changed") else { return value.clone() };
    let prog = world.program();
    let names: Vec<&str> = prog
        .screens
        .keys()
        .filter_map(|name| prog.screen(name))
        .flat_map(|screen| {
            screen.presence.iter().filter_map(|stmt| match &stmt.kind {
                StmtKind::Presence { name, .. } => Some(name.as_str()),
                _ => None,
            })
        })
        .collect();
    let kept: Vec<(Arc<str>, Value)> =
        changed.fields().iter().filter(|(name, _)| !names.contains(&&**name)).cloned().collect();
    if kept.len() == changed.fields().len() {
        return value.clone();
    }
    let fields = rec
        .fields()
        .iter()
        .map(|(name, held)| {
            if &**name == "changed" {
                (name.clone(), Value::Rec(Rec::new(kept.clone(), changed.ty().clone())))
            } else {
                (name.clone(), held.clone())
            }
        })
        .collect();
    Value::Rec(Rec::new(fields, rec.ty().clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading() -> (Arc<LineState>, Handle, std::sync::mpsc::Receiver<crate::host::Job>) {
        let (jobs, queue) = std::sync::mpsc::channel();
        (Line::new().0.state, Handle(jobs), queue)
    }

    // A window whose network is gone says nothing, not even that it closed: it stayed on its screen for the others, and
    // among the sixteen its person may open.
    #[tokio::test(start_paused = true)]
    async fn a_window_that_does_not_answer_a_ping_is_gone_and_one_not_sent_it_yet_is_not() {
        let (state, handle, _queue) = reading();
        let name: Arc<str> = "window-1".into();
        let began = Instant::now();
        let mut silent = futures_util::stream::pending();
        let mut gone = std::pin::pin!(read(&mut silent, &state, &handle, &name));
        // It is asked after a while, and waited for while the ping waits behind a large screen.
        assert!(tokio::time::timeout(SILENCE * 5, &mut gone).await.is_err());
        state.ping.notified().await;
        *state.pinged() = Some(Instant::now());
        gone.await;
        assert!(began.elapsed() >= SILENCE * 6 && began.elapsed() <= SILENCE * 7, "{:?}", began.elapsed());
    }

    // As many frames of a window are with the world as there is room for, and the next is read once one was run.
    #[tokio::test(start_paused = true)]
    async fn the_next_frame_is_read_once_there_is_room_for_it() {
        let (state, handle, queue) = reading();
        let name: Arc<str> = "window-1".into();
        let mut frames = futures_util::stream::iter((0..100).map(|_| Ok(Message::Binary(vec![0; 10].into()))))
            .chain(futures_util::stream::pending());
        let mut reading = std::pin::pin!(read(&mut frames, &state, &handle, &name));
        assert!(tokio::time::timeout(Duration::from_secs(1), &mut reading).await.is_err());
        assert_eq!(queue.try_iter().count(), ROOM / FRAME_ROOM, "the rest wait in the window's network");
        // The jobs dropped gave their room back, as jobs run do.
        assert!(tokio::time::timeout(Duration::from_secs(1), &mut reading).await.is_err());
        assert_eq!(queue.try_iter().count(), ROOM / FRAME_ROOM);
    }

    // What waits for a window is counted from when it is made, and the world is told once, when half is taken.
    #[test]
    fn a_line_is_full_until_half_of_it_is_taken() {
        let (line, _frames) = Line::new();
        line.count(OUT_BYTES - 1);
        assert!(!line.full());
        line.count(1);
        assert!(line.full());
        assert!(!line.state.took());
        line.state.waiting.fetch_sub(OUT_BYTES / 2 + 1, Ordering::SeqCst);
        assert!(line.state.took() && !line.state.took());
    }
}

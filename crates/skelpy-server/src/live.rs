//! A window's socket (docs/spec/protocols.md, "A window"): each frame it sends goes to the world's thread, and what the
//! world sends it is written out by a task of its own, as fast as the socket takes it or, under `--slow`, as a slow
//! network would carry it.

use crate::host::{Handle, Out};
use futures_util::{SinkExt, StreamExt};
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use skelpy_core::syntax::ast::StmtKind;
use skelpy_core::value::{Rec, Value, codec};
use skelpy_runtime::world::World;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

/// How a slow network carries frames, `--slow`: each arrives this long after it was sent, and this many bytes go at
/// each tick.
const LATENCY: Duration = Duration::from_millis(300);
const BAND_BYTES: usize = 256;
const TICK: Duration = Duration::from_millis(250);

/// How many windows' sockets are open: a server that hands its log over ends once each has answered its close, so the
/// close reaches the window and not a connection cut under it.
pub(crate) static OPEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// One socket counted among the open, until it is let go of.
struct Counted;

impl Drop for Counted {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A window's socket, from its upgrade until it closes.
pub(crate) async fn run(
    ws: WebSocketStream<TokioIo<Upgraded>>,
    handle: Handle,
    token: String,
    address: String,
    slow: bool,
) {
    OPEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _counted = Counted;
    let (sink, mut stream) = ws.split();
    let (out, frames) = tokio::sync::mpsc::unbounded_channel();
    let Some(name) = handle.ask(move |host| host.open(out, token, address)).await else { return };
    let writer = tokio::spawn(write(sink, frames, slow));
    while let Some(message) = stream.next().await {
        match message {
            Ok(Message::Binary(bytes)) => {
                let name = name.clone();
                handle.tell(move |host| host.receive(&name, &bytes));
            }
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }
    handle.tell(move |host| host.close(&name));
    // The writer ends once the world lets go of the window's channel, having sent what it held.
    let _ = writer.await;
}

type Sink = futures_util::stream::SplitSink<WebSocketStream<TokioIo<Upgraded>>, Message>;

// What the world sends a window, written to its socket.
async fn write(mut sink: Sink, mut frames: UnboundedReceiver<Out>, slow: bool) {
    if slow {
        return write_slowly(sink, frames).await;
    }
    while let Some(out) = frames.recv().await {
        match out {
            Out::Frame(bytes) => {
                if sink.send(Message::Binary(bytes.into())).await.is_err() {
                    return;
                }
            }
            Out::Close(code, reason) => {
                let _ = sink.send(Message::Close(Some(CloseFrame { code: code.into(), reason: reason.into() }))).await;
                return;
            }
        }
    }
}

// Under `--slow`, the frames wait for the link to be ready, and go a band of bytes at each tick; a frame larger than a
// band goes alone.
async fn write_slowly(mut sink: Sink, mut frames: UnboundedReceiver<Out>) {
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
                Some(Out::Close(code, reason)) => {
                    let _ = sink.send(Message::Close(Some(CloseFrame { code: code.into(), reason: reason.into() }))).await;
                    return;
                }
                None => return,
            },
            _ = ticks.tick() => {
                if ready_at.is_none_or(|at| Instant::now() < at) {
                    continue;
                }
                let mut budget = BAND_BYTES;
                while lane.front().is_some_and(|chunk| chunk.len() <= budget) {
                    let chunk = lane.pop_front().unwrap_or_default();
                    budget -= chunk.len();
                    if sink.send(Message::Binary(chunk.into())).await.is_err() {
                        return;
                    }
                }
                if budget == BAND_BYTES
                    && let Some(chunk) = lane.pop_front()
                    && sink.send(Message::Binary(chunk.into())).await.is_err()
                {
                    return;
                }
            }
        }
    }
}

/// Under `--slow`, what changed of the windows' presence is left out of a frame larger than a band, so a slow link
/// carries what the program changed first.
pub(crate) fn thin(world: &World, value: &Value) -> Value {
    if codec::size(value).is_ok_and(|size| size <= BAND_BYTES) {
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

//! The connections of a server (docs/spec/protocols.md, "Connections"): how many an address holds, and how long one may
//! keep the server waiting, before its request, in the middle of a body, or as it does not take what it is sent. A
//! connection that waits costs a descriptor of the process, which also opens the log.

use crate::routes::{self, Shared};
use crate::tls;
use http_body_util::BodyExt;
use hyper::body::{Body, Bytes};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Sleep;

/// The connections an address may hold open at once: the windows it may hold, and as many again and more for the pages
/// and the files they load. Behind a proxy that is trusted every connection is the proxy's, and it is the one to bound
/// them.
const PER_ADDRESS: usize = 512;

/// How long a request's line and headers may take to come whole, from when the connection opened or the request before
/// it was answered; so a connection that asks nothing is closed after as long.
pub(crate) const HEAD_WAIT: Duration = Duration::from_secs(30);

/// How long the next piece of a body may take to come, and the whole of it.
const PIECE_WAIT: Duration = Duration::from_secs(10);
const BODY_WAIT: Duration = Duration::from_mins(1);

/// How long a connection may take none of what is written to it before it is cut: a client that does not read, or whose
/// network is gone.
const STALL: Duration = Duration::from_secs(30);

/// How long the server waits to accept again when the system refuses it a connection, as when the process has as many
/// files open as it may.
const REFUSED_WAIT: Duration = Duration::from_millis(100);

/// The address limits are kept by: of IPv6 the network of 64 bits a home or a machine is given, any address of which
/// one client may take.
pub(crate) fn source_of(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) => {
            let network = u128::from(address) & !u128::from(u64::MAX);
            IpAddr::V6(network.into())
        }
        v4 @ IpAddr::V4(_) => v4,
    }
}

// How many connections each address holds open.
#[derive(Clone, Default)]
struct Open(Arc<Mutex<HashMap<IpAddr, usize>>>);

// A connection counted among its address's, until it is let go of.
struct Counted {
    open: Open,
    source: IpAddr,
}

impl Open {
    // A connection more of an address, when it may hold one more.
    fn count(&self, source: IpAddr) -> Option<Counted> {
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let held = open.entry(source).or_default();
        if *held >= PER_ADDRESS {
            return None;
        }
        *held += 1;
        Some(Counted { open: self.clone(), source })
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        let mut open = self.open.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = open.get_mut(&self.source) {
            *held -= 1;
            if *held == 0 {
                open.remove(&self.source);
            }
        }
    }
}

/// Takes the connections of a listener, each served by a task of its own, until it is told to stop.
pub(crate) async fn accept(
    shared: Arc<Shared>,
    listener: TcpListener,
    mut stopped: tokio::sync::oneshot::Receiver<()>,
) {
    let open = Open::default();
    let mut said = false;
    loop {
        let accepted = tokio::select! {
            _ = &mut stopped => return,
            accepted = listener.accept() => accepted,
        };
        let (stream, peer) = match accepted {
            Ok(accepted) => accepted,
            Err(why) => {
                // Said once until a connection is taken again, and tried again after a moment and not at once.
                if !std::mem::replace(&mut said, true) {
                    shared.first().handle.tell(move |host| {
                        host.world.server_log(format!("a connection could not be taken: {why}; it is tried again"));
                    });
                }
                tokio::time::sleep(REFUSED_WAIT).await;
                continue;
            }
        };
        said = false;
        let counted = if shared.opts.trust_proxy {
            None
        } else {
            let Some(counted) = open.count(source_of(peer.ip())) else { continue };
            Some(counted)
        };
        let _ = stream.set_nodelay(true);
        let shared = shared.clone();
        tokio::spawn(async move {
            let _counted = counted;
            serve(shared, Paced { stream, stalled: None }, peer).await;
        });
    }
}

// A connection, over TLS when the server serves it, its requests answered one after another, and upgraded when one is
// a window's socket. A client that does not finish its handshake in time is let go.
async fn serve(shared: Arc<Shared>, stream: Paced, peer: SocketAddr) {
    match shared.tls.clone() {
        Some(tls) => {
            let accepted = tokio::time::timeout(tls::HANDSHAKE, tls.acceptor.accept(stream)).await;
            if let Some(mistake) = tls.mistake() {
                shared.first().handle.tell(move |host| host.world.server_log(mistake));
            }
            let Ok(Ok(stream)) = accepted else { return };
            answer_on(shared, stream, peer).await;
        }
        None => answer_on(shared, stream, peer).await,
    }
}

async fn answer_on<S>(shared: Arc<Shared>, stream: S, peer: SocketAddr)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let service = service_fn(move |req| {
        let shared = shared.clone();
        async move { Ok::<_, std::convert::Infallible>(routes::answer(shared, req, peer).await) }
    });
    let _ = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEAD_WAIT)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades()
        .await;
}

/// Why a body was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unread {
    /// It is larger than its route takes.
    TooLarge,
    /// It did not come whole in time, or its connection failed.
    Cut,
}

/// A body whole, of at most `most` bytes, refused before it is all read when it is larger, or as soon as it is late: so
/// a sender no one knows yet cannot make the server hold more, or wait for it without end.
///
/// # Errors
/// Why it was not read.
pub(crate) async fn read_whole<B>(body: B, most: usize) -> Result<Bytes, Unread>
where
    B: Body<Data = Bytes> + Unpin,
{
    read_within(body, most, BODY_WAIT).await
}

/// A body whole, as `read_whole` reads one, that may take as long as `wait` as long as it comes.
///
/// # Errors
/// Why it was not read.
pub(crate) async fn read_within<B>(mut body: B, most: usize, wait: Duration) -> Result<Bytes, Unread>
where
    B: Body<Data = Bytes> + Unpin,
{
    if body.size_hint().lower() > most as u64 {
        return Err(Unread::TooLarge);
    }
    let whole = async {
        // A body that came in one piece, as most do, is given as it is.
        let mut first: Option<Bytes> = None;
        let mut rest: Vec<u8> = Vec::new();
        let mut length = 0;
        loop {
            let piece = match tokio::time::timeout(PIECE_WAIT, body.frame()).await {
                Ok(Some(Ok(frame))) => frame.into_data().unwrap_or_default(),
                Ok(None) => break,
                Ok(Some(Err(_))) | Err(_) => return Err(Unread::Cut),
            };
            length += piece.len();
            if length > most {
                return Err(Unread::TooLarge);
            }
            match &first {
                None => first = Some(piece),
                Some(held) => {
                    if rest.is_empty() {
                        rest.extend_from_slice(held);
                    }
                    rest.extend_from_slice(&piece);
                }
            }
        }
        Ok(if rest.is_empty() { first.unwrap_or_default() } else { rest.into() })
    };
    tokio::time::timeout(wait, whole).await.unwrap_or(Err(Unread::Cut))
}

// A connection whose writes may not stall for longer than `STALL`: cut then, whoever writes, an answer to a request or
// a window's frames.
struct Paced {
    stream: TcpStream,
    stalled: Option<Pin<Box<Sleep>>>,
}

impl Paced {
    fn paced<T>(&mut self, cx: &mut Context<'_>, wrote: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        if wrote.is_ready() {
            self.stalled = None;
            return wrote;
        }
        let stalled = self.stalled.get_or_insert_with(|| Box::pin(tokio::time::sleep(STALL)));
        stalled.as_mut().poll(cx).map(|()| Err(io::ErrorKind::TimedOut.into()))
    }
}

impl AsyncRead for Paced {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, into: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, into)
    }
}

impl AsyncWrite for Paced {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        let wrote = Pin::new(&mut self.stream).poll_write(cx, bytes);
        self.paced(cx, wrote)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        pieces: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let wrote = Pin::new(&mut self.stream).poll_write_vectored(cx, pieces);
        self.paced(cx, wrote)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::Full;

    #[test]
    fn an_address_holds_so_many_connections_and_one_more_once_one_closes() {
        let open = Open::default();
        let source = source_of("203.0.113.7".parse().expect("an address"));
        let mut held: Vec<Counted> = (0..PER_ADDRESS).map_while(|_| open.count(source)).collect();
        assert_eq!(held.len(), PER_ADDRESS);
        assert!(open.count(source).is_none(), "and no more");
        assert!(open.count(source_of("203.0.113.8".parse().expect("an address"))).is_some(), "another has its own");
        held.pop();
        assert!(open.count(source).is_some());
        drop(held);
        assert!(open.0.lock().expect("unpoisoned").is_empty(), "and what closed is forgotten");
    }

    #[test]
    fn the_addresses_of_one_network_of_ipv6_are_one() {
        let of = |text: &str| source_of(text.parse().expect("an address"));
        assert_eq!(of("2001:db8:1:2::1"), of("2001:db8:1:2:ffff:ffff:ffff:ffff"));
        assert_ne!(of("2001:db8:1:2::1"), of("2001:db8:1:3::1"));
        assert_eq!(of("::ffff:203.0.113.7"), of("203.0.113.7"));
    }

    // A body that gives its first piece and then nothing, or a piece every five seconds without end.
    struct Slow {
        every: Option<Duration>,
        next: Pin<Box<Sleep>>,
    }

    impl Slow {
        fn new(every: Option<Duration>) -> Slow {
            Slow { every, next: Box::pin(tokio::time::sleep(Duration::ZERO)) }
        }
    }

    impl Body for Slow {
        type Data = Bytes;
        type Error = io::Error;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<Option<Result<hyper::body::Frame<Bytes>, io::Error>>> {
            if self.next.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            let after = self.every.unwrap_or(Duration::MAX / 4);
            self.next = Box::pin(tokio::time::sleep(after));
            Poll::Ready(Some(Ok(hyper::body::Frame::data(Bytes::from_static(b"some of")))))
        }
    }

    // A body that never ended held its connection, and a server that had handed its log over, for good.
    #[tokio::test(start_paused = true)]
    async fn a_body_that_stops_coming_or_never_ends_is_let_go_of() {
        let began = tokio::time::Instant::now();
        assert_eq!(read_whole(Slow::new(None), 1000).await, Err(Unread::Cut));
        assert_eq!(began.elapsed().as_secs(), PIECE_WAIT.as_secs());
        assert_eq!(read_whole(Slow::new(Some(Duration::from_secs(5))), 1000).await, Err(Unread::Cut));
        assert_eq!(began.elapsed().as_secs(), (PIECE_WAIT + BODY_WAIT).as_secs());
        assert_eq!(read_whole(Slow::new(Some(Duration::from_secs(5))), 20).await, Err(Unread::TooLarge));
        assert_eq!(read_whole(Full::new(Bytes::from_static(b"whole")), 20).await, Ok(Bytes::from_static(b"whole")));
    }
}

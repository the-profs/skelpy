//! A window of a program, whichever stack serves it: its socket, the screen it holds, the calls it makes, and what
//! it waits to see. A stack says how its windows speak in a module of its own, `skelpy`, `plain`, or `phoenix`; what
//! a window holds is the same for all, JSON by the names of the program, so a check or a load is written once.

use crate::{phoenix, plain, skelpy};
use futures_util::{SinkExt, StreamExt};
use skelpy_core::value::json::Json;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::Request;

/// How long a window waits for a word of its server before it says the server is gone.
pub const LOST: Duration = Duration::from_secs(20);

/// The stacks a program of the comparison is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stack {
    /// Skelpy, the server that `skelpy build` writes.
    Skelpy,
    /// Node.js with PostgreSQL.
    Node,
    /// Elixir with Phoenix and PostgreSQL.
    Phoenix,
    /// Rust with axum and SQLite.
    Axum,
}

impl Stack {
    /// The stack of a name, as the commands take it.
    pub fn named(name: &str) -> Option<Stack> {
        [Stack::Skelpy, Stack::Node, Stack::Phoenix, Stack::Axum].into_iter().find(|stack| stack.name() == name)
    }

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            Stack::Skelpy => "skelpy",
            Stack::Node => "node",
            Stack::Phoenix => "phoenix",
            Stack::Axum => "axum",
        }
    }
}

/// How the operator of a server is reached.
#[derive(Clone, Debug)]
pub enum Operator {
    /// By the commands of a server that `skelpy build` wrote, on the log in this folder.
    Server {
        /// The server's file.
        server: PathBuf,
        /// The folder of its data.
        data: PathBuf,
    },
    /// By a window that says this key.
    Key(String),
}

/// A server of a program.
#[derive(Clone, Debug)]
pub struct Target {
    /// The stack it is written in.
    pub stack: Stack,
    /// The port it listens on, on this machine.
    pub port: u16,
    /// How its operator is reached.
    pub operator: Operator,
}

/// A device: the token its cookie holds, and the address it comes from.
#[derive(Clone, Debug)]
pub struct Device {
    /// 32 small hex digits.
    pub token: String,
    /// An address of IPv4.
    pub address: String,
}

/// A value a call is given, by the kind the program reads it as.
#[derive(Clone, Debug)]
pub enum Arg {
    /// An `Id`, as the stack writes one.
    Id(String),
    /// A whole number.
    Int(i64),
    /// A text.
    Text(String),
}

/// What a call was answered.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// It was done, and what it gave, when the stack says it.
    Ok(Option<String>),
    /// The program refused it, and said this to the person.
    Reject(String),
    /// It failed, with this word.
    Failure(String),
}

/// A screen a window asks to be at.
#[derive(Clone, Copy, Debug)]
pub struct Place<'p> {
    /// The `Id` of the organisation it is a screen of, and none of the program's first screen.
    pub of: Option<&'p str>,
    /// The screen's name.
    pub screen: &'p str,
}

/// The screen a window holds: each value its page reads, by its name, a flow as the list of its rows.
#[derive(Clone, Debug, Default)]
pub struct Screen {
    held: Vec<(String, Json)>,
    /// The organisation its page is of, and none of a page outside any.
    pub of: Option<String>,
}

impl Screen {
    /// What it holds under a name.
    pub fn get(&self, name: &str) -> Option<&Json> {
        self.held.iter().find(|(held, _)| held == name).map(|(_, value)| value)
    }

    /// The names it holds something under.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.held.iter().map(|(name, _)| name.as_str())
    }

    /// Another page whole, in the place of this one: of an organisation, or of none.
    pub fn turn(&mut self, of: Option<String>) {
        self.held.clear();
        self.of = of;
    }

    /// The rows of a flow, none of one it does not hold.
    pub fn rows(&self, name: &str) -> &[Json] {
        match self.get(name) {
            Some(Json::List(rows)) => rows,
            _ => &[],
        }
    }

    /// A value set, in the place of the one of its name.
    pub fn set(&mut self, name: &str, value: Json) {
        match self.held.iter_mut().find(|(held, _)| held == name) {
            Some((_, held)) => *held = value,
            None => self.held.push((name.to_string(), value)),
        }
    }

    /// Rows of a flow that changed: those whose `id` is one of `drop` go, and each of `upsert` takes the place of the
    /// row of its `id`, or comes last.
    pub fn change(&mut self, name: &str, drop: &[Json], upsert: Vec<Json>) {
        if !matches!(self.get(name), Some(Json::List(_))) {
            self.set(name, Json::List(Vec::new()));
        }
        let Some((_, Json::List(rows))) = self.held.iter_mut().find(|(held, _)| held == name) else { return };
        rows.retain(|row| !drop.iter().any(|key| row.get("id") == Some(key)));
        for row in upsert {
            match rows.iter_mut().find(|held| held.get("id").is_some() && held.get("id") == row.get("id")) {
                Some(held) => *held = row,
                None => rows.push(row),
            }
        }
    }
}

/// What a frame a window was sent said.
pub enum Said {
    /// A page whole, which its screen now holds in the place of what it held.
    Page,
    /// What changed of its page, which its screen now holds.
    Screen,
    /// The answer of a call, by the number the window gave it.
    Answer(u64, Answer),
    /// The page it asked for is not open to its person.
    Closed,
    /// Nothing a window of the comparison reads.
    Other,
}

/// What a window keeps of how its stack speaks.
pub enum Speaks {
    /// As a window of Skelpy.
    Skelpy(skelpy::Heard),
    /// JSON as the ports on Node.js and axum say it.
    Plain,
    /// A channel of Phoenix.
    Phoenix(phoenix::Channel),
}

/// A window on a server.
pub struct Window {
    socket: WebSocketStream<TcpStream>,
    speaks: Speaks,
    calls: u64,
    /// What it holds.
    pub screen: Screen,
}

impl Window {
    /// A window opened on a server by a device, with its screen: the operator's when it says so, on a stack whose
    /// operator is a window.
    ///
    /// # Errors
    /// A server that does not answer, or says what no server of the stack says.
    pub async fn open(target: &Target, device: &Device, operator: bool) -> Result<Window, String> {
        let key = match (&target.operator, operator) {
            (Operator::Key(key), true) => Some(key.as_str()),
            _ => None,
        };
        Window::opened(target, device, key, None).await
    }

    /// A window opened by a device at a screen of an organisation, as a browser opened at its address. Its screen
    /// says the organisation when its person is let in, and is the program's first, of no organisation, when not.
    ///
    /// # Errors
    /// A server that does not answer, or says what no server of the stack says.
    pub async fn open_in(target: &Target, device: &Device, place: Place<'_>) -> Result<Window, String> {
        Window::opened(target, device, None, Some(place)).await
    }

    async fn opened(
        target: &Target,
        device: &Device,
        key: Option<&str>,
        place: Option<Place<'_>>,
    ) -> Result<Window, String> {
        let (request, speaks, hello): (Request, Speaks, Vec<Message>) = match target.stack {
            Stack::Skelpy => skelpy::opens(target.port, device, place)?,
            Stack::Node | Stack::Axum => plain::opens(target.port, device, key, place)?,
            Stack::Phoenix => phoenix::opens(target.port, device, key, place)?,
        };
        let stream = TcpStream::connect(("127.0.0.1", target.port)).await.map_err(|err| format!("no server: {err}"))?;
        stream.set_nodelay(true).map_err(|err| err.to_string())?;
        let (socket, _) =
            tokio_tungstenite::client_async(request, stream).await.map_err(|err| format!("no socket: {err}"))?;
        let mut window = Window { socket, speaks, calls: 0, screen: Screen::default() };
        for message in hello {
            window.say(message).await?;
        }
        window.page().await?;
        Ok(window)
    }

    // The page the window asked for, waited for: the first page is asked for, on a stack that waits to be asked, when
    // the one it asked for is not open to its person.
    async fn page(&mut self) -> Result<(), String> {
        loop {
            match self.hear().await? {
                Said::Page => return Ok(()),
                Said::Closed => {
                    if let Some(first) = phoenix::first(&mut self.speaks) {
                        self.say(first).await?;
                    }
                }
                Said::Screen | Said::Answer(..) | Said::Other => {}
            }
        }
    }

    /// The window taken to another screen, as a page does when its person opens one: whether the person was let in,
    /// and the window is where it was when not.
    ///
    /// # Errors
    /// A server that does not answer.
    pub async fn go(&mut self, place: Place<'_>) -> Result<bool, String> {
        self.calls += 1;
        let id = self.calls;
        let says = match &mut self.speaks {
            Speaks::Skelpy(_) => vec![skelpy::goes(place)?],
            Speaks::Plain => vec![plain::goes(id, place)],
            Speaks::Phoenix(channel) => phoenix::goes(channel, place),
        };
        for message in says {
            self.say(message).await?;
        }
        loop {
            match self.hear().await? {
                Said::Page => return Ok(self.screen.of.as_deref() == place.of),
                Said::Closed => match phoenix::first(&mut self.speaks) {
                    Some(first) => self.say(first).await?,
                    None => return Ok(false),
                },
                Said::Answer(of, Answer::Failure(_)) if of == id => return Ok(false),
                Said::Screen | Said::Answer(..) | Said::Other => {}
            }
        }
    }

    async fn say(&mut self, message: Message) -> Result<(), String> {
        self.socket.send(message).await.map_err(|err| format!("the socket closed: {err}"))
    }

    // The next frame the window is sent, taken into its screen.
    async fn hear(&mut self) -> Result<Said, String> {
        loop {
            if let Some(beat) = phoenix::beat(&mut self.speaks) {
                self.say(beat).await?;
            }
            let heard = tokio::time::timeout(LOST, self.socket.next()).await;
            let message = match heard {
                Err(_) => return Err(format!("the server said nothing for {} s", LOST.as_secs())),
                Ok(Some(Ok(message))) => message,
                Ok(closed) => return Err(format!("the socket closed: {closed:?}")),
            };
            let said = match (&mut self.speaks, &message) {
                (Speaks::Skelpy(_), Message::Binary(bytes)) => skelpy::hears(bytes, &mut self.screen)?,
                (Speaks::Plain, Message::Text(text)) => plain::hears(text.as_str(), &mut self.screen)?,
                (Speaks::Phoenix(channel), Message::Text(text)) => {
                    phoenix::hears(channel, text.as_str(), &mut self.screen)?
                }
                (_, Message::Close(why)) => return Err(format!("the server closed the window: {why:?}")),
                _ => continue,
            };
            return Ok(said);
        }
    }

    /// A call made, and its answer, once the window holds what the server sent before it.
    ///
    /// # Errors
    /// A server that does not answer.
    pub async fn call(&mut self, name: &str, args: &[(&str, Arg)]) -> Result<Answer, String> {
        self.calls += 1;
        let id = self.calls;
        let message = match &mut self.speaks {
            Speaks::Skelpy(speaks) => skelpy::calls(speaks, id, name, args)?,
            Speaks::Plain => plain::calls(id, name, args),
            Speaks::Phoenix(speaks) => phoenix::calls(speaks, id, name, args),
        };
        self.say(message).await?;
        loop {
            if let Said::Answer(of, answer) = self.hear().await?
                && of == id
            {
                if let Speaks::Skelpy(speaks) = &mut self.speaks {
                    skelpy::heard(speaks, id);
                }
                return Ok(answer);
            }
        }
    }

    /// Whether its screen came to hold what is looked for, within a time: it reads what it is sent until then.
    ///
    /// # Errors
    /// A server that closed the window.
    pub async fn until(&mut self, most: Duration, seen: impl Fn(&Screen) -> bool) -> Result<bool, String> {
        let end = Instant::now() + most;
        while !seen(&self.screen) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            match tokio::time::timeout(left, self.hear()).await {
                Err(_) => return Ok(false),
                Ok(said) => {
                    said?;
                }
            }
        }
        Ok(true)
    }

    /// What it was sent for this long, taken into its screen.
    ///
    /// # Errors
    /// A server that closed the window.
    pub async fn watch(&mut self, time: Duration) -> Result<(), String> {
        self.until(time, |_| false).await.map(|_| ())
    }

    /// The window closed.
    pub async fn close(mut self) {
        if let Speaks::Skelpy(speaks) = &mut self.speaks
            && let Some(last) = skelpy::leaves(speaks)
        {
            let _ = self.socket.send(last).await;
        }
        let _ = self.socket.close(None).await;
    }
}

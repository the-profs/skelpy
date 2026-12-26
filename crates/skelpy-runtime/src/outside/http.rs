//! Another system a program sends to (docs/design/outside.md): a model, asked through the Messages API, which
//! Anthropic and DeepSeek speak, or a service over HTTP. Each answers a text. The address is the program's, the key the
//! environment's; what is sent goes to that address only, never to one a redirect names, and nothing of what comes
//! back is run. TLS is spoken with the certificates the system trusts.

use super::{Again, Asked, Fault};
use skelpy_core::syntax::ast::{Secret, Source};
use skelpy_core::value::json::{Json, parse_json};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

/// The most an answer holds, in bytes: an answer that is longer fails the call, so a service cannot fill the server.
use skelpy_core::bounds::ANSWER_BYTES;
/// The most a model writes in one answer.
const MODEL_TOKENS: i64 = 2048;
/// How many times a call that may be asked again is, after the first, and how long it waits before the first of them,
/// twice as long before the next.
const RETRIES: u32 = skelpy_core::bounds::ASK_ATTEMPTS - 1;
#[allow(clippy::cast_sign_loss)]
const RETRY: Duration = Duration::from_millis(skelpy_core::bounds::ASK_AGAIN_MS as u64);

// How a call to a model or a service failed, by which it is known whether it may be made again.
#[derive(Debug)]
pub(super) enum Failed {
    // Nothing was done: the system was not reached, or answered that it is asked too much, 429.
    NotDone(String),
    // It was sent, and whether it was done is not known: a status of 5xx, or a connection that broke.
    Unknown(String),
    // The same, of a system that took longer than its time, which is not waited for again at once.
    Late(String),
    // It never will be, asked so: a path that is not one, another status, or an answer that is not read.
    Refused(String),
}

impl Failed {
    // What the call that asked is told: a post that may have been done is done twice if it is sent again, unless the
    // service knows it by its key.
    pub(super) fn fault(self, asked: &Asked) -> Fault {
        let twice = matches!(asked, Asked::Post(_, _, key) if key.is_empty());
        match self {
            Failed::Unknown(why) | Failed::Late(why) if twice => Fault { why, again: Again::Repeats },
            Failed::NotDone(why) | Failed::Unknown(why) | Failed::Late(why) => Fault::for_now(why),
            Failed::Refused(why) => Fault::for_good(why),
        }
    }
}

/// What a model or a service is reached by.
#[derive(Clone)]
pub enum Client {
    /// A model at an address, by its name, with its key.
    Model {
        /// The address of the Messages API.
        address: String,
        /// The model.
        model: String,
        /// The key.
        key: String,
        /// The connections.
        agent: ureq::Agent,
    },
    /// A service at an address, with its key.
    Service {
        /// The address, under which every path is.
        address: String,
        /// The key.
        key: String,
        /// The header a post carries its key in, when the service knows one it is sent again by it.
        once: Option<String>,
        /// The connections.
        agent: ureq::Agent,
    },
}

// The connections of a client: no redirect followed, which could take the request, and its key, to another address,
// but read as the status it is, TLS with AWS-LC and the system's trust, and
// a time for the whole of each call; and as many kept open to an address, once a call is answered, as `kept` says.
fn agent(time: Duration, kept: usize) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .timeout_global(Some(time))
        .max_idle_connections_per_host(kept)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .tls_config(tls)
        .build()
        .new_agent()
}

// How many connections to an address are kept open for the next call.
const KEPT: usize = 3;

/// Why an address did not answer: what was said of it, and whether it was only late, when what was sent may have been
/// done all the same.
#[derive(Clone, Debug)]
pub struct Unanswered {
    /// What was said of it.
    pub why: String,
    /// Whether it did not answer in time.
    pub late: bool,
}

impl From<ureq::Error> for Unanswered {
    fn from(err: ureq::Error) -> Unanswered {
        Unanswered { late: matches!(err, ureq::Error::Timeout(_)), why: failed(&err) }
    }
}

// Why a request failed, in words of whoever runs the program and not of the library that made it.
fn failed(err: &ureq::Error) -> String {
    use std::io::ErrorKind::{
        AddrNotAvailable, BrokenPipe, ConnectionAborted, ConnectionRefused, ConnectionReset, HostUnreachable,
        NetworkUnreachable, UnexpectedEof,
    };
    match err {
        ureq::Error::HostNotFound => "no address is known for its name".into(),
        ureq::Error::ConnectionFailed => "it is not reached".into(),
        ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect) => "it is not reached in time".into(),
        ureq::Error::Timeout(_) => "it did not answer in time".into(),
        ureq::Error::Io(io) => match io.kind() {
            ConnectionRefused => "nothing answers at its address".into(),
            HostUnreachable | NetworkUnreachable | AddrNotAvailable => "it is not reached".into(),
            ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof => {
                "it closed the connection before it answered".into()
            }
            _ => io.to_string(),
        },
        other => other.to_string(),
    }
}

/// Bytes posted to an address, with headers, as the operator's commands ask a server: its status and the text it
/// answered, or why it did not answer.
///
/// # Errors
/// When the address is not reached, or does not answer in time.
pub fn post(
    address: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
    time: Duration,
) -> Result<(u16, String), Unanswered> {
    let mut request = agent(time, 0).post(address);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let mut answer = request.send(body)?;
    let status = answer.status().as_u16();
    let text = answer.body_mut().read_to_string()?;
    Ok((status, text))
}

/// What an address answered to a GET: its status, the address a redirect names, and its body, or none when it is
/// longer than the most asked for, which is found without reading it whole. A redirect is not followed: the one who
/// asked decides whether the address it names may be asked.
pub struct Got {
    /// The status.
    pub status: u16,
    /// Where a redirect sends to, as it is written.
    pub location: Option<String>,
    /// The body, when it is no longer than the most asked for.
    pub body: Option<Vec<u8>>,
}

/// An address asked for what it holds, at most `most` bytes of it, as `skelpy add` fetches a package.
///
/// # Errors
/// When the address is not reached, or does not answer in time.
pub fn get(address: &str, most: u64, time: Duration) -> Result<Got, String> {
    let mut answer = agent(time, 0).get(address).call().map_err(|err| err.to_string())?;
    let status = answer.status().as_u16();
    let location = answer.headers().get("location").and_then(|value| value.to_str().ok()).map(str::to_string);
    // A length that says the body is too long is believed before any of it is read.
    let said = answer.headers().get("content-length").and_then(|value| value.to_str().ok()?.parse::<u64>().ok());
    if said.is_some_and(|length| length > most) {
        return Ok(Got { status, location, body: None });
    }
    let mut body = Vec::new();
    answer.body_mut().as_reader().take(most + 1).read_to_end(&mut body).map_err(|err| err.to_string())?;
    let whole = body.len() as u64 <= most;
    Ok(Got { status, location, body: whole.then_some(body) })
}

/// The address of a path of a service: under the service's address, and never another host or a path above it, as a
/// URL is read in a browser.
///
/// # Errors
/// A path that does not start with `/`, or that leaves the address.
pub fn path_of(address: &str, path: &str) -> Result<String, String> {
    let quoted = Json::Text(path.to_string()).line();
    if !path.starts_with('/') {
        return Err(format!("a path starts with /, and {quoted} does not"));
    }
    let leaves = || format!("{quoted} leaves {address}");
    let base = url::Url::parse(address).map_err(|_| leaves())?;
    let url = url::Url::parse(&format!("{}{path}", address.trim_end_matches('/'))).map_err(|_| leaves())?;
    let root = base.path().trim_end_matches('/');
    let under = root.is_empty() || url.path() == root || url.path().starts_with(&format!("{root}/"));
    if url.origin() != base.origin() || !under || url.fragment().is_some_and(|fragment| !fragment.is_empty()) {
        return Err(leaves());
    }
    Ok(url.to_string())
}

impl Client {
    /// The client of a model or a service at an address, with its key from the environment.
    ///
    /// # Errors
    /// A key that is not set.
    pub fn new(secret: &Secret, key: &str) -> Result<Client, Fault> {
        let address = secret.address.clone().unwrap_or_default();
        // A key that is not set is a server that is not ready yet, which an operator mends.
        if key.is_empty() {
            return Err(Fault::for_now(format!("{} is not set, so {address} is not asked", secret.env)));
        }
        let key = key.to_string();
        // As long as its secret says, or a minute for a model and ten seconds for a service.
        let time = Duration::from_millis(u64::try_from(secret.wait_ms()).unwrap_or(0));
        Ok(if secret.source == Source::Model {
            Client::Model { address, model: secret.model.clone().unwrap_or_default(), key, agent: agent(time, KEPT) }
        } else {
            // A connection kept open is one the service may close as it is sent a post, which is then not known to be
            // done: a service that knows no key is sent each on one of its own.
            let once = secret.once_by.clone();
            let kept = if once.is_some() { KEPT } else { 0 };
            Client::Service { address, key, agent: agent(time, kept), once }
        })
    }

    /// What the system answers. A model asked and a path read are asked again at once when the system was busy or could
    /// not be reached, since asking again changes nothing there; and so is a post the service knows by its key, which it
    /// does once. A delete is asked again by the outbox, until it is done.
    ///
    /// # Errors
    /// Why the system did not answer, and whether the same may be asked later.
    pub fn answer(&self, asked: &Asked) -> Result<String, Fault> {
        let again = match asked {
            Asked::Ask(_) | Asked::Get(_) => true,
            Asked::Post(_, _, key) => !key.is_empty(),
            Asked::Delete(_) => false,
        };
        let mut attempt = 0;
        loop {
            match self.ask(asked) {
                Err(Failed::NotDone(_) | Failed::Unknown(_)) if again && attempt < RETRIES => {
                    std::thread::sleep(RETRY * 2u32.pow(attempt));
                    attempt += 1;
                }
                answered => return answered.map_err(|failed| failed.fault(asked)),
            }
        }
    }

    fn ask(&self, asked: &Asked) -> Result<String, Failed> {
        let refused = |why: &str| Failed::Refused(why.to_string());
        match self {
            Client::Model { address, model, key, agent } => {
                let Asked::Ask(prompt) = asked else { return Err(refused("a model is asked")) };
                let body = Json::Object(vec![
                    ("model".into(), Json::Text(model.clone())),
                    ("max_tokens".into(), Json::Int(MODEL_TOKENS)),
                    (
                        "messages".into(),
                        Json::List(vec![Json::Object(vec![
                            ("role".into(), Json::Text("user".into())),
                            ("content".into(), Json::Text(prompt.clone())),
                        ])]),
                    ),
                ]);
                let answer = agent
                    .post(address)
                    .header("x-api-key", key)
                    .header("anthropic-version", "2023-06-01")
                    .content_type("application/json")
                    .send(body.line())
                    .map_err(|err| link(&err))?;
                // What a model said of a request it refused may hold what it was sent, so only its status is said.
                let status = answer.status().as_u16();
                if !answer.status().is_success() {
                    return Err(status_failed(status, "the model"));
                }
                let text = bounded(answer)?;
                let data = parse_json(&text).map_err(|_| refused("the answer of the model is not JSON"))?;
                let mut said = String::new();
                if let Json::Object(fields) = &data
                    && let Some((_, Json::List(blocks))) = fields.iter().find(|(name, _)| name == "content")
                {
                    for block in blocks {
                        let Json::Object(block) = block else { continue };
                        let field = |name: &str| block.iter().find(|(key, _)| key == name).map(|(_, value)| value);
                        if let (Some(Json::Text(kind)), Some(Json::Text(text))) = (field("type"), field("text"))
                            && kind == "text"
                        {
                            said.push_str(text);
                        }
                    }
                }
                Ok(said)
            }
            Client::Service { address, key, once, agent } => {
                let bearer = format!("Bearer {key}");
                let url = |path: &str| path_of(address, path).map_err(Failed::Refused);
                let sent = match asked {
                    Asked::Ask(_) => return Err(refused("a service is asked by get or post")),
                    Asked::Get(path) => agent.get(&url(path)?).header("authorization", &bearer).call(),
                    Asked::Post(path, body, known) => {
                        let mut post =
                            agent.post(&url(path)?).header("authorization", &bearer).content_type("application/json");
                        if let Some(header) = once
                            && !known.is_empty()
                        {
                            post = post.header(header, known);
                        }
                        post.send(body.as_str())
                    }
                    Asked::Delete(path) => agent.delete(&url(path)?).header("authorization", &bearer).call(),
                };
                let answer = sent.map_err(|err| link(&err))?;
                let status = answer.status().as_u16();
                // A person who is not there is deleted too; and what a service says of one it deleted is not read.
                if matches!(asked, Asked::Delete(_)) && (status == 404 || answer.status().is_success()) {
                    return Ok(String::new());
                }
                if !answer.status().is_success() {
                    return Err(status_failed(status, "the service"));
                }
                bounded(answer)
            }
        }
    }
}

// A status the system answered: 429 says it did nothing, and may later; 5xx, that it failed as it did it; and another,
// that it never will.
pub(super) fn status_failed(status: u16, who: &str) -> Failed {
    let why = format!("{who} answered {status}");
    match status {
        429 => Failed::NotDone(why),
        500.. => Failed::Unknown(why),
        _ => Failed::Refused(why),
    }
}

// A connection that failed: one that was never made sent nothing.
fn link(err: &ureq::Error) -> Failed {
    use std::io::ErrorKind::{AddrNotAvailable, ConnectionRefused, HostUnreachable, NetworkUnreachable};
    let why = failed(err);
    match err {
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::Tls(_)
        | ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect) => Failed::NotDone(why),
        ureq::Error::Io(io)
            if matches!(io.kind(), ConnectionRefused | HostUnreachable | NetworkUnreachable | AddrNotAvailable) =>
        {
            Failed::NotDone(why)
        }
        ureq::Error::Timeout(_) => Failed::Late(why),
        _ => Failed::Unknown(why),
    }
}

// The body of an answer, read up to the limit.
fn bounded(answer: ureq::http::Response<ureq::Body>) -> Result<String, Failed> {
    let mut bytes = Vec::new();
    answer
        .into_body()
        .into_reader()
        .take(ANSWER_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| link(&ureq::Error::from(err)))?;
    if bytes.len() as u64 > ANSWER_BYTES {
        return Err(Failed::Refused(format!("the answer is over {ANSWER_BYTES} bytes")));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

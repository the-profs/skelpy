//! `skelpy mcp`: the language, served to an AI agent over the Model Context Protocol, on standard input and output. It
//! teaches the language from the documentation that ships with this version of skelpy, so the two never disagree, and it
//! checks, tests, and maps a program, so the agent learns from the compiler, which is the best teacher a model has of a
//! language it has seldom seen (docs/research.md, part two).
//!
//! It speaks the revision of 2026-07-28, which is stateless: each request says its version in `_meta`, and
//! `server/discover` says what the server is. It answers `initialize` too, so a client of an earlier revision is served
//! as that revision asks (docs/design/ai.md). Its tools, its prompt, and what it tells the model are files the first
//! build reads too (docs/agents/).

use crate::End;
use crate::args::{Parsed, Usage};
use crate::check::{entry_of, folder_of, lines_of};
use crate::confirm::{Confirmations, Refused, call_key};
use crate::explain::error_pages;
use crate::map::{between, diff_text, effect_text, field_line, map_text, program_map};
use crate::operate::{
    Answered, Running, Signed, Unasked, ask_operator, ask_running, forgotten_text, id_from_hex, operator_call_of,
};
use crate::paths::{leaves, relative, resolve};
use crate::processing::{processing_of, processing_text};
use crate::security::program_report;
use crate::surface::{Surface, surfaces_of, surfaces_text};
use crate::why::why_reaches;
use skelpy_core::check::program::Program;
use skelpy_core::errors::diagnostics::diagnostics;
use skelpy_core::errors::render::{AGENT, render_errors, render_found};
use skelpy_core::log::event::record;
use skelpy_core::log::why::why_history;
use skelpy_core::package::Failure;
use skelpy_core::package::read::{Reading, resolve_program};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::syntax::show::written_name;
use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, js_number, parse_json};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::log::lock::holder;
use skelpy_runtime::world::forget::erasing_services;
use skelpy_runtime::world::serve::wall_clock;
use skelpy_runtime::world::{Failed, Ids, Stopped, World};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// The revision this server speaks, and those of before it that it serves as they ask.
pub const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

// The errors of JSON-RPC, and the one of MCP for a version the server does not speak.
const PARSE: i64 = -32700;
const INVALID: i64 = -32600;
const NO_METHOD: i64 = -32601;
const PARAMS: i64 = -32602;
const INTERNAL: i64 = -32603;
const VERSION: i64 = -32022;

/// How long a change waits for the server.
const CHANGE: Duration = Duration::from_mins(1);

const REFERENCE: &str = include_str!("../../../docs/reference.md");
const GUIDE: &str = include_str!("../../../docs/guide.md");
const INSTRUCTIONS_TEXT: &str = include_str!("../../../docs/agents/instructions.md");
const AGENTS: &str = include_str!("../../../docs/agents/mcp.json");

/// What the server tells the model, once, about how to work with it.
fn instructions() -> &'static str {
    INSTRUCTIONS_TEXT.trim_end()
}

// The tools and the prompt, as the file both builds read holds them.
static LISTS: LazyLock<(Vec<Json>, Vec<Json>)> = LazyLock::new(|| {
    let Some(Json::Object(fields)) = parse_json(AGENTS) else { return (Vec::new(), Vec::new()) };
    let list = |key: &str| match fields.iter().find(|(name, _)| name == key) {
        Some((_, Json::List(items))) => items.clone(),
        _ => Vec::new(),
    };
    (list("tools"), list("prompts"))
});

fn supported() -> Vec<&'static str> {
    std::iter::once(MODERN).chain(LEGACY).collect()
}

fn server_info() -> Json {
    obj(vec![("name", text("skelpy")), ("version", text(skelpy_core::VERSION))])
}

fn obj(fields: Vec<(&str, Json)>) -> Json {
    Json::Object(fields.into_iter().map(|(name, value)| (name.to_string(), value)).collect())
}

fn text(value: impl Into<String>) -> Json {
    Json::Text(value.into())
}

fn texts(items: &[String]) -> Json {
    Json::List(items.iter().map(|item| Json::Text(item.clone())).collect())
}

fn get<'a>(fields: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    fields.iter().rev().find(|(name, _)| name == key).map(|(_, value)| value)
}

fn str_of<'a>(fields: &'a [(String, Json)], key: &str) -> Option<&'a str> {
    match get(fields, key) {
        Some(Json::Text(text)) => Some(text),
        _ => None,
    }
}

fn object_of<'a>(fields: &'a [(String, Json)], key: &str) -> &'a [(String, Json)] {
    match get(fields, key) {
        Some(Json::Object(inner)) => inner,
        _ => &[],
    }
}

// A value as JavaScript's `String` writes it, `undefined` for none.
fn js_string(value: Option<&Json>) -> String {
    match value {
        None => "undefined".into(),
        Some(Json::Null) => "null".into(),
        Some(Json::Bool(b)) => b.to_string(),
        Some(Json::Int(n)) => n.to_string(),
        Some(Json::Number(n)) => js_number(*n),
        Some(Json::Digits(digits)) => digits.clone(),
        Some(Json::Text(text)) => text.clone(),
        Some(Json::List(items)) => items
            .iter()
            .map(|item| if matches!(item, Json::Null) { String::new() } else { js_string(Some(item)) })
            .collect::<Vec<_>>()
            .join(","),
        Some(Json::Object(_)) => "[object Object]".into(),
    }
}

// A number the agent gave, when it is one.
fn number(value: Option<&Json>) -> Option<String> {
    match value {
        Some(Json::Int(n)) => Some(n.to_string()),
        Some(Json::Number(n)) => Some(js_number(*n)),
        Some(Json::Digits(digits)) => Some(digits.clone()),
        _ => None,
    }
}

/// Why a request was not answered with a result: an error of the protocol, said to the client; a mistake the model can
/// mend, said to it as the tool's answer, so it reads it and tries again; or a failure of skelpy, said as the
/// protocol's.
enum Fault {
    Rpc(i64, String, Option<Json>),
    Tool(String),
    Internal(String),
}

type Out<T> = Result<T, Fault>;

fn tool<T>(why: impl Into<String>) -> Out<T> {
    Err(Fault::Tool(why.into()))
}

/// A section of the documentation: its id, its title, and its text.
pub struct Section {
    pub id: String,
    pub title: String,
    pub text: String,
}

// The parts of a text, cut before each line that starts with `## `.
fn cut(doc: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut at) = (0, 0);
    for line in doc.split_inclusive('\n') {
        if line.starts_with("## ") && at > 0 {
            parts.push(&doc[start..at]);
            start = at;
        }
        at += line.len();
    }
    parts.push(&doc[start..]);
    parts
}

/// The documentation, cut at each heading of the second level, with the guide's sections after the reference's, and
/// the pages of the kinds of mistakes after them.
#[must_use]
pub fn sections_of() -> Vec<Section> {
    let mut out = Vec::new();
    for (doc, prefix, named) in [(REFERENCE, "reference", "Reference"), (GUIDE, "guide", "Guide")] {
        for part in cut(doc) {
            let Some(title) = part.lines().find_map(|line| line.strip_prefix("## ")).map(str::trim) else { continue };
            if title.is_empty() {
                continue;
            }
            let mut id = String::new();
            for c in title.to_lowercase().chars() {
                if c.is_ascii_lowercase() || c.is_ascii_digit() {
                    id.push(c);
                } else if !id.ends_with('-') {
                    id.push('-');
                }
            }
            let id = id.trim_matches('-');
            out.push(Section {
                id: format!("{prefix}/{id}"),
                title: format!("{named}: {title}"),
                text: part.trim().to_string(),
            });
        }
    }
    for page in error_pages() {
        out.push(Section {
            id: format!("errors/{}", page.code),
            title: format!("Mistake: {}", page.code),
            text: page.text,
        });
    }
    out
}

// The first line of a section's body, not a fence, cut at 160 characters.
fn first_line(text: &str) -> String {
    let body = text.split('\n').skip(1).find(|line| !line.trim().is_empty() && !line.starts_with("```")).unwrap_or("");
    if body.encode_utf16().count() <= 160 {
        return body.to_string();
    }
    let mut out = String::new();
    let mut units = 0;
    for c in body.chars() {
        units += c.len_utf16();
        if units > 157 {
            break;
        }
        out.push(c);
    }
    format!("{out}...")
}

// A client that can ask a person for a yes: it says elicitation in its capabilities, in form mode or with no mode named.
fn can_ask(meta: &[(String, Json)]) -> bool {
    let Some(Json::Object(capabilities)) = get(meta, "io.modelcontextprotocol/clientCapabilities") else {
        return false;
    };
    let Some(Json::Object(elicitation)) = get(capabilities, "elicitation") else { return false };
    get(elicitation, "form").is_some() || get(elicitation, "url").is_none()
}

/// A server of the protocol, for one folder. `answer` takes one message and gives the reply, or none for a
/// notification; the stream around it is in `serve`.
pub struct McpServer {
    root: PathBuf,
    remote: Option<Running>,
    legacy: Option<&'static str>,
    // What a person said yes to, and the states given with each question.
    confirmations: Confirmations,
}

impl McpServer {
    /// A server for the programs under a folder; `remote`, a server on another machine, asked with the operator's key,
    /// in place of the one on this machine.
    #[must_use]
    pub fn new(root: PathBuf, remote: Option<Running>, now: Box<dyn Fn() -> i64 + Send>) -> McpServer {
        McpServer { root, remote, legacy: None, confirmations: Confirmations::new(now) }
    }

    // The running server of a program: the one `remote` names, or the one that holds its log here.
    fn running(&self, file: &str) -> Running {
        self.remote.clone().unwrap_or_else(|| Running::Log(format!("{file}.log")))
    }

    fn rel(&self, file: &str) -> String {
        relative(&self.root, Path::new(file))
    }

    // A read of the running server, or a mistake that says there is none.
    fn read_server(&self, file: &str, read: &str, args: &[String]) -> Out<Json> {
        match ask_running(&self.running(file), read, args) {
            Ok(Some(answer)) => Ok(answer),
            Ok(None) => tool(format!(
                "no server holds {}.log on this machine: start it, or give skelpy mcp --remote",
                self.rel(file)
            )),
            Err(why) => tool(why),
        }
    }

    /// The reply to one message, or none for a notification.
    pub fn answer(&mut self, message: &Json) -> Option<Json> {
        let Json::Object(request) = message else {
            return Some(failed(&Json::Null, INVALID, "a request is a JSON object", None));
        };
        let id = match get(request, "id") {
            None | Some(Json::Null) => Json::Null,
            Some(id) => id.clone(),
        };
        if get(request, "jsonrpc") != Some(&Json::Text("2.0".into())) || str_of(request, "method").is_none() {
            return Some(failed(&id, INVALID, "a request has jsonrpc 2.0 and a method", None));
        }
        // A notification has no id, and no answer.
        get(request, "id")?;
        let method = str_of(request, "method").unwrap_or_default().to_string();
        let params = object_of(request, "params").to_vec();
        Some(match self.dispatch(&method, &params) {
            Ok(result) => obj(vec![("jsonrpc", text("2.0")), ("id", id), ("result", result)]),
            Err(Fault::Rpc(code, message, data)) => failed(&id, code, &message, data),
            Err(Fault::Tool(message) | Fault::Internal(message)) => failed(&id, INTERNAL, &message, None),
        })
    }

    fn capabilities() -> Json {
        obj(vec![("tools", obj(vec![])), ("resources", obj(vec![])), ("prompts", obj(vec![]))])
    }

    fn dispatch(&mut self, method: &str, params: &[(String, Json)]) -> Out<Json> {
        let meta = object_of(params, "_meta");
        let asked = match get(params, "_meta") {
            Some(Json::Object(meta)) => get(meta, "io.modelcontextprotocol/protocolVersion"),
            _ => None,
        };
        if method == "initialize" {
            // A client of an earlier revision: it is served as that revision asks, for as long as this process lives.
            let wanted = str_of(params, "protocolVersion").unwrap_or(LEGACY[0]);
            let legacy = LEGACY.iter().find(|one| **one == wanted).copied().unwrap_or(LEGACY[0]);
            self.legacy = Some(legacy);
            return Ok(obj(vec![
                ("protocolVersion", text(legacy)),
                ("capabilities", McpServer::capabilities()),
                ("serverInfo", server_info()),
                ("instructions", text(instructions())),
            ]));
        }
        if method == "ping" {
            return Ok(obj(vec![]));
        }
        let modern = asked.is_some();
        let speaks = matches!(asked, Some(Json::Text(version)) if supported().contains(&version.as_str()));
        if modern && !speaks {
            let requested = match asked {
                Some(Json::Text(version)) => text(version.clone()),
                _ => Json::Null,
            };
            let data = obj(vec![
                ("supported", texts(&supported().iter().map(ToString::to_string).collect::<Vec<_>>())),
                ("requested", requested),
            ]);
            return Err(Fault::Rpc(VERSION, "Unsupported protocol version".into(), Some(data)));
        }
        if !modern && self.legacy.is_none() && method != "server/discover" {
            return Err(Fault::Rpc(
                INVALID,
                format!(
                    "a request says its protocol version in _meta, or the client first sends initialize; this server speaks {}",
                    supported().join(", ")
                ),
                None,
            ));
        }
        let stamped = modern || method == "server/discover";
        match method {
            "tools/call" => {
                let asking = matches!(asked, Some(Json::Text(version)) if version == MODERN) && can_ask(meta);
                let result = self.call(params, asking)?;
                // A question for the person is not a result: it carries its own type, and is never cached.
                let Json::Object(mut fields) = result else { return Ok(result) };
                if get(&fields, "resultType") == Some(&text("input_required")) {
                    fields.push(("_meta".into(), obj(vec![("io.modelcontextprotocol/serverInfo", server_info())])));
                    return Ok(Json::Object(fields));
                }
                Ok(done(fields.iter().map(|(name, value)| (name.as_str(), value.clone())).collect(), stamped, false))
            }
            _ => listed(method, params, stamped),
        }
    }

    // A path the agent gave, inside the folder the server runs in, and never outside it. A file checked from the text
    // given with it need not be on disk yet: its folder is where what it imports is looked for.
    fn inside(&self, given: Option<&Json>, from_text: bool) -> Out<String> {
        let Some(Json::Text(given)) = given.filter(|given| !matches!(given, Json::Text(text) if text.is_empty()))
        else {
            return tool("path is the program's .sky file, its folder, its sky.json, or one of its views");
        };
        let path = resolve(&self.root, given);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        // Where it is once its links are followed, or, for a file not written yet, its folder's, so a link inside the
        // folder does not lead out of it.
        let real = |at: &Path| -> Option<PathBuf> {
            if at.exists() {
                return std::fs::canonicalize(at).ok();
            }
            let parent = std::fs::canonicalize(at.parent()?).ok()?;
            Some(parent.join(at.file_name()?))
        };
        let outside = |at: &Path| {
            let Ok(root) = std::fs::canonicalize(&self.root) else { return true };
            leaves(&relative(&root, at))
        };
        let from_root = relative(&self.root, &path);
        if leaves(&from_root) || (dir.exists() && real(&path).is_none_or(|at| outside(&at))) {
            return tool(format!("{given} is outside {}, the folder this server reads", self.root.display()));
        }
        let shown = path.to_string_lossy().into_owned();
        if from_text && !path.exists() && shown.ends_with(".sky") && dir.exists() {
            return Ok(shown);
        }
        if !path.exists() {
            return tool(format!("no file or folder {given}"));
        }
        entry_of(&shown).map_err(Fault::Tool)
    }

    // A program that must compile for the tool to run: a mistake is said as check says it.
    fn compiled(&self, file: &str, tests: bool) -> Out<Arc<Program>> {
        let bytes = std::fs::read(file).map_err(|err| Fault::Internal(format!("{file}: {err}")))?;
        let source = read_source(&String::from_utf8_lossy(&bytes));
        let (result, reading) = read_at(file, &source, tests);
        match result {
            Ok(prog) => Ok(Arc::new(prog)),
            Err(Failure::Said(why)) => Err(Fault::Internal(why)),
            Err(Failure::Mistake(err)) => {
                let shown = render_errors(&err, &self.rel(file), &lines_of(&source, &reading), &AGENT);
                tool(format!("the program does not compile; call check and fix it first.\n\n{shown}"))
            }
        }
    }

    fn call(&mut self, params: &[(String, Json)], asking: bool) -> Out<Json> {
        let name = get(params, "name");
        let args = object_of(params, "arguments").to_vec();
        let known = LISTS.0.iter().any(|one| {
            matches!(one, Json::Object(fields) if matches!((get(fields, "name"), name), (Some(Json::Text(a)), Some(Json::Text(b))) if a == b))
        });
        let Some(Json::Text(name)) = name.filter(|_| known) else {
            return Err(Fault::Rpc(PARAMS, format!("Unknown tool: {}", js_string(name)), None));
        };
        let ran = if name == "server_call" || name == "server_forget" {
            match self.change(name, &args, params, asking) {
                Ok(Changed::Asked(question)) => return Ok(question),
                Ok(Changed::Done(said, structured)) => Ok((said, Some(structured))),
                Err(fault) => Err(fault),
            }
        } else {
            self.run(name, &args)
        };
        match ran {
            Ok((said, structured)) => {
                let mut fields =
                    vec![("content", Json::List(vec![obj(vec![("type", text("text")), ("text", text(said))])]))];
                if let Some(structured) = structured {
                    fields.push(("structuredContent", structured));
                }
                fields.push(("isError", Json::Bool(false)));
                Ok(obj(fields))
            }
            // A mistake the model can mend is said to it as the tool's answer, so it reads it and tries again.
            Err(Fault::Tool(said)) => Ok(obj(vec![
                ("content", Json::List(vec![obj(vec![("type", text("text")), ("text", text(said))])])),
                ("isError", Json::Bool(true)),
            ])),
            Err(other) => Err(other),
        }
    }

    // What a change of the running server says the person would agree to, and what it asks of the server.
    fn change_of(name: &str, args: &[(String, Json)], prog: &Program, place: &str, server: &str) -> Out<Change> {
        if name == "server_forget" {
            let person = str_of(args, "person").unwrap_or("");
            let id = id_from_hex(person).map_err(Fault::Tool)?;
            let asked = record(vec![("effect", Value::text("forget")), ("args", Value::List(vec![id.clone()].into()))]);
            let map = program_map(prog);
            let kept: Vec<String> = map
                .records
                .iter()
                .flat_map(|record| record.personal.iter().map(move |field| format!("{}.{field}", record.name)))
                .collect();
            let services: Vec<String> = erasing_services(prog).map(|secret| secret.name.clone()).collect();
            let mut seen = vec![
                format!("Forget the person {} on {server}? It cannot be undone.", person.to_lowercase()),
                format!(
                    "Their values are cleared from the state and the log, and their keys deleted{}.",
                    if kept.is_empty() { String::new() } else { format!(": {}", kept.join(", ")) }
                ),
            ];
            if !services.is_empty() {
                let verb = if services.len() == 1 { "is" } else { "are" };
                seen.push(format!("{} {verb} asked to delete them.", services.join(" and ")));
            }
            return Ok(Change { asked, sign: "forget".into(), args: vec![id], tenant: None, seen: seen.join("\n") });
        }
        let effect = str_of(args, "effect").unwrap_or("");
        if effect == "forget" {
            return tool("a person is forgotten with server_forget");
        }
        let words: Vec<String> = match get(args, "args") {
            Some(Json::List(items)) => {
                let mut words = Vec::new();
                for item in items {
                    let Json::Text(word) = item else {
                        return tool("args are words, one for each parameter, as skelpy call takes them");
                    };
                    words.push(word.clone());
                }
                words
            }
            _ => Vec::new(),
        };
        let within = str_of(args, "in");
        let called = operator_call_of(prog, place, effect, &words, within).map_err(|err| Fault::Tool(err.said()))?;
        let decl = prog.effect(effect).ok_or_else(|| Fault::Internal(format!("no effect {effect}")))?;
        let given: Vec<String> = decl
            .params
            .iter()
            .filter(|param| !param.secret)
            .zip(&words)
            .map(|(param, word)| format!("{} = {}", written_name(&param.name), Json::Text(word.clone()).line()))
            .collect();
        let organisation = if called.tenant.is_some() {
            format!(", in the organisation {}", within.unwrap_or("").to_lowercase())
        } else {
            String::new()
        };
        let mut seen = vec![format!("Run {effect}({}) as the operator on {server}{organisation}?", given.join(", "))];
        if let Some(described) = program_map(prog).effects.iter().find(|item| item.name == effect) {
            seen.extend(effect_text(described));
        }
        Ok(Change {
            asked: called.asked,
            sign: effect.to_string(),
            args: called.args,
            tenant: called.tenant,
            seen: seen.join("\n"),
        })
    }

    // A change of the running server: the person is asked first, and the call runs on their yes
    // (docs/design/operate.md). The answer is the question, or what the call did.
    fn change(&mut self, name: &str, args: &[(String, Json)], params: &[(String, Json)], asking: bool) -> Out<Changed> {
        let file = self.inside(get(args, "path"), false)?;
        let prog = self.compiled(&file, false)?;
        let place = self.rel(&file);
        let running = self.running(&file);
        let server = match &running {
            Running::Log(_) => format!("the server of {place} on this machine"),
            Running::Remote { address, .. } => format!("the server at {address}"),
        };
        let change = McpServer::change_of(name, args, &prog, &place, &server)?;
        // No server, no question: the person is not asked about a call that cannot run.
        if let Running::Log(log) = &running
            && holder(Path::new(log)).is_none()
        {
            return tool(format!("no server holds {place}.log on this machine: start it, or give skelpy mcp --remote"));
        }
        if !asking {
            return tool(
                "this client does not say it can ask a person for a yes (elicitation in form mode, MCP 2026-07-28), so nothing runs: the operator can run it with skelpy call or skelpy forget",
            );
        }
        let key = call_key(name, &Json::Object(args.to_vec()));
        let state = str_of(params, "requestState");
        let answer = match get(params, "inputResponses") {
            Some(Json::Object(responses)) => match get(responses, "confirm") {
                Some(Json::Object(answer)) => Some(answer.clone()),
                _ => None,
            },
            _ => None,
        };
        // Asked first, and again when the answer is missing, too old, or was given to something the call no longer says.
        let (Some(state), Some(answer)) = (state, answer) else {
            return Ok(question(&self.confirmations, &key, &change.seen));
        };
        match self.confirmations.redeem(state, &key, &change.seen) {
            Ok(()) => {}
            Err(Refused::Stale | Refused::Changed) => return Ok(question(&self.confirmations, &key, &change.seen)),
            Err(Refused::Used) => {
                return tool(
                    "this yes was given once and has run: nothing runs again; call the tool again to ask the person again",
                );
            }
            Err(Refused::Forged | Refused::Other) => {
                return Err(Fault::Rpc(PARAMS, "requestState is not one this server gave for this call".into(), None));
            }
        }
        let action = str_of(&answer, "action");
        let content = object_of(&answer, "content");
        if action != Some("accept") || get(content, "confirm") != Some(&Json::Bool(true)) {
            let said = action.filter(|one| *one == "decline" || *one == "cancel").unwrap_or("decline");
            let why = if said == "cancel" { "they dismissed the question" } else { "they declined" };
            return Ok(Changed::Done(
                format!("the person did not say yes ({why}): nothing ran"),
                obj(vec![("ran", Json::Bool(false)), ("answer", text(said))]),
            ));
        }
        let signs = Signed { name: &change.sign, args: &change.args, tenant: change.tenant.as_ref() };
        let outcome: Answered = match ask_operator(&running, &change.asked, &signs, CHANGE) {
            Ok(Some(outcome)) => outcome,
            Ok(None) => return tool(format!("no server holds {place}.log on this machine any more: nothing ran")),
            Err(Unasked::Late(_)) => {
                return tool(format!(
                    "{server} did not answer in {} s: the call may have run, and server_events says whether it did",
                    CHANGE.as_secs()
                ));
            }
            Err(Unasked::Said(why)) => return tool(why),
        };
        changed(name, &outcome)
    }

    #[allow(clippy::too_many_lines, reason = "each tool is a few lines, as the first build has them")]
    fn run(&self, name: &str, args: &[(String, Json)]) -> Out<(String, Option<Json>)> {
        match name {
            "list_sections" => {
                let list: Vec<(String, String, String)> = sections_of()
                    .into_iter()
                    .map(|section| {
                        let first = first_line(&section.text);
                        (section.id, section.title, first)
                    })
                    .collect();
                let said: Vec<String> = list.iter().map(|(id, _, first)| format!("{id}: {first}")).collect();
                let sections = list
                    .into_iter()
                    .map(|(id, title, first)| {
                        obj(vec![("id", text(id)), ("title", text(title)), ("first", text(first))])
                    })
                    .collect();
                Ok((said.join("\n"), Some(obj(vec![("sections", Json::List(sections))]))))
            }
            "get_documentation" => {
                let wanted: Vec<&str> = match get(args, "sections") {
                    Some(Json::List(items)) => items
                        .iter()
                        .filter_map(|item| if let Json::Text(id) = item { Some(id.as_str()) } else { None })
                        .collect(),
                    _ => Vec::new(),
                };
                if wanted.is_empty() {
                    return tool("sections names at least one id from list_sections");
                }
                let all = sections_of();
                let unknown: Vec<&str> =
                    wanted.iter().copied().filter(|id| !all.iter().any(|section| section.id == *id)).collect();
                if !unknown.is_empty() {
                    return tool(format!("no section {}; list_sections gives the ids", unknown.join(", ")));
                }
                let found: Vec<String> = all
                    .into_iter()
                    .filter(|section| wanted.contains(&section.id.as_str()))
                    .map(|section| section.text)
                    .collect();
                Ok((found.join("\n\n"), None))
            }
            "check" => {
                let given = str_of(args, "source");
                let file = self.inside(get(args, "path"), given.is_some())?;
                let source = if let Some(source) = given {
                    source.to_string()
                } else {
                    let bytes = std::fs::read(&file).map_err(|err| Fault::Internal(format!("{file}: {err}")))?;
                    read_source(&String::from_utf8_lossy(&bytes))
                };
                let place = self.rel(&file);
                let (result, reading) = read_at(&file, &source, false);
                match result {
                    Ok(prog) => {
                        let (screens, effects) = (prog.screens.len(), prog.effects.len() - 1);
                        let said = format!(
                            "{place}: ok, {screens} screen{}, {effects} effect{}",
                            if screens == 1 { "" } else { "s" },
                            if effects == 1 { "" } else { "s" }
                        );
                        Ok((said, Some(obj(vec![("ok", Json::Bool(true)), ("errors", Json::List(Vec::new()))]))))
                    }
                    Err(Failure::Said(why)) => Err(Fault::Internal(why)),
                    Err(Failure::Mistake(err)) => {
                        let lines = lines_of(&source, &reading);
                        let errors = diagnostics(&err, &place, &lines);
                        let said = render_errors(&err, &place, &lines, &AGENT);
                        Ok((said, Some(obj(vec![("ok", Json::Bool(false)), ("errors", errors)]))))
                    }
                }
            }
            "test" => {
                let file = self.inside(get(args, "path"), false)?;
                let prog = self.compiled(&file, true)?;
                let place = self.rel(&file);
                let failures = World::run_tests(&prog, Ids::Random);
                let lines = |name: Option<&str>| {
                    let path = name.map_or_else(|| PathBuf::from(&file), |name| folder_of(&file).join(name));
                    let text = std::fs::read_to_string(path).ok()?;
                    Some(text.split('\n').map(str::to_string).collect())
                };
                let shown: Vec<String> = failures
                    .iter()
                    .map(|Failed { test, stopped: Stopped { span, why, found } }| {
                        render_found(&format!("\"{test}\": {why}"), span, found, &place, &lines)
                    })
                    .collect();
                let tests = prog.tests.len();
                let said = if tests == 0 {
                    "no tests: write test blocks in the program".to_string()
                } else if !failures.is_empty() {
                    shown.join("\n\n")
                } else {
                    format!("{tests} test{}, all passed", if tests == 1 { "" } else { "s" })
                };
                let structured = obj(vec![
                    ("ok", Json::Bool(tests > 0 && failures.is_empty())),
                    ("tests", Json::Int(i64::try_from(tests).unwrap_or(i64::MAX))),
                    ("failures", texts(&shown)),
                ]);
                Ok((said, Some(structured)))
            }
            "map" => {
                let file = self.inside(get(args, "path"), false)?;
                let map = program_map(&*self.compiled(&file, false)?);
                if let Some(field) = str_of(args, "field") {
                    let Some(line) = field_line(&map, field) else {
                        return Err(Fault::Rpc(
                            PARAMS,
                            format!("No field is named {field}: a field is written Record.field."),
                            None,
                        ));
                    };
                    let structured =
                        map.fields.iter().find(|item| item.name == field).map_or(Json::Null, crate::map::Entry::json);
                    return Ok((line, Some(structured)));
                }
                if let Some(other) = get(args, "diff_from") {
                    let before = program_map(&*self.compiled(&self.inside(Some(other), false)?, false)?);
                    let changes = between(&before, &map);
                    return Ok((diff_text(&changes), Some(obj(vec![("changes", texts(&changes))]))));
                }
                Ok((map_text(&map), Some(map.json())))
            }
            "processing" => {
                let file = self.inside(get(args, "path"), false)?;
                let record = processing_of(&*self.compiled(&file, false)?);
                Ok((processing_text(&record), Some(record.json())))
            }
            "security" => {
                let file = self.inside(get(args, "path"), false)?;
                let runs = match get(args, "runs") {
                    Some(Json::Int(n)) if (1..=10_000).contains(n) => u32::try_from(*n).unwrap_or(100),
                    _ => 100,
                };
                let prog = self.compiled(&file, true)?;
                let (report, sbom, _) = program_report(&file, &prog, runs).map_err(Fault::Internal)?;
                Ok((report.text(), Some(obj(vec![("report", report.report_json()), ("sbom", sbom)]))))
            }
            "server_state" => {
                let file = self.inside(get(args, "path"), false)?;
                let wanted = match get(args, "name") {
                    None | Some(Json::Null) => String::new(),
                    some => js_string(some),
                };
                let answer = self.read_server(&file, "state", &[wanted])?;
                let found = matches!(&answer, Json::Object(fields) if get(fields, "found") == Some(&Json::Bool(true)));
                let said = match &answer {
                    Json::Object(fields) if found => get(fields, "value").unwrap_or(&Json::Null).pretty(),
                    _ => format!("no row {}", js_string(get(args, "name"))),
                };
                Ok((said, Some(answer)))
            }
            "server_events" => {
                let file = self.inside(get(args, "path"), false)?;
                let after = number(get(args, "after")).unwrap_or_default();
                let limit = number(get(args, "limit")).unwrap_or_else(|| "20".into());
                let events = self.read_server(&file, "events", &[after, limit])?;
                let lines: Vec<String> = match &events {
                    Json::List(items) => items.iter().map(event_line).collect(),
                    _ => Vec::new(),
                };
                let said = if lines.is_empty() { "no event".to_string() } else { lines.join("\n") };
                Ok((said, Some(obj(vec![("events", events)]))))
            }
            "server_log" => {
                let file = self.inside(get(args, "path"), false)?;
                let limit = number(get(args, "limit")).unwrap_or_else(|| "20".into());
                let lines = self.read_server(&file, "logs", &[limit])?;
                let said: Vec<String> = match &lines {
                    Json::List(items) => items.iter().map(|item| js_string(Some(item))).collect(),
                    _ => Vec::new(),
                };
                let said = if said.is_empty() || said.join("\n").is_empty() {
                    "nothing in the log".to_string()
                } else {
                    said.join("\n")
                };
                Ok((said, Some(obj(vec![("lines", lines)]))))
            }
            "server_windows" => {
                let file = self.inside(get(args, "path"), false)?;
                let screens = self.read_server(&file, "windows", &[])?;
                let lines: Vec<String> = match &screens {
                    Json::Object(fields) => fields
                        .iter()
                        .map(|(screen, counts)| {
                            let count = |key: &str| match counts {
                                Json::Object(counts) => match get(counts, key) {
                                    Some(Json::Int(n)) => *n,
                                    _ => 0,
                                },
                                _ => 0,
                            };
                            let elsewhere = count("elsewhere");
                            let others =
                                if elsewhere == 0 { String::new() } else { format!(", {elsewhere} on other nodes") };
                            format!("{screen}: {} here{others}", count("here"))
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let said = if lines.is_empty() { "no window is open".to_string() } else { lines.join("\n") };
                Ok((said, Some(obj(vec![("screens", screens)]))))
            }
            "why" => {
                let file = self.inside(get(args, "path"), false)?;
                let prog = self.compiled(&file, false)?;
                let wanted = match get(args, "name") {
                    None | Some(Json::Null) => String::new(),
                    some => js_string(some),
                };
                let lines = match str_of(args, "screen") {
                    Some(screen) => why_reaches(&prog, screen, &wanted).map_err(Fault::Tool)?,
                    // A value of a running server is told from its history as it is now.
                    None => match ask_running(&self.running(&file), "why", std::slice::from_ref(&wanted))
                        .map_err(Fault::Tool)?
                    {
                        Some(Json::List(items)) => items.iter().map(|item| js_string(Some(item))).collect(),
                        Some(_) => Vec::new(),
                        None => {
                            // Read as `skelpy why` reads it, from the last checkpoint: of the events before, only
                            // those that wrote the value.
                            let log = format!("{file}.log");
                            if Path::new(&log).exists() {
                                let world = World::looking_up(&prog, Path::new(&log))
                                    .map_err(|why| Fault::Tool(why.join("\n")))?;
                                world.why(&wanted).map_err(Fault::Tool)?
                            } else {
                                why_history(&prog, &[], &wanted, &[]).map_err(Fault::Tool)?
                            }
                        }
                    },
                };
                Ok((lines.join("\n"), Some(obj(vec![("lines", texts(&lines))]))))
            }
            "surface" => {
                let file = self.inside(get(args, "path"), false)?;
                let prog = self.compiled(&file, false)?;
                let screen = str_of(args, "screen");
                let surfaces = surfaces_of(&prog, screen).map_err(Fault::Tool)?;
                let structured = match screen {
                    Some(_) => surfaces.first().map_or(Json::Null, Surface::json),
                    None => obj(vec![("screens", Json::List(surfaces.iter().map(Surface::json).collect()))]),
                };
                Ok((surfaces_text(&surfaces), Some(structured)))
            }
            _ => Err(Fault::Rpc(PARAMS, format!("Unknown tool: {name}"), None)),
        }
    }
}

// The result of a method, stamped with the server when the request said its version, and kept for an hour when what it
// says changes only with the version of skelpy.
fn done(result: Vec<(&str, Json)>, stamped: bool, cacheable: bool) -> Json {
    let mut fields = result;
    if stamped {
        fields.push(("resultType", text("complete")));
        fields.push(("_meta", obj(vec![("io.modelcontextprotocol/serverInfo", server_info())])));
    }
    if cacheable {
        fields.push(("ttlMs", Json::Int(3_600_000)));
        fields.push(("cacheScope", text("public")));
    }
    obj(fields)
}

// What the server says of itself, and what it lists: its tools, the documentation as resources, and its prompt.
fn listed(method: &str, params: &[(String, Json)], stamped: bool) -> Out<Json> {
    let done = |result: Vec<(&str, Json)>, cacheable: bool| done(result, stamped, cacheable);
    match method {
        "server/discover" => Ok(done(
            vec![
                ("supportedVersions", texts(&supported().iter().map(ToString::to_string).collect::<Vec<_>>())),
                ("capabilities", McpServer::capabilities()),
                ("instructions", text(instructions())),
            ],
            true,
        )),
        "tools/list" => Ok(done(vec![("tools", Json::List(LISTS.0.clone()))], true)),
        "resources/list" => {
            let resources = sections_of()
                .into_iter()
                .map(|section| {
                    obj(vec![
                        ("uri", text(format!("skelpy://docs/{}", section.id))),
                        ("name", text(section.id)),
                        ("title", text(section.title)),
                        ("mimeType", text("text/markdown")),
                    ])
                })
                .collect();
            Ok(done(vec![("resources", Json::List(resources))], true))
        }
        "resources/templates/list" => Ok(done(vec![("resourceTemplates", Json::List(Vec::new()))], true)),
        "resources/read" => {
            let uri = str_of(params, "uri").unwrap_or("").to_string();
            let Some(section) = sections_of().into_iter().find(|item| format!("skelpy://docs/{}", item.id) == uri)
            else {
                return Err(Fault::Rpc(PARAMS, format!("no resource {uri}"), Some(obj(vec![("uri", text(uri))]))));
            };
            let contents =
                obj(vec![("uri", text(uri)), ("mimeType", text("text/markdown")), ("text", text(section.text))]);
            Ok(done(vec![("contents", Json::List(vec![contents]))], true))
        }
        "prompts/list" => Ok(done(vec![("prompts", Json::List(LISTS.1.clone()))], true)),
        "prompts/get" => {
            if str_of(params, "name") != Some("write_program") {
                return Err(Fault::Rpc(PARAMS, format!("no prompt {}", js_string(get(params, "name"))), None));
            }
            let task = str_of(object_of(params, "arguments"), "task").unwrap_or("");
            let description = LISTS
                .1
                .first()
                .and_then(|prompt| if let Json::Object(fields) = prompt { str_of(fields, "description") } else { None })
                .unwrap_or("")
                .to_string();
            let content =
                obj(vec![("type", text("text")), ("text", text(format!("{}\n\nThe task:\n{task}", instructions())))]);
            let message = obj(vec![("role", text("user")), ("content", content)]);
            Ok(done(vec![("description", text(description)), ("messages", Json::List(vec![message]))], false))
        }
        _ => Err(Fault::Rpc(NO_METHOD, format!("no method {method}"), None)),
    }
}

// What the person is asked: a form with one yes, what the call does, and the state the client sends back with the
// answer.
fn question(confirmations: &Confirmations, key: &str, seen: &str) -> Changed {
    let confirm = obj(vec![
        ("type", text("boolean")),
        ("title", text("Yes, do it")),
        ("description", text("Runs it on the server now.")),
    ]);
    let schema = obj(vec![
        ("type", text("object")),
        ("properties", obj(vec![("confirm", confirm)])),
        ("required", texts(&["confirm".to_string()])),
    ]);
    let ask = obj(vec![
        ("method", text("elicitation/create")),
        ("params", obj(vec![("mode", text("form")), ("message", text(seen)), ("requestedSchema", schema)])),
    ]);
    Changed::Asked(obj(vec![
        ("resultType", text("input_required")),
        ("inputRequests", obj(vec![("confirm", ask)])),
        ("requestState", text(confirmations.issue(key, seen))),
    ]))
}

// What a change did, from what the server answered.
fn changed(name: &str, outcome: &Answered) -> Out<Changed> {
    if !outcome.ok() {
        return tool(outcome.text("reject").or_else(|| outcome.text("failure")).unwrap_or("refused").to_string());
    }
    if name == "server_forget" {
        let waiting = outcome.texts("erasing");
        let structured = obj(vec![("ran", Json::Bool(true)), ("waiting", texts(&waiting))]);
        return Ok(Changed::Done(forgotten_text(&waiting), structured));
    }
    let result = outcome.text("result").filter(|result| !result.is_empty());
    let said = result.map_or_else(|| "ok".to_string(), |result| format!("ok\n{result}"));
    let mut structured = vec![("ran", Json::Bool(true))];
    if let Some(result) = result {
        structured.push(("result", text(result)));
    }
    Ok(Changed::Done(said, obj(structured)))
}

// What a change asks of the server, what its stamp signs, and what the person is shown.
struct Change {
    asked: Value,
    sign: String,
    args: Vec<Value>,
    tenant: Option<Value>,
    seen: String,
}

// A change: the question for the person, or what it did, said and as data.
enum Changed {
    Asked(Json),
    Done(String, Json),
}

// An event of the running server, on its line.
fn event_line(event: &Json) -> String {
    let Json::Object(fields) = event else { return String::new() };
    let field = |key: &str| js_string(get(fields, key));
    let changed: Vec<String> = match get(fields, "changed") {
        Some(Json::List(items)) => items.iter().map(|item| js_string(Some(item))).collect(),
        _ => Vec::new(),
    };
    let names = if changed.is_empty() { String::new() } else { format!(": {}", changed.join(", ")) };
    format!("#{} {} {}, called by {}{names}", field("seq"), field("time"), field("effect"), field("by"))
}

// The program of a file, with its text as given, read from its folder.
fn read_at(file: &str, source: &str, tests: bool) -> (Result<Program, Failure>, Reading) {
    let at = Path::new(file);
    let dir = at.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let entry = at.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    resolve_program(source, &DiskTree::new(dir), &entry, tests)
}

fn failed(id: &Json, code: i64, message: &str, data: Option<Json>) -> Json {
    let mut error = vec![("code", Json::Int(code)), ("message", text(message))];
    if let Some(data) = data {
        error.push(("data", data));
    }
    obj(vec![("jsonrpc", text("2.0")), ("id", id.clone()), ("error", obj(error))])
}

/// The protocol on standard input and output: one JSON message on each line. What is not a reply goes to standard
/// error, so standard output holds only the protocol.
pub fn serve(
    server: &mut McpServer,
    input: impl std::io::BufRead,
    output: &mut impl std::io::Write,
) -> std::io::Result<()> {
    for line in input.split(b'\n') {
        let line = String::from_utf8_lossy(&line?).into_owned();
        if line.trim().is_empty() {
            continue;
        }
        let reply = match parse_json(&line) {
            Some(message) => server.answer(&message),
            None => Some(failed(&Json::Null, PARSE, "a message is one line of JSON", None)),
        };
        // A batch is not part of the protocol since 2025-06-18; each message is answered on its own.
        if let Some(reply) = reply {
            writeln!(output, "{}", reply.line())?;
            output.flush()?;
        }
    }
    Ok(())
}

/// Runs `skelpy mcp`.
pub fn run(args: &Parsed) -> End {
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(err) => return End::Failed(err.to_string()),
    };
    let root = resolve(&cwd, args.pos.first().map_or(".", String::as_str));
    if !root.is_dir() {
        return End::Failed(format!("no folder {}", root.display()));
    }
    let key = std::env::var("SKELPY_OPERATOR_KEY").unwrap_or_default();
    let remote = match args.value("--remote") {
        Some(_) if key.is_empty() => {
            return End::Usage(Usage("skelpy mcp --remote signs with SKELPY_OPERATOR_KEY, and it is not set".into()));
        }
        Some(address) => Some(Running::Remote {
            address: address.to_string(),
            key,
            key_id: std::env::var("SKELPY_OPERATOR_KEY_ID").unwrap_or_else(|_| "operator".into()),
        }),
        None => None,
    };
    let mut server = McpServer::new(root, remote, Box::new(wall_clock));
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    match serve(&mut server, stdin.lock(), &mut stdout) {
        Ok(()) => End::Code(0),
        Err(err) => End::Failed(err.to_string()),
    }
}

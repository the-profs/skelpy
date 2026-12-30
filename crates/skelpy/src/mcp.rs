//! `skelpy mcp`: the language, served to an AI agent over the Model Context Protocol, on standard input and output. It
//! teaches the language from the documentation that ships with this version of skelpy, so the two never disagree, and it
//! checks, tests, and maps a program, so the agent learns from the compiler, which is the best teacher a model has of a
//! language it has seldom seen (docs/research.md, part two).
//!
//! It speaks the revision of 2026-07-28, which is stateless: each request says its version in `_meta`, and
//! `server/discover` says what the server is. It answers `initialize` too, so a client of an earlier revision is served
//! as that revision asks (docs/design/ai.md). Its tools, its prompt, and what it tells the model are in docs/agents/.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::check::{self, entry_of, entry_of_view, folder_of, lines_of, read_program};
use crate::confirm::{Confirmations, Refused, call_key};
use crate::doc::{Unfound, read_book};
use crate::documentation::{Section, sections};
use crate::map::{between, diff_text, effect_text, field_line, map_text, program_map};
use crate::moving::{MoveError, move_in};
use crate::operate::{
    Answered, Running, Signed, Unasked, ask_operator, ask_running, forgotten_text, id_from_hex, operator_call_of,
    read_logs,
};
use crate::paths::{leaves, relative, resolve, written_with_slashes};
use crate::processing::{processing_of, processing_text};
use crate::programs::{Part, Programs};
use crate::reader::Reader;
use crate::security::program_report;
use crate::status::status_lines;
use crate::surface::{Surface, surfaces_of, surfaces_text};
use crate::test::{How, test};
use crate::why::why_reaches;
use skelpy_core::check::program::Program;
use skelpy_core::errors::render::{AGENT, render_errors};
use skelpy_core::log::event::{event_said, record};
use skelpy_core::log::why::why_history;
use skelpy_core::package::read::Reading;
use skelpy_core::package::{Failure, Overlay};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::syntax::show::written_name;
use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, js_number, parse_json};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::log::lock::holder;
use skelpy_runtime::world::forget::erasing_services;
use skelpy_runtime::world::serve::wall_clock;
use skelpy_server::asked_at;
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

const INSTRUCTIONS_TEXT: &str = include_str!("../../../docs/agents/instructions.md");
const AGENTS: &str = include_str!("../../../docs/agents/mcp.json");

/// What the server tells the model, once, about how to work with it.
fn instructions() -> &'static str {
    INSTRUCTIONS_TEXT.trim_end()
}

// The tools and the prompt, as docs/agents/mcp.json holds them.
static LISTS: LazyLock<(Vec<Json>, Vec<Json>)> = LazyLock::new(|| {
    let Ok(Json::Object(fields)) = parse_json(AGENTS) else { return (Vec::new(), Vec::new()) };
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

// A value as a word: a text as it is, another as its JSON, and nothing for none.
fn word(value: Option<&Json>) -> String {
    match value {
        None | Some(Json::Null) => String::new(),
        Some(Json::Text(text)) => text.clone(),
        Some(value) => value.line(),
    }
}

// The words of a list the agent gave, those that are words.
fn words_of<'a>(fields: &'a [(String, Json)], key: &str) -> Vec<&'a str> {
    let Some(Json::List(items)) = get(fields, key) else { return Vec::new() };
    items.iter().filter_map(|item| if let Json::Text(word) = item { Some(word.as_str()) } else { None }).collect()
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

/// What a tool answers: what it says, and the same as data.
type Ran = (String, Option<Json>);

fn tool<T>(why: impl Into<String>) -> Out<T> {
    Err(Fault::Tool(why.into()))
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
        Reader::agent(&self.root).name(file)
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

    // The file of the program a path the agent gave is of.
    fn inside(&self, given: Option<&Json>) -> Out<String> {
        entry_of(&self.place(given, false)?).map_err(Fault::Tool)
    }

    // A path the agent gave, inside the folder the server runs in, and never outside it. A file whose text is given with
    // it need not be on disk yet.
    fn place(&self, given: Option<&Json>, with_text: bool) -> Out<String> {
        let Some(Json::Text(given)) = given.filter(|given| !matches!(given, Json::Text(text) if text.is_empty()))
        else {
            return tool("path is the program's .sky file, its folder, its sky.json, or one of its views");
        };
        let path = resolve(&self.root, given);
        // Where it is once its links are followed, so one inside the folder does not lead out of it: of a file not
        // written yet, the nearest folder above it that is there.
        let there = path.ancestors().find(|at| at.exists()).unwrap_or(&path);
        let is_inside = match (std::fs::canonicalize(&self.root), std::fs::canonicalize(there)) {
            (Ok(root), Ok(there)) => !leaves(&relative(&root, &there)),
            _ => false,
        };
        if leaves(&relative(&self.root, &path)) || !is_inside {
            return tool(format!("{given} is outside {}, the folder this server reads", self.root.display()));
        }
        let shown = path.to_string_lossy().into_owned();
        let is_new = with_text && (shown.ends_with(".sky") || shown.ends_with(".skyview"));
        if !path.exists() && !is_new {
            return tool(format!("no file or folder {given}"));
        }
        Ok(shown)
    }

    // A program that must compile for the tool to run, its mistakes said as check says them; with `tests`, its tests
    // are read with it.
    fn compiled(&self, file: &str, tests: bool) -> Out<Arc<Program>> {
        self.right(file, read_program(file, tests).map_err(Fault::Tool)?).map(Arc::new)
    }

    // What was read of a program, when nothing in it is wrong.
    fn right<T>(&self, file: &str, (source, result, reading): (String, Result<T, Failure>, Reading)) -> Out<T> {
        match result {
            Ok(made) => Ok(made),
            Err(Failure::Said(why)) => Err(Fault::Tool(why)),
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
            return Err(Fault::Rpc(PARAMS, format!("Unknown tool: {}", word(name)), None));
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
        let file = self.inside(get(args, "path"))?;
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
            && holder(&asked_at(Path::new(log))).is_none()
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

    fn run(&self, name: &str, args: &[(String, Json)]) -> Out<Ran> {
        match name {
            "list_sections" => {
                let list = sections();
                let said: Vec<String> =
                    list.iter().map(|section| format!("{}: {}", section.id, section.first_line())).collect();
                let line = |section: Section| {
                    let first = section.first_line();
                    obj(vec![("id", text(section.id)), ("title", text(section.title)), ("first", text(first))])
                };
                let sections = list.into_iter().map(line).collect();
                Ok((said.join("\n"), Some(obj(vec![("sections", Json::List(sections))]))))
            }
            "get_documentation" => {
                let wanted = words_of(args, "sections");
                if wanted.is_empty() {
                    return tool("sections names at least one id from list_sections");
                }
                let all = sections();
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
            "check" => self.check(args),
            "fix" => self.fix(args),
            "test" => self.test(args),
            "move" => self.moved(args),
            "map" => {
                let file = self.inside(get(args, "path"))?;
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
                    let before = program_map(&*self.compiled(&self.inside(Some(other))?, false)?);
                    let changes = between(&before, &map);
                    return Ok((diff_text(&changes), Some(obj(vec![("changes", texts(&changes))]))));
                }
                Ok((map_text(&map), Some(map.json())))
            }
            "doc" => {
                let file = self.inside(get(args, "path"))?;
                let book = self.right(&file, read_book(&file).map_err(Fault::Tool)?)?;
                let Some(name) = str_of(args, "name") else { return Ok((book.text(), None)) };
                let found = book.find(name).map_err(|Unfound(why)| Fault::Tool(why))?;
                Ok((found.text(), None))
            }
            "processing" => {
                let file = self.inside(get(args, "path"))?;
                let record = processing_of(&*self.compiled(&file, false)?);
                Ok((processing_text(&record), Some(record.json())))
            }
            "security" => {
                let file = self.inside(get(args, "path"))?;
                let runs = match get(args, "runs") {
                    Some(Json::Int(n)) if (1..=10_000).contains(n) => u32::try_from(*n).unwrap_or(100),
                    _ => 100,
                };
                let prog = self.compiled(&file, true)?;
                let (report, sbom, _) = program_report(&file, &prog, runs).map_err(Fault::Internal)?;
                Ok((report.text(), Some(obj(vec![("report", report.report_json()), ("sbom", sbom)]))))
            }
            _ if name.starts_with("server_") => self.of_server(name, args),
            "why" => self.why(args),
            "surface" => {
                let prog = self.compiled(&self.inside(get(args, "path"))?, false)?;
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

    // The edits that the compiler is sure of, made in the program's files, and the mistakes that are left.
    fn fix(&self, args: &[(String, Json)]) -> Out<Ran> {
        let file = self.inside(get(args, "path"))?;
        let mut report = check::Report::to(Reader::agent(&self.root));
        check::fix(&file, &mut report).map_err(Fault::Tool)?;
        let tree = DiskTree::new(folder_of(&file));
        let asked = check::Asked { file: &file, tree: &tree, log: None, databases: false };
        check::check(&asked, &mut report).map_err(Fault::Tool)?;
        let found = report.json();
        Ok((report.reader.lines(), Some(found)))
    }

    // The tests of a program, or of those of a folder, run once or simulated.
    fn test(&self, args: &[(String, Json)]) -> Out<Ran> {
        let target = self.place(get(args, "path"), false)?;
        let count = |name: &str| match get(args, name) {
            None => Ok(None),
            Some(Json::Int(n)) if *n >= 1 => Ok(u32::try_from(*n).ok()),
            Some(_) => tool(format!("{name} is a whole number from 1")),
        };
        let asked = get(args, "simulate") == Some(&Json::Bool(true));
        let how = How::of(asked, count("runs")?, count("seed")?, count("nodes")?).map_err(Fault::Tool)?;
        let mut programs = Programs::new(Part::Tests, Reader::agent(&self.root), str_of(args, "only"));
        test(&mut programs, &target, &how).map_err(Fault::Tool)?;
        let found = programs.json(None);
        Ok((programs.reader.lines(), Some(found)))
    }

    // Declarations, or a module, moved to another file.
    fn moved(&self, args: &[(String, Json)]) -> Out<Ran> {
        let file = self.inside(get(args, "path"))?;
        let (Some(from), Some(to)) = (str_of(args, "from"), str_of(args, "to")) else {
            return tool("from is a declaration, orders.place, or a module, and to is where it goes, billing");
        };
        let done = move_in(&file, from, to).map_err(|why| match why {
            MoveError::Said(why) => Fault::Tool(why),
            MoveError::Failed(why) => Fault::Internal(why),
        })?;
        let written: Vec<String> = done.files.into_iter().map(|(file, _)| file).collect();
        let found = obj(vec![("written", texts(&written)), ("removed", texts(&done.emptied))]);
        Ok((done.said.join("\n"), Some(found)))
    }

    // The program checked, with a text given for one of its files in place of what is on disk.
    fn check(&self, args: &[(String, Json)]) -> Out<Ran> {
        let given = str_of(args, "source");
        let path = self.place(get(args, "path"), given.is_some())?;
        let is_new = given.is_some() && !Path::new(&path).exists();
        let file = if is_new && path.ends_with(".skyview") { entry_of_view(&path) } else { entry_of(&path) };
        let file = file.map_err(Fault::Tool)?;
        let folder = folder_of(&file);
        let changed = if Path::new(&path).is_dir() { &file } else { &path };
        let changed = written_with_slashes(&relative(&folder, Path::new(changed)));
        let files = given.map(|text| (changed, read_source(text))).into_iter().collect();
        let tree = Overlay { tree: &DiskTree::new(&folder), files: &files };
        let log = match get(args, "log") {
            None => None,
            Some(log) => Some(self.place(Some(log), false)?),
        };
        let mut report = check::Report::to(Reader::agent(&self.root));
        let asked = check::Asked { file: &file, tree: &tree, log: log.as_deref(), databases: false };
        check::check(&asked, &mut report).map_err(Fault::Tool)?;
        let found = report.json();
        Ok((report.reader.lines(), Some(found)))
    }

    // Why a screen shows a value, or which events of the log made it.
    fn why(&self, args: &[(String, Json)]) -> Out<Ran> {
        let file = self.inside(get(args, "path"))?;
        let prog = self.compiled(&file, false)?;
        let wanted = word(get(args, "name"));
        let lines = if let Some(screen) = str_of(args, "screen") {
            why_reaches(&prog, &file, screen, &wanted).map_err(Fault::Tool)?
        } else {
            // A value of a running server is told from its history as it is now.
            let (log, asked) = (format!("{file}.log"), std::slice::from_ref(&wanted));
            let told = match ask_running(&self.running(&file), "why", asked).map_err(Fault::Tool)? {
                Some(told) => told,
                // Read as `skelpy why` reads it, from the last checkpoint: of the events before, only those that
                // wrote the value.
                None if Path::new(&log).exists() => {
                    read_logs(&prog, Path::new(&log), "why", asked).map_err(Fault::Tool)?
                }
                None => {
                    let lines = why_history(&prog, &[], &wanted, &[]).map_err(Fault::Tool)?;
                    Json::List(lines.into_iter().map(Json::Text).collect())
                }
            };
            match told {
                Json::List(items) => items.iter().map(|item| word(Some(item))).collect(),
                _ => Vec::new(),
            }
        };
        Ok((lines.join("\n"), Some(obj(vec![("lines", texts(&lines))]))))
    }

    // What the running server holds, read and never changed.
    fn of_server(&self, name: &str, args: &[(String, Json)]) -> Out<Ran> {
        let file = self.inside(get(args, "path"))?;
        match name {
            "server_state" => {
                let wanted = word(get(args, "name"));
                let answer = self.read_server(&file, "state", &[wanted])?;
                let found = matches!(&answer, Json::Object(fields) if get(fields, "found") == Some(&Json::Bool(true)));
                let said = match &answer {
                    Json::Object(fields) if found => get(fields, "value").unwrap_or(&Json::Null).pretty(),
                    _ => format!("no row {}", word(get(args, "name"))),
                };
                Ok((said, Some(answer)))
            }
            "server_events" => {
                let after = number(get(args, "after")).unwrap_or_default();
                let limit = number(get(args, "limit")).unwrap_or_else(|| "20".into());
                let node = str_of(args, "node").unwrap_or_default().to_string();
                let events = self.read_server(&file, "events", &[after, limit, node])?;
                let lines: Vec<String> = match &events {
                    Json::List(items) => items.iter().map(event_line).collect(),
                    _ => Vec::new(),
                };
                let said = if lines.is_empty() { "no event".to_string() } else { lines.join("\n") };
                Ok((said, Some(obj(vec![("events", events)]))))
            }
            "server_log" => {
                let limit = number(get(args, "limit")).unwrap_or_else(|| "20".into());
                let lines = self.read_server(&file, "logs", &[limit])?;
                let said: Vec<String> = match &lines {
                    Json::List(items) => items.iter().map(|item| word(Some(item))).collect(),
                    _ => Vec::new(),
                };
                let said = if said.is_empty() || said.join("\n").is_empty() {
                    "nothing in the log".to_string()
                } else {
                    said.join("\n")
                };
                Ok((said, Some(obj(vec![("lines", lines)]))))
            }
            "server_status" => {
                let status = self.read_server(&file, "status", &[])?;
                Ok((status_lines(&status).join("\n"), Some(status)))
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
            let resources = sections()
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
            let Some(section) = sections().into_iter().find(|item| format!("skelpy://docs/{}", item.id) == uri) else {
                return Err(Fault::Rpc(PARAMS, format!("no resource {uri}"), Some(obj(vec![("uri", text(uri))]))));
            };
            let contents =
                obj(vec![("uri", text(uri)), ("mimeType", text("text/markdown")), ("text", text(section.text))]);
            Ok(done(vec![("contents", Json::List(vec![contents]))], true))
        }
        "prompts/list" => Ok(done(vec![("prompts", Json::List(LISTS.1.clone()))], true)),
        "prompts/get" => {
            if str_of(params, "name") != Some("write_program") {
                return Err(Fault::Rpc(PARAMS, format!("no prompt {}", word(get(params, "name"))), None));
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
        let held = Json::Bool(outcome.held());
        let structured = obj(vec![("ran", Json::Bool(true)), ("held", held), ("waiting", texts(&waiting))]);
        return Ok(Changed::Done(forgotten_text(outcome.held(), &waiting), structured));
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
    let field = |key: &str| word(get(fields, key));
    let changed: Vec<String> = match get(fields, "changed") {
        Some(Json::List(items)) => items.iter().map(|item| word(Some(item))).collect(),
        _ => Vec::new(),
    };
    let names = if changed.is_empty() { String::new() } else { format!(": {}", changed.join(", ")) };
    let seq = if let Some(Json::Int(seq)) = get(fields, "seq") { *seq } else { 0 };
    let said = event_said(str_of(fields, "node"), seq);
    format!("{said} {} {}, called by {}{names}", field("time"), field("effect"), field("by"))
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
            Ok(message) => server.answer(&message),
            Err(_) => Some(failed(&Json::Null, PARSE, "a message is one line of JSON", None)),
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

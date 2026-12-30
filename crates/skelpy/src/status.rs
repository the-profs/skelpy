//! `skelpy status`: how the server of a program goes, asked of it: since when it runs, the last event, the windows open,
//! the calls that ask another system now, what waits to run and why it did not, the jobs of `every`, the variables that
//! are not set, and the last lines of its log. Of a log no server holds, it says what the log holds, and what will wait
//! for the server. A server that hosts several nodes, as one on several cores does, is said as one, with the events of
//! each node and the node each job waits on.

use crate::End;
use crate::args::Parsed;
use crate::operate::{Running, ask_running, read_logs, remote_of};
use crate::site::Site;
use skelpy_core::text::counted;
use skelpy_core::value::json::Json;
use skelpy_runtime::log::lock::holder;
use skelpy_server::asked_at;
use std::path::Path;

// How many lines of the server's log are said.
const LINES: &str = "10";
// How many of what waits are said a line each.
const WAITS: usize = 20;

fn text<'a>(value: &'a Json, key: &str) -> Option<&'a str> {
    if let Some(Json::Text(text)) = value.get(key) { Some(text) } else { None }
}

fn int(value: &Json, key: &str) -> i64 {
    if let Some(Json::Int(n)) = value.get(key) { *n } else { 0 }
}

fn items<'a>(value: &'a Json, key: &str) -> &'a [Json] {
    if let Some(Json::List(items)) = value.get(key) { items } else { &[] }
}

fn fields<'a>(value: &'a Json, key: &str) -> &'a [(String, Json)] {
    if let Some(Json::Object(fields)) = value.get(key) { fields } else { &[] }
}

fn many(n: i64, word: &str) -> String {
    counted(usize::try_from(n).unwrap_or(0), word)
}

// How many times what is to run did not, and why it last did not.
fn tried(one: &Json) -> String {
    let why = text(one, "why").map(|why| format!(": {why}")).unwrap_or_default();
    match int(one, "tries") {
        0 => String::new(),
        tries => format!(", did not run {}{why}", many(tries, "time")),
    }
}

/// What the read `status` of a server says, a line each.
#[must_use]
pub fn status_lines(status: &Json) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(since) = text(status, "since") {
        out.push(format!("{} runs since {since}", text(status, "serves").unwrap_or("the server")));
    }
    // Of a server that hosts several nodes, the events of each, which numbers its own.
    let nodes = items(status, "nodes");
    let of_each: Vec<String> =
        nodes.iter().map(|node| format!("{} {}", text(node, "node").unwrap_or(""), int(node, "event"))).collect();
    let of_each = if of_each.is_empty() { String::new() } else { format!(": {}", of_each.join(", ")) };
    out.push(match text(status, "at") {
        Some(at) => format!("{}, the last at {at}{of_each}", many(int(status, "event"), "event")),
        None => "no event yet".into(),
    });
    if let Some(why) = text(status, "unwritten") {
        out.push(format!("the log cannot be written, so every call is refused: {why}"));
    }
    for node in nodes {
        if let Some(why) = text(node, "unwritten") {
            let node = text(node, "node").unwrap_or("");
            out.push(format!("the log of {node} cannot be written, so every call there is refused: {why}"));
        }
    }
    let windows: Vec<String> = fields(status, "windows")
        .iter()
        .map(|(screen, open)| match int(open, "elsewhere") {
            0 => format!("{screen} {}", int(open, "here")),
            elsewhere => format!("{screen} {} and {elsewhere} on other nodes", int(open, "here")),
        })
        .collect();
    out.push(if windows.is_empty() {
        "no window is open".into()
    } else {
        format!("windows open: {}", windows.join(", "))
    });
    for (system, _) in fields(status, "asking") {
        let calls = int(status.get("asking").unwrap_or(&Json::Null), system);
        out.push(format!(
            "{} for {system} to answer",
            if calls == 1 { "1 call waits".into() } else { format!("{calls} calls wait") }
        ));
    }
    let waiting = int(status, "waiting");
    out.push(match waiting {
        0 => "nothing waits to run".into(),
        1 => "1 job or message waits to run:".into(),
        n => format!("{n} jobs and messages wait to run:"),
    });
    let first = items(status, "first");
    for one in &first[..first.len().min(WAITS)] {
        // On a server of several nodes, the one it waits on, whose event sent it.
        let sent = match (int(one, "sent_by"), text(one, "on")) {
            (0, None) => String::new(),
            (0, Some(on)) => format!(", on {on}"),
            (seq, None) => format!(", sent by event {seq}"),
            (seq, Some(on)) => format!(", sent by event {seq} of {on}"),
        };
        let node = text(one, "node").map(|node| format!(" at node {node}")).unwrap_or_default();
        out.push(format!(
            "  {}{node}{sent}, due {}{}",
            text(one, "effect").unwrap_or(""),
            text(one, "due").unwrap_or(""),
            tried(one)
        ));
    }
    if let Some(more) = usize::try_from(waiting).ok().and_then(|all| all.checked_sub(WAITS)).filter(|more| *more > 0) {
        out.push(format!("  and {more} more, due later"));
    }
    for job in items(status, "every") {
        let (said, next) = (text(job, "job").unwrap_or(""), text(job, "next").unwrap_or(""));
        out.push(format!("{said}, next {next}{}", tried(job)));
    }
    for name in items(status, "unset") {
        if let Json::Text(name) = name {
            out.push(format!("{name} is not set"));
        }
    }
    out
}

/// Runs `skelpy status`.
pub fn run(site: &Site, args: &Parsed) -> Result<End, End> {
    let running = match args.value("--remote") {
        Some(address) => remote_of("status", address)?,
        None => Running::Log(site.log.clone()),
    };
    let served = ask_running(&running, "status", &[]).map_err(End::Failed)?;
    let (mut status, lines) = if let Some(status) = served {
        let lines = ask_running(&running, "logs", &[LINES.to_string()]).map_err(End::Failed)?;
        (status, lines.unwrap_or(Json::Null))
    } else {
        site.has_log()?;
        let log = Path::new(&site.log);
        if let Some(held) = holder(&asked_at(log)) {
            return Err(End::Failed(format!(
                "{} is open in process {}; try again when it is done",
                site.log, held.pid
            )));
        }
        (read_logs(&site.prog, log, "status", &[]).map_err(End::Failed)?, Json::Null)
    };
    let runs = status.get("since").is_some();
    if args.has("--json") {
        if let Json::Object(fields) = &mut status {
            fields.insert(0, ("running".into(), Json::Bool(runs)));
            if runs {
                fields.push(("log".into(), lines));
            }
        }
        println!("{}", status.pretty());
        return Ok(End::Code(0));
    }
    if !runs {
        println!("no server runs on {}", site.log);
    }
    println!("{}", status_lines(&status).join("\n"));
    if let Json::List(lines) = &lines
        && !lines.is_empty()
    {
        println!("the last lines of its log:");
        for line in lines {
            if let Json::Text(line) = line {
                println!("  {line}");
            }
        }
    }
    Ok(End::Code(0))
}

//! The conformance suite's runner (docs/foundation-roadmap.md, step A2). It runs each case against the `skelpy` it is
//! given, whichever language builds it, and says each difference with the step and the line where it is:
//!
//! ```sh
//! cargo run -p skelpy-conformance -- conformance/cases -- target/release/skelpy
//! ```
//!
//! What comes before `--` is the cases, folders searched for `case.toml`; what comes after is the command, whose
//! words that are paths from here are made absolute, since each case runs in a folder of its own.
//!
//! `--steps check,test` runs, of each case, only the steps that run those commands, and a case with none of them not
//! at all: for a build that runs some of the commands yet, as the build in Rust while it is ported. A step it leaves
//! out may make what a later one reads, so a flow that mixes commands is held whole only without it. `--skip` leaves
//! out the cases it names, folders of cases, each said where it is run, for a step whose command is ported and that
//! reaches what is not yet.
//!
//! `--write` writes into each case what its runs give where it differs from what the case says: the exit code, the
//! outputs, and the files a run step names, so a case is written by its runs and read before it is kept. What another
//! step gives is not written, and a difference there fails as it does without it.

mod case;
mod http;
mod json;
mod log;
mod pattern;
mod port;
mod run;
#[cfg(test)]
mod seed;
mod value;
mod window;

use case::{Case, Step};
use pattern::Place;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(split) = args.iter().position(|arg| arg == "--") else {
        eprintln!("usage: skelpy-conformance <cases>... -- <skelpy command>...");
        return ExitCode::from(2);
    };
    let mut before: Vec<String> = args[..split].to_vec();
    let mut only: Option<Vec<String>> = None;
    if let Some(at) = before.iter().position(|arg| arg == "--steps") {
        let Some(list) = before.get(at + 1).cloned() else {
            eprintln!("usage: skelpy-conformance [--steps <command>,...] <cases>... -- <skelpy command>...");
            return ExitCode::from(2);
        };
        only = Some(list.split(',').map(str::to_string).collect());
        before.drain(at..=at + 1);
    }
    let mut skip: Vec<PathBuf> = Vec::new();
    if let Some(at) = before.iter().position(|arg| arg == "--skip") {
        let Some(list) = before.get(at + 1).cloned() else {
            eprintln!("usage: skelpy-conformance [--skip <case>,...] <cases>... -- <skelpy command>...");
            return ExitCode::from(2);
        };
        skip = list.split(',').map(PathBuf::from).collect();
        before.drain(at..=at + 1);
    }
    let write = if let Some(at) = before.iter().position(|arg| arg == "--write") {
        before.remove(at);
        true
    } else {
        false
    };
    let paths: Vec<PathBuf> = before.iter().map(PathBuf::from).collect();
    let command: Vec<String> = args[split + 1..].iter().map(|word| absolute(word)).collect();
    if paths.is_empty() || command.is_empty() {
        eprintln!("usage: skelpy-conformance <cases>... -- <skelpy command>...");
        return ExitCode::from(2);
    }
    let cases = match case::find(&paths) {
        Ok(cases) => cases,
        Err(why) => {
            eprintln!("skelpy-conformance: {why}");
            return ExitCode::from(2);
        }
    };
    // A case named to be left out that is not a case is a mistake of the list, said rather than passed over.
    if let Some(stray) = skip.iter().find(|folder| !cases.contains(folder)) {
        eprintln!("skelpy-conformance: {} is not a case of the folders given", stray.display());
        return ExitCode::from(2);
    }
    let cases: Vec<PathBuf> = cases.into_iter().filter(|folder| !skip.contains(folder)).collect();
    let cases: Vec<PathBuf> = match &only {
        Some(only) => cases
            .into_iter()
            .filter(|folder| Case::read(folder).is_ok_and(|case| case.steps.iter().any(|step| runs(step, only))))
            .collect(),
        None => cases,
    };
    // The cases run at once, as many as the machine has cores; a difference is said as soon as it is found.
    let next = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get).min(cases.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(folder) = cases.get(index) else { break };
                    if let Err(why) = check(folder, &command, index, only.as_deref(), write) {
                        failed.fetch_add(1, Ordering::Relaxed);
                        println!("FAIL {}\n     {}", folder.display(), why.replace('\n', "\n     "));
                    }
                }
            });
        }
    });
    let failed = failed.into_inner();
    println!("{} case{}, {failed} failed", cases.len(), if cases.len() == 1 { "" } else { "s" });
    if failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

// A word of the command that names a file or a folder from here, made absolute.
fn absolute(word: &str) -> String {
    let path = Path::new(word);
    if word.contains(['/', '\\'])
        && path.exists()
        && let Ok(full) = std::fs::canonicalize(path)
    {
        return full.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    }
    word.to_string()
}

// Whether a step runs one of the commands: the first word of what it runs.
fn runs(step: &Step, only: &[String]) -> bool {
    step.run.as_ref().and_then(|run| run.first()).is_some_and(|word| only.contains(word))
}

// A case run in a copy of its folder, which is removed after; with `only`, its steps that run those commands.
fn check(folder: &Path, command: &[String], index: usize, only: Option<&[String]>, write: bool) -> Result<(), String> {
    let case = Case::read(folder)?;
    let mut written: Vec<(usize, Given)> = Vec::new();
    let dir = std::env::temp_dir().join(format!("skelpy-conformance-{}-{index}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(folder, &dir).map_err(|err| format!("copying the case: {err}"))?;
    // The server a step started runs until the case ends, and is stopped then, whatever the case gave; so are the
    // windows of it, before it.
    let mut held =
        Held { servers: HashMap::new(), windows: HashMap::new(), cookies: HashMap::new(), kept: HashMap::new() };
    let result =
        case.steps.iter().enumerate().filter(|(_, step)| only.is_none_or(|only| runs(step, only))).try_for_each(
            |(at, step)| {
                let mut given = write.then(Given::default);
                let result = one_step(step, command, &dir, &mut held, given.as_mut())
                    .map_err(|why| format!("step {} ({}): {why}", at + 1, said(step)));
                if let Some(given) = given.filter(|given| !given.is_empty()) {
                    written.push((at, given));
                }
                result
            },
        );
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
    if !written.is_empty() {
        write_case(folder, &written)?;
        println!("WROTE {}", folder.display());
    }
    result.map_err(|why| format!("{}\n{why}", case.about))
}

/// What a run step gave where the case says otherwise, for `--write` to put in the case.
#[derive(Default)]
struct Given {
    exit: Option<i32>,
    stdout: Option<String>,
    stdout_json: Option<String>,
    stderr: Option<String>,
    files: Vec<(String, String)>,
}

impl Given {
    fn is_empty(&self) -> bool {
        self.exit.is_none()
            && self.stdout.is_none()
            && self.stdout_json.is_none()
            && self.stderr.is_none()
            && self.files.is_empty()
    }
}

// A text as the cases write one: on one line, between quotes, its ends of lines and the rest escaped as JSON escapes
// them, which TOML reads the same.
fn one_line(text: &str) -> Result<toml_edit::Value, String> {
    let quoted = serde_json::to_string(text).map_err(|err| err.to_string())?;
    quoted.parse().map_err(|err: toml_edit::TomlError| err.to_string())
}

// What the runs of a case gave written into its `case.toml`, each in its step, the rest of the file as it was.
fn write_case(folder: &Path, written: &[(usize, Given)]) -> Result<(), String> {
    let path = folder.join(case::FILE);
    let text = std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|err| format!("{}: {err}", path.display()))?;
    let steps = doc["step"].as_array_of_tables_mut().ok_or("a case without steps")?;
    for (at, given) in written {
        let step = steps.get_mut(*at).ok_or("a step that is not in the case")?;
        if let Some(exit) = given.exit {
            if exit == 0 {
                step.remove("exit");
            } else {
                step["exit"] = toml_edit::value(i64::from(exit));
            }
        }
        for (key, given) in [("stdout", &given.stdout), ("stdout_json", &given.stdout_json), ("stderr", &given.stderr)]
        {
            let Some(given) = given else { continue };
            // A stream that says nothing is left out, as a case says it.
            if given.is_empty() {
                step.remove(key);
            } else {
                step[key] = toml_edit::Item::Value(one_line(given)?);
            }
        }
        if !given.files.is_empty() {
            let files = step
                .entry("files")
                .or_insert(toml_edit::Item::Value(toml_edit::Value::InlineTable(toml_edit::InlineTable::default())));
            let table = files.as_inline_table_mut().ok_or("files of a step are a table on one line")?;
            for (name, text) in &given.files {
                table.insert(name, one_line(text)?);
            }
        }
    }
    std::fs::write(&path, doc.to_string()).map_err(|err| format!("{}: {err}", path.display()))
}

// What the steps of a case started and the next ones use: a server, and its windows by name.
struct Held {
    windows: HashMap<String, window::Window>,
    // The cookie of each window's person, which outlives its socket.
    cookies: HashMap<String, String>,
    // What a step kept for the steps after it.
    kept: HashMap<String, String>,
    // The servers the case started, by name, `main` when a step names none.
    servers: HashMap<String, run::Server>,
}

impl Held {
    // A text of the case with what earlier steps kept in place of their names, `{{link}}`; a server's address in
    // place of `{{base}}`, the main one's, or `{{base:b}}`; and a port of this machine that nothing listens on, the
    // same for each place that names it, in place of `{{free:b}}`, as the address of a node a case starts later.
    fn filled(&mut self, text: &str) -> String {
        let mut out = text.to_string();
        while let Some(start) = out.find("{{free:") {
            let Some(end) = out[start..].find("}}").map(|end| start + end) else { break };
            let name = format!("free:{}", &out[start + 7..end]);
            let port = self.kept.entry(name.clone()).or_insert_with(|| port::free_port().to_string()).clone();
            out.replace_range(start..end + 2, &port);
        }
        for (name, server) in &self.servers {
            out = out.replace(&format!("{{{{base:{name}}}}}"), &server.base);
            if name == MAIN {
                out = out.replace("{{base}}", &server.base);
            }
        }
        for (name, value) in &self.kept {
            out = out.replace(&format!("{{{{{name}}}}}"), value);
        }
        out
    }

    // The address of the server a step names, or of the main one.
    fn base(&self, step: &Step) -> Result<String, String> {
        let name = step.server.as_deref().unwrap_or(MAIN);
        self.servers
            .get(name)
            .map(|server| server.base.clone())
            .ok_or_else(|| format!("no server {name} is running: a serve step starts one"))
    }
}

// The server a step names when it names none.
const MAIN: &str = "main";

// How long a window that drains what it is sent waits for one more frame before it stops, once what it sent is answered.
const DRAIN_QUIET: Duration = Duration::from_millis(500);

// How long a window waits for each frame it is sent.
const FRAME_WAIT: Duration = Duration::from_secs(10);

// A step as a person would say it.
fn said(step: &Step) -> String {
    if let Some(name) = &step.window {
        return format!("the window {name} opens");
    }
    if let Some(send) = &step.send {
        return format!("{} sends {}", send.window, send.frame);
    }
    if let Some(name) = &step.receive {
        return format!("{name} is sent {} frames", step.frames.len());
    }
    if let Some(name) = &step.close {
        return format!("the window {name} closes");
    }
    if let Some(log) = &step.log {
        return format!("the log {log} is read");
    }
    if let Some(args) = &step.serve {
        return format!("skelpy {}, serving", args.join(" "));
    }
    if let Some(http) = &step.http {
        return format!("{} {}", http.method, http.path);
    }
    format!("skelpy {}", step.run.as_deref().unwrap_or_default().join(" "))
}

fn one_step(
    step: &Step,
    command: &[String],
    dir: &Path,
    held: &mut Held,
    given: Option<&mut Given>,
) -> Result<(), String> {
    let said = run_step(step, command, dir, held, given)?;
    for (name, kind) in &step.keep {
        let value = pattern::first_of(kind, &said)
            .ok_or_else(|| format!("nothing of the kind {kind} to keep as {name} in:\n{said}"))?;
        held.kept.insert(name.clone(), value);
    }
    Ok(())
}

// A step run, and what it gave, its output, body, or frames, for what the step keeps.
fn run_step(
    step: &Step,
    command: &[String],
    dir: &Path,
    held: &mut Held,
    given: Option<&mut Given>,
) -> Result<String, String> {
    let limit = Duration::from_secs(step.timeout.unwrap_or(60));
    let at = step.cwd.as_ref().map_or_else(|| dir.to_path_buf(), |cwd| dir.join(cwd));
    let env: std::collections::BTreeMap<String, String> =
        step.env.iter().map(|(name, value)| (name.clone(), held.filled(value))).collect();
    if let Some(args) = &step.serve {
        let args: Vec<String> = args.iter().map(|arg| held.filled(arg)).collect();
        let started = run::serve(command, &args, &env, &at, limit)?;
        let said = pattern::normalize(&started.said, &place_of(dir));
        text("stdout", step.stdout.as_deref().unwrap_or("{{any}}"), &said)?;
        held.servers.insert(step.server.clone().unwrap_or_else(|| MAIN.to_string()), started);
        return Ok(said);
    }
    if let Some(name) = &step.window {
        let base = held.base(step)?;
        let cookie = match held.cookies.get(name) {
            Some(cookie) => cookie.clone(),
            None => window::new_person(&base)?,
        };
        // A window opened again is a new socket of the same person.
        held.windows.remove(name);
        held.windows.insert(name.clone(), window::open(&base, &cookie)?);
        held.cookies.insert(name.clone(), cookie);
        return Ok(String::new());
    }
    if step.send.is_some() || step.receive.is_some() {
        return frames_step(step, held);
    }
    if let Some(name) = &step.close {
        held.windows.remove(name).ok_or_else(|| format!("no window is named {name}"))?;
        return Ok(String::new());
    }
    if step.http.is_some() {
        return http_step(step, held, &place_of(dir));
    }
    if let Some(log) = &step.log {
        let read = log::read(&dir.join(log)).map_err(|why| format!("the log {log} does not read: {why}"))?;
        match given {
            Some(given) if text("stdout", step.stdout.as_deref().unwrap_or(""), &read).is_err() => {
                given.stdout = Some(read.clone());
            }
            Some(_) => {}
            None => text("stdout", step.stdout.as_deref().unwrap_or(""), &read)?,
        }
        return Ok(read);
    }
    let args: Vec<String> = step.run.as_deref().unwrap_or_default().iter().map(|arg| held.filled(arg)).collect();
    let stdin = step.stdin.as_ref().map(|text| held.filled(text));
    let out = run::run(command, &args, &env, &at, stdin.as_deref(), limit)?;
    let place = place_of(dir);
    let stdout = pattern::normalize(&out.stdout, &place);
    let stderr = pattern::normalize(&out.stderr, &place);
    if let Some(given) = given {
        return write_given(step, dir, &place, &out, &stdout, &stderr, given);
    }
    if out.code != Some(step.exit) {
        let got = out.code.map_or_else(|| "a stop by a signal".to_string(), |code| code.to_string());
        return Err(format!("exit code: expected {}, got {got}\n{}", step.exit, shown_output(&stdout, &stderr)));
    }
    // An output that differs is shown whole with the other, since what one says is often why the other differs.
    let outputs = || -> Result<(), String> {
        match (&step.stdout, &step.stdout_json) {
            (_, Some(expected)) => {
                let want: serde_json::Value =
                    serde_json::from_str(expected).map_err(|err| format!("stdout_json of the case: {err}"))?;
                let got: serde_json::Value =
                    serde_json::from_str(&out.stdout).map_err(|err| format!("stdout is not JSON ({err})"))?;
                if let Some(why) = json::difference(&want, &json::normalized(got, &place)) {
                    return Err(format!("stdout: {why}"));
                }
            }
            (expected, None) => text("stdout", expected.as_deref().unwrap_or(""), &stdout)?,
        }
        text("stderr", step.stderr.as_deref().unwrap_or(""), &stderr)
    };
    outputs().map_err(|why| format!("{why}\n{}", shown_output(&stdout, &stderr)))?;
    for (name, expected) in &step.files {
        let path = dir.join(name);
        let got = std::fs::read_to_string(&path).map_err(|err| format!("file {name}: {err}"))?;
        text(&format!("file {name}"), expected, &pattern::normalize(&got, &place))?;
    }
    if let Some(name) = step.absent.iter().find(|name| dir.join(name).exists()) {
        return Err(format!("file {name} is there, and the case says it is not"));
    }
    Ok(stdout)
}

// A stream as the case is to say it, when what it says is not what the run gave.
fn write_text(expected: Option<&str>, given: &str) -> Option<String> {
    let expected = expected.unwrap_or("");
    text("", expected, given).is_err().then(|| pattern::written(expected, given))
}

// What a run step gave, kept where it differs from what the step says, for `--write`.
fn write_given(
    step: &Step,
    dir: &Path,
    place: &Place,
    out: &run::Output,
    stdout: &str,
    stderr: &str,
    given: &mut Given,
) -> Result<String, String> {
    let code = out.code.ok_or("a stop by a signal, which a case does not say")?;
    if code != step.exit {
        given.exit = Some(code);
    }
    if let Some(expected) = &step.stdout_json {
        let want: Result<serde_json::Value, _> = serde_json::from_str(expected);
        let got: Result<serde_json::Value, _> = serde_json::from_str(&out.stdout);
        let same = match (want, got) {
            (Ok(want), Ok(got)) => json::difference(&want, &json::normalized(got, place)).is_none(),
            _ => false,
        };
        if !same {
            given.stdout_json = Some(pattern::written(expected, stdout.trim_end()));
        }
    } else {
        given.stdout = write_text(step.stdout.as_deref(), stdout);
    }
    given.stderr = write_text(step.stderr.as_deref(), stderr);
    for (name, expected) in &step.files {
        let got = std::fs::read_to_string(dir.join(name)).map_err(|err| format!("file {name}: {err}"))?;
        let got = pattern::normalize(&got, place);
        if text(name, expected, &got).is_err() {
            given.files.push((name.clone(), pattern::written(expected, &got)));
        }
    }
    if let Some(name) = step.absent.iter().find(|name| dir.join(name).exists()) {
        return Err(format!("file {name} is there, and the case says it is not"));
    }
    Ok(stdout.to_string())
}

// A frame a window sends, and the frames it is sent then.
fn frames_step(step: &Step, held: &mut Held) -> Result<String, String> {
    let name = step.send.as_ref().map_or_else(|| step.receive.clone().unwrap_or_default(), |send| send.window.clone());
    let frame = step.send.as_ref().map(|send| held.filled(&send.frame));
    let open =
        held.windows.get_mut(&name).ok_or_else(|| format!("no window is named {name}: a window step opens one"))?;
    let sent = frame.map(|frame| value::bytes_of(&frame).map_err(|why| format!("the frame of the case: {}", why.0)));
    let sent = sent.transpose()?;
    if let Some(sent) = &sent {
        open.send(sent.clone())?;
    }
    if step.drain {
        if let Some(sent) = &sent {
            answer(open, sent)?;
        }
        while open.next(DRAIN_QUIET).is_ok() {}
        return Ok(String::new());
    }
    let mut said = String::new();
    for (at, expected) in step.frames.iter().enumerate() {
        let bytes = open.next(FRAME_WAIT).map_err(|why| format!("frame {}: {why}", at + 1))?;
        let got = value::text_of(&bytes).map_err(|why| format!("frame {} is not a value: {}", at + 1, why.0))?;
        text(&format!("frame {}", at + 1), expected, &got)?;
        said.push_str(&got);
        said.push('\n');
    }
    if let Some(code) = step.closed {
        match open.next(FRAME_WAIT) {
            Err(why) if why == format!("the server closed the socket, {code}") => {}
            Err(why) => return Err(format!("expected the socket closed with {code}: {why}")),
            Ok(bytes) => {
                let got = value::text_of(&bytes).unwrap_or_default();
                return Err(format!("expected the socket closed with {code}, and a frame came: {got}"));
            }
        }
    }
    Ok(said)
}

// Waits for the answer to a frame that has one, so a server that is slow to give it is not taken for one that is done:
// to a call, the frame with its id, and to a hello, the first frame.
fn answer(open: &mut window::Window, sent: &[u8]) -> Result<(), String> {
    let read = |bytes: &[u8]| value::decode(bytes).map_err(|why| format!("a frame that is not a value: {}", why.0));
    let sent = read(sent)?;
    let id = sent.field("id");
    if id.is_none() && sent.field("k") != Some(&value::Value::Text("hello".into())) {
        return Ok(());
    }
    loop {
        let bytes = open.next(FRAME_WAIT).map_err(|why| format!("the answer to {}: {why}", sent.text()))?;
        if id.is_none() || read(&bytes)?.field("id") == id {
            return Ok(());
        }
    }
}

// A request to the server, as a window's person or as no one.
fn http_step(step: &Step, held: &mut Held, place: &Place) -> Result<String, String> {
    let Some(request) = &step.http else { return Ok(String::new()) };
    let base = held.base(step)?;
    let path = held.filled(&request.path);
    let headers = request.headers.iter().map(|(name, value)| (name.clone(), held.filled(value))).collect();
    let body = request.body.as_ref().map(|body| held.filled(body));
    let mut filled = case::Http { method: request.method.clone(), path, headers, body, window: request.window.clone() };
    if let Some(name) = &request.window {
        let cookie =
            held.cookies.get(name).ok_or_else(|| format!("no window is named {name}: a window step opens one"))?;
        filled.headers.insert("cookie".to_string(), cookie.clone());
    }
    let got = http::request(&base, &filled)?;
    // A device that joined a person is that person from now on: its window has their cookie.
    if let (Some(name), Some(cookie)) = (&request.window, window::cookie_of(&got)) {
        held.cookies.insert(name.clone(), cookie);
    }
    answered(step, &got, place)?;
    Ok(String::from_utf8_lossy(&got.body).into_owned())
}

// What a server answered, against what the step says of it.
fn answered(step: &Step, got: &http::Answer, place: &Place) -> Result<(), String> {
    let body = pattern::normalize(&String::from_utf8_lossy(&got.body), place);
    if let Some(status) = step.status
        && status != got.status
    {
        return Err(format!("status: expected {status}, got {}\n{body}", got.status));
    }
    for (name, expected) in &step.headers {
        let value =
            got.headers.iter().find(|(have, _)| have.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str());
        let Some(value) = value else { return Err(format!("header {name}: expected {expected:?}, and there is none")) };
        text(&format!("header {name}"), expected, value)?;
    }
    match (&step.body, &step.body_json) {
        (_, Some(expected)) => {
            let want: serde_json::Value =
                serde_json::from_str(expected).map_err(|err| format!("body_json of the case: {err}"))?;
            let have: serde_json::Value =
                serde_json::from_slice(&got.body).map_err(|err| format!("the body is not JSON ({err}):\n{body}"))?;
            json::difference(&want, &json::normalized(have, place)).map_or(Ok(()), |why| Err(format!("body: {why}")))
        }
        (expected, None) => text("body", expected.as_deref().unwrap_or(""), &body),
    }
}

// Where a case runs, as a command may name it once it has run.
fn place_of(dir: &Path) -> Place {
    let made = dir.to_string_lossy().to_string();
    let resolved = std::fs::canonicalize(dir)
        .map_or_else(|_| made.clone(), |full| full.to_string_lossy().trim_start_matches(r"\\?\").to_string());
    let mut inside = Vec::new();
    if std::path::MAIN_SEPARATOR != '/' {
        ways_in(dir, Path::new(""), &mut inside);
    }
    Place { dirs: vec![made, resolved], inside }
}

// The way from a folder to all that the folders in it hold, each after what it holds itself, whose way starts with its.
fn ways_in(dir: &Path, way: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir.join(way)).into_iter().flatten().flatten() {
        let way = way.join(entry.file_name());
        if entry.path().is_dir() {
            ways_in(dir, &way, out);
        }
        if way.components().count() > 1 {
            out.push(way.to_string_lossy().into_owned());
        }
    }
}

fn text(what: &str, expected: &str, got: &str) -> Result<(), String> {
    let pattern = pattern::Pattern::new(expected).map_err(|why| format!("{what} of the case: {why}"))?;
    if pattern.matches(got) { Ok(()) } else { Err(format!("{what}: {}", pattern::first_difference(expected, got))) }
}

fn shown_output(stdout: &str, stderr: &str) -> String {
    format!("stdout:\n{}\nstderr:\n{}", stdout.trim_end(), stderr.trim_end())
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        if path.file_name().is_some_and(|name| name == case::FILE) {
            continue;
        }
        let target = to.join(entry.file_name());
        if path.is_dir() { copy(&path, &target)? } else { std::fs::copy(&path, &target).map(|_| ())? }
    }
    Ok(())
}

#[cfg(test)]
mod writing {
    use super::{Given, write_case};

    #[test]
    fn what_a_run_gave_is_written_into_its_step_and_the_rest_stays_as_it_was() {
        let dir = std::env::temp_dir().join(format!("skelpy-conformance-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        let case = "about = \"a case\"\n\n# The first run.\n[[step]]\nrun = [\"check\", \"app.sky\"]\nstdout = \"old\\n\"\n\n[[step]]\nrun = [\"test\", \"app.sky\"]\nexit = 1\nstderr = \"why\\n\"\n";
        std::fs::write(dir.join("case.toml"), case).expect("written");
        let first = Given { stdout: Some("new\n\"quoted\"\ttab\n".into()), ..Given::default() };
        let second = Given {
            exit: Some(0),
            stdout: Some("app.sky: ok\n".into()),
            stderr: Some(String::new()),
            ..Given::default()
        };
        write_case(&dir, &[(0, first), (1, second)]).expect("written");
        let written = std::fs::read_to_string(dir.join("case.toml")).expect("read");
        assert_eq!(
            written,
            "about = \"a case\"\n\n# The first run.\n[[step]]\nrun = [\"check\", \"app.sky\"]\nstdout = \"new\\n\\\"quoted\\\"\\ttab\\n\"\n\n[[step]]\nrun = [\"test\", \"app.sky\"]\nstdout = \"app.sky: ok\\n\"\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! The conformance suite's runner (docs/foundation-roadmap.md, step A2). It runs each case against the `skelpy` it is
//! given, whichever language builds it, and says each difference with the step and the line where it is:
//!
//! ```sh
//! cargo run -p skelpy-conformance -- conformance/cases -- bun src/serve/cli.ts
//! cargo run -p skelpy-conformance -- conformance/cases -- target/debug/skelpy
//! ```
//!
//! What comes before `--` is the cases, folders searched for `case.toml`; what comes after is the command, whose
//! words that are paths from here are made absolute, since each case runs in a folder of its own.

mod case;
mod http;
mod json;
mod pattern;
mod run;
mod value;
mod window;

use case::{Case, Step};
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
    let paths: Vec<PathBuf> = args[..split].iter().map(PathBuf::from).collect();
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
                    if let Err(why) = check(folder, &command, index) {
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

// A case run in a copy of its folder, which is removed after.
fn check(folder: &Path, command: &[String], index: usize) -> Result<(), String> {
    let case = Case::read(folder)?;
    let dir = std::env::temp_dir().join(format!("skelpy-conformance-{}-{index}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(folder, &dir).map_err(|err| format!("copying the case: {err}"))?;
    // The server a step started runs until the case ends, and is stopped then, whatever the case gave; so are the
    // windows of it, before it.
    let mut held = Held { server: None, windows: HashMap::new() };
    let result = case.steps.iter().enumerate().try_for_each(|(at, step)| {
        one_step(step, command, &dir, &mut held).map_err(|why| format!("step {} ({}): {why}", at + 1, said(step)))
    });
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
    result.map_err(|why| format!("{}\n{why}", case.about))
}

// What the steps of a case started and the next ones use: a server, and its windows by name.
struct Held {
    windows: HashMap<String, window::Window>,
    server: Option<run::Server>,
}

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
    if let Some(args) = &step.serve {
        return format!("skelpy {}, serving", args.join(" "));
    }
    if let Some(http) = &step.http {
        return format!("{} {}", http.method, http.path);
    }
    format!("skelpy {}", step.run.as_deref().unwrap_or_default().join(" "))
}

fn one_step(step: &Step, command: &[String], dir: &Path, held: &mut Held) -> Result<(), String> {
    let server = &mut held.server;
    let limit = Duration::from_secs(step.timeout.unwrap_or(60));
    let at = step.cwd.as_ref().map_or_else(|| dir.to_path_buf(), |cwd| dir.join(cwd));
    let dirs = names_of(dir);
    if let Some(args) = &step.serve {
        let started = run::serve(command, args, &at, limit)?;
        text("stdout", step.stdout.as_deref().unwrap_or("{{any}}"), &pattern::normalize(&started.said, &dirs))?;
        *server = Some(started);
        return Ok(());
    }
    if let Some(name) = &step.window {
        let base = &server.as_ref().ok_or("no server is running: a serve step starts one")?.base;
        held.windows.insert(name.clone(), window::open(base)?);
        return Ok(());
    }
    if step.send.is_some() || step.receive.is_some() {
        let name =
            step.send.as_ref().map_or_else(|| step.receive.clone().unwrap_or_default(), |send| send.window.clone());
        let open =
            held.windows.get_mut(&name).ok_or_else(|| format!("no window is named {name}: a window step opens one"))?;
        if let Some(send) = &step.send {
            open.send(value::bytes_of(&send.frame).map_err(|why| format!("the frame of the case: {}", why.0))?)?;
        }
        for (at, expected) in step.frames.iter().enumerate() {
            let bytes = open.next(FRAME_WAIT).map_err(|why| format!("frame {}: {why}", at + 1))?;
            let got = value::text_of(&bytes).map_err(|why| format!("frame {} is not a value: {}", at + 1, why.0))?;
            text(&format!("frame {}", at + 1), expected, &got)?;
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
        return Ok(());
    }
    if let Some(request) = &step.http {
        let base = &server.as_ref().ok_or("no server is running: a serve step starts one")?.base;
        return answered(step, &http::request(base, request)?, &dirs);
    }
    let out = run::run(command, step.run.as_deref().unwrap_or_default(), &at, step.stdin.as_deref(), limit)?;
    let stdout = pattern::normalize(&out.stdout, &dirs);
    let stderr = pattern::normalize(&out.stderr, &dirs);
    if out.code != Some(step.exit) {
        let got = out.code.map_or_else(|| "a stop by a signal".to_string(), |code| code.to_string());
        return Err(format!("exit code: expected {}, got {got}\n{}", step.exit, shown_output(&stdout, &stderr)));
    }
    match (&step.stdout, &step.stdout_json) {
        (_, Some(expected)) => {
            let want: serde_json::Value =
                serde_json::from_str(expected).map_err(|err| format!("stdout_json of the case: {err}"))?;
            let got: serde_json::Value =
                serde_json::from_str(&stdout).map_err(|err| format!("stdout is not JSON ({err}):\n{stdout}"))?;
            if let Some(why) = json::difference(&want, &got) {
                return Err(format!("stdout: {why}"));
            }
        }
        (expected, None) => text("stdout", expected.as_deref().unwrap_or(""), &stdout)?,
    }
    text("stderr", step.stderr.as_deref().unwrap_or(""), &stderr)?;
    for (name, expected) in &step.files {
        let path = dir.join(name);
        let got = std::fs::read_to_string(&path).map_err(|err| format!("file {name}: {err}"))?;
        text(&format!("file {name}"), expected, &pattern::normalize(&got, &dirs))?;
    }
    if let Some(name) = step.absent.iter().find(|name| dir.join(name).exists()) {
        return Err(format!("file {name} is there, and the case says it is not"));
    }
    Ok(())
}

// What a server answered, against what the step says of it.
fn answered(step: &Step, got: &http::Answer, dirs: &[String]) -> Result<(), String> {
    let body = pattern::normalize(&String::from_utf8_lossy(&got.body), dirs);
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
                serde_json::from_str(&body).map_err(|err| format!("the body is not JSON ({err}):\n{body}"))?;
            json::difference(&want, &have).map_or(Ok(()), |why| Err(format!("body: {why}")))
        }
        (expected, None) => text("body", expected.as_deref().unwrap_or(""), &body),
    }
}

// The names a command may give the case's folder: as it was made, and as the system resolves it.
fn names_of(dir: &Path) -> Vec<String> {
    let made = dir.to_string_lossy().to_string();
    let resolved = std::fs::canonicalize(dir)
        .map_or_else(|_| made.clone(), |full| full.to_string_lossy().trim_start_matches(r"\\?\").to_string());
    vec![made, resolved]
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

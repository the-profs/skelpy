//! A step run: the command started in the case's folder, its output read while it runs, and stopped past its time.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// What a command gave.
pub struct Output {
    /// Its exit code, or `None` when it was stopped by a signal.
    pub code: Option<i32>,
    /// Its standard output.
    pub stdout: String,
    /// Its standard error.
    pub stderr: String,
}

/// Runs `command` with `args` and the variables `env` in `dir`, gives it `stdin`, and stops it after `limit`.
pub fn run(
    command: &[String],
    args: &[String],
    env: &BTreeMap<String, String>,
    dir: &Path,
    stdin: Option<&str>,
    limit: Duration,
) -> Result<Output, String> {
    let (program, before) = command.split_first().ok_or("no command to run")?;
    let mut cmd = Command::new(program);
    cmd.args(before).args(args).current_dir(dir).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    // What a run may not depend on: the operator's keys of whoever runs the suite, colours, and the zone.
    for (key, _) in std::env::vars() {
        if key.starts_with("SKELPY_") {
            cmd.env_remove(key);
        }
    }
    cmd.env("NO_COLOR", "1").env("TZ", "UTC").envs(env);
    let mut child = cmd.spawn().map_err(|err| format!("{program}: {err}"))?;
    if let Some(text) = stdin {
        let mut input = child.stdin.take().ok_or("no standard input")?;
        let text = text.to_string();
        thread::spawn(move || {
            let _ = input.write_all(text.as_bytes());
        });
    }
    let out = reader(child.stdout.take());
    let err = reader(child.stderr.take());
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("it did not end in {} s", limit.as_secs()));
        }
        thread::sleep(Duration::from_millis(5));
    };
    Ok(Output { code: status.code(), stdout: joined(out)?, stderr: joined(err)? })
}

fn reader(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<std::io::Result<String>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            pipe.read_to_end(&mut bytes)?;
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    })
}

fn joined(handle: thread::JoinHandle<std::io::Result<String>>) -> Result<String, String> {
    handle.join().map_err(|_| "a reader stopped".to_string())?.map_err(|err| err.to_string())
}

/// A server a case started, which is stopped when the case ends.
pub struct Server {
    child: std::process::Child,
    /// Its address, `http://localhost:4173`.
    pub base: String,
    /// What it said before its address, and the address's line.
    pub said: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts `command` with `args` in `dir` and waits, at most `limit`, for the first line of its output that holds an
/// address; what it writes after is read and set aside, so it never waits on a full pipe.
pub fn serve(
    command: &[String],
    args: &[String],
    env: &BTreeMap<String, String>,
    dir: &Path,
    limit: Duration,
) -> Result<Server, String> {
    use std::io::BufRead;
    let (program, before) = command.split_first().ok_or("no command to run")?;
    let mut cmd = Command::new(program);
    cmd.args(before).args(args).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (key, _) in std::env::vars() {
        if key.starts_with("SKELPY_") {
            cmd.env_remove(key);
        }
    }
    cmd.env("NO_COLOR", "1").env("TZ", "UTC").envs(env);
    let mut child = cmd.spawn().map_err(|err| format!("{program}: {err}"))?;
    let stdout = child.stdout.take().ok_or("no standard output")?;
    let stderr = child.stderr.take().ok_or("no standard error")?;
    thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::BufReader::new(stderr), &mut std::io::sink());
    });
    let (sender, receiver) = std::sync::mpsc::channel::<String>();
    thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let address = regex::Regex::new(r"https?://[^\s,]+").map_err(|err| err.to_string())?;
    let started = Instant::now();
    let mut said = String::new();
    loop {
        // A server that says no address in its time is stopped, as one that ended is waited for.
        let left = limit.checked_sub(started.elapsed()).filter(|left| !left.is_zero());
        let Some(line) = left.and_then(|left| receiver.recv_timeout(left).ok()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("it said no address in {} s, or ended:\n{said}", limit.as_secs()));
        };
        said.push_str(&line);
        said.push('\n');
        if let Some(found) = address.find(&line) {
            let base = found.as_str().trim_end_matches('/').to_string();
            // What it says after its address is not read by the case, and not left to fill the pipe either.
            thread::spawn(move || while receiver.recv().is_ok() {});
            return Ok(Server { child, base, said });
        }
    }
}

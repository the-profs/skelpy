//! A step run: the command started in the case's folder, its output read while it runs, and stopped past its time.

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

/// Runs `command` with `args` in `dir`, gives it `stdin`, and stops it after `limit`.
pub fn run(
    command: &[String],
    args: &[String],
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
    cmd.env("NO_COLOR", "1").env("TZ", "UTC");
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

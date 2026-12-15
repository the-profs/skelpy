//! A case of the suite: a folder with the program's files and `case.toml`, which says what is run, in order, and what
//! each step must give. Every field a step does not name must be empty: a case says all that comes out.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The name of the file that makes a folder a case.
pub const FILE: &str = "case.toml";

/// A case, as `case.toml` writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// One sentence: what the case holds.
    pub about: String,
    /// What is run, in order.
    #[serde(rename = "step")]
    pub steps: Vec<Step>,
}

/// One step: a run of `skelpy` that ends, `run`; a server it starts and leaves running until the case ends, `serve`;
/// a request to that server, `http`; a window of it to open, `window`, a frame it sends, `send`, or frames it is sent,
/// `receive`. Each in the folder of the case, with what it must give.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// The arguments given to `skelpy`, for a run that ends; none at all, `run = []`, is `skelpy` alone.
    pub run: Option<Vec<String>>,
    /// The arguments given to `skelpy` for a server, which says its address on its first lines and runs until the case
    /// ends; `stdout` is then what it says before its address and the address's line.
    pub serve: Option<Vec<String>>,
    /// A request to the server the case started.
    pub http: Option<Http>,
    /// The server a `serve` step starts, by a name of the case's, or the one an `http` or `window` step goes to;
    /// `main` when not said.
    pub server: Option<String>,
    /// A window of that server to open, by the name the case gives it: a new person, with the page's cookie.
    pub window: Option<String>,
    /// A frame a window sends, as the text of its value.
    pub send: Option<Send>,
    /// A window that is sent `frames`, with nothing sent by it first.
    pub receive: Option<String>,
    /// A window to close, as a person closes a tab; its person stays, and a `window` step opens it again.
    pub close: Option<String>,
    /// What the window of `send` or `receive` is sent next, each frame as the text of its value with placeholders.
    #[serde(default)]
    pub frames: Vec<String>,
    /// For `receive`: the frames the window is sent until it is sent none for half a second, set aside unread, as
    /// what other nodes say comes at no time a case can say.
    #[serde(default)]
    pub drain: bool,
    /// The code the server closes the socket of the window with, after `frames`.
    pub closed: Option<u16>,
    /// What the steps after it use of what this one gave, each by its name and the kind of placeholder it is, as
    /// `keep = { link = "code" }`: the first such text of its output, its body, or its frames. A step after it writes
    /// `{{link}}` in its arguments, its request, or its frame.
    #[serde(default)]
    pub keep: BTreeMap<String, String>,
    /// The status of the answer to `http`.
    pub status: Option<u16>,
    /// The body of the answer to `http`, as text with placeholders; an empty body when not said.
    pub body: Option<String>,
    /// The body of the answer to `http`, as JSON whose texts may hold placeholders.
    pub body_json: Option<String>,
    /// Headers of the answer to `http`, each as text with placeholders; the others are not compared.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// The folder of the case it runs in, as a command run in a program's folder is; the case's own when not said.
    pub cwd: Option<String>,
    /// Variables of the environment a run or a server is given, as the address of a database or the secret of a gate.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// What is written to its standard input; nothing when not said.
    pub stdin: Option<String>,
    /// Its exit code; 0 when not said.
    #[serde(default)]
    pub exit: i32,
    /// Its standard output, as text with placeholders.
    pub stdout: Option<String>,
    /// Its standard output, as JSON, whose texts may hold placeholders.
    pub stdout_json: Option<String>,
    /// Its standard error, as text with placeholders.
    pub stderr: Option<String>,
    /// Files of the folder after the step, each with what it holds, as text with placeholders.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Files that must not be in the folder after the step.
    #[serde(default)]
    pub absent: Vec<String>,
    /// How long the step may take, in seconds; 60 when not said.
    pub timeout: Option<u64>,
}

/// A frame a window sends.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Send {
    /// The window, by its name.
    pub window: String,
    /// The text of the value it sends.
    pub frame: String,
}

/// A request, as `http` writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Http {
    /// `GET` when not said.
    #[serde(default = "get")]
    pub method: String,
    /// The path and the query, `/account?x=1`.
    pub path: String,
    /// Headers sent with it; `{{base}}` in one is the server's address, `origin = "{{base}}"`.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Its body, as text.
    pub body: Option<String>,
    /// The window whose person sends it, with their cookie; an answer that sets another cookie gives it to them.
    pub window: Option<String>,
}

fn get() -> String {
    "GET".to_string()
}

impl Case {
    /// The case of a folder, or what is wrong with its `case.toml`.
    pub fn read(folder: &Path) -> Result<Case, String> {
        let path = folder.join(FILE);
        let text = std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let case: Case = toml::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))?;
        if case.steps.is_empty() {
            return Err(format!("{}: a case has at least one step", path.display()));
        }
        for step in &case.steps {
            if step.stdout.is_some() && step.stdout_json.is_some() {
                return Err(format!("{}: a step says its output as text or as JSON, not both", path.display()));
            }
            let kinds = [
                step.run.is_some(),
                step.serve.is_some(),
                step.http.is_some(),
                step.window.is_some(),
                step.send.is_some(),
                step.receive.is_some(),
                step.close.is_some(),
            ];
            if kinds.iter().filter(|kind| **kind).count() != 1 {
                return Err(format!(
                    "{}: a step is one of run, serve, http, window, send, receive, and close",
                    path.display()
                ));
            }
        }
        Ok(case)
    }
}

/// Every case under the paths given, each a folder with `case.toml`, in the order of their paths.
pub fn find(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for path in paths {
        if !path.exists() {
            return Err(format!("{} is not there", path.display()));
        }
        walk(path, &mut found).map_err(|err| format!("{}: {err}", path.display()))?;
    }
    found.sort();
    found.dedup();
    Ok(found)
}

fn walk(folder: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if folder.join(FILE).is_file() {
        found.push(folder.to_path_buf());
        return Ok(());
    }
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(&path, found)?;
        }
    }
    Ok(())
}

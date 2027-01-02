//! The command as a person runs it.

#[allow(dead_code, reason = "each test uses a part of it")]
#[path = "../../../conformance/runner/src/service.rs"]
mod service;

use service::{Answer, service};
use std::process::Command;

fn skelpy(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_skelpy")).args(args).output().expect("the command runs")
}

#[test]
fn says_its_version() {
    let out = skelpy(&["--version"]);
    assert!(out.status.success());
    // The commit a release builds at, or `source`, as the command was built with it.
    let commit = option_env!("SKELPY_COMMIT").unwrap_or("source");
    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("skelpy {} ({commit})\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn says_its_usage_when_called_wrong() {
    let out = skelpy(&["move", "orders.place"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .starts_with("skelpy: skelpy move takes [file.sky | folder] <from> <to>\n\nusage: skelpy move")
    );
}

// A command run in a folder.
fn skelpy_in(dir: &std::path::Path, args: &[&str]) -> (bool, String, String) {
    let out =
        Command::new(env!("CARGO_BIN_EXE_skelpy")).args(args).current_dir(dir).output().expect("the command runs");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn a_backup_the_first_build_wrote_is_restored_into_the_store_and_its_people_keep_their_keys() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("restore");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases/flows/logs/sqlite");
    for name in ["app.sky", "app.sky.log", "app.sky.log.keys"] {
        std::fs::copy(from.join(name), dir.join(name)).expect("copied");
    }
    // The backup, as the first build wrote it, before this build takes the log over.
    std::fs::copy(dir.join("app.sky.log"), dir.join("backup.log")).expect("copied");
    let anna = "7def50ab7b8fae62bd4447d063fbf555";
    let (_, before, _) = skelpy_in(&dir, &["person", "app.sky", anna]);
    let (ok, said, why) = skelpy_in(&dir, &["call", "app.sky", "bump"]);
    assert!(ok, "{said}{why}");
    assert!(dir.join("app.sky.log").is_dir(), "the log is a store now");
    let (ok, said, why) = skelpy_in(&dir, &["restore", "app.sky", "backup.log"]);
    assert!(ok, "{why}");
    let kept = |last: i64, name: &str| {
        format!(
            "the log that was there, up to event {last}, is kept in app.sky.log.{name}: skelpy restore app.sky app.sky.log.{name} puts it back\n"
        )
    };
    assert_eq!(said, format!("restored 6 events\n{}", kept(7, "replaced")));
    // The call made since is gone, and anna's values open with her key, which stayed the log's.
    let (_, after, _) = skelpy_in(&dir, &["person", "app.sky", anna]);
    assert_eq!(after, before);
    assert!(after.contains("anna's note"), "{after}");
    let (ok, said, _) = skelpy_in(&dir, &["call", "app.sky", "bump"]);
    assert!(ok && said == "ok\n");
    // The log the backup took the place of is a copy like another, and is put back as one: its call is there again. One
    // that holds every event of the log takes its place, and keeps nothing.
    let (ok, said, why) = skelpy_in(&dir, &["restore", "app.sky", "app.sky.log.replaced"]);
    assert!(ok, "{why}");
    assert_eq!(said, format!("restored 7 events\n{}", kept(7, "replaced-2")));
    let (ok, said, why) = skelpy_in(&dir, &["restore", "app.sky", "app.sky.log.replaced"]);
    assert!(ok, "{why}");
    assert_eq!(said, "restored 7 events\n");
    let (_, again, _) = skelpy_in(&dir, &["person", "app.sky", anna]);
    assert_eq!(again, before);
}

#[test]
fn a_log_whose_keys_are_not_there_says_what_to_do_and_a_command_goes_on_without_them() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("lost-keys");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let program = "record Note {
  id: Id
  personal body of id: Text
}
shared notes: List[Note] = []
effect write(personal body of caller: Text) {
  allow anyone
  notes[caller] <- Note { id: caller, body: body }
}
";
    std::fs::write(dir.join("app.sky"), program).expect("a program");
    let run = |args: &[&str]| skelpy_in(&dir, args);
    assert!(run(&["call", "app.sky", "write", "a letter"]).0);
    let (ok, said, why) = run(&["copy", "app.sky", "copy.log"]);
    assert!(ok, "{why}");
    assert!(said.ends_with(
        "the keys of its people stay in app.sky.log/keys, not in the copy: keep a copy of that file apart\n"
    ));
    let lost = |log: &str| {
        format!(
            "{log}: the values of the people in it are sealed with keys that are not in {log}{}keys, and each would read as forgotten. Put back the file keys that was there, which no copy of the log holds; when it is lost for good, the command forget lost-keys goes on without it",
            std::path::MAIN_SEPARATOR
        )
    };
    // A machine that has the copy and not the keys.
    std::fs::remove_dir_all(dir.join("app.sky.log")).expect("the disk is gone");
    let (ok, said, _) = run(&["restore", "app.sky", "copy.log"]);
    assert!(ok);
    assert_eq!(said, format!("restored 1 event\n{}\n", lost("app.sky.log")));
    let (ok, said, why) = run(&["call", "app.sky", "write", "another"]);
    assert_eq!((ok, said.as_str(), why), (false, "", format!("skelpy: {}\n", lost("app.sky.log"))));
    let (ok, said, _) = run(&["check", "app.sky", "--log", "app.sky.log"]);
    assert!(ok && said.ends_with(&format!("(1 event)\nnote: {}\n", lost("app.sky.log"))), "{said}");
    let (ok, said, why) = run(&["forget", "app.sky", "lost-keys"]);
    assert!(ok, "{why}");
    assert_eq!(
        said,
        "app.sky.log opens without the keys it lost: what it holds of 1 person, up to event 1, reads as forgotten from now on\n"
    );
    assert_eq!(run(&["forget", "app.sky", "lost-keys"]).1, "app.sky.log lost no keys: they are in app.sky.log/keys\n");
    assert!(run(&["call", "app.sky", "write", "another"]).0);
    let (ok, said, _) = run(&["check", "app.sky", "--log", "app.sky.log"]);
    assert!(ok && said.ends_with("(2 events)\n"), "{said}");
}

#[test]
fn the_security_report_names_the_platform_the_program_runs_on_and_its_bill_of_materials_is_the_same_each_time() {
    let notes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/notes");
    let report = || {
        let (ok, said, why) = skelpy_in(&notes, &["security", ".", "--json", "--runs", "2"]);
        assert!(ok, "{why}");
        said
    };
    let (one, two) = (report(), report());
    assert_eq!(one, two, "the same program makes the same report");
    assert!(one.contains("compiled with Rust "), "the description says what the server is");
    assert!(one.contains("\"bom-ref\": \"rust\""), "the bill of materials names the platform");
    assert!(one.contains("\"serialNumber\": \"urn:uuid:"), "with a serial number from what it holds");
    let (ok, _, why) = skelpy_in(&notes, &["security", ".", "--check", "--runs", "2"]);
    assert!(!ok && why.starts_with("missing: the manufacturer"), "{why}");
}

// A registry on this machine that serves one package, `shop`, and sends `/here` to it and `/away` off the machine over
// plain http; how many times `/away` was asked is counted.
fn registry() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let away = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = away.clone();
    let port = service(move |request| {
        let found = |to: String| Answer { status: 302, header: Some(("location", to)), body: Vec::new() };
        let path = request.path.as_str();
        Some(if let Some(rest) = path.strip_prefix("/away") {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            found(format!("http://example.com/away{rest}"))
        } else if let Some(rest) = path.strip_prefix("/here") {
            found(format!("/shop{rest}"))
        } else if path == "/shop/sky.json" {
            Answer::fine(r#"{"name":"shop","version":"1.0.0"}"#)
        } else if path == "/shop/lib.sky" {
            Answer::fine("export pure hello() -> Text {\n  \"one\"\n}\n")
        } else {
            Answer { status: 404, header: None, body: b"no".to_vec() }
        })
    });
    (port, away)
}

#[test]
fn a_package_is_fetched_only_from_where_a_package_may_be_and_put_back_from_the_lock() {
    let dir = std::env::temp_dir().join(format!("skelpy-packages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let app = dir.join("app");
    std::fs::create_dir_all(&app).expect("a folder");
    let (port, away) = registry();
    // A redirect off the machine over plain http is refused before it is asked, and nothing is written.
    let (ok, _, why) = skelpy_in(&app, &["add", &format!("http://127.0.0.1:{port}/away/shop")]);
    assert!(!ok);
    assert_eq!(
        why,
        "skelpy: http://example.com/away/shop/sky.json: a package is fetched over https, and http only from this machine\n"
    );
    assert_eq!(away.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(std::fs::read_dir(&app).expect("the folder").count(), 0);
    // One on this machine is followed.
    let (ok, said, why) = skelpy_in(&app, &["add", &format!("http://127.0.0.1:{port}/here")]);
    assert!(ok, "{why}");
    assert!(said.starts_with("shop 1.0.0 "), "{said}");
    let lock = std::fs::read_to_string(app.join("sky.lock.json")).expect("the lock");
    assert!(lock.contains(&format!("\"path\": \"http://127.0.0.1:{port}/here\"")), "{lock}");
    // A checkout without packages/ gets them back from where the lock says.
    std::fs::remove_dir_all(app.join("packages")).expect("removed");
    let (ok, said, why) = skelpy_in(&app, &["install"]);
    assert!(ok, "{why}");
    assert_eq!(said, "shop 1.0.0 installed\n");
    let (ok, said, _) = skelpy_in(&app, &["install"]);
    assert!(ok);
    assert_eq!(said, "shop 1.0.0 kept\n");
    let _ = std::fs::remove_dir_all(&dir);
}

// An agent's session with `skelpy mcp`: each message written on its own line, and its answer read back.
struct Agent {
    child: std::process::Child,
    input: std::process::ChildStdin,
    output: std::io::BufReader<std::process::ChildStdout>,
    next: u64,
}

impl Agent {
    fn start(dir: &std::path::Path) -> Agent {
        let mut child = Command::new(env!("CARGO_BIN_EXE_skelpy"))
            .args(["mcp", "."])
            .current_dir(dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("mcp starts");
        let input = child.stdin.take().expect("its input");
        let output = std::io::BufReader::new(child.stdout.take().expect("its output"));
        Agent { child, input, output, next: 1 }
    }

    // A tool called as a client that can ask a person, with what the call before it gave back.
    fn call(&mut self, name: &str, arguments: &str, more: &str) -> String {
        use std::io::{BufRead as _, Write as _};
        let meta = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {"elicitation": {}}}"#;
        let message = format!(
            r#"{{"jsonrpc": "2.0", "id": {}, "method": "tools/call", "params": {{"name": "{name}", "arguments": {arguments}, {meta}{more}}}}}"#,
            self.next
        );
        self.next += 1;
        writeln!(self.input, "{message}").expect("written");
        let mut line = String::new();
        self.output.read_line(&mut line).expect("an answer");
        line
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// A server of a program, started as a person starts one, until it is dropped.
struct Served(std::process::Child);

impl Served {
    fn start(dir: &std::path::Path, more: &[&str]) -> Served {
        use std::io::BufRead as _;
        let mut child = Command::new(env!("CARGO_BIN_EXE_skelpy"))
            .args(["dev", ".", "--port", "0"])
            .args(more)
            .current_dir(dir)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("the server starts");
        let mut said = std::io::BufReader::new(child.stdout.take().expect("its output"));
        let mut line = String::new();
        said.read_line(&mut line).expect("it says where it is");
        assert!(line.starts_with("skelpy dev"), "{line}");
        Served(child)
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// A program that is still being written changes its records as it goes, and its log is of a program no longer there.
#[test]
fn dev_starts_with_an_empty_log_when_it_is_asked_to_and_keeps_the_one_that_was_there() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("fresh");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let run = |args: &[&str]| skelpy_in(&dir, args);
    let write = |more: (&str, &str)| {
        let program = format!(
            "record Note {{\n  id: Id\n  personal body of id: Text{}\n}}\nshared notes: List[Note] = []\neffect write(personal body of caller: Text) {{\n  allow anyone\n  notes[caller] <- Note {{ id: caller, body: body{} }}\n}}\n",
            more.0, more.1
        );
        std::fs::write(dir.join("app.sky"), program).expect("a program");
    };
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).expect("named");
    write(("", ""));
    // With no log there, there is nothing to keep.
    drop(Served::start(&dir, &["--fresh"]));
    assert!(run(&["call", "write", "a letter"]).0);
    write(("\n  read: Bool", ", read: false"));
    let (ok, _, why) = run(&["dev", "--port", "0"]);
    assert!(!ok && why.contains("migrate Note 1 -> 2"), "{why}");
    assert!(why.ends_with("skelpy dev --fresh starts with an empty log, and keeps this one beside it\n"), "{why}");
    let (ok, _, why) = run(&["dev", "--port", "0", "--fresh", "--take-over"]);
    assert!(!ok && why.starts_with("skelpy: --fresh starts with an empty log, and --take-over with the one"), "{why}");
    drop(Served::start(&dir, &["--fresh"]));
    let holds = |log: &str| run(&["check", "--log", log]).1;
    assert!(holds("app.sky.log").ends_with("(0 events)\n"), "{}", holds("app.sky.log"));
    assert!(!dir.join("app.sky.log.empty").exists());
    // The one that was there goes back in its place, with the values of its people.
    write(("", ""));
    let (ok, said, why) = run(&["restore", "app.sky.log.replaced"]);
    assert!(ok && said.starts_with("restored 1 event\n"), "{said}{why}");
    let (_, said, _) = run(&["person", "01000000000000000000000000000000"]);
    assert!(said.contains("a letter"), "{said}");
}

// The state of a question an answer asks, as the client sends it back.
fn state_of(answer: &str) -> String {
    let at = answer.find("\"requestState\":\"").expect("a question") + "\"requestState\":\"".len();
    answer[at..at + answer[at..].find('"').expect("its end")].to_string()
}

#[test]
fn an_agent_changes_a_running_server_only_on_a_persons_yes_and_once() {
    let dir = std::env::temp_dir().join(format!("skelpy-mcp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/notes");
    for entry in std::fs::read_dir(&from).expect("the example") {
        let path = entry.expect("a file").path();
        if path.is_file() {
            std::fs::copy(&path, dir.join(path.file_name().expect("a name"))).expect("copied");
        }
    }
    let mut agent = Agent::start(&dir);
    // No server: the person is not asked about a call that cannot run.
    let said = agent.call("server_call", r#"{"path": ".", "effect": "write", "args": ["1", "first"]}"#, "");
    assert!(said.contains("no server holds notes.sky.log on this machine"), "{said}");
    let _served = Served::start(&dir, &[]);
    let args = r#"{"path": ".", "effect": "write", "args": ["1", "first"]}"#;
    let asked = agent.call("server_call", args, "");
    assert!(asked.contains(r#""resultType":"input_required""#), "{asked}");
    assert!(
        asked.contains(
            r#"Run write(n = \"1\", body = \"first\") as the operator on the server of notes.sky on this machine?"#
        ),
        "{asked}"
    );
    // A no runs nothing.
    let declined = agent.call(
        "server_call",
        args,
        &format!(
            r#", "requestState": "{}", "inputResponses": {{"confirm": {{"action": "decline"}}}}"#,
            state_of(&asked)
        ),
    );
    assert!(declined.contains("the person did not say yes (they declined): nothing ran"), "{declined}");
    // A yes runs it, once.
    let asked = agent.call("server_call", args, "");
    let yes = format!(
        r#", "requestState": "{}", "inputResponses": {{"confirm": {{"action": "accept", "content": {{"confirm": true}}}}}}"#,
        state_of(&asked)
    );
    let ran = agent.call("server_call", args, &yes);
    assert!(ran.contains(r#""structuredContent":{"ran":true}"#), "{ran}");
    let again = agent.call("server_call", args, &yes);
    assert!(again.contains("this yes was given once and has run"), "{again}");
    // A yes given for one call does not run another.
    let other = agent.call("server_call", r#"{"path": ".", "effect": "write", "args": ["2", "second"]}"#, &yes);
    assert!(other.contains("requestState is not one this server gave for this call"), "{other}");
    // What it changed is read back from the running server.
    let events = agent.call("server_events", r#"{"path": "."}"#, "");
    assert!(events.contains("write, called by the operator: notes"), "{events}");
    let why = agent.call("why", r#"{"path": ".", "name": "notes"}"#, "");
    assert!(why.contains("write"), "{why}");
    let windows = agent.call("server_status", r#"{"path": "."}"#, "");
    assert!(windows.contains("no window is open"), "{windows}");
    drop(agent);
    let _ = std::fs::remove_dir_all(&dir);
}

// An example of one screen built for this machine, in a folder without it: the server carries what it serves. With
// them, what the build said after its first line.
fn built(example: &str, what: &str) -> (std::path::PathBuf, std::path::PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("skelpy-build-{what}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let program = dir.join(example);
    std::fs::create_dir_all(&program).expect("a folder");
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(example);
    for entry in std::fs::read_dir(&from).expect("the example") {
        let path = entry.expect("a file").path();
        if path.is_file() {
            std::fs::copy(&path, program.join(path.file_name().expect("a name"))).expect("copied");
        }
    }
    let (ok, said, why) = skelpy_in(&dir, &["build", example, "--host"]);
    assert!(ok, "{why}");
    let (first, rest) = said.split_once('\n').expect("a line");
    assert!(first.starts_with(&format!("built {example}-")) && first.ends_with(" (1 screen)"), "{said}");
    let targets = std::fs::read_to_string(dir.join("dist/targets.json")).expect("the targets");
    assert!(targets.contains("\"ok\": true"), "{targets}");
    let built = std::fs::read_dir(dir.join("dist"))
        .expect("dist")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(&format!("{example}-"))))
        .expect("the server");
    std::fs::remove_dir_all(&program).expect("removed");
    (dir, built, rest.to_string())
}

#[test]
fn build_writes_each_screen_it_compiles_as_a_module_beside_what_the_modules_are_drawn_with() {
    // The screen of the sign-up is compiled whole: a module that draws it, and one module more, which imports
    // nothing, of what a compiled screen is drawn with.
    let (dir, server, rest) = built("signup", "compiled");
    assert_eq!(rest, "", "and the build says nothing more of it");
    // The server it built serves the page of those modules, which downloads no engine.
    let (mut server, port, _) = started(&server, &dir.join("data"));
    let page = answered(port, "/");
    let _ = server.kill();
    let _ = server.wait();
    assert!(page.contains("<script type=\"module\" src=\"/front.") && !page.contains("runtime."), "{page}");
    let screen = std::fs::read_to_string(dir.join("dist/screens/Page.js")).expect("the screen as a module");
    assert!(screen.contains("from\"../front.js\"") && screen.contains("export let draw="), "{screen}");
    let common = std::fs::read_to_string(dir.join("dist/front.js")).expect("what the module is drawn with");
    assert!(!common.contains("import") && common.contains("open"), "{common}");
    assert!(dir.join("dist/screens/Page.bin").exists(), "the screen as the window of today reads it");
    let _ = std::fs::remove_dir_all(&dir);
    // The screen of the notes opens a dialog, which the compiler does not take yet: it is the window's of today,
    // no module is written for it, and the build says which screen it is, where, and what it holds.
    let (dir, _, rest) = built("notes", "left");
    let told = [
        "line 11, the window of the rows of a flow (`s-scroll`), which is not compiled yet",
        "line 17, a `<dialog>`, which is not compiled yet",
        "line 17, what is done on cancel, which is not compiled yet",
    ];
    assert_eq!(rest, told.map(|what| format!("Page is drawn by the engine: {what}\n")).concat());
    assert!(dir.join("dist/screens/Page.bin").exists(), "the screen as the window of today reads it");
    assert!(!dir.join("dist/screens/Page.js").exists() && !dir.join("dist/front.js").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_says_what_a_screen_asks_the_engine_and_writes_the_engine_beside_it() {
    let dir = std::env::temp_dir().join(format!("skelpy-build-asks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let home = |name: &str| {
        let setup = format!("<skelpy setup screen>\n  import tally {{ {name} }}\n</skelpy>\n\n");
        let view = format!("{setup}<template>\n  <main>\n    <p>now {{{name}}}</p>\n  </main>\n</template>\n");
        std::fs::write(dir.join("Home.skyview"), view).expect("the view");
    };
    std::fs::write(dir.join("sky.json"), r#"{ "name": "tally", "version": "0.1.0", "main": "tally.sky" }"#)
        .expect("written");
    std::fs::write(dir.join("tally.sky"), "export shared count = 3\nexport shared rate = 0.22\n").expect("written");
    home("rate");
    let (ok, said, why) = skelpy_in(&dir, &["build", ".", "--host"]);
    assert!(ok, "{why}");
    let rest = said.split_once('\n').expect("a line").1;
    assert_eq!(rest, "Home asks the engine: line 7, a hole of the kind `Decimal`\n");
    let built = |name: &str| dir.join("dist").join(name).exists();
    assert!(built("screens/Home.js") && built("screens/Home.e.js") && built("engine.js") && built("engine.wasm"));
    // One that asks it nothing has none beside it: what an earlier build wrote and this one does not is taken away, a
    // screen that is gone too, and a file no build writes stays.
    home("count");
    for (path, kept) in [
        ("screens/Gone.js", false),
        ("runtime.0123456789ab.js", false),
        ("screens/notes.txt", true),
        ("engine.md", true),
    ] {
        std::fs::write(dir.join("dist").join(path), if kept { "kept" } else { "gone" }).expect("written");
    }
    let (ok, said, why) = skelpy_in(&dir, &["build", ".", "--host"]);
    assert!(ok && said.lines().count() == 1, "{said}{why}");
    assert!(built("screens/Home.js") && !built("screens/Home.e.js") && !built("engine.js") && !built("engine.wasm"));
    assert!(!built("screens/Gone.js") && !built("runtime.0123456789ab.js"));
    assert!(built("screens/notes.txt") && built("engine.md"));
    let _ = std::fs::remove_dir_all(&dir);
}

// A built server started on the log of a folder, on a port of its own, and the line it says first.
fn started(built: &std::path::Path, data: &std::path::Path) -> (std::process::Child, u16, String) {
    use std::io::BufRead as _;
    let mut server = Command::new(built)
        .args(["--port", "0", "--host", "127.0.0.1", "--data"])
        .arg(data)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the server starts");
    let mut line = String::new();
    std::io::BufReader::new(server.stdout.take().expect("its output")).read_line(&mut line).expect("where it is");
    let port = line
        .rsplit(':')
        .next()
        .and_then(|rest| rest.trim().split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|port| port.parse().ok())
        .expect("a port");
    (server, port, line)
}

// What a server on this machine answers to a GET, its head and its body.
fn answered(port: u16, path: &str) -> String {
    use std::io::{Read as _, Write as _};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connected");
    write!(stream, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").expect("asked");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("answered");
    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn a_built_server_serves_the_program_it_carries_and_nothing_beside_it() {
    let (dir, built, _) = built("notes", "serve");
    let out = Command::new(&built).arg("--version").output().expect("it runs");
    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("notes 0.1.0 on skelpy {}\n", env!("CARGO_PKG_VERSION")));
    let data = dir.join("data");
    let (mut server, port, line) = started(&built, &data);
    let answer = answered(port, skelpy_server::page::RUNTIME);
    let _ = server.kill();
    let _ = server.wait();
    assert!(line.starts_with("notes 0.1.0 on http://"), "{line}");
    assert!(answer.starts_with("HTTP/1.1 200"), "{}", &answer[..answer.len().min(200)]);
    assert!(
        answer.to_ascii_lowercase().contains("content-type: text/javascript"),
        "{}",
        &answer[..answer.len().min(400)]
    );
    assert!(data.join("notes.sky.log").exists(), "the log is in the folder of its data");
    let _ = std::fs::remove_dir_all(&dir);
}

// The operator's commands of a built server, of its own log, with no source and no skelpy on the machine.
#[test]
fn a_built_server_has_the_commands_of_its_operator() {
    let (dir, built, _) = built("notes", "operate");
    let bin = built.to_string_lossy().into_owned();
    let run = |words: &[&str]| {
        let out = Command::new(&built).args(words).current_dir(&dir).output().expect("it runs");
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    let of_data = |words: &[&str]| run(&[words, &["--data", "data"]].concat());
    let done = |words: &[&str]| {
        let (code, said, why) = of_data(words);
        assert_eq!(code, Some(0), "{words:?}: {why}");
        said
    };
    let help = run(&["--help"]).1;
    for name in
        ["check", "call <effect>", "copy <dest>", "forget <id-hex | lost-keys>", "person <id-hex>", "status", "why"]
    {
        assert!(help.lines().any(|line| line.trim_start().starts_with(name)), "{name} in {help}");
    }
    let (code, _, why) = run(&["cal", "write"]);
    assert_eq!(code, Some(2));
    assert_eq!(why, format!("skelpy: cal is not a command. Did you mean call? {bin} --help lists them\n"));
    let (code, _, why) = of_data(&["why", "notes"]);
    let none = "is not there: the program has no events yet, or --data <folder>, or SKELPY_DATA, says where it is\n";
    assert!(code == Some(1) && why.ends_with(none), "{why}");
    assert_eq!(done(&["call", "write", "1", "first"]), "ok\n");
    assert!(done(&["copy", "kept"]).ends_with(" bytes, 1 event, to kept\n"));
    // While it serves, its commands ask it.
    let (mut server, ..) = started(&built, &dir.join("data"));
    assert_eq!(done(&["call", "write", "2", "second"]), "ok\n");
    let why = done(&["why", "notes"]);
    let status = done(&["status"]);
    let _ = server.kill();
    let _ = server.wait();
    assert!(status.starts_with("notes 0.1.0 runs since "), "{status}");
    assert!(
        status.contains("\n2 events, the last at ") && status.contains("\nno window is open\nnothing waits to run\n")
    );
    let rest = done(&["status"]);
    assert!(rest.starts_with("no server runs on ") && rest.contains("\n2 events, the last at "), "{rest}");
    assert_eq!(why.lines().filter(|line| line.contains("write")).count(), 2, "{why}");
    assert!(done(&["check"]).contains("(2 events)"));
    let said = done(&["restore", "kept"]);
    assert!(said.starts_with("restored 1 event\n"), "{said}");
    assert!(said.contains(&format!("{bin} restore ")) && said.ends_with(" --data data puts it back\n"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_command_whose_reader_has_gone_ends_without_a_word() {
    use std::process::Stdio;
    let dir = std::env::temp_dir().join(format!("skelpy-pipe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let text = "shared n = 0\n\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\n";
    std::fs::write(dir.join("app.sky"), text).expect("a program");
    let anna = "7def50ab7b8fae62bd4447d063fbf555";
    // The first call of a log says that it is new.
    assert!(skelpy_in(&dir, &["call", "app.sky", "bump"]).0);
    let commands: [&[&str]; 4] =
        [&["--help"], &["map", "app.sky"], &["call", "app.sky", "bump"], &["person", "app.sky", anna]];
    for args in commands {
        let mut child = Command::new(env!("CARGO_BIN_EXE_skelpy"))
            .args(args)
            .current_dir(&dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the command runs");
        // The reader goes before the command says anything.
        drop(child.stdout.take());
        let out = child.wait_with_output().expect("it ends");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{args:?}");
        if cfg!(unix) {
            assert_eq!(out.status.code(), Some(141), "{args:?}");
        }
    }
    // What it did is done.
    let (ok, said, why) = skelpy_in(&dir, &["call", "app.sky", "bump"]);
    assert!(ok, "{said}{why}");
    let (_, history, _) = skelpy_in(&dir, &["why", "app.sky", "n"]);
    assert_eq!(history.lines().count(), 3, "{history}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_a_command_writes_again_keeps_its_byte_order_mark_and_its_line_endings() {
    let dir = std::env::temp_dir().join(format!("skelpy-form-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let app =
        "import prices\n\nshared last: Int = 0\n\neffect set(n: Int) {\n  allow anyone\n  last <- prices.full(n)\n}\n";
    let with = |text: &str| format!("\u{feff}{}", text.replace('\n', "\r\n"));
    std::fs::write(dir.join("app.sky"), with(app)).expect("a program");
    std::fs::write(dir.join("prices.sky"), "export pure full(n: Int) -> Int { n + 1 }\n").expect("a module");
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).expect("a file");
    let (ok, said, why) = skelpy_in(&dir, &["move", "app.sky", "prices.full", "costs"]);
    assert!(ok, "{said}{why}");
    assert_eq!(read("app.sky"), with(&app.replace("prices", "costs")));
    // A new file has the line endings of the program's.
    assert_eq!(read("costs.sky"), "export pure full(n: Int) -> Int { n + 1 }\r\n");
    std::fs::write(dir.join("app.sky"), with(&app.replace("prices", "costs").replace("costs.full", "costs.ful")))
        .expect("a program");
    let (ok, said, why) = skelpy_in(&dir, &["check", "app.sky", "--fix"]);
    assert!(ok, "{said}{why}");
    assert_eq!(read("app.sky"), with(&app.replace("prices", "costs")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
#[test]
fn a_call_the_disk_refused_says_so_and_so_does_a_forget() {
    let dir = std::env::temp_dir().join(format!("skelpy-full-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let text = "shared last = \"\"\n\neffect say(note: Text) {\n  allow anyone\n  last <- note\n}\n";
    std::fs::write(dir.join("app.sky"), text).expect("a program");
    assert!(skelpy_in(&dir, &["call", "app.sky", "say", "first"]).0);
    // A disk that takes no file past 8 KiB: the note does not fit, and then the forget does not either.
    let limited = |blocks: u32, args: &str| {
        let line = format!("trap '' XFSZ; ulimit -f {blocks}; exec {} {args}", env!("CARGO_BIN_EXE_skelpy"));
        let out = Command::new("bash").args(["-c", &line]).current_dir(&dir).output().expect("it runs");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let note = "x".repeat(1700);
    assert_eq!(limited(8, &format!("call app.sky say {note}")), (Some(0), "ok\n".into()));
    assert_eq!(limited(8, &format!("call app.sky say {note}y")), (Some(1), String::new()));
    let anna = "7def50ab7b8fae62bd4447d063fbf555";
    assert_eq!(limited(3, &format!("forget app.sky {anna}")), (Some(1), String::new()));
    // The log is whole, and goes on once there is room.
    let (ok, said, why) = skelpy_in(&dir, &["check", "app.sky", "--log", "app.sky.log"]);
    assert!(ok, "{said}{why}");
    assert!(skelpy_in(&dir, &["call", "app.sky", "say", "second"]).0);
    let (_, history, _) = skelpy_in(&dir, &["why", "app.sky", "last"]);
    assert_eq!(history.lines().count(), 3, "{history}");
    let _ = std::fs::remove_dir_all(&dir);
}

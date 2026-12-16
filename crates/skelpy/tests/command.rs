//! The command as a person runs it.

use std::process::Command;

fn skelpy(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_skelpy")).args(args).output().expect("the command runs")
}

#[test]
fn says_its_version() {
    let out = skelpy(&["--version"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("skelpy {} (source)\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn says_its_usage_when_called_wrong() {
    let out = skelpy(&["check"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .starts_with("skelpy: skelpy check takes <file.sky | folder>\n\nusage: skelpy check")
    );
}

#[test]
fn says_what_it_cannot_do_yet() {
    let out = skelpy(&["build", "app.sky"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("build is not in the build in Rust yet"));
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
    let dir = std::env::temp_dir().join(format!("skelpy-restore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases/flows/logs/sqlite");
    for name in ["app.sky", "app.sky.log", "app.sky.log.keys"] {
        std::fs::copy(from.join(name), dir.join(name)).expect("copied");
    }
    // The backup, as the first build wrote it, before this build takes the log over.
    std::fs::copy(dir.join("app.sky.log"), dir.join("backup.log")).expect("copied");
    let anna = "7def50ab7b8fae62bd4447d063fbf555";
    let (_, before, _) = skelpy_in(&dir, &["person", anna, "app.sky"]);
    let (ok, said, why) = skelpy_in(&dir, &["call", "bump", "app.sky"]);
    assert!(ok, "{said}{why}");
    assert!(dir.join("app.sky.log").is_dir(), "the log is a store now");
    let (ok, said, why) = skelpy_in(&dir, &["restore", "backup.log", "app.sky"]);
    assert!(ok, "{why}");
    assert_eq!(said, "restored 6 events\n");
    // The call made since is gone, and anna's values open with her key, which stayed the log's.
    let (_, after, _) = skelpy_in(&dir, &["person", anna, "app.sky"]);
    assert_eq!(after, before);
    assert!(after.contains("anna's note"), "{after}");
    let (ok, said, _) = skelpy_in(&dir, &["call", "bump", "app.sky"]);
    assert!(ok && said == "ok\n");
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
    use std::io::{BufRead as _, BufReader, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let away = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = away.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().expect("a stream"));
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split(' ').nth(1).unwrap_or("/").to_string();
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).map_or(true, |read| read == 0) || header == "\r\n" {
                    break;
                }
            }
            let (status, location, body) = if let Some(rest) = path.strip_prefix("/away") {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                ("302 Found", Some(format!("http://example.com/away{rest}")), String::new())
            } else if let Some(rest) = path.strip_prefix("/here") {
                ("302 Found", Some(format!("/shop{rest}")), String::new())
            } else if path == "/shop/sky.json" {
                ("200 OK", None, r#"{"name":"shop","version":"1.0.0"}"#.to_string())
            } else if path == "/shop/lib.sky" {
                ("200 OK", None, "export pure hello() -> Text {\n  \"one\"\n}\n".to_string())
            } else {
                ("404 Not Found", None, "no".to_string())
            };
            let location = location.map(|to| format!("Location: {to}\r\n")).unwrap_or_default();
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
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

//! What the documents say of the repository holds: each link and each path they name is there, each command and flag
//! of skelpy is in the reference, each project is listed, each folder of programs, each bench, and the checks in a
//! browser run in CI, each design says where it stands as the roadmap does, and the changelog's last release is the
//! version. A document that has fallen behind the code fails here, so it is written again with the change that made
//! it wrong, and not found wrong later.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|err| panic!("{path}: {err}"))
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a pattern")
}

// What a build, an install, or a run writes, and git ignores, is not of the repository.
const WRITTEN: [&str; 9] = ["node_modules", ".git", "dist", "release", "packages", "work", "target", "_build", "deps"];

// Every Markdown file the repository holds, as git would list it, by its path from the root with `/`.
fn documents() -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("a folder").flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if WRITTEN.contains(&name.as_str()) || name == "SKELPY.md" {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "md") {
                let relative = path.strip_prefix(root()).expect("in the repository");
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(&root(), &mut out);
    out.sort();
    out
}

// The text a document says, without its blocks of code, which show programs and not the repository.
fn prose(text: &str) -> String {
    static BLOCK: LazyLock<Regex> = LazyLock::new(|| re(r"(?ms)^```.*?^```$"));
    BLOCK.replace_all(text, "").to_string()
}

// And without its code in a line, which may show a link as a program writes one.
fn words(text: &str) -> String {
    static INLINE: LazyLock<Regex> = LazyLock::new(|| re(r"`[^`\n]*`"));
    INLINE.replace_all(&prose(text), "").to_string()
}

// The anchor GitHub gives a heading: lower case, its punctuation gone, its spaces dashes.
fn anchor_of(heading: &str) -> String {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| re(r"[`*_]"));
    static OTHER: LazyLock<Regex> = LazyLock::new(|| re(r"[^\p{L}\p{N} -]"));
    let lower = heading.trim().to_lowercase();
    OTHER.replace_all(&MARKS.replace_all(&lower, ""), "").replace(' ', "-")
}

fn anchors_of(text: &str) -> BTreeSet<String> {
    static HEADING: LazyLock<Regex> = LazyLock::new(|| re(r"(?m)^#{1,6} (.+)$"));
    HEADING.captures_iter(&prose(text)).map(|heading| anchor_of(&heading[1])).collect()
}

// A path joined to a folder, `..` and `.` taken away, with `/`.
fn joined(dir: &str, path: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

// A path of a link as written, `%20` read as a space.
fn decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let Some(byte) = path.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[test]
fn every_document_is_found() {
    let all = documents();
    assert!(all.contains(&"README.md".to_string()) && all.contains(&"docs/reference.md".to_string()), "{all:?}");
}

#[test]
fn every_link_to_a_file_of_the_repository_and_to_a_heading_in_one_is_there() {
    let link = re(r"\]\(([^)\s]+)\)");
    let scheme = re(r"^[A-Za-z]+:");
    let mut broken = Vec::new();
    for document in documents() {
        let dir = document.rsplit_once('/').map_or("", |(dir, _)| dir);
        for found in link.captures_iter(&words(&read(&document))) {
            let target = &found[1];
            if scheme.is_match(target) {
                continue;
            }
            let (file, anchor) = target.split_once('#').map_or((target, None), |(file, anchor)| (file, Some(anchor)));
            let path = if file.is_empty() { document.clone() } else { joined(dir, &decoded(file)) };
            if !root().join(&path).exists() {
                broken.push(format!("{document}: {target}"));
                continue;
            }
            if let Some(anchor) = anchor
                && Path::new(&path).extension().is_some_and(|ext| ext == "md")
                && !anchors_of(&read(&path)).contains(anchor)
            {
                broken.push(format!("{document}: {target} (no such heading)"));
            }
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

#[test]
fn every_path_of_the_repository_a_document_names_in_code_is_there() {
    let named = re(r"`((?:crates|conformance|scripts|projects|examples|docs|measure|\.github)/[^`\s]*)`");
    let line = re(r":\d+$");
    let pattern = re(r"[*<>{}$]");
    let mut missing = Vec::new();
    // The changelog is history: a path it names was there when it was written.
    for document in documents().into_iter().filter(|document| document != "CHANGELOG.md") {
        for found in named.captures_iter(&prose(&read(&document))) {
            // A pattern, a placeholder, or a line of a file names no one file.
            let path = line.replace(&found[1], "").trim_end_matches(['.', ',', ';', ':']).to_string();
            // What a run writes and git ignores is not in a checkout.
            if pattern.is_match(&path) || path.starts_with("measure/work") {
                continue;
            }
            if !root().join(&path).exists() {
                missing.push(format!("{document}: {path}"));
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

// What the command says of itself, with `--help`.
fn help(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_skelpy")).args(args).output().expect("the command runs");
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn commands() -> Vec<String> {
    re(r"(?m)^ {2}([a-z]+) ").captures_iter(&help(&["--help"])).map(|found| found[1].to_string()).collect()
}

fn commands_block() -> String {
    let reference = read("docs/reference.md");
    re(r"(?s)## Commands\n\n```\n(.*?)```").captures(&reference).expect("the commands of the reference")[1].to_string()
}

#[test]
fn each_command_of_skelpy_has_its_line_in_the_reference_and_the_reference_no_other() {
    let mut commands = commands();
    assert!(commands.len() > 10, "{commands:?}");
    let mut listed: Vec<String> =
        re(r"(?m)^skelpy ([a-z]+)").captures_iter(&commands_block()).map(|found| found[1].to_string()).collect();
    listed.sort();
    commands.sort();
    assert_eq!(listed, commands);
}

#[test]
fn each_flag_of_each_command_is_in_its_line() {
    let block = commands_block();
    let flag = re(r"(?m)^ {2}(--[a-z-]+)");
    let mut missing = Vec::new();
    for name in commands() {
        let line = re(&format!(r"(?m)^skelpy {name}\b.*$")).find(&block).map_or("", |found| found.as_str()).to_string();
        for found in flag.captures_iter(&help(&[&name, "--help"])) {
            if !line.contains(&found[1]) {
                missing.push(format!("{name} {}", &found[1]));
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

// A zone keeps the rules of the version the binary holds, which the reference says and the table was written from.
#[test]
fn the_reference_says_the_version_of_the_time_zones() {
    let table = read("crates/skelpy-core/data/offsets.txt");
    let version = table.lines().next().and_then(|line| line.strip_prefix("# ")).expect("a version");
    let said = format!("the version {version} of the database");
    assert!(read("docs/reference.md").contains(&said), "docs/reference.md does not say {said:?}");
}

#[test]
fn each_project_has_a_readme_and_is_in_the_list_of_projects() {
    let list = read("projects/README.md");
    let mut wrong = Vec::new();
    for entry in std::fs::read_dir(root().join("projects")).expect("the projects").flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !entry.path().join("README.md").exists() {
            wrong.push(format!("{name} has no README"));
        }
        if !list.contains(&format!("[`{name}`]({name})")) {
            wrong.push(format!("{name} is not in projects/README.md"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn each_example_is_in_the_readme() {
    let readme = read("README.md");
    let missing: Vec<String> = std::fs::read_dir(root().join("examples"))
        .expect("the examples")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| !readme.contains(&format!("examples/{name}")))
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}

// Whether a folder holds a `.sky` file, at any depth.
fn sky_under(dir: &Path) -> bool {
    std::fs::read_dir(dir).expect("a folder").flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            entry.file_name() != "node_modules" && sky_under(&path)
        } else {
            path.extension().is_some_and(|ext| ext == "sky")
        }
    })
}

// The folders whose programs' tests run, as the release's tool lists them, which CI runs too.
fn programs() -> Vec<String> {
    let release = read("scripts/release/src/main.rs");
    let list =
        re(r"const PROGRAMS: \[&str; \d+\] = \[([^\]]*)\];").captures(&release).expect("the list of the release")[1]
            .to_string();
    re(r#""([^"]+)""#).captures_iter(&list).map(|found| found[1].to_string()).collect()
}

#[test]
fn the_tests_of_every_folder_of_programs_run_in_ci_and_in_the_release() {
    // A folder of the repository that holds a program is one whose tests run, or one that holds no program to test:
    // the cases of the conformance suite, many wrong on purpose, and the fixtures the scripts serve.
    let not_programs = ["conformance", "scripts"];
    let programs = programs();
    let holding: Vec<String> = std::fs::read_dir(root())
        .expect("the repository")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| !name.starts_with('.') && !WRITTEN.contains(&name.as_str()))
        .filter(|name| root().join(name).is_dir() && sky_under(&root().join(name)))
        .filter(|name| !programs.contains(name) && !not_programs.contains(&name.as_str()))
        .collect();
    assert!(holding.is_empty(), "folders of programs whose tests run nowhere: {holding:?}");
    let ci = read(".github/workflows/ci.yml");
    let each = format!("for folder in {}; do", programs.join(" "));
    assert_eq!(
        ci.matches(&each).count(),
        3,
        "CI runs the tests of {programs:?} plainly, simulated, and on three nodes"
    );
    assert!(read(".github/workflows/release.yml").contains("-p skelpy-release -- run"));
}

#[test]
fn each_bench_runs_in_ci() {
    let ci = read(".github/workflows/ci.yml");
    let bench = re(r#"(?m)^\[\[bench\]\]\nname = "([^"]+)""#);
    let mut found = 0;
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(root().join("crates")).expect("the crates").flatten() {
        let manifest = std::fs::read_to_string(entry.path().join("Cargo.toml")).unwrap_or_default();
        let name = entry.file_name().to_string_lossy().to_string();
        for named in bench.captures_iter(&manifest) {
            found += 1;
            let run = format!("cargo bench --locked -p {name} --bench {}", &named[1]);
            if !ci.contains(&run) {
                missing.push(run);
            }
        }
    }
    assert!(found >= 2, "{found} benches");
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn each_check_in_a_browser_runs_in_ci_in_each_engine() {
    // CI runs them all through the one script that finds them, in each engine of its matrix.
    let ci = read(".github/workflows/ci.yml");
    assert!(read("scripts/browsers.ts").contains("browserChecks(root)"));
    assert!(ci.contains("node scripts/browsers.ts"));
    assert!(ci.contains("engine: [chromium, firefox, webkit]"));
    // Two of them hold compiled code to the evaluator and the session of a compiled page to the client's, with a tool
    // of the workspace that is built before them.
    assert!(read("scripts/compiled.ts").contains("skelpy-compiled"));
    assert!(read("scripts/sessions.ts").contains("skelpy-compiled"));
    assert!(ci.contains("cargo build --locked --release -p skelpy -p skelpy-compiled"));
}

#[test]
fn each_design_says_where_it_stands_and_the_roadmap_links_it() {
    let roadmap = read("docs/roadmap.md");
    let status = re(r"(?m)^Status: (.+)$");
    let mut wrong = Vec::new();
    for entry in std::fs::read_dir(root().join("docs/design")).expect("the designs").flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let text = std::fs::read_to_string(entry.path()).expect("a design");
        // A design is built, built in part, or designed, and says it first.
        let said = status.captures(&text).map(|found| found[1].to_string()).unwrap_or_default();
        if !re(r"^(built in part|built|designed)\b").is_match(&said) {
            wrong.push(format!("{name} has no Status line that says built, built in part, or designed"));
        }
        if !roadmap.contains(&format!("design/{name}")) {
            wrong.push(format!("{name} is not linked from the roadmap"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_design_built_on_main_is_a_step_the_roadmap_says_is_built_and_a_step_it_says_is_designed_is_not_built() {
    let roadmap = read("docs/roadmap.md");
    let status = re(r"(?m)^Status: (.+)$");
    let linked = re(r"\(design/([a-z-]+\.md)\)");
    let built = re(r"\*\* (Built|Released)\b");
    let mut wrong = Vec::new();
    // A step is the paragraph that starts with its number in bold.
    for step in re(r"(?m)^\*\*\d+\.\d+ [^\n]*").find_iter(&roadmap).map(|found| found.as_str()) {
        let Some(design) = linked.captures(step).map(|found| found[1].to_string()) else { continue };
        let said = status
            .captures(&read(&format!("docs/design/{design}")))
            .map(|found| found[1].to_string())
            .unwrap_or_default();
        let step_built = built.is_match(step);
        if step_built != said.starts_with("built") {
            let says = if step_built { "built" } else { "not built" };
            wrong.push(format!(
                "{design}: the roadmap says {says}, the design \"{}\"",
                said.chars().take(60).collect::<String>()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn work_not_in_a_tag_is_under_unreleased_and_the_latest_release_is_the_version() {
    let changelog = read("CHANGELOG.md");
    assert!(changelog.contains("## [Unreleased]"));
    let released = re(r"(?m)^## \[(\d+\.\d+\.\d+)\]").captures(&changelog).map(|found| found[1].to_string());
    assert_eq!(released.as_deref(), Some(env!("CARGO_PKG_VERSION")));
}

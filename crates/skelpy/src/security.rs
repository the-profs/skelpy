//! `skelpy security`: the technical documentation that the EU's Cyber Resilience Act asks of a product with digital
//! elements (its Annex VII), as far as the program says it, and a software bill of materials in CycloneDX
//! (docs/design/security.md). It is worked out from what the compiler and the server already know, through `skelpy
//! map`, `surface`, `processing`, and `place`, so it holds no second copy of a rule; what only the manufacturer knows is
//! read from the manifest, and what is missing is said, never made up. It is evidence for the manufacturer, not a
//! declaration that the program conforms.

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_of};
use crate::map::{program_map, system_text, tenant_guarantees};
use crate::processing::processing_of;
use crate::surface::{surface_text, surfaces_of};
use skelpy_core::bounds::{AFTER_QUOTA, BYTE_QUOTA, CALL_QUOTA, MESSAGE_BYTES, STEPS, written_count};
use skelpy_core::check::place::{place_text, plan};
use skelpy_core::check::program::Program;
use skelpy_core::package::manifest::{Lock, check_lock, check_manifest};
use skelpy_core::syntax::ast::{self, ItemKind, Source};
use skelpy_core::syntax::show::show_written;
use skelpy_core::value::hex;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_runtime::world::serve::{ADDRESS_QUOTA, SOCKETS_PER_ADDRESS, SOCKETS_PER_PERSON};
use skelpy_runtime::world::{Failed, Ids, Simulated, World};
use skelpy_server::page::{ACCOUNT, ACCOUNT_BYTES, CLUSTER_BYTES, GATES, LIVE, OPERATOR, OPERATOR_BYTES};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The version of Rust the command was compiled with, the platform a program it serves runs on.
const RUST: &str = env!("SKELPY_RUSTC");

/// What the manifest names that only the manufacturer knows, and how the report says each when it is missing.
const ASKED: [(&str, &str); 5] = [
    ("manufacturer", "the manufacturer, its name and its address (security.manufacturer in sky.json)"),
    ("purpose", "the intended purpose of the program (security.purpose)"),
    ("contact", "where a vulnerability is reported (security.contact), Annex I, Part II, 6"),
    ("disclosure", "the policy for disclosing vulnerabilities (security.disclosure), Annex I, Part II, 5"),
    (
        "support",
        "the end of the support period, the last day security updates are given (security.support), Annex VII, 4",
    ),
];

/// The product: its name and version, the Skelpy and the platform it runs on, and what its manifest says of its security.
pub struct Product {
    pub name: String,
    pub version: String,
    pub skelpy: String,
    pub runtime: String,
    /// `security` of the manifest, as it is written.
    pub security: Vec<(String, Json)>,
}

impl Product {
    fn said(&self, name: &str) -> Option<String> {
        match self.security.iter().find(|(held, _)| held == name).map(|(_, value)| value) {
            Some(Json::Text(text)) if !text.is_empty() => Some(text.clone()),
            _ => None,
        }
    }

    fn standards(&self) -> Vec<String> {
        match self.security.iter().find(|(held, _)| held == "standards").map(|(_, value)| value) {
            Some(Json::List(items)) => items
                .iter()
                .filter_map(|item| if let Json::Text(text) = item { Some(text.clone()) } else { None })
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// A requirement of Annex I, Part I: what it asks, who answers for it, and how the program meets it.
pub struct Requirement {
    pub id: &'static str,
    pub asks: &'static str,
    pub who: &'static [&'static str],
    pub how: Vec<String>,
}

/// The evidence of the tests: those that failed, their names, the runs of the simulation, and the invariants.
pub struct Evidence {
    pub failures: Vec<Failed>,
    pub tests: Vec<String>,
    pub runs: u32,
    pub simulated: Vec<Simulated>,
    pub invariants: Vec<String>,
}

/// The report, in the order of Annex VII.
pub struct SecurityReport {
    pub product: Product,
    pub description: Vec<String>,
    pub design: Vec<String>,
    pub surface: Vec<String>,
    pub screens: Vec<String>,
    pub requirements: Vec<Requirement>,
    pub handling: Vec<String>,
    pub tests: Vec<String>,
    pub standards: Vec<String>,
    pub missing: Vec<String>,
}

// A size as it is set: in MiB or KiB when it is a whole number of them, in MB when it is one of those, in bytes else.
// The largest of the bounds the program says, or the default when it says none.
fn longest(said: impl Iterator<Item = i64>, default: i64) -> i64 {
    said.max().unwrap_or(default)
}

// The longest the program waits for a model or a service, as their secrets say.
fn outside_wait(prog: &Program, source: Source, default: i64) -> i64 {
    longest(prog.secrets().filter(|secret| secret.source == source).map(ast::Secret::wait_ms), default)
}

// A time in milliseconds as the report says it: in seconds when it is whole seconds.
fn seconds(ms: i64) -> String {
    if ms % 1000 == 0 { format!("{} s", ms / 1000) } else { format!("{ms} ms") }
}

fn bytes(n: usize) -> String {
    if n >= 1 << 20 && n.is_multiple_of(1 << 20) {
        return format!("{} MiB", n >> 20);
    }
    if n >= 1_000_000 && n.is_multiple_of(1_000_000) {
        return format!("{} MB", n / 1_000_000);
    }
    if n >= 1 << 10 && n.is_multiple_of(1 << 10) {
        return format!("{} KiB", n >> 10);
    }
    format!("{n} bytes")
}

fn count(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn texts(items: &[String]) -> Json {
    Json::List(items.iter().cloned().map(Json::Text).collect())
}

/// The report of a program.
#[must_use]
#[allow(clippy::too_many_lines, reason = "the requirements of Annex I, each said as the first build says it")]
pub fn security_report(prog: &Program, product: Product, evidence: Option<&Evidence>) -> SecurityReport {
    let map = program_map(prog);
    let processing = processing_of(prog);
    let writes_open: Vec<&str> = map
        .effects
        .iter()
        .filter(|effect| {
            effect.allow == "anyone"
                && (!effect.changes.is_empty()
                    || !effect.writes.is_empty()
                    || !effect.schedules.is_empty()
                    || effect.forgets)
        })
        .map(|effect| effect.name.as_str())
        .collect();
    let sends_personal: Vec<String> = processing
        .purposes
        .iter()
        .flat_map(|purpose| {
            purpose.sent_to.iter().map(|sent| {
                format!(
                    "{}, a {} at {}, by {}, for {}: it {}",
                    sent.system, sent.kind, sent.address, sent.by, purpose.purpose, sent.keeps
                )
            })
        })
        .collect();
    let widgets: Vec<&str> = prog
        .widgets
        .values()
        .filter_map(|at| {
            if let ItemKind::Widget(widget) = &prog.items[*at].kind { Some(widget.path.as_str()) } else { None }
        })
        .collect();
    let systems: Vec<String> =
        prog.secrets().map(|secret| format!("{}: {}", secret.name, system_text(prog, &secret.name))).collect();
    let personal: Vec<String> = map
        .records
        .iter()
        .flat_map(|record| record.personal.iter().map(move |field| format!("{}.{field}", record.name)))
        .collect();

    let mut surface = vec![
        format!(
            "`{LIVE}`: the socket of a window, from a page of the same origin only; a frame of at most {}; at most {SOCKETS_PER_ADDRESS} sockets from an address and {SOCKETS_PER_PERSON} of a person, and {ADDRESS_QUOTA} new people from an address an hour. What a window may send, and what it receives, is the section on the screens.",
            bytes(MESSAGE_BYTES)
        ),
        "The page of each screen, at its address, and what it loads: `/runtime.js`, `/app.css`, `/screens`, `/styles`, and `/assets`, the files the program imports, each at an address with the hash of its bytes, served with `nosniff` and a policy that runs nothing in them. A page and `/account` may not be drawn in another site's frame.".to_string(),
        format!(
            "`{ACCOUNT}`: a person links a device with a code made on another, lists their devices, and signs one out; from a page of the same origin only, at most {} a request, and a code works once, for five minutes.",
            bytes(ACCOUNT_BYTES)
        ),
        format!(
            "`{OPERATOR}`: what `skelpy call`, `forget`, and `copy` send to a running server, from this machine with the token of the log's lock, which only its user can read, or from another signed with an operator's key of `sky.operator.json`, at most {}.",
            bytes(OPERATOR_BYTES)
        ),
    ];
    for (_, gate) in prog.gates() {
        let calls: Vec<&str> = gate.calls.iter().map(|call| call.name.as_str()).collect();
        surface.push(format!(
            "`{GATES}/{}`: a gate, a door for another system, which calls {} as {} once for each key, kept for {}, signed with the secret {}, at most {}.",
            gate.name,
            calls.join(", "),
            gate.name,
            skelpy_core::value::time::write_duration(gate.keep_ms()),
            gate.secret,
            bytes(MESSAGE_BYTES)
        ));
    }
    surface.push(format!(
        "`/cluster/...`, on a node of a cluster only: what the other nodes send, each request signed with the key of the cluster, its time, and a word used once, at most {}.",
        bytes(CLUSTER_BYTES)
    ));
    if systems.is_empty() {
        surface.push("The program reaches no other system.".into());
    } else {
        surface.push("What the program reaches, each by an address the operator gives, and never with a secret sent to a window:".into());
        surface.extend(systems.iter().map(|line| format!("  - {line}")));
    }
    surface.extend(widgets.iter().map(|path| {
        format!("A widget, `{path}`, code that is not Skelpy's, runs in a sandboxed frame whose origin is no one's and which may load nothing and reach no address.")
    }));

    let mut access = vec![
        "Every effect has an `allow`, checked before it reads anything; a screen is opened only when its `allow` holds; a value reaches a window only through a view whose `allow` holds for the row. A call its `allow` refused is said in the server's log, the first of each effect in a minute with who called.".to_string(),
        if writes_open.is_empty() {
            "No effect open to anyone changes anything.".to_string()
        } else {
            format!(
                "Effects open to anyone that change something, which the manufacturer confirms are meant so: {}.",
                writes_open.join(", ")
            )
        },
    ];
    access.extend(tenant_guarantees(prog));
    let mut minimal = vec![if personal.is_empty() {
        "The program keeps no personal data.".to_string()
    } else {
        format!(
            "The program keeps personal data in {}; the record of processing (`skelpy processing`) says each purpose, who receives it, and how long it is kept.",
            personal.join(", ")
        )
    }];
    if !processing.unstated.is_empty() {
        let fields: Vec<&str> = processing.unstated.iter().map(|kept| kept.field.as_str()).collect();
        minimal.push(format!(
            "Personal fields kept for no stated purpose, which the manufacturer justifies or gives one: {}.",
            fields.join(", ")
        ));
    }
    if !sends_personal.is_empty() {
        minimal.push("A person's data sent to another system:".into());
        minimal.extend(sends_personal.iter().map(|line| format!("  - {line}")));
    }
    let requirements = vec![
        Requirement {
            id: "2(a)",
            asks: "no known exploitable vulnerability",
            who: &["the manufacturer"],
            how: vec!["The components are in the software bill of materials, each with its version and, for a package, the hash it is locked at, for the manufacturer to check against what is known.".into()],
        },
        Requirement {
            id: "2(b)",
            asks: "a secure configuration by default",
            who: &["Skelpy", "the operator"],
            how: vec![
                "`skelpy dev` answers this machine only; a built server answers every address, behind TLS or serving it with the certificate `SKELPY_TLS_CERT` and `SKELPY_TLS_KEY` name. A cookie is `HttpOnly` and `SameSite=Lax`, and `Secure` over https; a server reached over plain http by a name says so in its log.".into(),
                "Nothing is open that the program does not say: an effect has an `allow`, a screen an address the program declares, and a value a window receives a view that names it.".into(),
            ],
        },
        Requirement {
            id: "2(c)",
            asks: "vulnerabilities fixed by security updates",
            who: &["Skelpy", "the manufacturer"],
            how: vec!["A new version is checked against the log before it runs (`skelpy check --log`) and takes the place of the running one without the program going down (`--take-over`); the windows are brought to it where they are.".into()],
        },
        Requirement {
            id: "2(d)",
            asks: "protection from unauthorised access, and its attempts reported",
            who: &["Skelpy", "the program"],
            how: access,
        },
        Requirement {
            id: "2(e)",
            asks: "confidentiality of data stored, sent, and worked on",
            who: &["Skelpy", "the operator"],
            how: vec![
                "A window receives only what its screen reads, through views that name each field; a person's value reaches only those the program shows it to, for a purpose it states, and every other window receives it sealed.".into(),
                "In the log, each person's values are sealed with a key of that person, kept apart from the log, so a copy or a backup of the log does not hold them open. Over the network, TLS is served with the operator's certificate, or by what stands in front of the server.".into(),
            ],
        },
        Requirement {
            id: "2(f)",
            asks: "integrity of data, commands, and configuration, and corruption reported",
            who: &["Skelpy"],
            how: vec![
                "An effect commits whole or not at all; each argument is checked against its parameter's kind before anything reads it; a value only the server makes cannot come from outside.".into(),
                "Each frame of the log is summed with a salt the log holds: a frame a crash cut short is trimmed and said, and a damaged one makes the server refuse the log, untouched, and say where. A request between nodes, a gate's message, and an operator's call from another machine are signed.".into(),
            ],
        },
        Requirement { id: "2(g)", asks: "only the data the purpose needs", who: &["Skelpy", "the program"], how: minimal },
        Requirement {
            id: "2(h)",
            asks: "essential functions available, also under a denial of service",
            who: &["Skelpy", "the operator"],
            how: vec![
                format!(
                    "A caller is held to {CALL_QUOTA} calls and {} of arguments an hour, and {AFTER_QUOTA} jobs waiting; every route reads at most what it takes before it knows who sent it; a call that waits for the queue waits {} at most, computes for {} steps at most, and writes at most {}, as the program's effects say; what a window reads is computed within {} steps.",
                    bytes(usize::try_from(BYTE_QUOTA).unwrap_or(usize::MAX)),
                    seconds(longest(prog.effects().map(ast::Effect::wait_ms), skelpy_core::bounds::WAIT_MS)),
                    written_count(longest(prog.effects().map(ast::Effect::steps), STEPS)),
                    bytes(usize::try_from(longest(prog.effects().map(ast::Effect::commit_bytes), skelpy_core::bounds::COMMIT_BYTES)).unwrap_or(usize::MAX)),
                    written_count(STEPS)
                ),
                "A server that stops opens its log again where it was, and a commit answered was on the disk. Many machines in front of it, and a node that stands in for a dead one, are the operator's.".into(),
            ],
        },
        Requirement {
            id: "2(i)",
            asks: "no undue harm to the availability of other devices and networks",
            who: &["Skelpy"],
            how: vec![format!(
                "A model is given {} to answer and a service {}, as the program's secrets say; a message that is not delivered is sent again, each time later; a write a database did not take waits, and is sent once it may be.",
                seconds(outside_wait(prog, Source::Model, skelpy_core::bounds::MODEL_WAIT_MS)),
                seconds(outside_wait(prog, Source::Http, skelpy_core::bounds::SERVICE_WAIT_MS))
            )],
        },
        Requirement {
            id: "2(j)",
            asks: "a limited attack surface",
            who: &["Skelpy", "the program"],
            how: vec!["The routes and the systems of the attack surface above are all the server answers and reaches.".into()],
        },
        Requirement {
            id: "2(k)",
            asks: "the impact of an incident reduced",
            who: &["Skelpy"],
            how: vec!["A call that fails or is refused appends nothing; code that is not Skelpy's runs in a sandbox that reaches nothing; a page may not be framed; a file the program serves runs nothing.".into()],
        },
        Requirement {
            id: "2(l)",
            asks: "relevant activity recorded and monitored",
            who: &["Skelpy", "the operator"],
            how: vec!["Every change is an event of the log, with who called, what, and when, which `skelpy why` reads back; a refused call, a damaged log, and a system that does not answer are said in the server's log, which the operator keeps and watches.".into()],
        },
        Requirement {
            id: "2(m)",
            asks: "data deleted for good, and moved, by its user",
            who: &["Skelpy", "the program"],
            how: vec!["`skelpy person` exports what the program holds of a person as JSON; `forget`, in the program or by `skelpy forget`, deletes their key and clears their values, also in the other systems that keep them, and `forgotten` says when it is done everywhere; a value kept for a time is cleared after it.".into()],
        },
    ];

    let mut missing: Vec<String> =
        ASKED.iter().filter(|(key, _)| product.said(key).is_none()).map(|(_, said)| (*said).to_string()).collect();
    if let Some(evidence) = evidence.filter(|evidence| !evidence.failures.is_empty()) {
        missing.push(format!("tests that pass: {} failed", evidence.failures.len()));
    }
    let screens_count = prog.screens.len();
    let description = vec![
        format!(
            "{}, version {}, a program written in Skelpy {}, served by a server Skelpy builds for it, compiled with Rust {}.",
            product.name, product.version, product.skelpy, product.runtime
        ),
        product.said("purpose").map_or_else(
            || "Its purpose is not said (security.purpose).".to_string(),
            |purpose| format!("Its purpose: {purpose}"),
        ),
        product.said("manufacturer").map_or_else(
            || "Its manufacturer is not said (security.manufacturer).".to_string(),
            |maker| format!("Made by {maker}."),
        ),
        format!(
            "It has {}, {}, and {} of state kept in its log.",
            count(screens_count, "screen"),
            count(map.effects.len(), "effect"),
            count(map.state.len(), "piece")
        ),
    ];
    let mut design = vec!["The program runs as one server with one log, in which each change is an event committed whole; on many nodes, each with its own log, the domains of its state are placed as follows, by the program and the list of nodes alone:".to_string()];
    design.extend(place_text(prog, &plan(prog), None).split('\n').map(|line| format!("  {line}")));
    design.push("What each effect may do and who may call it is `skelpy map`; what each window receives and why is the section on the screens below. Where each field of a record goes, as the compiler holds it:".into());
    design.extend(map.guarantees.iter().map(|line| format!("  - {}", line.text)));
    let handling = vec![
        "The software bill of materials is `sbom.cdx.json`, in CycloneDX: the program, Skelpy, the runtime, each package at the hash it is locked at, each widget's file, and the systems the program reaches.".to_string(),
        "A fix reaches the users as a new version of the program that takes the place of the running one, checked against the log first, without the program going down; the windows are brought to it.".into(),
        product.said("contact").map_or_else(
            || "Where a vulnerability is reported is not said (security.contact).".to_string(),
            |contact| format!("A vulnerability is reported to {contact}."),
        ),
        product.said("disclosure").map_or_else(
            || "The policy for disclosing vulnerabilities is not said (security.disclosure).".to_string(),
            |policy| format!("The policy for disclosing vulnerabilities: {policy}."),
        ),
        product.said("support").map_or_else(
            || "The end of the support period is not said (security.support).".to_string(),
            |support| format!("Security updates are given until {support}."),
        ),
    ];
    let tests = match evidence {
        None => vec!["The tests were not run for this report.".to_string()],
        Some(evidence) => {
            let failed = if evidence.failures.is_empty() {
                ", all passed".to_string()
            } else {
                format!(": {} failed", evidence.failures.len())
            };
            let mut out = vec![format!("{}, run once{failed}.", count(evidence.tests.len(), "test"))];
            out.extend(evidence.failures.iter().map(|one| format!("  - {}: {}", one.test, one.stopped.why)));
            out.push(format!(
                "Each run {} times under `skelpy test --simulate`, with messages delayed, repeated, and reordered, the clock moving, and the server stopping between commits, the invariants checked after each step:",
                evidence.runs
            ));
            out.extend(evidence.simulated.iter().map(|one| match &one.broken {
                Some(broken) => format!(
                    "  - {}: broken at seed {} after {} runs: {}",
                    one.test, broken.seed, one.runs, broken.stopped.why
                ),
                None => format!("  - {}: held in {} runs", one.test, one.runs),
            }));
            if evidence.invariants.is_empty() {
                out.push("The program states no invariant.".into());
            } else {
                out.push("The invariants:".into());
                out.extend(evidence.invariants.iter().map(|line| format!("  - {line}")));
            }
            out
        }
    };
    let surfaces = surfaces_of(prog, None).unwrap_or_default();
    SecurityReport {
        standards: product.standards(),
        product,
        description,
        design,
        surface,
        screens: surfaces.iter().map(surface_text).collect(),
        requirements,
        handling,
        tests,
        missing,
    }
}

impl SecurityReport {
    /// The report as JSON, by its parts.
    fn fields(&self) -> Vec<(String, Json)> {
        let product = Json::Object(vec![
            ("name".into(), Json::Text(self.product.name.clone())),
            ("version".into(), Json::Text(self.product.version.clone())),
            ("skelpy".into(), Json::Text(self.product.skelpy.clone())),
            ("runtime".into(), Json::Text(self.product.runtime.clone())),
            ("security".into(), Json::Object(self.product.security.clone())),
        ]);
        let requirements = self
            .requirements
            .iter()
            .map(|requirement| {
                Json::Object(vec![
                    ("id".into(), Json::Text(requirement.id.into())),
                    ("asks".into(), Json::Text(requirement.asks.into())),
                    ("who".into(), Json::List(requirement.who.iter().map(|who| Json::Text((*who).into())).collect())),
                    ("how".into(), texts(&requirement.how)),
                ])
            })
            .collect();
        vec![
            ("product".into(), product),
            ("description".into(), texts(&self.description)),
            ("design".into(), texts(&self.design)),
            ("surface".into(), texts(&self.surface)),
            ("screens".into(), texts(&self.screens)),
            ("requirements".into(), Json::List(requirements)),
            ("handling".into(), texts(&self.handling)),
            ("tests".into(), texts(&self.tests)),
            ("standards".into(), texts(&self.standards)),
            ("missing".into(), texts(&self.missing)),
        ]
    }

    /// As JSON, with the bill of materials after it.
    #[must_use]
    pub fn json(&self, sbom: Json) -> Json {
        let mut fields = self.fields();
        fields.push(("sbom".into(), sbom));
        Json::Object(fields)
    }

    /// As JSON, without the bill of materials.
    #[must_use]
    pub fn report_json(&self) -> Json {
        Json::Object(self.fields())
    }

    /// The report as Markdown, in the order of Annex VII.
    #[must_use]
    pub fn text(&self) -> String {
        let lines = |items: &[String]| -> Vec<String> {
            items.iter().map(|line| if line.starts_with("  ") { line.clone() } else { format!("- {line}") }).collect()
        };
        let product = &self.product;
        let mut out = vec![
            format!("# Security of {} {}", product.name, product.version),
            String::new(),
            "Written by `skelpy security` from the program and its `sky.json`, as the technical documentation of the Cyber Resilience Act (Regulation (EU) 2024/2847, Annex VII) asks, as far as a program says it. It is evidence for the manufacturer, and not a declaration that the program conforms.".into(),
            String::new(),
            "## 1. The product".into(),
            String::new(),
        ];
        out.extend(lines(&self.description));
        out.extend([
            String::new(),
            "## 2. Design, development, and vulnerability handling".into(),
            String::new(),
            "### Architecture".into(),
            String::new(),
        ]);
        out.extend(lines(&self.design));
        out.extend([String::new(), "### Attack surface".into(), String::new()]);
        out.extend(lines(&self.surface));
        out.extend([String::new(), "### The screens: what each window receives, and may call".into(), String::new()]);
        for text in &self.screens {
            out.extend(["```".into(), text.clone(), "```".into(), String::new()]);
        }
        out.extend(["### Vulnerability handling".into(), String::new()]);
        out.extend(lines(&self.handling));
        out.extend([
            String::new(),
            "## 3. Cybersecurity risk assessment".into(),
            String::new(),
            "Each requirement of Annex I, Part I, with how this program meets it and who answers for it.".into(),
            String::new(),
        ]);
        for requirement in &self.requirements {
            out.extend([
                format!("### {}: {}", requirement.id, requirement.asks),
                String::new(),
                format!("Answered by {}.", requirement.who.join(", ")),
                String::new(),
            ]);
            out.extend(lines(&requirement.how));
            out.push(String::new());
        }
        out.extend(["## 4. Support period".into(), String::new()]);
        out.push(product.said("support").map_or_else(
            || "Not said (security.support in sky.json).".to_string(),
            |support| format!("Security updates are given until {support}."),
        ));
        out.extend([String::new(), "## 5. Standards and specifications".into(), String::new()]);
        if self.standards.is_empty() {
            out.push("None named; the solutions adopted are the ones this report describes.".into());
        } else {
            out.extend(lines(&self.standards));
        }
        out.extend([String::new(), "## 6. Tests".into(), String::new()]);
        out.extend(lines(&self.tests));
        out.extend([
            String::new(),
            "## 7. Declaration of conformity".into(),
            String::new(),
            "The manufacturer's, and not written here.".into(),
            String::new(),
            "## 8. Software bill of materials".into(),
            String::new(),
            "`sbom.cdx.json`, beside this file.".into(),
            String::new(),
            "## What the manufacturer has still to give".into(),
            String::new(),
        ]);
        if self.missing.is_empty() {
            out.push("Nothing the program asks for.".into());
        } else {
            out.extend(lines(&self.missing));
        }
        out.push(String::new());
        out.join("\n")
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

// The components of the bill of materials: Skelpy, the platform, each package at the hash it is locked at, and each
// widget's file.
fn components_of(
    prog: &Program,
    product: &Product,
    lock: Option<&Lock>,
    file_bytes: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Vec<Json> {
    let text = |value: &str| Json::Text(value.to_string());
    let mut components = vec![
        Json::Object(vec![
            ("type".into(), text("framework")),
            ("bom-ref".into(), text("skelpy")),
            ("name".into(), text("skelpy")),
            ("version".into(), text(&product.skelpy)),
            ("purl".into(), Json::Text(format!("pkg:github/the-profs/skelpy@v{}", product.skelpy))),
        ]),
        Json::Object(vec![
            ("type".into(), text("platform")),
            ("bom-ref".into(), text("rust")),
            ("name".into(), text("rust")),
            ("version".into(), text(&product.runtime)),
            ("purl".into(), Json::Text(format!("pkg:github/rust-lang/rust@{}", product.runtime))),
        ]),
    ];
    let mut packages: Vec<_> = lock.map(|lock| lock.packages.iter().collect()).unwrap_or_default();
    packages.sort_by(|(a, _), (b, _)| a.cmp(b));
    for (name, pinned) in packages {
        components.push(Json::Object(vec![
            ("type".into(), text("library")),
            ("bom-ref".into(), Json::Text(format!("package:{name}"))),
            ("name".into(), text(name)),
            ("version".into(), text(&pinned.version)),
            (
                "hashes".into(),
                Json::List(vec![Json::Object(vec![
                    ("alg".into(), text("SHA-256")),
                    ("content".into(), text(&pinned.hash)),
                ])]),
            ),
        ]));
    }
    for at in prog.widgets.values() {
        let ItemKind::Widget(widget) = &prog.items[*at].kind else { continue };
        let mut fields = vec![
            ("type".to_string(), text("file")),
            ("bom-ref".into(), Json::Text(format!("widget:{}", widget.path))),
            ("name".into(), text(&widget.path)),
        ];
        if let Some(bytes) = file_bytes(&widget.path) {
            fields.push((
                "hashes".into(),
                Json::List(vec![Json::Object(vec![
                    ("alg".into(), text("SHA-256")),
                    ("content".into(), Json::Text(sha256_hex(&bytes))),
                ])]),
            ));
        }
        components.push(Json::Object(fields));
    }
    components
}

/// The software bill of materials, CycloneDX 1.6 in JSON. Made from the program alone, so the same program makes the
/// same file: no time, and a serial number from what it holds.
#[must_use]
pub fn sbom_of(
    prog: &Program,
    product: &Product,
    lock: Option<&Lock>,
    file_bytes: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Json {
    let text = |value: &str| Json::Text(value.to_string());
    let components = components_of(prog, product, lock, file_bytes);
    let services: Vec<Json> = prog
        .secrets()
        .map(|secret| {
            Json::Object(vec![
                ("bom-ref".into(), Json::Text(format!("service:{}", secret.name))),
                ("name".into(), text(&secret.name)),
                ("description".into(), Json::Text(system_text(prog, &secret.name))),
            ])
        })
        .collect();
    let refs: Vec<Json> = components
        .iter()
        .filter_map(|one| match one {
            Json::Object(fields) => fields.iter().find(|(name, _)| name == "bom-ref").map(|(_, value)| value.clone()),
            _ => None,
        })
        .collect();
    let mut component = vec![
        ("type".to_string(), text("application")),
        ("bom-ref".into(), text("program")),
        ("name".into(), text(&product.name)),
        ("version".into(), text(&product.version)),
    ];
    if let Some(maker) = product.said("manufacturer") {
        component.push(("supplier".into(), Json::Object(vec![("name".into(), Json::Text(maker))])));
    }
    let mut body = vec![
        ("bomFormat".to_string(), text("CycloneDX")),
        ("specVersion".into(), text("1.6")),
        ("version".into(), Json::Int(1)),
        (
            "metadata".into(),
            Json::Object(vec![
                (
                    "tools".into(),
                    Json::Object(vec![(
                        "components".into(),
                        Json::List(vec![Json::Object(vec![
                            ("type".into(), text("application")),
                            ("name".into(), text("skelpy")),
                            ("version".into(), text(&product.skelpy)),
                        ])]),
                    )]),
                ),
                ("component".into(), Json::Object(component)),
            ]),
        ),
        ("components".into(), Json::List(components)),
    ];
    if !services.is_empty() {
        body.push(("services".into(), Json::List(services)));
    }
    body.push((
        "dependencies".into(),
        Json::List(vec![Json::Object(vec![("ref".into(), text("program")), ("dependsOn".into(), Json::List(refs))])]),
    ));
    let digest = sha256_hex(Json::Object(body.clone()).line().as_bytes());
    let variant = (u8::from_str_radix(&digest[16..18], 16).unwrap_or(0) & 0x3f) | 0x80;
    body.push((
        "serialNumber".into(),
        Json::Text(format!(
            "urn:uuid:{}-{}-5{}-{variant:x}{}-{}",
            &digest[..8],
            &digest[8..12],
            &digest[13..16],
            &digest[18..20],
            &digest[20..32]
        )),
    ));
    Json::Object(body)
}

/// The report and the bill of materials of a program, at the path of its entry: what its manifest and its lock say
/// beside it, and its tests run once and `runs` times under the simulation as the evidence; the tests the simulation
/// broke.
///
/// # Errors
/// A manifest or a lock that does not read.
pub fn program_report(
    file: &str,
    prog: &Arc<Program>,
    runs: u32,
) -> Result<(SecurityReport, Json, Vec<Simulated>), String> {
    let dir: PathBuf = std::path::absolute(file)
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let read_json = |name: &str| -> Result<Option<Json>, String> {
        match std::fs::read_to_string(dir.join(name)) {
            Ok(text) => parse_json(&text).map(Some).ok_or_else(|| format!("{name} is not JSON")),
            Err(_) => Ok(None),
        }
    };
    let manifest = read_json("sky.json")?.map(|json| check_manifest(&json, true)).transpose()?;
    let lock = read_json("sky.lock.json")?.map(|json| check_lock(&json)).transpose()?;
    let entry = Path::new(file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let security = manifest
        .as_ref()
        .and_then(|manifest| manifest.json.iter().find(|(name, _)| name == "security"))
        .and_then(|(_, value)| if let Json::Object(fields) = value { Some(fields.clone()) } else { None })
        .unwrap_or_default();
    let product = Product {
        name: manifest
            .as_ref()
            .map_or_else(|| entry.strip_suffix(".sky").unwrap_or(&entry).to_string(), |m| m.name.clone()),
        version: manifest.as_ref().map_or_else(|| "0.0.0".to_string(), |m| m.version.clone()),
        skelpy: skelpy_core::VERSION.to_string(),
        runtime: RUST.to_string(),
        security,
    };
    let simulated = World::simulate(prog, runs, 1);
    let tests: Vec<String> = prog
        .tests
        .iter()
        .filter_map(|at| if let ItemKind::Test(test) = &prog.items[*at].kind { Some(test.name.clone()) } else { None })
        .collect();
    let invariants = prog
        .invariants
        .iter()
        .filter_map(|at| {
            if let ItemKind::Invariant(rule) = &prog.items[*at].kind { Some(show_written(&rule.expr)) } else { None }
        })
        .collect();
    let evidence = Evidence {
        failures: World::run_tests(prog, Ids::Random),
        tests,
        runs,
        simulated: simulated.clone(),
        invariants,
    };
    let report = security_report(prog, product, Some(&evidence));
    let lock = lock.filter(|lock| lock.format == 2);
    let sbom = sbom_of(prog, &report.product, lock.as_ref(), &|path| std::fs::read(dir.join(path)).ok());
    let broken = simulated.into_iter().filter(|one| one.broken.is_some()).collect();
    Ok((report, sbom, broken))
}

/// Runs `skelpy security`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_of(&args.pos[0]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let prog = match compiled(&file, true) {
        Ok(prog) => Arc::new(prog),
        Err(end) => return end,
    };
    let runs = args.value("--runs").and_then(|runs| runs.parse().ok()).unwrap_or(1000);
    let (report, sbom, broken) = match program_report(&file, &prog, runs) {
        Ok(made) => made,
        Err(why) => return End::Failed(why),
    };
    let failing = !report.missing.is_empty() || !broken.is_empty();
    if args.has("--json") {
        println!("{}", report.json(sbom).pretty());
        return End::Code(0);
    }
    if args.has("--check") {
        for line in &report.missing {
            eprintln!("missing: {line}");
        }
        for one in &broken {
            if let Some(found) = &one.broken {
                eprintln!("broken: {}, seed {}: {}", one.test, found.seed, found.stopped.why);
            }
        }
        if !failing {
            println!("{file}: the security report has all it asks for");
        }
        return End::Code(u8::from(failing));
    }
    let out = match args.value("--out") {
        Some(out) => std::path::absolute(out).unwrap_or_else(|_| PathBuf::from(out)),
        None => std::path::absolute(&file)
            .ok()
            .and_then(|path| path.parent().map(|dir| dir.join("security")))
            .unwrap_or_else(|| PathBuf::from("security")),
    };
    if let Err(why) = std::fs::create_dir_all(&out) {
        return End::Failed(format!("{}: {why}", out.display()));
    }
    let (markdown, bill) = (out.join("security.md"), out.join("sbom.cdx.json"));
    if let Err(why) =
        std::fs::write(&markdown, report.text()).and_then(|()| std::fs::write(&bill, format!("{}\n", sbom.pretty())))
    {
        return End::Failed(format!("{}: {why}", out.display()));
    }
    println!("wrote {} and {}", markdown.display(), bill.display());
    let missing = report.missing.len();
    if missing > 0 {
        println!(
            "the manufacturer has still to give: {missing} thing{}, listed at the end",
            if missing == 1 { "" } else { "s" }
        );
    }
    End::Code(0)
}

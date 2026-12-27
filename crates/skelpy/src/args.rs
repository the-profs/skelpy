//! What each command takes: its arguments, its flags and the kind of each flag's value, and what it does, as
//! `skelpy --help` and `skelpy <command> --help` say it; and the reading of a command's words against it.

use skelpy_core::errors::suggest::nearest;
use skelpy_core::value::time::parse_duration;
use std::ffi::OsStr;
use std::path::Path;

/// A mistake in how a command is called. It says the usage and exits 2.
#[derive(Debug)]
pub struct Usage(pub String);

/// The kind of a flag's value: none, a text, an instant, a length of time, a port, an address, or a whole
/// number from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A flag that takes no value.
    Switch,
    /// A text.
    Text,
    /// An instant, `2026-12-05T10:00:00Z`.
    Instant,
    /// A port, from 0 to 65535.
    Port,
    /// A length of time, `2s`.
    Duration,
    /// An address, `https://example.com`.
    Url,
    /// A whole number from 1.
    Count,
}

/// A flag of a command.
#[derive(Clone, Copy, Debug)]
pub struct Flag {
    /// The flag, `--json`.
    pub name: &'static str,
    /// The kind of its value.
    pub kind: Kind,
    /// Its value, as the usage names it.
    pub value: Option<&'static str>,
    /// What it does.
    pub help: &'static str,
}

/// A command.
#[derive(Debug)]
pub struct Command<'a> {
    /// Its name.
    pub name: &'static str,
    /// Whether it is of a program, which comes before its arguments, and is the one of this folder when it is left out.
    pub program: bool,
    /// Its arguments after the program, as the usage names them.
    pub args: &'a str,
    /// The fewest arguments it takes.
    pub min: usize,
    /// The most.
    pub max: usize,
    /// What it does.
    pub help: &'static str,
    /// Its flags.
    pub flags: &'a [Flag],
}

impl Command<'_> {
    /// What is written after its name: the program, and its arguments.
    #[must_use]
    pub fn takes(&self) -> String {
        let words = [if self.program { PROGRAM } else { "" }, self.args];
        words.into_iter().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(" ")
    }

    // How it is written after the name of the program that has it: a built server is a command itself.
    fn written(&self, bin: &str) -> String {
        if self.name.is_empty() { bin.to_string() } else { format!("{bin} {}", self.name) }
    }
}

// How the usage of a command names the program it is of.
const PROGRAM: &str = "[file.sky | folder]";

// The flag of a command of the operator, whose program may be one that was built.
const DATA: Flag = Flag {
    name: "--data",
    kind: Kind::Text,
    value: Some("<folder>"),
    help: "the folder of a built server's data, where its log is; beside the program's file when not given",
};

/// The commands, in the order `skelpy --help` lists them.
pub const COMMANDS: &[Command<'static>] = &[
    Command {
        name: "dev",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "serve a program while it is written, on this machine",
        flags: &[
            Flag {
                name: "--port",
                kind: Kind::Port,
                value: Some("<port>"),
                help: "the port to listen on; PORT, or 4173",
            },
            Flag {
                name: "--host",
                kind: Kind::Text,
                value: Some("<address>"),
                help: "the address to listen on: 0.0.0.0 for every one; this machine only when not given",
            },
            Flag { name: "--slow", kind: Kind::Switch, value: None, help: "send as a slow network would" },
            Flag {
                name: "--at",
                kind: Kind::Instant,
                value: Some("<instant>"),
                help: "show the state as it was at that instant, read only",
            },
            Flag {
                name: "--take-over",
                kind: Kind::Switch,
                value: None,
                help: "take the place of the server that holds the log, once this version is checked against it",
            },
            Flag {
                name: "--fresh",
                kind: Kind::Switch,
                value: None,
                help: "start with an empty log, and keep the one that is there beside it",
            },
        ],
    },
    Command {
        name: "check",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "compile a program and say every mistake, without running it",
        flags: &[
            Flag {
                name: "--db",
                kind: Kind::Switch,
                value: None,
                help: "ask each database the program connects to about each of its statements; the address is read from the environment, as the server reads it",
            },
            Flag {
                name: "--json",
                kind: Kind::Switch,
                value: None,
                help: "print the mistakes as JSON, each with its file, line, column, reason, help, kind, and the edits that mend it when the compiler is sure of them",
            },
            Flag {
                name: "--fix",
                kind: Kind::Switch,
                value: None,
                help: "make the edits the compiler is sure of in the program's files, say each, and check again",
            },
            Flag {
                name: "--log",
                kind: Kind::Text,
                value: Some("<file.log>"),
                help: "read that log, also while a server holds it, and say what of it the program would lose, as a new version is checked before it takes over",
            },
        ],
    },
    Command {
        name: "security",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "write the program's security report, as the Cyber Resilience Act asks a product's technical documentation, and its software bill of materials in CycloneDX, running its tests and their simulation as evidence",
        flags: &[
            Flag {
                name: "--out",
                kind: Kind::Text,
                value: Some("<folder>"),
                help: "where to write security.md and sbom.cdx.json; security/ beside the program",
            },
            Flag {
                name: "--json",
                kind: Kind::Switch,
                value: None,
                help: "print the report as JSON, with the bill of materials, and write nothing",
            },
            Flag {
                name: "--check",
                kind: Kind::Switch,
                value: None,
                help: "write nothing, and exit 1 when the manufacturer has something still to give, or a test fails",
            },
            Flag {
                name: "--runs",
                kind: Kind::Count,
                value: Some("<n>"),
                help: "how many times each test runs under the simulation; 1000",
            },
        ],
    },
    Command {
        name: "agents",
        program: false,
        args: "[folder]",
        min: 0,
        max: 1,
        help: "write into a program's folder what an AI agent needs to write Skelpy: .mcp.json, a section of AGENTS.md, and an Agent Skill, matched to this version",
        flags: &[Flag {
            name: "--check",
            kind: Kind::Switch,
            value: None,
            help: "write nothing, and exit 1 if a file is not as this version would write it",
        }],
    },
    Command {
        name: "mcp",
        program: false,
        args: "[folder]",
        min: 0,
        max: 1,
        help: "serve the language to an AI agent over MCP, on standard input and output: its documentation, and check, test, and map of the programs under the folder, and what their running servers hold",
        flags: &[Flag {
            name: "--remote",
            kind: Kind::Url,
            value: Some("<url>"),
            help: "read the server at that address, signed with SKELPY_OPERATOR_KEY, in place of the one on this machine",
        }],
    },
    Command {
        name: "move",
        program: true,
        args: "<from> <to>",
        min: 2,
        max: 2,
        help: "move a declaration to another module, orders.place to billing, or a whole module with its tests, seats to rooms: every file that names it is rewritten, and a stored name gets the was that keeps the log readable",
        flags: &[],
    },
    Command {
        name: "explain",
        program: false,
        args: "[name]",
        min: 0,
        max: 1,
        help: "print the page of a kind of mistake, as check names it: what it means, and the program mended; with no name, the list",
        flags: &[],
    },
    Command {
        name: "map",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "print the rules of a program in its own words: who may call each effect, what it changes and sends, what each screen shows",
        flags: &[
            Flag { name: "--json", kind: Kind::Switch, value: None, help: "print the map as JSON" },
            Flag {
                name: "--diff",
                kind: Kind::Text,
                value: Some("<file.sky | folder>"),
                help: "say what changed from that version of the program to this one",
            },
            Flag {
                name: "--field",
                kind: Kind::Text,
                value: Some("<Record.field>"),
                help: "say only who sees that field, and through what",
            },
        ],
    },
    Command {
        name: "doc",
        program: true,
        args: "[name]",
        min: 0,
        max: 1,
        help: "write the pages of a program or a package: what the comment above each declaration says, who may use it and what changes it, and the tests that name it; with a name, print what is said of that one",
        flags: &[
            Flag {
                name: "--out",
                kind: Kind::Text,
                value: Some("<folder>"),
                help: "where to write the pages; doc/ beside the program",
            },
            Flag { name: "--json", kind: Kind::Switch, value: None, help: "print it all as JSON, and write nothing" },
            Flag {
                name: "--check",
                kind: Kind::Switch,
                value: None,
                help: "write nothing, and exit 1 when something exported has no comment above it, or a comment names what is not there",
            },
        ],
    },
    Command {
        name: "surface",
        program: true,
        args: "[Screen]",
        min: 0,
        max: 1,
        help: "print what a screen receives and may do: each name it reads and where it lives, each effect it may call and what that changes",
        flags: &[Flag { name: "--json", kind: Kind::Switch, value: None, help: "print the surface as JSON" }],
    },
    Command {
        name: "processing",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "print the record of processing (GDPR article 30): each purpose, the personal data kept for it, who receives it, and how long it is kept",
        flags: &[Flag { name: "--json", kind: Kind::Switch, value: None, help: "print the record as JSON" }],
    },
    Command {
        name: "place",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "print where each domain of a program runs on many nodes: what stays together, what is spread by row, and why",
        flags: &[Flag {
            name: "--nodes",
            kind: Kind::Text,
            value: Some("<a,b,c>"),
            help: "the names of the nodes, to say the node of each group",
        }],
    },
    Command {
        name: "why",
        program: true,
        args: "[Screen] <name>",
        min: 1,
        max: 2,
        help: "say why a value is what it is: with a screen, through which flow, view, and allow it reaches the screen; without, which events of the log changed it, who called them, and when",
        flags: &[DATA],
    },
    Command {
        name: "graph",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "print the files of a program and what each one imports and uses",
        flags: &[],
    },
    Command {
        name: "test",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "run the tests of a program, or of every program under a folder",
        flags: &[
            Flag {
                name: "--only",
                kind: Kind::Text,
                value: Some("<module | words>"),
                help: "run the tests of that module alone, and those whose name says these words",
            },
            Flag {
                name: "--simulate",
                kind: Kind::Switch,
                value: None,
                help: "run each test many times, with messages delayed, reordered, and delivered twice, the clock moving, and the server stopping between commits; say the seed that breaks a rule",
            },
            Flag {
                name: "--runs",
                kind: Kind::Count,
                value: Some("<n>"),
                help: "how many times each test runs under --simulate, 1000; without it, with how many values a test for all runs, 100 or as many as try what its lines write",
            },
            Flag {
                name: "--seed",
                kind: Kind::Count,
                value: Some("<seed>"),
                help: "under --simulate, run this seed alone and say each of its steps",
            },
            Flag {
                name: "--nodes",
                kind: Kind::Count,
                value: Some("<n>"),
                help: "under --simulate, run each test on n nodes of a cluster, with a network that loses, repeats, and goes silent; 1",
            },
            Flag {
                name: "--json",
                kind: Kind::Switch,
                value: None,
                help: "print what the tests came to as JSON, each failure with its test, file, line, column, reason, and what was found",
            },
        ],
    },
    Command {
        name: "bench",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "measure the benches of a program, or of every program under a folder: how long the lines of each take, and how many steps",
        flags: &[
            Flag {
                name: "--only",
                kind: Kind::Text,
                value: Some("<module | words>"),
                help: "measure the benches of that module alone, and those whose name says these words",
            },
            Flag {
                name: "--time",
                kind: Kind::Duration,
                value: Some("<time>"),
                help: "how long a bench is measured with each of its values; 1s",
            },
            Flag {
                name: "--against",
                kind: Kind::Text,
                value: Some("<file>"),
                help: "say what changed since the measure that --json printed in this file",
            },
            Flag {
                name: "--json",
                kind: Kind::Switch,
                value: None,
                help: "print what the benches came to as JSON, each with its values, times, steps, and bytes logged",
            },
        ],
    },
    Command {
        name: "build",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "write dist/: the screens, the browser runtime, and a server of the program for each system",
        flags: &[
            Flag { name: "--host", kind: Kind::Switch, value: None, help: "build the server for this system only" },
            Flag {
                name: "--runtime",
                kind: Kind::Text,
                value: Some("<folder>"),
                help: "the folder of the skelpy commands for the other systems",
            },
        ],
    },
    Command {
        name: "package",
        program: false,
        args: "<name>",
        min: 1,
        max: 1,
        help: "make a package in a new folder",
        flags: &[],
    },
    Command {
        name: "install",
        program: false,
        args: "",
        min: 0,
        max: 0,
        help: "put back in packages/ every package of sky.lock.json, each checked against its hash, so a checkout need not hold packages/",
        flags: &[],
    },
    Command {
        name: "add",
        program: false,
        args: "<folder | url | name[@version]>",
        min: 1,
        max: 1,
        help: "install a package into the program of this folder, or of the nearest one above with a sky.json",
        flags: &[],
    },
    Command {
        name: "publish",
        program: false,
        args: "[folder]",
        min: 0,
        max: 1,
        help: "check a package, write the signatures of what it exports, and put the version in the registry",
        flags: &[],
    },
    Command {
        name: "call",
        program: true,
        args: "<effect> [arguments...]",
        min: 1,
        max: usize::MAX,
        help: "call an effect as the operator, on the log or through the server that holds it",
        flags: &[
            Flag {
                name: "--remote",
                kind: Kind::Url,
                value: Some("<url>"),
                help: "send the call to a server, signed with SKELPY_OPERATOR_KEY",
            },
            Flag {
                name: "--in",
                kind: Kind::Text,
                value: Some("<id>"),
                help: "the organisation the call runs in, in a program with a tenant",
            },
            DATA,
        ],
    },
    Command {
        name: "status",
        program: true,
        args: "",
        min: 0,
        max: 0,
        help: "say how the server of a program goes: since when it runs, the windows open, what waits to run and why it did not, and the last lines of its log",
        flags: &[
            Flag { name: "--json", kind: Kind::Switch, value: None, help: "print it as JSON" },
            Flag {
                name: "--remote",
                kind: Kind::Url,
                value: Some("<url>"),
                help: "ask the server at that address, signed with SKELPY_OPERATOR_KEY",
            },
            DATA,
        ],
    },
    Command {
        name: "operator",
        program: true,
        args: "<link | unlink>",
        min: 1,
        max: 1,
        help: "link prints a code that makes a window the operator, given at /account; unlink makes every window that is the operator a stranger again",
        flags: &[DATA],
    },
    Command {
        name: "person",
        program: true,
        args: "<id-hex>",
        min: 1,
        max: 1,
        help: "print as JSON everything the program holds about one person: their values, the rows that name them, and the calls they made",
        flags: &[DATA],
    },
    Command {
        name: "forget",
        program: true,
        args: "<id-hex | lost-keys>",
        min: 1,
        max: 1,
        help: "clear what is personal of one person, named by the 32 hex digits of their Id; with lost-keys, open the log without the people's keys it lost",
        flags: &[DATA],
    },
    Command {
        name: "copy",
        program: true,
        args: "<dest>",
        min: 1,
        max: 1,
        help: "write the log of a program to another file, or into a folder",
        flags: &[DATA],
    },
    Command {
        name: "restore",
        program: true,
        args: "<copy>",
        min: 1,
        max: 1,
        help: "put a copy back as the log of a program, while nothing holds the log",
        flags: &[DATA],
    },
];

/// The command of a name.
#[must_use]
pub fn command(name: &str) -> Option<&'static Command<'static>> {
    COMMANDS.iter().find(|command| command.name == name)
}

/// A command's words, read: the program it is of, its arguments in their order, and each flag given with its value, or
/// none for a switch.
#[derive(Debug, Default)]
pub struct Parsed {
    /// The program, as it is named; none when it is left out, or when the command is of none.
    pub program: Option<String>,
    /// The arguments.
    pub pos: Vec<String>,
    /// The flags given.
    pub flags: Vec<(&'static str, Option<String>)>,
}

impl Parsed {
    /// Whether a flag is given.
    #[must_use]
    pub fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|(one, _)| *one == flag)
    }

    /// The value a flag is given, when it is.
    #[must_use]
    pub fn value(&self, flag: &str) -> Option<&str> {
        self.flags.iter().find(|(one, _)| *one == flag).and_then(|(_, value)| value.as_deref())
    }
}

fn digits(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// A value of its kind, or the mistake of one that is not.
///
/// # Errors
/// A value that is not of its kind.
pub fn flag_value(name: &str, kind: Kind, value: &str) -> Result<String, Usage> {
    let quoted = || skelpy_core::value::json::Json::Text(value.to_string()).line();
    let fine = match kind {
        Kind::Instant => instant(value),
        Kind::Duration => parse_duration(value).is_some_and(|ms| ms > 0),
        Kind::Port => digits(value, 5) && value.parse::<u32>().is_ok_and(|port| port <= 65535),
        Kind::Url => ["http://", "https://"]
            .iter()
            .any(|scheme| value.strip_prefix(scheme).is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))),
        Kind::Count => digits(value, 9) && value.parse::<u32>().is_ok_and(|count| count >= 1),
        Kind::Switch | Kind::Text => true,
    };
    if fine {
        return Ok(value.to_string());
    }
    let what = match kind {
        Kind::Instant => "an instant such as 2026-12-05T10:00:00Z",
        Kind::Duration => "a length of time such as 2s or 500ms",
        Kind::Port => "a port from 0 to 65535",
        Kind::Url => "an address such as https://example.com",
        _ => "a whole number from 1",
    };
    Err(Usage(format!("{name} takes {what}, and {} is not one", quoted())))
}

// An instant as a day, `2026-12-05`, and a time of it after `T` and a zone, as the command reads one.
fn instant(value: &str) -> bool {
    let b = value.as_bytes();
    let day = b.len() >= 10
        && b[4] == b'-'
        && b[7] == b'-'
        && [0, 1, 2, 3, 5, 6, 8, 9].iter().all(|at| b[*at].is_ascii_digit());
    if !day {
        return false;
    }
    let month: u32 = value[5..7].parse().unwrap_or(0);
    let date: u32 = value[8..10].parse().unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&date) {
        return false;
    }
    let rest = &value[10..];
    if rest.is_empty() {
        return true;
    }
    let Some(time) = rest.strip_prefix('T') else { return false };
    let (clock, zone) = match time.find(['Z', '+', '-']) {
        Some(at) => (&time[..at], &time[at..]),
        None => (time, ""),
    };
    let clock_fine = {
        let parts: Vec<&str> = clock.split(':').collect();
        (2..=3).contains(&parts.len())
            && parts[0].len() == 2
            && parts[1].len() == 2
            && parts[..2].iter().all(|part| part.bytes().all(|b| b.is_ascii_digit()))
            && parts.get(2).is_none_or(|seconds| {
                let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, "0"));
                whole.len() == 2
                    && whole.bytes().all(|b| b.is_ascii_digit())
                    && !fraction.is_empty()
                    && fraction.bytes().all(|b| b.is_ascii_digit())
            })
    };
    let zone_fine = zone.is_empty()
        || zone == "Z"
        || (zone.len() == 6 && zone.as_bytes()[3] == b':' && digits(&zone[1..3], 2) && digits(&zone[4..], 2));
    clock_fine && zone_fine
}

// Whether a word names a program: a file of one, or a folder that holds one.
fn names_program(word: &str) -> bool {
    let at = Path::new(word);
    let ending = at.extension().and_then(OsStr::to_str);
    matches!(ending, Some("sky" | "skyview"))
        || at.join("sky.json").is_file()
        || (at.ends_with("sky.json") && at.is_file())
}

// A word as it is typed: in quotes when it holds a space, or nothing.
fn typed(word: &str) -> String {
    if word.is_empty() || word.contains(char::is_whitespace) { format!("\"{word}\"") } else { word.to_string() }
}

// Which of a command's words, those before `--`, is its program: the first, when it names one, or when there is a word
// more than the arguments it takes. Otherwise it was left out, and then no other word names one: written after an
// argument, it would be given to an effect as a text, on the log of the program that is here.
fn program_of(written: &str, command: &Command, words: &[String], given: usize) -> Result<Option<String>, Usage> {
    let Some(first) = words.first() else { return Ok(None) };
    if names_program(first) {
        return Ok(Some(first.clone()));
    }
    if let Some(at) = words.iter().position(|word| names_program(word)) {
        let others = words.iter().enumerate().filter(|(one, _)| *one != at).map(|(_, word)| word);
        let again: Vec<String> = std::iter::once(&words[at]).chain(others).map(|word| typed(word)).collect();
        return Err(Usage(format!("{written} takes the program first: {written} {}", again.join(" "))));
    }
    Ok((given > command.max).then(|| first.clone()))
}

/// A command's words, written after `bin`, read against what it takes: every flag is one the command has, every value is
/// of its kind, and the arguments are as many as it takes. After `--`, every word is an argument, for an argument of
/// `call` that starts with dashes, or that names a program.
///
/// # Errors
///
/// A flag the command does not have, one given twice, a value that is not of its kind, too few or too many arguments, or
/// a program that does not come first.
pub fn parse_args(bin: &str, command: &Command, argv: &[String]) -> Result<Parsed, Usage> {
    let mut parsed = Parsed::default();
    let mut words = argv.iter();
    // How many of the words that are no flags come before `--`.
    let mut before = None;
    while let Some(token) = words.next() {
        if token == "--" {
            before = Some(parsed.pos.len());
            parsed.pos.extend(words.by_ref().cloned());
            break;
        }
        if !token.starts_with("--") {
            parsed.pos.push(token.clone());
            continue;
        }
        let (flag, given) = match token.find('=') {
            Some(eq) => (&token[..eq], Some(&token[eq + 1..])),
            None => (token.as_str(), None),
        };
        let Some(spec) = command.flags.iter().find(|one| one.name == flag) else {
            let near = nearest(flag, command.flags.iter().map(|one| one.name))
                .map(|near| format!("; did you mean {near}?"))
                .unwrap_or_default();
            return Err(Usage(format!("{} has no flag {flag}{near}", command.written(bin))));
        };
        if parsed.has(spec.name) {
            return Err(Usage(format!("{flag} is given twice")));
        }
        if spec.kind == Kind::Switch {
            if given.is_some() {
                return Err(Usage(format!("{flag} takes no value")));
            }
            parsed.flags.push((spec.name, None));
            continue;
        }
        let Some(value) = given.map(str::to_string).or_else(|| words.next().cloned()) else {
            return Err(Usage(format!("{flag} takes {}", spec.value.unwrap_or("a value"))));
        };
        parsed.flags.push((spec.name, Some(flag_value(flag, spec.kind, &value)?)));
    }
    if command.program {
        let before = before.unwrap_or(parsed.pos.len());
        parsed.program = program_of(&command.written(bin), command, &parsed.pos[..before], parsed.pos.len())?;
        parsed.pos.drain(..usize::from(parsed.program.is_some()));
    }
    if parsed.pos.len() < command.min || parsed.pos.len() > command.max {
        let takes = command.takes();
        let takes = if takes.is_empty() { "nothing" } else { &takes };
        return Err(Usage(format!("{} takes {takes}", command.written(bin))));
    }
    Ok(parsed)
}

/// What a command takes and does, as `skelpy <command> --help` says it, `bin` in place of `skelpy`.
#[must_use]
pub fn usage_of(bin: &str, command: &Command) -> String {
    let usage = format!("usage: {} {}", command.written(bin), command.takes());
    let mut lines = vec![usage.trim_end().to_string(), String::new(), format!("  {}", command.help)];
    if !command.flags.is_empty() {
        lines.push(String::new());
        let named: Vec<String> = command
            .flags
            .iter()
            .map(|flag| flag.value.map_or_else(|| flag.name.to_string(), |value| format!("{} {value}", flag.name)))
            .collect();
        lines.extend(listed(named.iter().zip(command.flags).map(|(named, flag)| (named.as_str(), flag.help))));
    }
    lines.join("\n")
}

/// What commands and flags do, each beside its name, one under the other.
#[must_use]
pub fn listed<'a>(all: impl Iterator<Item = (&'a str, &'a str)> + Clone) -> Vec<String> {
    let width = all.clone().map(|(name, _)| name.chars().count()).max().unwrap_or(0);
    all.map(|(name, help)| format!("  {name:<width$}   {help}")).collect()
}

/// Every command, as `skelpy --help` says them.
#[must_use]
pub fn usage(version: &str) -> String {
    let named: Vec<String> =
        COMMANDS.iter().map(|command| format!("{} {}", command.name, command.takes()).trim_end().to_string()).collect();
    let mut lines =
        vec![format!("skelpy {version}"), String::new(), "usage: skelpy <command> [arguments]".into(), String::new()];
    lines.extend(listed(named.iter().zip(COMMANDS).map(|(named, command)| (named.as_str(), command.help))));
    lines.extend([
        String::new(),
        "A command of a program takes it first; without it, it is the program of this folder, or of the nearest above."
            .into(),
        "skelpy <command> --help says more of one command. skelpy --version says the version.".into(),
    ]);
    lines.join("\n")
}

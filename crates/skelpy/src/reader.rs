//! Who reads what a command found: a person on the terminal, a program that asked for JSON, or an agent, through
//! `skelpy mcp`. A command finds the same for each, and says it in their words.

use crate::args::Parsed;
use crate::paths::{relative, written_with_slashes};
use skelpy_core::errors::render::{AGENT, COMMAND, Pointers};
use std::path::{Path, PathBuf};

/// Who reads what a command found.
#[derive(Debug, Default)]
pub enum Reader {
    /// A person, on the terminal, each line as it is found.
    #[default]
    Terminal,
    /// A program, which is given one JSON document at the end, and no line.
    Json,
    /// An agent, which is given the lines together at the end, beside what the JSON document holds. It names the files
    /// from the folder it was opened in.
    Agent {
        /// The folder.
        root: PathBuf,
        /// What was said.
        lines: Vec<String>,
    },
}

impl Reader {
    /// The one a command was asked for by.
    pub fn of(args: &Parsed) -> Reader {
        if args.has("--json") { Reader::Json } else { Reader::Terminal }
    }

    /// An agent opened in a folder.
    pub fn agent(root: &Path) -> Reader {
        Reader::Agent { root: root.to_path_buf(), lines: Vec::new() }
    }

    /// Whether what was found is given as one JSON document at the end.
    pub fn is_json(&self) -> bool {
        matches!(self, Reader::Json)
    }

    /// Says a line of what a command did or found.
    pub fn say(&mut self, line: &str) {
        match self {
            Reader::Terminal => println!("{line}"),
            Reader::Json => {}
            Reader::Agent { lines, .. } => lines.push(line.to_string()),
        }
    }

    /// Says a line of what is wrong.
    pub fn warn(&mut self, line: &str) {
        match self {
            Reader::Terminal => eprintln!("{line}"),
            Reader::Json => {}
            Reader::Agent { lines, .. } => lines.push(line.to_string()),
        }
    }

    /// A file, as they name it.
    pub fn name(&self, file: &str) -> String {
        match self {
            Reader::Agent { root, .. } => written_with_slashes(&relative(root, Path::new(file))),
            _ => file.to_string(),
        }
    }

    /// Where they read the page of a mistake, and how they make a fix.
    pub fn pointers(&self) -> &'static Pointers {
        match self {
            Reader::Agent { .. } => &AGENT,
            _ => &COMMAND,
        }
    }

    /// The lines an agent is given.
    pub fn lines(self) -> String {
        match self {
            Reader::Agent { lines, .. } => lines.join("\n"),
            _ => String::new(),
        }
    }
}

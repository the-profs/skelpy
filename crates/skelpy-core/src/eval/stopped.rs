//! Where a run was when it stopped. Each function keeps the line each of its operations was written on and what that
//! line is written in, a pure by its name and its file, so a mistake met as a program runs is said with the pure it was
//! met in and those that called it, the innermost first: `division by zero, in mean at math.sky:3, called by spread at
//! math.sky:7`. What is no pure, an expression of an effect, of a test, or of a page, is not named: who asked for it
//! says its line. The lines are read only when a run stops, so one that does not stop pays nothing for them.

use super::code::{Code, Func, place};
use crate::bounds::written_count;
use crate::errors::Span;
use crate::syntax::show::written_name;
use std::fmt::Write;
use std::sync::Arc;

/// The most pures a mistake names, after which it says how many more there are.
const NAMED: usize = 8;

/// The line the operations of a function from one on were written on, and what it is written in, by its place among
/// `Code::withins`.
#[derive(Clone, Copy)]
pub(crate) struct Line {
    pub(crate) from: u32,
    pub(crate) number: u32,
    pub(crate) within: u32,
}

// A pure, its file when it is named, and a line of it.
type Place<'a> = (&'a str, Option<&'a str>, u32);

/// What lines are written in: a pure, by its name, or what is no pure; its file, when it is named; and, of the body of
/// a pure written where it is called, what the call is written in and its line.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Within {
    pure: Option<Arc<str>>,
    file: Option<Arc<str>>,
    called: Option<(u32, u32)>,
}

impl Func {
    // The line an operation was written on, and what it is written in.
    fn written(&self, op: usize) -> Option<(u32, u32)> {
        let after = self.lines.partition_point(|line| line.from as usize <= op);
        after.checked_sub(1).map(|at| (self.lines[at].number, self.lines[at].within))
    }
}

impl Code {
    /// What lines are written in, by its place: a pure of this name, or none, in the file of a place of its text,
    /// called from a line of another when its body is written there.
    pub(super) fn within(&mut self, pure: Option<&str>, text: &Span, called: Option<(u32, u32)>) -> u32 {
        let within = Within { pure: pure.map(Arc::from), file: text.file().map(Arc::from), called };
        if let Some(at) = self.within_at.get(&within) {
            return *at;
        }
        let at = place(self.withins.len());
        self.withins.push(within.clone());
        self.within_at.insert(within, at);
        at
    }

    /// What a mistake says after why of where the run was, given the operations it was at, each by its function, the
    /// innermost first: the pure of each and its line, one after another that is the same once, with how many times,
    /// and nothing when none is in a pure.
    pub(super) fn said_at(&self, stops: &[(usize, usize)]) -> String {
        let mut named: Vec<(Place, i64)> = Vec::new();
        let mut more: i64 = 0;
        for &(func, op) in stops {
            // The pure an operation is written in, then each its body is written in, where it is called.
            let mut written = self.funcs[func].written(op);
            while let Some((line, within)) = written {
                let within = &self.withins[within as usize];
                written = within.called.map(|(within, line)| (line, within));
                let Some(pure) = &within.pure else { continue };
                let at = (written_name(pure), within.file.as_deref(), line);
                let full = named.len() == NAMED;
                match named.last_mut() {
                    _ if more > 0 => more += 1,
                    Some((last, times)) if *last == at => *times += 1,
                    _ if full => more += 1,
                    _ => named.push((at, 1)),
                }
            }
        }
        let mut said = String::new();
        for (nth, ((pure, file, line), times)) in named.iter().enumerate() {
            said.push_str(if nth == 0 { ", in " } else { ", called by " });
            said.push_str(pure);
            let _ = match file {
                Some(file) => write!(said, " at {file}:{line}"),
                None => write!(said, " at line {line}"),
            };
            if *times > 1 {
                let _ = write!(said, ", {} times", written_count(*times));
            }
        }
        if more > 0 {
            let _ = write!(said, ", and {} more", written_count(more));
        }
        said
    }
}

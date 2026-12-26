//! What a window works out once (`check::once`): the value of an expression kept with the names it read and what each of
//! them was, and given again while each is as it was, however many places of the page read it.

use super::code::Code;
use super::library::step;
use super::machine::{At, Machine, Run};
use super::{Global, Names, Stop};
use crate::value::Value;
use std::sync::Arc;

/// The most values compared to tell whether what a name holds is as it was. One that was not changed is the same value,
/// which one look tells, whatever it holds.
const COMPARED: usize = 64;

/// A value kept, with what it was worked out from.
pub(super) struct Kept {
    from: Vec<Read>,
    value: Value,
}

// A name that was read, and what it was, or that no one gave it.
struct Read {
    at: u32,
    name: Arc<str>,
    value: Option<Value>,
}

/// What was read since a value to keep began to be worked out.
#[derive(Default)]
pub(super) struct Reads {
    names: Vec<Read>,
    /// Whether something was asked that no name says, such as whether a call is on its way.
    passing: bool,
}

impl Read {
    fn stands(&self, names: &dyn Names) -> bool {
        match (&self.value, names.value(Global { at: self.at, name: &self.name })) {
            (Some(was), Some(now)) => was.equal(now, &mut COMPARED.clone()) == Some(true),
            (was, now) => was.is_none() && now.is_none(),
        }
    }
}

impl Reads {
    // A name has one value for as long as an expression runs, so it is said once.
    fn add(&mut self, at: u32, name: &Arc<str>, value: Option<&Value>) {
        if !self.names.iter().any(|read| read.name == *name) {
            self.names.push(Read { at, name: name.clone(), value: value.cloned() });
        }
    }
}

impl Machine {
    /// A name was read, which a value being worked out to be kept is worked out from.
    pub(super) fn has_read(&mut self, at: u32, name: &Arc<str>, value: Option<&Value>) {
        if let Some(reads) = &mut self.reads {
            reads.add(at, name, value);
        }
    }

    /// Something was asked that no name says, so what is being worked out is not kept.
    pub(super) fn has_asked(&mut self) {
        if let Some(reads) = &mut self.reads {
            reads.passing = true;
        }
    }

    /// The value of one of the expressions of the code that are worked out once: the one kept, or worked out now.
    pub(super) fn once(&mut self, run: &mut Run, at: At, once: usize) -> Result<Value, Box<Stop>> {
        let stands = |kept: &Kept| kept.from.iter().all(|read| read.stands(run.names));
        if let Some(kept) = self.kept[once].as_ref().filter(|kept| stands(kept)) {
            step(&mut self.left, 1 + kept.from.len() as u64)?;
            if let Some(reads) = &mut self.reads {
                kept.from.iter().for_each(|read| reads.add(read.at, &read.name, read.value.as_ref()));
            }
            return Ok(kept.value.clone());
        }
        // What it was is held here no more, while what it is now is worked out.
        self.kept[once] = None;
        let around = self.reads.replace(Reads::default());
        let worked_out = self.apart(run, at, run.code.once[once] as usize);
        let reads = std::mem::replace(&mut self.reads, around).unwrap_or_default();
        let value = worked_out?;
        if let Some(around) = &mut self.reads {
            around.passing |= reads.passing;
            reads.names.iter().for_each(|read| around.add(read.at, &read.name, read.value.as_ref()));
        }
        if !reads.passing {
            self.kept[once] = Some(Kept { from: reads.names, value: value.clone() });
        }
        Ok(value)
    }

    // The value of a function of the code that takes nothing, run past the frame of the one that asks for it.
    fn apart(&mut self, run: &mut Run, at: At, func: usize) -> Result<Value, Box<Stop>> {
        let code: &Code = run.code;
        let called = &code.funcs[func];
        step(&mut self.left, u64::from(called.enters))?;
        let base = at.base + code.funcs[at.func].slots;
        self.hold(base + called.slots)?;
        let value = self.exec(run, At { func, base, walk: self.walks.len() }, 0)?;
        // What it worked out is held here no more, so what is changed after is held once.
        self.frames[base..base + called.slots].fill(Value::None);
        Ok(value)
    }
}

//! The virtual machine: it runs a function of the code on a frame of values, each name of the function and each value
//! it works out a place in the frame, and asks the hooks and the names for what the code does not hold.

use super::code::{Code, FieldCode, Func, NO_FIELD, Op, Piece, Shape as Asked, Src};
use super::data::{self, Ask};
use super::library::{Bin, Lib, bin, checked, chosen, library, mean, of_kind, one, order, unknown};
use super::{Global, Hooks, Names, Stop, TEXT_MAX};
use crate::text;
use crate::value::key::map_of;
use crate::value::list::List;
use crate::value::number::{Fixed, Float};
use crate::value::tree::Cursor;
use crate::value::{Rec, Shape, Value};
use std::fmt::Write;
use std::sync::Arc;

/// A machine, which keeps its frames between runs so a run does not make them.
#[derive(Default)]
pub struct Machine {
    frames: Vec<Value>,
    gathered: Vec<(Vec<Value>, Vec<Value>)>,
    // The walks of the lists the loops being run go over, the innermost last.
    walks: Vec<Cursor<u64, Value>>,
    // Where each pure being run goes back to.
    calls: Vec<Back>,
    // For each place in the code that reads a field, the shape of the record it was last read of there and its place in
    // it: a loop over rows of one kind finds each field where it found it the row before, without comparing names. They
    // are of the code it ran last, by its serial, as are the shapes of the records it makes.
    places: Vec<Option<(Arc<Shape>, usize)>>,
    shapes: Vec<Option<(i64, Arc<Shape>)>>,
    serial: u64,
}

// What a pure goes back to when it ends: the function that called it, where that one is in its operations and in the
// frames, and the place its value goes to.
#[derive(Clone, Copy)]
struct Back {
    func: usize,
    pc: usize,
    base: usize,
    walk: usize,
    dst: u16,
}

// What a run reads: the code, the hooks, and the names.
struct Run<'r> {
    code: &'r Code,
    hooks: &'r mut dyn Hooks,
    names: &'r dyn Names,
}

// Where a run is: the function, where its frame starts, and where its walks do.
#[derive(Clone, Copy)]
struct At {
    func: usize,
    base: usize,
    walk: usize,
}

fn held_text(text: &str) -> Result<(), Stop> {
    if text.len() > TEXT_MAX {
        return Err(Stop::said("text is over the byte ceiling"));
    }
    Ok(())
}

impl Machine {
    /// A machine.
    #[must_use]
    pub fn new() -> Machine {
        Machine::default()
    }

    /// The value of a function of the code given its arguments, in the order of its names.
    ///
    /// # Errors
    /// When the expression stops: a number outside 64 bits, a name no one gives, a hook that refuses.
    ///
    /// # Panics
    /// When the code is not of a function the code compiled, which is a mistake of the caller.
    pub fn run(
        &mut self,
        code: &Code,
        func: usize,
        args: impl IntoIterator<Item = Value>,
        hooks: &mut dyn Hooks,
        names: &dyn Names,
    ) -> Result<Value, Stop> {
        self.frames.clear();
        self.gathered.clear();
        self.walks.clear();
        self.calls.clear();
        if self.serial != code.serial {
            self.places.clear();
            self.shapes.clear();
            self.serial = code.serial;
        }
        // The code grows as expressions are asked of it.
        self.places.resize(code.fields.len(), None);
        self.shapes.resize(code.records.len(), None);
        let f = &code.funcs[func];
        // A parameter not given is none.
        self.frames.extend(args.into_iter().take(f.params));
        self.frames.resize(f.slots, Value::None);
        let mut run = Run { code, hooks, names };
        self.exec(&mut run, At { func, base: 0, walk: 0 }, 0)
    }

    /// The value of a condition of the code given its arguments, and, when it holds, the values of the names it binds,
    /// in the order `Code::binds` names them.
    ///
    /// # Errors
    /// As `run`.
    ///
    /// # Panics
    /// As `run`.
    pub fn run_bound(
        &mut self,
        code: &Code,
        func: usize,
        args: impl IntoIterator<Item = Value>,
        hooks: &mut dyn Hooks,
        names: &dyn Names,
        binds: &mut Vec<Value>,
    ) -> Result<Value, Stop> {
        let value = self.run(code, func, args, hooks, names)?;
        binds.clear();
        if value.is_truthy() {
            // The frame of the function run is the first, and is there until the next run.
            binds.extend(code.funcs[func].binds.iter().map(|(_, slot)| self.frames[usize::from(*slot)].clone()));
        }
        Ok(value)
    }

    // The value of an operand to take away: moved from a place nothing reads after, and copied from any other.
    fn own(&mut self, code: &Code, at: At, src: Src) -> Result<Value, Stop> {
        if let Src::Take(slot) = src {
            return Ok(std::mem::take(&mut self.frames[at.base + usize::from(slot)]));
        }
        Ok(read(&self.frames, &self.walks, &mut self.places, code, at, src)?.clone())
    }

    // The values in places one after another, to take away.
    fn take_all(&mut self, at: At, first: u16, n: u16) -> Vec<Value> {
        let first = at.base + usize::from(first);
        self.frames[first..first + usize::from(n)].iter_mut().map(std::mem::take).collect()
    }

    // The values in places one after another, a person's as the value it is, as the library is given them.
    fn revealed(&mut self, at: At, first: u16, n: u8) -> &mut [Value] {
        let first = at.base + usize::from(first);
        let args = &mut self.frames[first..first + usize::from(n)];
        for arg in &mut *args {
            if matches!(arg, Value::Personal(_)) {
                *arg = arg.reveal().clone();
            }
        }
        args
    }

    // Runs the operations of a function from `pc` to where it gives its value, or to the end of a part of it.
    #[allow(clippy::too_many_lines)]
    fn exec(&mut self, run: &mut Run, mut at: At, mut pc: usize) -> Result<Value, Stop> {
        let code = run.code;
        let mut f: &Func = &code.funcs[at.func];
        // How many pures were being run when this began, which are not this one's to go back to.
        let outer = self.calls.len();
        macro_rules! get {
            ($src:expr) => {
                read(&self.frames, &self.walks, &mut self.places, code, at, $src)?
            };
        }
        macro_rules! put {
            ($dst:expr, $value:expr) => {{
                let value = $value;
                self.frames[at.base + usize::from($dst)] = value;
            }};
        }
        // A whole number to a place, which most often holds one: it is written over, and nothing is dropped.
        macro_rules! put_int {
            ($dst:expr, $n:expr) => {{
                let n = $n;
                match &mut self.frames[at.base + usize::from($dst)] {
                    Value::Int(held) => *held = n,
                    place => *place = Value::Int(n),
                }
            }};
        }
        loop {
            let now = pc;
            pc += 1;
            match f.ops[now] {
                Op::End => return Ok(Value::None),
                Op::Move { dst, src } => put!(dst, self.own(code, at, src)?),
                Op::Bin { dst, op, a, b } => {
                    let (x, y) = (get!(a), get!(b));
                    if let (Value::Int(x), Value::Int(y)) = (x, y)
                        && let Some(n) = int_math(op, *x, *y)
                    {
                        put_int!(dst, n);
                        continue;
                    }
                    // Two whole numbers, the most of what a program works out, are worked out at once.
                    let value = match (x, y) {
                        (Value::Int(x), Value::Int(y)) => int_bin(op, *x, *y),
                        (Value::Float(x), Value::Float(y)) => float_bin(op, *x, *y),
                        (Value::Fixed(x), Value::Fixed(y)) if x.width() == y.width() => fixed_bin(op, *x, *y),
                        // A list put after another, which is changed where it is when nothing else holds it.
                        (Value::List(_), Value::List(y)) if op == Bin::Add => {
                            let y = y.clone();
                            let Value::List(x) = self.own(code, at, a)? else { unreachable!("a list") };
                            put!(dst, Value::List(x.concat(&y)));
                            continue;
                        }
                        _ => None,
                    };
                    put!(dst, if let Some(value) = value { value? } else { bin(op, get!(a), get!(b))? });
                }
                Op::UnlessBin { op, a, b, to } => {
                    let (x, y) = (get!(a), get!(b));
                    let held = match (x, y) {
                        (Value::Int(x), Value::Int(y)) => holds(op, *x, *y),
                        // Whether a row is in a state, which most conditions ask.
                        (Value::Tag(x), Value::Tag(y)) if matches!(op, Bin::Eq | Bin::Ne) => {
                            (x == y) == (op == Bin::Eq)
                        }
                        _ => bin(op, x, y)?.is_truthy(),
                    };
                    if !held {
                        pc = to as usize;
                    }
                }
                Op::AddTo { total, src } => {
                    let total = at.base + usize::from(total);
                    let value = read(&self.frames, &self.walks, &mut self.places, code, at, src)?;
                    if let (Value::Int(x), Value::Int(y)) = (&self.frames[total], value)
                        && let Some(n) = x.checked_add(*y)
                    {
                        if let Value::Int(held) = &mut self.frames[total] {
                            *held = n;
                        }
                        continue;
                    }
                    let sum = match (&self.frames[total], value) {
                        // A forgotten value adds nothing.
                        (_, Value::Forgotten) => continue,
                        (Value::Int(x), Value::Int(y)) => checked(x.checked_add(*y), "+").map(Value::Int)?,
                        (held, value) => bin(Bin::Add, held, value)?,
                    };
                    self.frames[total] = sum;
                }
                Op::Tally { total, src } => {
                    if get!(src).is_truthy()
                        && let Value::Int(n) = &mut self.frames[at.base + usize::from(total)]
                    {
                        *n += 1;
                    }
                }
                Op::Next(top) => {
                    if self.walks.last_mut().expect("a walk").advance(ask_for) {
                        pc = top as usize;
                    } else {
                        self.walks.pop();
                    }
                }
                Op::Jump(to) => pc = to as usize,
                Op::Unless { src, to } => {
                    if !get!(src).is_truthy() {
                        pc = to as usize;
                    }
                }
                Op::When { src, to } => {
                    if get!(src).is_truthy() {
                        pc = to as usize;
                    }
                }
                Op::Truth { dst, src, not } => put!(dst, Value::Bool(get!(src).is_truthy() != not)),
                Op::Is { dst, src, shape } => put!(dst, Value::Bool(is(code, get!(src), shape))),
                Op::UnlessIs { src, shape, to } => {
                    if !is(code, get!(src), shape) {
                        pc = to as usize;
                    }
                }
                Op::BindSome { dst, src, to } => {
                    if !matches!(get!(src), Value::Some(_) | Value::Ok(_)) {
                        pc = to as usize;
                        continue;
                    }
                    // What nothing else holds is moved out, and changed where it is after.
                    let (Value::Some(inner) | Value::Ok(inner)) = self.own(code, at, src)? else {
                        unreachable!("held")
                    };
                    put!(dst, Arc::unwrap_or_clone(inner));
                }
                Op::BindErr { dst, src, to } => {
                    if let Value::Err(inner) = get!(src) {
                        put!(dst, Value::clone(inner));
                    } else {
                        pc = to as usize;
                    }
                }
                Op::BindAt { dst, held, key, to } => {
                    let (held, key) = (get!(held), get!(key));
                    let found = match held {
                        Value::List(rows) => row_at(rows, key).cloned(),
                        _ => match data::at(held.reveal(), key.reveal()).transpose()? {
                            Some(Value::Some(inner)) => Some(Arc::unwrap_or_clone(inner)),
                            _ => None,
                        },
                    };
                    match found {
                        Some(value) => put!(dst, value),
                        None => pc = to as usize,
                    }
                }
                Op::Index { dst, held, key } => {
                    let (held, key) = (get!(held), get!(key));
                    put!(
                        dst,
                        match held {
                            Value::List(rows) =>
                                row_at(rows, key).map_or(Value::None, |row| Value::Some(Arc::new(row.clone()))),
                            _ => data::at(held.reveal(), key.reveal()).unwrap_or(Ok(Value::None))?,
                        }
                    );
                }
                Op::FieldOf { dst, src, field } => {
                    let held = read(&self.frames, &self.walks, &mut self.places, code, at, src)?;
                    put!(dst, field_ref(&mut self.places, held, code, field)?.clone());
                }
                Op::FieldOr { dst, src, field, to } => {
                    let held = read(&self.frames, &self.walks, &mut self.places, code, at, src)?;
                    let value = field_ref(&mut self.places, held, code, field)?;
                    // A forgotten value no longer counts, and reads as the code that follows says.
                    if !matches!(value, Value::Forgotten) {
                        put!(dst, value.clone());
                        pc = to as usize;
                    }
                }
                Op::Call { dst, func, first, n } => {
                    let callee = &code.funcs[func as usize];
                    self.calls.push(Back { func: at.func, pc, base: at.base, walk: at.walk, dst });
                    // The arguments are the first places of the callee's frame, where they were worked out.
                    let base = at.base + usize::from(first);
                    let given = base + usize::from(n).min(callee.params);
                    let whole = base + callee.slots;
                    if self.frames.len() < whole {
                        self.frames.resize(whole, Value::None);
                    }
                    for missing in &mut self.frames[given..base + callee.params] {
                        *missing = Value::None;
                    }
                    at = At { func: func as usize, base, walk: self.walks.len() };
                    f = callee;
                    pc = 0;
                }
                Op::Return(src) => {
                    let value = self.own(code, at, src)?;
                    if self.calls.len() == outer {
                        return Ok(value);
                    }
                    let back = self.calls.pop().expect("a pure that called this one");
                    at = At { func: back.func, base: back.base, walk: back.walk };
                    f = &code.funcs[at.func];
                    pc = back.pc;
                    self.frames.truncate(at.base + f.slots);
                    put!(back.dst, value);
                }
                Op::Gave(src) => return Err(Stop::Gave(self.own(code, at, src)?)),
                Op::Leave { walks, gathers } => {
                    self.walks.truncate(self.walks.len() - usize::from(walks));
                    self.gathered.truncate(self.gathered.len() - usize::from(gathers));
                }
                Op::Walk { src, text } => {
                    let Value::List(rows) = get!(src) else { return Err(Stop::said(&*code.strs[text as usize])) };
                    self.walks.push(rows.cursor());
                }
                Op::Library { dst, recv, lib, first, n, name } => {
                    // A map or a set changed is the operand's to take, so one nothing else holds is changed where it is.
                    if let Lib::Data(what @ (Ask::With | Ask::Without)) = lib {
                        let recv = self.own(code, at, recv)?;
                        let recv = if let Value::Personal(_) = recv { recv.reveal().clone() } else { recv };
                        match data::changed(recv, what, self.revealed(at, first, n))? {
                            Some(value) => put!(dst, value),
                            None => return Err(Stop::said(&*code.strs[name as usize])),
                        }
                        continue;
                    }
                    self.revealed(at, first, n);
                    let recv = read(&self.frames, &self.walks, &mut self.places, code, at, recv)?;
                    let first = at.base + usize::from(first);
                    let Some(value) = library(recv.reveal(), lib, &self.frames[first..first + usize::from(n)])? else {
                        return Err(Stop::said(&*code.strs[name as usize]));
                    };
                    put!(dst, value);
                }
                Op::Append { dst, list, item } => {
                    let item = self.own(code, at, item)?;
                    match self.own(code, at, list)? {
                        Value::List(items) => put!(dst, Value::List(items.pushed(item))),
                        other => put!(dst, bin(Bin::Add, &other, &Value::List(vec![item].into()))?),
                    }
                }
                Op::Record { dst, at: record, first } => {
                    let made = &code.records[record as usize];
                    let version = run.hooks.version(&made.name).unwrap_or(1);
                    let shape = match &self.shapes[record as usize] {
                        Some((of, shape)) if *of == version => shape.clone(),
                        _ => {
                            let names: Vec<&Arc<str>> = made.fields.iter().map(|(name, _)| name).collect();
                            let shape = Shape::of(&names, Some(&(made.name.clone(), version)));
                            self.shapes[record as usize] = Some((version, shape.clone()));
                            shape
                        }
                    };
                    // The fields in the order the compiler sorted them, each with the value it was given last.
                    let first = at.base + usize::from(first);
                    let given = &mut self.frames[first..first + usize::from(made.given)];
                    let values = made.fields.iter().map(|(_, at)| std::mem::take(&mut given[*at]));
                    put!(dst, Value::Rec(Rec::of(shape, values)));
                }
                Op::List { dst, first, n } => put!(dst, Value::List(self.take_all(at, first, n).into())),
                Op::Tuple { dst, first, n } => put!(dst, Value::Tuple(self.take_all(at, first, n).into())),
                Op::Entries { dst, first, n } => {
                    let mut all = self.take_all(at, first, n).into_iter();
                    let mut entries = Vec::with_capacity(usize::from(n / 2));
                    while let (Some(at), Some(value)) = (all.next(), all.next()) {
                        // What is at a forgotten key is at none.
                        if !unknown(&[&at]) {
                            entries.push((data::key(&at)?, value));
                        }
                    }
                    put!(dst, Value::Map(map_of(entries)));
                }
                Op::Interp { dst, at: text } => {
                    let mut out = String::new();
                    for piece in &code.interps[text as usize] {
                        match piece {
                            Piece::Lit(lit) => out.push_str(&code.strs[*lit as usize]),
                            Piece::Hole(src) => match get!(*src) {
                                Value::Text(text) => out.push_str(text),
                                Value::Int(n) => {
                                    let _ = write!(out, "{n}");
                                }
                                Value::Forgotten => {}
                                other => out.push_str(&other.show()),
                            },
                        }
                    }
                    held_text(&out)?;
                    put!(dst, Value::text(out));
                }
                Op::Name { dst, global, tag } => {
                    let name = &*code.globals()[global as usize];
                    run.hooks.read(Global { at: global, name });
                    // Inside an organisation, anyone is anyone who belongs to it, so a guest's call or window reads it
                    // false.
                    put!(
                        dst,
                        match run.names.value(Global { at: global, name }) {
                            Some(value) => value.clone(),
                            None if name == "anyone" => Value::Bool(true),
                            None if tag => Value::Tag(code.globals()[global as usize].clone()),
                            None => return Err(Stop::said(format!("unknown name {name}"))),
                        }
                    );
                }
                Op::Pending { dst, name } => put!(dst, Value::Bool(run.hooks.pending(&code.strs[name as usize]))),
                Op::Refusal { dst, name } => {
                    let refusal = Global { at: name, name: &code.globals()[name as usize] };
                    put!(dst, run.names.value(refusal).cloned().unwrap_or(Value::None));
                }
                Op::Offline { dst } => put!(dst, Value::Bool(run.hooks.offline())),
                Op::Phrase { dst, at: phrase } => {
                    let phrase = &code.phrases[phrase as usize];
                    let mut out = String::new();
                    let key = Global { at: phrase.key, name: &code.globals()[phrase.key as usize] };
                    let text = match run.names.value(key).cloned() {
                        // Of a text counted by an argument, the one of the form its number is counted in.
                        Some(Value::Rec(counted)) => {
                            let by = match counted.get("by") {
                                Some(Value::Int(by)) => usize::try_from(*by).ok().and_then(|by| phrase.args.get(by)),
                                _ => None,
                            };
                            let mut form = "other";
                            if let (Some(start), Some(Value::Text(language))) = (by, counted.get("language")) {
                                self.exec(run, at, *start)?;
                                let shown = self.frames[at.base + usize::from(phrase.arg)].show();
                                form = crate::plural::form(language, &shown);
                            }
                            counted.get("forms").and_then(|forms| forms.field(form).or(forms.field("other"))).cloned()
                        }
                        text => text,
                    };
                    if let Some(Value::List(parts)) = text {
                        for part in parts.iter() {
                            match part {
                                // An argument the text names and the call does not give shows nothing.
                                Value::Int(n) => {
                                    if let Some(start) = usize::try_from(*n).ok().and_then(|n| phrase.args.get(n)) {
                                        self.exec(run, at, *start)?;
                                        out.push_str(&self.frames[at.base + usize::from(phrase.arg)].show());
                                    }
                                }
                                Value::Text(text) => out.push_str(text),
                                _ => {}
                            }
                        }
                    }
                    put!(dst, Value::text(out));
                    pc = phrase.after as usize;
                }
                Op::Forgotten { dst, who } => {
                    let held = run.hooks.forgotten(get!(who));
                    put!(dst, Value::Bool(held));
                }
                Op::Related { dst, at: relation, first } => {
                    let first = at.base + usize::from(first);
                    let [rows, who, row] = &self.frames[first..first + 3] else { unreachable!("three places") };
                    put!(dst, Value::Bool(related(&code.relations[relation as usize], rows, who, row)));
                }
                Op::Some { dst, src } => put!(dst, Value::Some(Arc::new(self.own(code, at, src)?))),
                Op::Ok { dst, src } => put!(dst, Value::Ok(Arc::new(self.own(code, at, src)?))),
                Op::Err { dst, src } => put!(dst, Value::Err(Arc::new(self.own(code, at, src)?))),
                Op::One { dst, op, src } => put!(dst, one(op, get!(src))?),
                Op::Server(text) => {
                    if !run.hooks.server() {
                        return Err(Stop::said(&*code.strs[text as usize]));
                    }
                }
                Op::Declassify { dst, src, site, rows } => {
                    let value = self.own(code, at, src)?;
                    put!(dst, run.hooks.declassify(&code.sites[site as usize], rows as usize, value)?);
                }
                Op::Currency { dst, src, currency } => {
                    let amount = match get!(src) {
                        Value::Int(amount) => Value::Money { amount: *amount, currency },
                        Value::Forgotten => Value::Forgotten,
                        _ => return Err(Stop::said("money suffix expects an int")),
                    };
                    put!(dst, amount);
                }
                Op::IfMessage { name, other } => {
                    if !run.hooks.is_message(&code.strs[name as usize]) {
                        pc = other as usize;
                    }
                }
                Op::Message { dst, name, first, n } => {
                    let args = self.take_all(at, first, n);
                    put!(dst, run.hooks.message(&code.strs[name as usize], args, run.names)?);
                }
                Op::Least { dst, a, b, min } => {
                    let (a, b) = (get!(a).reveal(), get!(b).reveal());
                    // Of a forgotten value and another, the other.
                    let first = match (a, b) {
                        (Value::Forgotten, _) => false,
                        (_, Value::Forgotten) => true,
                        _ => order(a, b)?.is_le() == min,
                    };
                    put!(dst, if first { a.clone() } else { b.clone() });
                }
                Op::ListOf { src, text } => {
                    if !matches!(get!(src), Value::List(_)) {
                        return Err(Stop::said(&*code.strs[text as usize]));
                    }
                }
                Op::Fail(text) => return Err(Stop::said(&*code.strs[text as usize])),
                Op::Query { dst, at: query, first, n } => {
                    let params = self.take_all(at, first + 1, n);
                    let query = &code.queries[query as usize];
                    let db = &self.frames[at.base + usize::from(first)];
                    put!(dst, run.hooks.query(db, &code.strs[query.sql as usize], params, &query.read)?);
                }
                Op::SecretOr { src, text } => {
                    if !matches!(get!(src), Value::Tag(name) if name.starts_with("secret:")) {
                        return Err(Stop::said(&*code.strs[text as usize]));
                    }
                }
                Op::Outside { dst, at: asked, first, n } => {
                    let args = self.take_all(at, first + 1, n);
                    let asked = &code.outside[asked as usize];
                    let system = &self.frames[at.base + usize::from(first)];
                    let method = &code.strs[asked.method as usize];
                    put!(dst, run.hooks.outside(system, method, args, asked.kind.as_ref(), asked.personal)?);
                }
                Op::Verify { dst, secret, text } => {
                    let (secret, text) = (get!(secret), get!(text));
                    let Value::Text(text) = text else { return Err(Stop::said("verify takes a Text")) };
                    put!(dst, Value::Bool(run.hooks.verify(secret, text)?));
                }
                Op::IdNew { dst } => put!(dst, run.hooks.id_new()?),
                Op::IdParse { dst, src } => {
                    let id = match get!(src).reveal() {
                        Value::Text(given) => Value::id_of_hex(&text::trim(given).to_lowercase()),
                        Value::Forgotten => None,
                        _ => return Err(Stop::said("Id.parse takes a Text")),
                    };
                    put!(dst, id.map_or(Value::None, |id| Value::Some(Arc::new(id))));
                }
                Op::OfKind { dst, kind, asks, src } => put!(dst, of_kind(kind, asks, get!(src).reveal())?),
                Op::Make { dst, make, first, n, name } => {
                    let Some(value) = data::make(make, self.revealed(at, first, n))? else {
                        return Err(Stop::said(&*code.strs[name as usize]));
                    };
                    put!(dst, value);
                }
                Op::Place { dst, src, at: place } => {
                    let value = get!(src);
                    let value = if let Value::Some(inner) = value { inner } else { value };
                    let held = match value.reveal() {
                        Value::None => Value::None,
                        Value::Forgotten => Value::Forgotten,
                        Value::Tuple(items) if (place as usize) < items.len() => items[place as usize].reveal().clone(),
                        other => return Err(Stop::said(format!("{} has no {place}", other.kind_name()))),
                    };
                    put!(dst, held);
                }
                Op::Short { dst, src } => {
                    let short = match get!(src) {
                        Value::Forgotten => Value::Forgotten,
                        id => Value::text(id.short().ok_or_else(|| Stop::said("short is asked of an Id"))?),
                    };
                    put!(dst, short);
                }
                Op::Contains { dst, whole, part } => {
                    let held = match (get!(whole), get!(part)) {
                        (Value::Text(whole), Value::Text(part)) => whole.contains(&**part),
                        (whole, part) if unknown(&[whole, part]) => false,
                        _ => return Err(Stop::said("contains expects text")),
                    };
                    put!(dst, Value::Bool(held));
                }
                Op::Of { dst, names, name } => {
                    let (recv, name) = (get!(names), get!(name));
                    let want = if let Value::Text(want) = name { &**want } else { "" };
                    let Some(Value::List(names)) = recv.field("names") else {
                        return Err(Stop::said("of is not a value expression"));
                    };
                    let times =
                        names.iter().filter(|item| matches!(item, Value::Text(text) if **text == *want)).count();
                    put!(dst, Value::Int(i64::try_from(times).unwrap_or(i64::MAX)));
                }
                Op::Gather => self.gathered.push((Vec::new(), Vec::new())),
                Op::Keep(src) => {
                    let value = self.own(code, at, src)?;
                    let row = self.walks.last().and_then(Cursor::current).cloned().expect("a row");
                    let (rows, each) = self.gathered.last_mut().expect("a map gathers");
                    rows.push(row);
                    each.push(value);
                }
                Op::KeepValue(src) => {
                    let value = self.own(code, at, src)?;
                    self.gathered.last_mut().expect("a map gathers").1.push(value);
                }
                Op::Gathered { dst } => {
                    let (_, each) = self.gathered.pop().expect("a map gathers");
                    put!(dst, Value::List(each.into()));
                }
                Op::Choose { dst, last, by } => {
                    let (rows, held) = self.gathered.pop().expect("a map gathers");
                    let by = (by != NO_FIELD).then(|| &*code.strs[by as usize]);
                    put!(dst, chosen(&rows, &held, last, by)?);
                }
                Op::Totalled(total) => {
                    let (rows, each) = self.gathered.last().expect("a map gathers");
                    run.hooks.on_aggregate(&code.totals[total as usize], rows, each);
                }
                Op::Count { dst } => {
                    let (_, each) = self.gathered.pop().expect("a map gathers");
                    let held = each.iter().filter(|value| value.is_truthy()).count();
                    put!(dst, Value::Int(i64::try_from(held).unwrap_or(i64::MAX)));
                }
                Op::Mean { dst } => {
                    let (_, mut each) = self.gathered.pop().expect("a map gathers");
                    put!(dst, mean(&mut each)?);
                }
                Op::Sum { dst, start } => {
                    let mut total = self.own(code, at, start)?;
                    let (_, each) = self.gathered.pop().expect("a map gathers");
                    for value in each.iter().filter(|value| !unknown(&[value])) {
                        total = bin(Bin::Add, &total, value)?;
                    }
                    put!(dst, total);
                }
                Op::FieldTotal { dst, list, start, field, sum } => {
                    let list = read(&self.frames, &self.walks, &mut self.places, code, at, list)?;
                    let Value::List(rows) = list else { unreachable!("a list totalled") };
                    let total = field_total(&mut self.places, code, rows, &code.consts[start as usize], field, sum)?;
                    put!(dst, total);
                }
                Op::FieldsOf { dst, list, field } => {
                    let list = read(&self.frames, &self.walks, &mut self.places, code, at, list)?;
                    let Value::List(rows) = list else { unreachable!("a list mapped") };
                    let mut fields = Fields::new(code, field);
                    let mut each = Vec::with_capacity(rows.len());
                    for row in rows.runs().flatten() {
                        each.push(fields.of(&mut self.places, row)?.clone());
                    }
                    put!(dst, Value::List(each.into()));
                }
            }
        }
    }
}

// The value an operand is, where it is kept. It is a part of each operation that reads one, but for a field that is not
// where it was the time before.
#[allow(clippy::inline_always)]
#[inline(always)]
fn read<'v>(
    frames: &'v [Value],
    walks: &'v [Cursor<u64, Value>],
    places: &mut [Option<(Arc<Shape>, usize)>],
    code: &'v Code,
    at: At,
    src: Src,
) -> Result<&'v Value, Box<Stop>> {
    match src {
        Src::Slot(slot) | Src::Take(slot) => Ok(&frames[at.base + usize::from(slot)]),
        Src::Const(n) => Ok(&code.consts[n as usize]),
        Src::Row(depth) => Ok(row(walks, at, depth)),
        Src::Field(field) => {
            let held = match code.fields[field as usize].of {
                Src::Row(depth) => row(walks, at, depth),
                Src::Slot(slot) | Src::Take(slot) => &frames[at.base + usize::from(slot)],
                other => unreachable!("a field is of a place or a row, and not of {other:?}"),
            };
            field_ref(places, held, code, field)
        }
    }
}

// The rows a loop comes to next, each asked of the memory before the first is read: the processor waits for them
// together, and not for one after another, which is most of what a loop over more rows than its caches hold costs.
fn ask_for(rows: &[Value]) {
    let held = |row: &&Value| matches!(row, Value::Rec(row) if matches!(row.values().last(), Some(Value::None)));
    std::hint::black_box(rows.iter().filter(held).count());
}

// The row a loop is at.
#[inline]
fn row(walks: &[Cursor<u64, Value>], at: At, depth: u16) -> &Value {
    walks[at.walk + usize::from(depth)].current().expect("a loop is at a row")
}

// Whether a value is of a shape. What reaches only another window is sealed here, and is nothing.
fn is(code: &Code, value: &Value, shape: Asked) -> bool {
    match shape {
        Asked::None => matches!(value, Value::None | Value::Sealed | Value::Forgotten),
        Asked::Some => matches!(value, Value::Some(_)),
        Asked::Ok => matches!(value, Value::Ok(_)),
        Asked::Err => matches!(value, Value::Err(_)),
        Asked::Tag(name) => {
            // What may be missing is the tag when it is there and is it.
            let value = if let Value::Some(held) = value { held } else { value };
            matches!(value, Value::Tag(tag) if *tag == code.strs[name as usize])
        }
    }
}

// The row of a list at a place, or the one that answers to a key.
fn row_at<'v>(rows: &'v List, key: &Value) -> Option<&'v Value> {
    match key {
        Value::Int(n) => usize::try_from(*n).ok().and_then(|at| rows.get(at)),
        _ => rows.find(key).and_then(|slot| rows.row(slot)),
    }
}

// A count of the rows whose field holds, or the sum of their field from a start.
fn field_total(
    places: &mut [Option<(Arc<Shape>, usize)>],
    code: &Code,
    rows: &List,
    start: &Value,
    field: u32,
    sum: bool,
) -> Result<Value, Stop> {
    let mut fields = Fields::new(code, field);
    let mut total = start.clone();
    for row in rows.runs().flatten() {
        let held = fields.of(places, row)?;
        if !sum {
            if held.is_truthy()
                && let Value::Int(n) = &mut total
            {
                *n += 1;
            }
            continue;
        }
        // Two whole numbers, as most totals are, are added in place.
        if let (Value::Int(x), Value::Int(y)) = (&mut total, held)
            && let Some(n) = x.checked_add(*y)
        {
            *x = n;
            continue;
        }
        if let (Value::Float(x), Value::Float(y)) = (&mut total, held)
            && let Some(n) = Float::of(x.get() + y.get())
        {
            *x = n;
            continue;
        }
        total = bin(Bin::Add, &total, held)?;
    }
    Ok(total)
}

// A field of each row of a list read one after another: the place of the field in the shape of the row before, which
// the rows of one kind share, is where it is in the next, found without a look at the machine's places. The list read
// holds the shape, so one at its address is it.
struct Fields<'c> {
    code: &'c Code,
    field: u32,
    last: Option<(*const Shape, usize)>,
}

impl<'c> Fields<'c> {
    fn new(code: &'c Code, field: u32) -> Fields<'c> {
        Fields { code, field, last: None }
    }

    fn of<'v>(&mut self, places: &mut [Option<(Arc<Shape>, usize)>], row: &'v Value) -> Result<&'v Value, Box<Stop>> {
        if let Value::Rec(rec) = row
            && let Some((shape, place)) = self.last
            && std::ptr::eq(shape, Arc::as_ptr(rec.shape()))
        {
            return Ok(rec.values()[place].reveal());
        }
        let held = field_ref(places, row, self.code, self.field)?;
        if let Value::Rec(rec) = row
            && let Some((_, place)) = &places[self.field as usize]
        {
            self.last = Some((Arc::as_ptr(rec.shape()), *place));
        }
        Ok(held)
    }
}

// A field of a value, and of what an Option holds, where the value keeps it: none of none.
#[inline]
fn field_ref<'v>(
    places: &mut [Option<(Arc<Shape>, usize)>],
    value: &'v Value,
    code: &Code,
    field: u32,
) -> Result<&'v Value, Box<Stop>> {
    // The shape kept is held there, so one at its address is it.
    if let Value::Rec(rec) = value
        && let Some((shape, place)) = &places[field as usize]
        && Arc::ptr_eq(shape, rec.shape())
    {
        return Ok(rec.values()[*place].reveal());
    }
    found(places, value, code, field)
}

// The same, of a value of another shape than the last, or of none: found by its name, and its place kept.
#[cold]
#[inline(never)]
fn found<'v>(
    places: &mut [Option<(Arc<Shape>, usize)>],
    value: &'v Value,
    code: &Code,
    field: u32,
) -> Result<&'v Value, Box<Stop>> {
    static NONE: Value = Value::None;
    static FORGOTTEN: Value = Value::Forgotten;
    let FieldCode { name, .. } = code.fields[field as usize];
    let name = &*code.strs[name as usize];
    let value = match value {
        Value::Some(inner) => inner,
        other => other,
    };
    let held = match value {
        Value::None => return Ok(&NONE),
        Value::Forgotten => return Ok(&FORGOTTEN),
        Value::Rec(rec) => rec.shape().position(name).map(|place| {
            places[field as usize] = Some((rec.shape().clone(), place));
            &rec.values()[place]
        }),
        other => other.field(name),
    };
    held.map(Value::reveal).ok_or_else(|| Box::new(Stop::said(format!("missing field {name}"))))
}

// Whether two whole numbers stand as an operator that compares says.
#[inline]
fn holds(op: Bin, x: i64, y: i64) -> bool {
    match op {
        Bin::Lt => x < y,
        Bin::Gt => x > y,
        Bin::Le => x <= y,
        Bin::Ge => x >= y,
        Bin::Eq => x == y,
        Bin::Ne => x != y,
        other => unreachable!("{} compares nothing", other.text()),
    }
}

// An operator of two whole numbers that gives one 64 bits hold: none for any other, which is worked out or said apart.
#[inline]
fn int_math(op: Bin, x: i64, y: i64) -> Option<i64> {
    match op {
        Bin::Add => x.checked_add(y),
        Bin::Sub => x.checked_sub(y),
        Bin::Mul => x.checked_mul(y),
        Bin::Div => x.checked_div(y),
        Bin::Rem => x.checked_rem(y),
        _ => None,
    }
}

// An operator of two whole numbers, as `bin` works it out, or none for one that is not of them alone.
#[inline]
fn int_bin(op: Bin, x: i64, y: i64) -> Option<Result<Value, Stop>> {
    let held = |held: bool| Some(Ok(Value::Bool(held)));
    match op {
        Bin::Add => Some(checked(x.checked_add(y), "+").map(Value::Int)),
        Bin::Sub => Some(checked(x.checked_sub(y), "-").map(Value::Int)),
        Bin::Mul => Some(checked(x.checked_mul(y), "*").map(Value::Int)),
        Bin::Lt => held(x < y),
        Bin::Gt => held(x > y),
        Bin::Le => held(x <= y),
        Bin::Ge => held(x >= y),
        Bin::Eq => held(x == y),
        Bin::Ne => held(x != y),
        // A division by zero is said by `bin`.
        Bin::Div if y != 0 => Some(checked(x.checked_div(y), "/").map(Value::Int)),
        Bin::Rem if y != 0 => Some(Ok(Value::Int(x.wrapping_rem(y)))),
        Bin::BitAnd => Some(Ok(Value::Int(x & y))),
        Bin::BitOr => Some(Ok(Value::Int(x | y))),
        Bin::BitXor => Some(Ok(Value::Int(x ^ y))),
        _ => None,
    }
}

// An operator of two `Float`s, as `bin` works it out, or none for one it is left to: a division, and a result that is
// not finite, which it says.
fn float_bin(op: Bin, x: Float, y: Float) -> Option<Result<Value, Stop>> {
    let held = |held: bool| Some(Ok(Value::Bool(held)));
    let result = match op {
        Bin::Add => x.get() + y.get(),
        Bin::Sub => x.get() - y.get(),
        Bin::Mul => x.get() * y.get(),
        Bin::Lt => return held(x < y),
        Bin::Gt => return held(x > y),
        Bin::Le => return held(x <= y),
        Bin::Ge => return held(x >= y),
        Bin::Eq => return held(x == y),
        Bin::Ne => return held(x != y),
        _ => return None,
    };
    Float::of(result).map(|n| Ok(Value::Float(n)))
}

// An operator of two whole numbers of one width of 32 bits or fewer, as `bin` works it out, or none for one it is left
// to: a wider one, and a result the width does not hold, which it says.
fn fixed_bin(op: Bin, x: Fixed, y: Fixed) -> Option<Result<Value, Stop>> {
    let (left, right) = (x.small()?, y.small()?);
    let result = match op {
        Bin::BitAnd => left & right,
        Bin::BitOr => left | right,
        Bin::BitXor => left ^ right,
        Bin::Lt | Bin::Gt | Bin::Le | Bin::Ge | Bin::Eq | Bin::Ne => {
            return Some(Ok(Value::Bool(holds(op, left, right))));
        }
        _ => int_math(op, left, right)?,
    };
    Fixed::of_small(x.width(), result).map(|result| Ok(Value::Fixed(result)))
}

// Whether a row of the relation ties the person to the row: one whose field `by` names the row, whose `person` is the
// person, and whose role, when roles are asked, is one of them.
fn related(relation: &super::code::RelationCode, rows: &Value, who: &Value, given: &Value) -> bool {
    let who = who.reveal();
    let given = given.reveal();
    let row = if matches!(given, Value::Rec(_)) {
        match given.field("id") {
            Some(id) => id.reveal(),
            None => return false,
        }
    } else {
        given
    };
    let Value::List(ties) = rows else { return false };
    ties.iter().any(|tie| {
        let (Some(by), Some(person)) = (tie.field(&relation.by), tie.field("person")) else { return false };
        if by.reveal() != row || person.reveal() != who {
            return false;
        }
        let Some(roles) = &relation.roles else { return true };
        matches!(tie.field("role").map(Value::reveal), Some(Value::Tag(role)) if roles.iter().any(|one| **one == **role))
    })
}

#[cfg(test)]
mod tests {
    use crate::check::compile::compile;
    use crate::errors::Span;
    use crate::eval::code::Code;
    use crate::eval::machine::Machine;
    use crate::eval::{Hooks, NoHooks, NoNames, Stop};
    use crate::syntax::ast::{Expr, ExprKind, ItemKind};
    use crate::syntax::parser::parse;
    use crate::value::{Currency, Rec, Value};
    use std::collections::HashMap;
    use std::sync::Arc;

    // The value of an expression, read as the body of a pure, as the first build's tests read it.
    fn value(text: &str) -> String {
        let items = parse(&format!("pure p() -> Int {{ {text} }}"), None).expect("it parses");
        let ItemKind::Pure(pure) = &items[0].kind else { panic!("a pure") };
        let mut code = nothing();
        let func = code.add(&pure.body, &[]);
        Machine::new().run(&code, func, Vec::new(), &mut NoHooks, &NoNames).expect("it runs").show()
    }

    #[test]
    fn a_mean_is_to_the_nearest_unit_a_half_up() {
        assert_eq!(value("mean([1, 2]) { x in x }"), "some(2)");
        assert_eq!(value("mean([1, 2, 2]) { x in x }"), "some(2)");
        assert_eq!(value("mean([-1, -2]) { x in x }"), "some(-1)");
        assert_eq!(value("mean([-1, -2, -2]) { x in x }"), "some(-2)");
        assert_eq!(value("mean([100 eur, 200 eur]) { x in x }"), value("some(150 eur)"));
        assert_eq!(value("mean([1 eur, 2 eur]) { x in x }"), value("some(2 eur)"));
        assert_eq!(value("mean([1, 2, 3]) { x in x where x > 5 }"), "none");
    }

    #[test]
    fn a_small_pure_written_where_it_is_called_gives_what_a_call_of_it_gives() {
        // A pure of many parts is called, and one of few is written in its place: `pad` makes any of these the first.
        let program = |pad: &str| {
            format!(
                "pure swap(a: Int, b: Int) -> Int {{ b * 10 + a{pad} }}
pure both(b: Int, a: Int) -> Int {{ swap(a, b) - swap(b, a){pad} }}
pure put(xs: List[Int], x: Int) -> List[Int] {{ if xs.length(){pad} > 2 {{ xs }} else {{ xs + [x, xs.length()] }} }}
pure at(xs: List[Int], n: Int) -> Int {{ if xs[n{pad}] is some(x) and x > n {{ x }} else {{ n }} }}
pure total(xs: List[Int], x: Int) -> Int {{ sum(xs) {{ y in at(xs, y) * x }}{pad} }}
pure all(xs: List[Int]) -> Text {{
  \"{{both(1, 2)}} {{put(put(put(xs, 7), 8), 9).length()}} {{fold(xs, 0) {{ x, y in x + total(xs, swap(y, x)) }}}} {{fold(xs, []) {{ a, x in put(a, at(xs, x)) }}.length()}}\"
}}
"
            )
        };
        let gives = |pad: &str| {
            let prog = compile(parse(&program(pad), None).expect("it parses")).expect("it compiles");
            let code = Code::new(&prog);
            let xs = Value::List([3, 1, 4, 1, 5].map(Value::Int).to_vec().into());
            let func = code.pure("all").expect("the pure");
            Machine::new().run(&code, func, [xs], &mut NoHooks, &NoNames).expect("it runs").show()
        };
        let small = gives("");
        let large = gives(&" + 0".repeat(60));
        assert_eq!(small, large);
        assert!(small.starts_with("-9 5 "), "{small}");
    }

    fn expr(kind: ExprKind) -> Expr {
        Expr { span: Span::default(), kind, level: 0, id: 0 }
    }

    fn name(name: &str) -> Expr {
        expr(ExprKind::Name(name.into()))
    }

    fn nothing() -> Code {
        Code::new(&compile(Vec::new()).expect("a program of nothing"))
    }

    // A window's hooks: a call of `place` is on its way.
    struct Window;

    impl Hooks for Window {
        fn pending(&self, name: &str) -> bool {
            name == "place"
        }
    }

    #[test]
    fn a_condition_names_what_it_finds_when_it_holds() {
        let items =
            parse("pure p(xs: List[Int]) -> Bool { xs[0] is some(first) and first > 1 }", None).expect("it parses");
        let ItemKind::Pure(pure) = &items[0].kind else { panic!("a pure") };
        let mut code = nothing();
        let func = code.add_bound(&pure.body, &["xs"]);
        let list = |n| Value::List(vec![Value::Int(n)].into());
        let mut machine = Machine::new();
        let mut binds = Vec::new();
        assert_eq!(code.binds(func), ["first"]);
        let held = machine.run_bound(&code, func, vec![list(5)], &mut NoHooks, &NoNames, &mut binds).expect("it runs");
        assert_eq!((held, binds.clone()), (Value::Bool(true), vec![Value::Int(5)]));
        let not = machine.run_bound(&code, func, vec![list(1)], &mut NoHooks, &NoNames, &mut binds).expect("it runs");
        assert_eq!((not, binds), (Value::Bool(false), Vec::new()));
    }

    #[test]
    fn a_window_reads_its_texts_its_refusals_and_its_calls_on_their_way() {
        // `t.left(n, n / zero)` of the text "{0} left of {0}", which shows the first argument twice and not the second.
        let divided = ExprKind::Binop { op: "/".into(), a: Box::new(name("n")), b: Box::new(name("zero")) };
        let phrase =
            expr(ExprKind::Phrase { set: "t".into(), key: "left".into(), args: vec![name("n"), expr(divided)] });
        let mut names: HashMap<String, Value> = HashMap::new();
        names.insert(
            "t:t:left".into(),
            Value::List(vec![Value::Int(0), Value::text(" left of "), Value::Int(0)].into()),
        );
        names.insert("n".into(), Value::Int(3));
        names.insert("zero".into(), Value::Int(0));
        names.insert("refusal:place".into(), Value::Some(Arc::new(Value::text("sold out"))));
        let mut code = nothing();
        let mut machine = Machine::new();
        // The second argument, which would divide by zero, is not worked out: the text does not show it.
        let func = code.add(&phrase, &[]);
        assert_eq!(machine.run(&code, func, Vec::new(), &mut Window, &names), Ok(Value::text("3 left of 3")));
        let func = code.add(&expr(ExprKind::Refusal("place".into())), &[]);
        let refusal = machine.run(&code, func, Vec::new(), &mut Window, &names).map(|value| value.show());
        assert_eq!(refusal, Ok("some(sold out)".into()));
        let func = code.add(&expr(ExprKind::Pending("place".into())), &[]);
        assert_eq!(machine.run(&code, func, Vec::new(), &mut Window, &names), Ok(Value::Bool(true)));
        let func = code.add(&expr(ExprKind::Offline), &[]);
        assert_eq!(machine.run(&code, func, Vec::new(), &mut Window, &names), Ok(Value::Bool(false)));
    }

    #[test]
    fn a_person_is_related_to_a_row_by_a_row_of_the_relation() {
        let member = |project: u8, person: u8, role: &str| {
            Value::Rec(Rec::sorted(vec![
                ("project".into(), Value::Id([project; 16])),
                ("person".into(), Value::Id([person; 16])),
                ("role".into(), Value::Tag(role.into())),
            ]))
        };
        let related = |roles: Option<Vec<String>>| {
            expr(ExprKind::Related {
                who: Box::new(name("who")),
                row: Box::new(name("row")),
                relation: "members".into(),
                roles,
                rows: Some(Box::new(name("members"))),
                by: Some("project".into()),
            })
        };
        let mut code = nothing();
        let any = code.add(&related(None), &["who", "row"]);
        let owners = code.add(&related(Some(vec!["Owner".into()])), &["who", "row"]);
        let mut names: HashMap<String, Value> = HashMap::new();
        names.insert("members".into(), Value::List(vec![member(1, 7, "Editor"), member(2, 8, "Owner")].into()));
        let project = |id: u8| Value::Rec(Rec::sorted(vec![("id".into(), Value::Id([id; 16]))]));
        let mut machine = Machine::new();
        let mut ask = |func, who: u8, row: Value| {
            machine.run(&code, func, vec![Value::Id([who; 16]), row], &mut NoHooks, &names).expect("it runs")
        };
        assert_eq!(ask(any, 7, project(1)), Value::Bool(true));
        assert_eq!(ask(any, 7, Value::Id([1; 16])), Value::Bool(true));
        assert_eq!(ask(owners, 7, project(1)), Value::Bool(false));
        assert_eq!(ask(owners, 8, project(2)), Value::Bool(true));
        assert_eq!(ask(any, 8, project(1)), Value::Bool(false));
    }

    #[test]
    fn a_preview_gives_the_pure_its_arguments() {
        let prog = compile(
            parse("pure with_coffee(total: Money[eur]) -> Money[eur] { total + 120 eur }", None).expect("it parses"),
        )
        .expect("it compiles");
        let mut code = Code::new(&prog);
        let preview = expr(ExprKind::Preview {
            name: "with_coffee".into(),
            args: vec![expr(ExprKind::Money { cents: 500, cur: "EUR".into() })],
        });
        let func = code.add(&preview, &[]);
        let shown = Machine::new().run(&code, func, Vec::new(), &mut NoHooks, &NoNames);
        assert_eq!(shown, Ok(Value::Money { amount: 620, currency: Currency::of("EUR").expect("a currency") }));
    }

    #[test]
    fn a_text_over_the_ceiling_stops() {
        let items = parse("pure p(t: Text) -> Text { \"{t}{t}\" }", None).expect("it parses");
        let ItemKind::Pure(pure) = &items[0].kind else { panic!("a pure") };
        let mut code = nothing();
        let func = code.add(&pure.body, &["t"]);
        let ran = Machine::new().run(&code, func, vec![Value::text("a".repeat(2049))], &mut NoHooks, &NoNames);
        assert_eq!(ran, Err(Stop::said("text is over the byte ceiling")));
    }

    // What a body gives of each row, run in one step when it reads a field of the row and nothing else, and step by
    // step when it reads more: `x.n` and `(x).n`, which the compiler does not take for a field of the row.
    fn both(rows: &Value, what: &str) -> (Result<Value, Stop>, Result<Value, Stop>) {
        let run = |body: &str| {
            let items = parse(&format!("pure p(xs: List[Int]) -> Int {{ {} }}", what.replace("BODY", body)), None)
                .expect("it parses");
            let ItemKind::Pure(pure) = &items[0].kind else { panic!("a pure") };
            let mut code = nothing();
            let func = code.add(&pure.body, &["xs"]);
            Machine::new().run(&code, func, vec![rows.clone()], &mut NoHooks, &NoNames)
        };
        (run("x.n"), run("if true { x.n } else { x.n }"))
    }

    #[test]
    fn a_sum_a_count_and_a_map_of_a_field_of_each_row_give_what_the_rows_read_one_by_one_give() {
        let row = |n: Value| Value::Rec(Rec::sorted(vec![("id".into(), Value::Int(1)), ("n".into(), n)]));
        let eur = |amount: i64| Value::Money { amount, currency: Currency::of("EUR").expect("a currency") };
        let lists = [
            vec![row(Value::Int(1)), row(Value::Int(2)), row(Value::Int(-7))],
            vec![row(eur(150)), row(eur(250))],
            vec![row(Value::Int(1)), row(eur(250))],
            vec![row(Value::Bool(true)), row(Value::Bool(false)), Value::Some(Arc::new(row(Value::Bool(true))))],
            vec![row(Value::Int(i64::MAX)), row(Value::Int(1))],
            vec![row(Value::Int(1)), Value::Rec(Rec::sorted(vec![("m".into(), Value::Int(2))]))],
            vec![row(Value::Int(3)), Value::None],
            Vec::new(),
        ];
        for list in lists {
            let rows = Value::List(list.into());
            for what in ["sum(xs, 0) { x in BODY }", "sum(xs, 5 eur) { x in BODY }", "count(xs) { x in BODY }"] {
                let (one, steps) = both(&rows, what);
                assert_eq!(one, steps, "{what} of {}", rows.show());
            }
            let (one, steps) = both(&rows, "map(xs) { x in BODY }");
            assert_eq!(one, steps, "map of {}", rows.show());
        }
    }

    #[test]
    fn a_map_keeps_the_rows_its_where_keeps_as_a_sum_does() {
        assert_eq!(value("map([1, 2, 3, 4]) { x in x * 10 where x > 2 }"), "[30, 40]");
        assert_eq!(value("map([1, 2]) { x in x where x > 5 }"), "[]");
    }
}

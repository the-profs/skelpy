//! The virtual machine: it runs a function of the code on a stack of values, each name of the function a place in its
//! frame, and asks the hooks and the names for what the code does not hold.

use super::code::{Code, Func, NO_FIELD, Op};
use super::data;
use super::library::{Bin, bin, checked, chosen, library, mean, of_kind, one, order};
use super::{Global, Hooks, Names, Stop};
use crate::text;
use crate::value::key::map_of;
use crate::value::number::Float;
use crate::value::tree::Cursor;
use crate::value::{Rec, Shape, Value};
use std::sync::Arc;

/// A machine, which keeps its stack between runs so a run does not make one.
#[derive(Default)]
pub struct Machine {
    stack: Vec<Value>,
    frames: Vec<Value>,
    gathered: Vec<(Vec<Value>, Vec<Value>)>,
    // The walks of the lists the loops being run go over, the innermost last.
    walks: Vec<Cursor<u64, Value>>,
    depth: usize,
    // For each name of a field the code reads, the shape of the record it was last read of and its place there: a
    // loop over rows of one kind finds each field where it found it the row before, without comparing names. They are
    // of the code it ran last, by its serial, whose names are at their places.
    places: Vec<Option<(Arc<Shape>, usize)>>,
    serial: u64,
}

// What a run reads: the code, the hooks, and the names.
struct Run<'r> {
    code: &'r Code,
    hooks: &'r mut dyn Hooks,
    names: &'r dyn Names,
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
        self.stack.clear();
        self.frames.clear();
        self.gathered.clear();
        self.walks.clear();
        self.depth = 0;
        if self.serial != code.serial {
            self.places.clear();
            self.serial = code.serial;
        }
        let mut run = Run { code, hooks, names };
        let f = &code.funcs[func];
        let base = self.enter(f, args);
        self.exec(&mut run, f, base, 0, f.ops.len())?;
        Ok(self.stack.pop().expect("a function leaves its value"))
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

    // A frame for a function, its parameters given: where it starts.
    fn enter(&mut self, f: &Func, args: impl IntoIterator<Item = Value>) -> usize {
        let base = self.frames.len();
        self.frames.resize(base + f.slots, Value::None);
        // A parameter not given is none.
        for (at, arg) in args.into_iter().take(f.params).enumerate() {
            self.frames[base + at] = arg;
        }
        base
    }

    fn pop(&mut self) -> Value {
        self.stack.pop().expect("an operation finds its values on the stack")
    }

    fn pop_n(&mut self, n: u32) -> Vec<Value> {
        let at = self.stack.len() - n as usize;
        self.stack.split_off(at)
    }

    fn slot(&mut self, base: usize, slot: u16) -> &mut Value {
        &mut self.frames[base + usize::from(slot)]
    }

    fn text_held(run: &Run, text: &str) -> Result<(), Stop> {
        if text.len() > run.hooks.text_max() {
            return Err(Stop::said("text is over the byte ceiling"));
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    fn exec(&mut self, run: &mut Run, f: &Func, base: usize, mut pc: usize, end: usize) -> Result<(), Stop> {
        let code = run.code;
        while pc < end {
            let op = f.ops[pc];
            pc += 1;
            match op {
                Op::Push(at) => self.stack.push(code.consts[at as usize].clone()),
                Op::Text(at) => {
                    let value = code.consts[at as usize].clone();
                    if let Value::Text(text) = &value {
                        Self::text_held(run, text)?;
                    }
                    self.stack.push(value);
                }
                Op::Interp(at) => {
                    let pieces = &code.interps[at as usize];
                    let holes = pieces.iter().filter(|piece| piece.is_none()).count();
                    let values = self.pop_n(u32::try_from(holes).expect("few holes"));
                    let mut values = values.iter();
                    let mut out = String::new();
                    for piece in pieces {
                        match piece {
                            Some(lit) => out.push_str(&code.strs[*lit as usize]),
                            None => out.push_str(&values.next().expect("a hole's value").show()),
                        }
                    }
                    Self::text_held(run, &out)?;
                    self.stack.push(Value::text(out));
                }
                Op::Load(slot) => {
                    let value = self.slot(base, slot).clone();
                    self.stack.push(value);
                }
                Op::Store(slot) => {
                    let value = self.pop();
                    *self.slot(base, slot) = value;
                }
                Op::Name { global, tag } => {
                    let name = &*code.globals()[global as usize];
                    run.hooks.read(Global { at: global, name });
                    // Inside an organisation, anyone is anyone who belongs to it, so a guest's call or window reads it
                    // false.
                    let value = match run.names.value(Global { at: global, name }) {
                        Some(value) => value.clone(),
                        None if name == "anyone" => Value::Bool(true),
                        None if tag => Value::Tag(code.globals()[global as usize].clone()),
                        None => return Err(Stop::said(format!("unknown name {name}"))),
                    };
                    self.stack.push(value);
                }
                Op::Pending(name) => self.stack.push(Value::Bool(run.hooks.pending(&code.strs[name as usize]))),
                Op::Refusal(name) => {
                    let refusal = Global { at: name, name: &code.globals()[name as usize] };
                    self.stack.push(run.names.value(refusal).cloned().unwrap_or(Value::None));
                }
                Op::Offline => self.stack.push(Value::Bool(run.hooks.offline())),
                Op::Phrase(at) => {
                    let phrase = &code.phrases[at as usize];
                    let mut out = String::new();
                    let key = Global { at: phrase.key, name: &code.globals()[phrase.key as usize] };
                    if let Some(Value::List(parts)) = run.names.value(key).cloned() {
                        for part in parts.iter() {
                            match part {
                                // An argument the text names and the call does not give shows nothing.
                                Value::Int(n) => {
                                    if let Some((start, stop)) =
                                        usize::try_from(*n).ok().and_then(|n| phrase.args.get(n))
                                    {
                                        self.exec(run, f, base, *start, *stop)?;
                                        out.push_str(&self.pop().show());
                                    }
                                }
                                Value::Text(text) => out.push_str(text),
                                _ => {}
                            }
                        }
                    }
                    self.stack.push(Value::text(out));
                    pc = phrase.after as usize;
                }
                Op::Forgotten => {
                    let who = self.pop();
                    self.stack.push(Value::Bool(run.hooks.forgotten(&who)));
                }
                Op::Related(at) => {
                    let given = self.pop();
                    let who = self.pop();
                    let rows = self.pop();
                    self.stack.push(Value::Bool(related(&code.relations[at as usize], &rows, &who, &given)));
                }
                Op::Some => {
                    let value = self.pop();
                    self.stack.push(Value::Some(Arc::new(value)));
                }
                Op::IsNone => {
                    let value = self.pop();
                    // What reaches only another window is sealed here, and is nothing.
                    self.stack.push(Value::Bool(matches!(value, Value::None | Value::Sealed)));
                }
                Op::IsSome => {
                    let value = self.pop();
                    self.stack.push(Value::Bool(matches!(value, Value::Some(_))));
                }
                Op::IsTag(name) => {
                    let value = self.pop();
                    let held = matches!(&value, Value::Tag(tag) if *tag == code.strs[name as usize]);
                    self.stack.push(Value::Bool(held));
                }
                Op::BindSome(slot) => {
                    let value = self.pop();
                    let held = if let Value::Some(inner) = value {
                        *self.slot(base, slot) = Arc::unwrap_or_clone(inner);
                        true
                    } else {
                        false
                    };
                    self.stack.push(Value::Bool(held));
                }
                Op::Jump(to) => pc = to as usize,
                Op::JumpUnless(to) => {
                    if !self.pop().is_truthy() {
                        pc = to as usize;
                    }
                }
                Op::AndElse(to) => {
                    if !self.pop().is_truthy() {
                        self.stack.push(Value::Bool(false));
                        pc = to as usize;
                    }
                }
                Op::OrElse(to) => {
                    if self.pop().is_truthy() {
                        self.stack.push(Value::Bool(true));
                        pc = to as usize;
                    }
                }
                Op::Truth | Op::Not => {
                    let held = self.pop().is_truthy();
                    self.stack.push(Value::Bool(if matches!(op, Op::Not) { !held } else { held }));
                }
                Op::One(op) => {
                    let value = one(op, &self.pop())?;
                    self.stack.push(value);
                }
                Op::Bin(op) => {
                    let b = self.pop();
                    let top = self.stack.last_mut().expect("an operator finds its values on the stack");
                    // Two whole numbers, the most of what a program works out, are worked out in place.
                    if let (Value::Int(x), Value::Int(y)) = (&*top, &b)
                        && let Some(n) = int_bin(op, *x, *y)
                    {
                        *top = n?;
                        continue;
                    }
                    if let (Value::Float(x), Value::Float(y)) = (&*top, &b)
                        && let Some(n) = float_bin(op, *x, *y)
                    {
                        *top = n?;
                        continue;
                    }
                    let a = std::mem::take(top);
                    *top = bin(op, &a, &b)?;
                }
                Op::Server(text) => {
                    if !run.hooks.server() {
                        return Err(Stop::said(&*code.strs[text as usize]));
                    }
                }
                Op::Declassify(site, rows) => {
                    let value = self.pop();
                    let value = run.hooks.declassify(&code.sites[site as usize], rows as usize, value)?;
                    self.stack.push(value);
                }
                Op::Field { name, blank, end } => {
                    let value = self.pop();
                    if let Some(field) = field_of(&mut self.places, &value, &code.strs[name as usize], name, blank)? {
                        self.stack.push(field);
                        pc = end as usize;
                    }
                }
                Op::LocalField { slot, name, blank, end } => {
                    // A field of a name of the frame is read where the name is kept, and only the field is copied.
                    let value = &self.frames[base + usize::from(slot)];
                    if let Some(field) = field_of(&mut self.places, value, &code.strs[name as usize], name, blank)? {
                        self.stack.push(field);
                        pc = end as usize;
                    }
                }
                Op::Int(n) => self.stack.push(Value::Int(n)),
                Op::Index => {
                    let key = self.pop();
                    let list = self.pop();
                    let Value::List(rows) = list else {
                        self.stack.push(data::at(list.reveal(), key.reveal()).unwrap_or(Ok(Value::None))?);
                        continue;
                    };
                    let row = match &key {
                        Value::Int(n) => usize::try_from(*n).ok().and_then(|at| rows.get(at)),
                        _ => rows.find(&key).and_then(|slot| rows.row(slot)),
                    };
                    self.stack.push(row.map_or(Value::None, |row| Value::Some(Arc::new(row.clone()))));
                }
                Op::List(n) => {
                    let items = self.pop_n(n);
                    self.stack.push(Value::List(items.into()));
                }
                Op::Currency(cur) => {
                    let Value::Int(amount) = self.pop() else {
                        return Err(Stop::said("money suffix expects an int"));
                    };
                    self.stack.push(Value::Money { amount, currency: cur });
                }
                Op::Record(at) => {
                    let record = &code.records[at as usize];
                    // The fields in the order the compiler sorted them, each with the value it was given last, taken
                    // from where it is on the stack.
                    let first = self.stack.len() - record.given as usize;
                    let fields = record
                        .fields
                        .iter()
                        .map(|(field, given)| (field.clone(), std::mem::take(&mut self.stack[first + given])))
                        .collect();
                    self.stack.truncate(first);
                    let ty = Some((record.name.clone(), run.hooks.version(&record.name).unwrap_or(1)));
                    self.stack.push(Value::Rec(Rec::new(fields, ty)));
                }
                Op::IfMessage { name, other } => {
                    if !run.hooks.is_message(&code.strs[name as usize]) {
                        pc = other as usize;
                    }
                }
                Op::Message { name, n } => {
                    let args = self.pop_n(n);
                    let value = run.hooks.message(&code.strs[name as usize], args, run.names)?;
                    self.stack.push(value);
                }
                Op::Least(min) => {
                    let b = self.pop().reveal().clone();
                    let a = self.pop().reveal().clone();
                    let less = order(&a, &b)?.is_le();
                    self.stack.push(if less == min { a } else { b });
                }
                Op::ListOf(text) => {
                    if !matches!(self.stack.last(), Some(Value::List(_))) {
                        return Err(Stop::said(&*code.strs[text as usize]));
                    }
                }
                Op::Append => {
                    let item = self.pop();
                    let Value::List(items) = self.pop() else { unreachable!("append is given a list") };
                    self.stack.push(Value::List(items.iter().cloned().chain([item]).collect()));
                }
                Op::Call { func, n } => {
                    let callee = &code.funcs[func as usize];
                    if run.hooks.pure_depth().is_some_and(|depth| self.depth >= depth) {
                        return Err(Stop::said(format!("{} calls pures too deep", callee.name)));
                    }
                    // The arguments go from the stack to the callee's frame, as its first names.
                    let inner = self.frames.len();
                    let given = self.stack.len() - n as usize;
                    self.frames.extend(self.stack.drain(given..));
                    self.frames.resize(inner + callee.slots, Value::None);
                    self.depth += 1;
                    self.exec(run, callee, inner, 0, callee.ops.len())?;
                    self.depth -= 1;
                    self.frames.truncate(inner);
                }
                Op::Fail(text) => return Err(Stop::said(&*code.strs[text as usize])),
                Op::Query { sql, read, n } => {
                    let params = self.pop_n(n);
                    let db = self.pop();
                    let read = &code.reads[read as usize];
                    let value = run.hooks.query(&db, &code.strs[sql as usize], params, read)?;
                    self.stack.push(value);
                }
                Op::SecretOr(text) => {
                    if !matches!(self.stack.last(), Some(Value::Tag(name)) if name.starts_with("secret:")) {
                        return Err(Stop::said(&*code.strs[text as usize]));
                    }
                }
                Op::Outside { method, kind, n, personal } => {
                    let args = self.pop_n(n);
                    let system = self.pop();
                    let kind = code.kinds[kind as usize].as_ref();
                    let value = run.hooks.outside(&system, &code.strs[method as usize], args, kind, personal)?;
                    self.stack.push(value);
                }
                Op::Verify => {
                    let Value::Text(text) = self.pop() else { return Err(Stop::said("verify takes a Text")) };
                    let secret = self.pop();
                    let held = run.hooks.verify(&secret, &text)?;
                    self.stack.push(Value::Bool(held));
                }
                Op::IdNew => {
                    let id = run.hooks.id_new()?;
                    self.stack.push(id);
                }
                Op::IdParse => {
                    let Value::Text(given) = self.pop().reveal().clone() else {
                        return Err(Stop::said("Id.parse takes a Text"));
                    };
                    let id = Value::id_of_hex(&text::trim(&given).to_lowercase());
                    self.stack.push(id.map_or(Value::None, |id| Value::Some(Arc::new(id))));
                }
                Op::OfKind { kind, asks } => {
                    let value = of_kind(kind, asks, self.pop().reveal())?;
                    self.stack.push(value);
                }
                Op::Make { make, n, name } => {
                    let args: Vec<Value> = self.pop_n(u32::from(n)).iter().map(|arg| arg.reveal().clone()).collect();
                    let Some(value) = data::make(make, &args)? else {
                        return Err(Stop::said(&*code.strs[name as usize]));
                    };
                    self.stack.push(value);
                }
                Op::Tuple(n) => {
                    let items = self.pop_n(n);
                    self.stack.push(Value::Tuple(items.into()));
                }
                Op::Entries(n) => {
                    let mut all = self.pop_n(n * 2).into_iter();
                    let mut entries = Vec::with_capacity(n as usize);
                    while let (Some(at), Some(value)) = (all.next(), all.next()) {
                        entries.push((data::key(&at)?, value));
                    }
                    self.stack.push(Value::Map(map_of(entries)));
                }
                Op::Place(at) => {
                    let value = self.pop();
                    let value = if let Value::Some(inner) = &value { inner } else { &value };
                    let held = match value.reveal() {
                        Value::None => Value::None,
                        Value::Tuple(items) if (at as usize) < items.len() => items[at as usize].reveal().clone(),
                        other => return Err(Stop::said(format!("{} has no {at}", other.kind_name()))),
                    };
                    self.stack.push(held);
                }
                Op::Short => {
                    let short = self.pop().short().ok_or_else(|| Stop::said("short is asked of an Id"))?;
                    self.stack.push(Value::text(short));
                }
                Op::Library { lib, n, name } => {
                    let args: Vec<Value> = self.pop_n(u32::from(n)).iter().map(|arg| arg.reveal().clone()).collect();
                    let recv = self.pop();
                    let Some(value) = library(recv.reveal(), lib, &args)? else {
                        return Err(Stop::said(&*code.strs[name as usize]));
                    };
                    self.stack.push(value);
                }
                Op::Contains => {
                    let part = self.pop();
                    let whole = self.pop();
                    let (Value::Text(whole), Value::Text(part)) = (whole, part) else {
                        return Err(Stop::said("contains expects text"));
                    };
                    self.stack.push(Value::Bool(whole.contains(&*part)));
                }
                Op::Of => {
                    let name = self.pop();
                    let recv = self.pop();
                    let want = if let Value::Text(want) = &name { &**want } else { "" };
                    let Some(Value::List(names)) = recv.field("names") else {
                        return Err(Stop::said("of is not a value expression"));
                    };
                    let times =
                        names.iter().filter(|item| matches!(item, Value::Text(text) if **text == *want)).count();
                    self.stack.push(Value::Int(i64::try_from(times).unwrap_or(i64::MAX)));
                }
                Op::Walk => {
                    let Value::List(rows) = self.pop() else { unreachable!("a list walked") };
                    self.walks.push(rows.cursor());
                }
                Op::Next { item, exit } => {
                    if let Some(row) = self.walks.last_mut().expect("a walk").next() {
                        *self.slot(base, item) = row;
                    } else {
                        self.walks.pop();
                        pc = exit as usize;
                    }
                }
                Op::Gather => self.gathered.push((Vec::new(), Vec::new())),
                Op::Keep(item) => {
                    let value = self.pop();
                    let row = self.slot(base, item).clone();
                    let (rows, each) = self.gathered.last_mut().expect("a map gathers");
                    rows.push(row);
                    each.push(value);
                }
                Op::Gathered => {
                    let (_, each) = self.gathered.pop().expect("a map gathers");
                    self.stack.push(Value::List(each.into()));
                }
                Op::Choose { last, by } => {
                    let (rows, held) = self.gathered.pop().expect("a map gathers");
                    let by = (by != NO_FIELD).then(|| &*code.strs[by as usize]);
                    self.stack.push(chosen(&rows, &held, last, by)?);
                }
                Op::Totalled(at) => {
                    let (rows, each) = self.gathered.last().expect("a map gathers");
                    run.hooks.on_aggregate(&code.totals[at as usize], rows, each);
                }
                Op::Count => {
                    let (_, each) = self.gathered.pop().expect("a map gathers");
                    let held = each.iter().filter(|value| value.is_truthy()).count();
                    self.stack.push(Value::Int(i64::try_from(held).unwrap_or(i64::MAX)));
                }
                Op::Mean => {
                    let (_, each) = self.gathered.pop().expect("a map gathers");
                    self.stack.push(mean(&each)?);
                }
                Op::Sum => {
                    let start = self.pop();
                    let (_, each) = self.gathered.pop().expect("a map gathers");
                    let mut total = start;
                    for value in each {
                        total = bin(Bin::Add, &total, &value)?;
                    }
                    self.stack.push(total);
                }
                Op::KeepValue => {
                    let value = self.pop();
                    self.gathered.last_mut().expect("a map gathers").1.push(value);
                }
                Op::Tally(total) => {
                    if self.pop().is_truthy()
                        && let Value::Int(n) = self.slot(base, total)
                    {
                        *n += 1;
                    }
                }
                Op::FieldTotal { name, sum } => {
                    let start = self.pop();
                    let Value::List(rows) = self.pop() else { unreachable!("a list totalled") };
                    let mut fields = Fields::new(&code.strs[name as usize], name);
                    let mut total = start;
                    for row in rows.runs().flatten() {
                        let held = fields.of(&mut self.places, row)?;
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
                    self.stack.push(total);
                }
                Op::FieldsOf(name) => {
                    let Value::List(rows) = self.pop() else { unreachable!("a list mapped") };
                    let mut fields = Fields::new(&code.strs[name as usize], name);
                    let mut each = Vec::with_capacity(rows.len());
                    for row in rows.runs().flatten() {
                        each.push(fields.of(&mut self.places, row)?.clone());
                    }
                    self.stack.push(Value::List(each.into()));
                }
                Op::AddTo(total) => {
                    let value = self.pop();
                    let held = self.slot(base, total);
                    // Two whole numbers, as most totals are, are added in place.
                    if let (Value::Int(x), Value::Int(y)) = (&*held, &value)
                        && let Some(n) = int_bin(Bin::Add, *x, *y)
                    {
                        *held = n?;
                        continue;
                    }
                    if let (Value::Float(x), Value::Float(y)) = (&mut *held, &value)
                        && let Some(n) = Float::of(x.get() + y.get())
                    {
                        *x = n;
                        continue;
                    }
                    let before = std::mem::take(held);
                    *self.slot(base, total) = bin(Bin::Add, &before, &value)?;
                }
            }
        }
        Ok(())
    }
}

// A field of a value, and of what an Option holds: none of none; nothing when it is forgotten and the code that
// follows says what it reads as, which the checker wrote: a forgotten value no longer counts.
fn field_of(
    places: &mut Vec<Option<(Arc<Shape>, usize)>>,
    value: &Value,
    name: &str,
    at: u32,
    blank: bool,
) -> Result<Option<Value>, Stop> {
    let field = field_ref(places, value, name, at)?;
    if blank && matches!(field, Value::Forgotten) {
        return Ok(None);
    }
    Ok(Some(field.clone()))
}

// A field of each row of a list read one after another: the place of the field in the shape of the row before, which
// the rows of one kind share, is where it is in the next, found without a look at the machine's places. The list read
// holds the shape, so one at its address is it.
struct Fields<'n> {
    name: &'n str,
    at: u32,
    last: Option<(*const Shape, usize)>,
}

impl<'n> Fields<'n> {
    fn new(name: &'n str, at: u32) -> Fields<'n> {
        Fields { name, at, last: None }
    }

    fn of<'v>(&mut self, places: &mut Vec<Option<(Arc<Shape>, usize)>>, row: &'v Value) -> Result<&'v Value, Stop> {
        if let Value::Rec(rec) = row
            && let Some((shape, place)) = self.last
            && std::ptr::eq(shape, Arc::as_ptr(rec.shape()))
        {
            return Ok(rec.values()[place].reveal());
        }
        let held = field_ref(places, row, self.name, self.at)?;
        if let Value::Rec(rec) = row
            && let Some(Some((_, place))) = places.get(self.at as usize)
        {
            self.last = Some((Arc::as_ptr(rec.shape()), *place));
        }
        Ok(held)
    }
}

// A field of a value, and of what an Option holds, where the value keeps it: none of none.
fn field_ref<'v>(
    places: &mut Vec<Option<(Arc<Shape>, usize)>>,
    value: &'v Value,
    name: &str,
    at: u32,
) -> Result<&'v Value, Stop> {
    static NONE: Value = Value::None;
    let value = match value {
        Value::Some(inner) => inner,
        other => other,
    };
    let found = match value {
        Value::None => return Ok(&NONE),
        Value::Rec(rec) => place_in(places, rec, name, at as usize).map(|place| &rec.values()[place]),
        other => other.field(name),
    };
    found.map(Value::reveal).ok_or_else(|| Stop::said(format!("missing field {name}")))
}

// The place of a field in a record: where it was in the last record of the same shape, or found by its name and kept.
fn place_in(places: &mut Vec<Option<(Arc<Shape>, usize)>>, rec: &Rec, name: &str, at: usize) -> Option<usize> {
    // The shape kept is held here, so one at its address is it, and the name of the code run is where it was.
    if let Some(Some((shape, place))) = places.get(at)
        && Arc::ptr_eq(shape, rec.shape())
    {
        return Some(*place);
    }
    let place = rec.shape().position(name)?;
    if places.len() <= at {
        places.resize(at + 1, None);
    }
    places[at] = Some((rec.shape().clone(), place));
    Some(place)
}

// An operator of two whole numbers, as `bin` works it out, or none for one that is not of them alone.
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

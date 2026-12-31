//! What a machine does of the operations programs do less often than they work out and compare numbers, move values, turn
//! loops, and call: what makes a value that holds others or a text, what reads and changes a collection, the library, and
//! what is asked of the server or of the window. They are apart from the loop that runs a function (`machine`), which the
//! processor then keeps what it needs of at hand.

use super::code::{Code, CopyCode, Op, Piece, Src};
use super::data::{self, Ask};
use super::library::{
    Bin, Lib, bin, compared, depth, goes_before, hashed, held_bytes, library, mean, of_kind, one, order, step,
    steps_of, taken_apart, unknown, walked, whole, written,
};
use super::lists;
use super::machine::{At, Copied, Machine, Run};
use super::read::{Fields, at_key, field_ref, field_total, is, read};
use super::texts::{Matching, matched, woven};
use super::{Global, Stop};
use crate::bounds::TEXT_BYTES_MOST;
use crate::text;
use crate::value::codec::{VALUE_DEPTH, too_deep};
use crate::value::func::Func as Function;
use crate::value::json::{Extra, How, Private, write_json};
use crate::value::key::map_of;
use crate::value::tree::Tree;
use crate::value::{Held, Rec, Shape, Value};
use crate::wire::rows_name;
use std::borrow::Cow;
use std::fmt::Write;
use std::sync::Arc;

// The value an operand is, where it is kept.
macro_rules! get {
    ($machine:ident, $code:expr, $at:expr, $src:expr) => {
        read(&$machine.frames[$at.base..], &$machine.walks, &mut $machine.places, $code, $at, $src)?
    };
}

// A value put in a place of the frame.
macro_rules! put {
    ($machine:ident, $at:expr, $dst:expr, $value:expr) => {{
        let value = $value;
        $machine.frames[$at.base + usize::from($dst)] = value;
    }};
}

// So many steps, of those left.
macro_rules! step {
    ($machine:ident, $n:expr) => {{
        let n = $n;
        step(&mut $machine.left, n)?;
    }};
}

impl Machine {
    // A record written from another, with the values in places from `first` in the fields it says. One of the names and
    // the version the record has is copied whole; of any other, each field is read by its name.
    fn copied(&mut self, code: &Code, copy: u32, version: i64, of: Value, first: usize) -> Result<Rec, Stop> {
        let CopyCode { made, rest } = &code.copies[copy as usize];
        let said = usize::from(made.given);
        let known = &mut self.copies[copy as usize];
        if let Value::Rec(rec) = &of
            && !matches!(known, Some(last) if last.version == version && Arc::ptr_eq(&last.shape, rec.shape()))
        {
            let is_whole = matches!(rec.ty(), Some((name, last)) if *name == made.name && *last == version)
                && rec.len() == made.fields.len();
            let names = made.fields.iter().filter(|(_, at)| *at < said);
            let mut places = vec![None; said];
            names.for_each(|(name, at)| places[*at] = rec.shape().position(name));
            let places: Option<Box<[usize]>> = places.into_iter().collect();
            let shape = rec.shape().clone();
            *known = places.filter(|_| is_whole).map(|places| Copied { version, shape, places });
        }
        match (of, known) {
            (Value::Rec(rec), Some(Copied { places, .. })) => {
                Ok(rec.with_taken(places, &mut self.frames[first..first + said]))
            }
            (of, _) => {
                let read = rest.iter().map(|field| Ok(field_ref(&mut self.places, &of, code, *field)?.clone()));
                let rest = read.collect::<Result<Vec<Value>, Box<Stop>>>()?;
                let mut given = self.frames[first..first + said].iter_mut().map(std::mem::take).collect::<Vec<_>>();
                given.extend(rest);
                let names: Vec<&Arc<str>> = made.fields.iter().map(|(name, _)| name).collect();
                let shape = Shape::of(&names, Some(&(made.name.clone(), version)));
                Ok(Rec::of(shape, made.fields.iter().map(|(_, at)| std::mem::take(&mut given[*at]))))
            }
        }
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

    // What a value that is some, or ok, holds, to a place: whether it is one (`Op::BindSome`).
    #[inline(never)]
    pub(super) fn bind_some(&mut self, code: &Code, at: At, dst: u16, src: Src) -> Result<bool, Box<Stop>> {
        if !matches!(get!(self, code, at, src), Value::Some(_) | Value::Ok(_)) {
            return Ok(false);
        }
        // What nothing else holds is moved out, and changed where it is after.
        let (Value::Some(inner) | Value::Ok(inner)) = self.own(code, at, src)? else { unreachable!("held") };
        put!(self, at, dst, Arc::unwrap_or_clone(inner));
        Ok(true)
    }

    // What a value of a tag holds, to places one after another: whether it is of it (`Op::BindHeld`).
    #[inline(never)]
    pub(super) fn bind_held(
        &mut self,
        code: &Code,
        at: At,
        src: Src,
        bound: u32,
        first: u16,
    ) -> Result<bool, Box<Stop>> {
        let bound = &code.helds[bound as usize];
        let value = match get!(self, code, at, src) {
            // What may be missing is of the tag when it is there and is of it, as `is` asks.
            Value::Some(held) => &**held,
            value => value,
        };
        let Value::Held(held) = value else {
            return Ok(false);
        };
        if *held.tag() != code.strs[bound.tag as usize] {
            return Ok(false);
        }
        step!(self, u64::from(bound.n));
        let held = match self.own(code, at, src)? {
            Value::Held(held) => held,
            Value::Some(inner) => match Arc::unwrap_or_clone(inner) {
                Value::Held(held) => held,
                _ => unreachable!("held"),
            },
            _ => unreachable!("held"),
        };
        let first = at.base + usize::from(first);
        held.each(|n, value| self.frames[first + n] = value);
        Ok(true)
    }

    // What a list or a map has at a key, to a place: whether it has it (`Op::BindAt`).
    #[inline(never)]
    pub(super) fn bind_at(&mut self, code: &Code, at: At, dst: u16, held: Src, key: Src) -> Result<bool, Box<Stop>> {
        let found = at_key(get!(self, code, at, held), get!(self, code, at, key), &mut self.left)?;
        match found {
            Some(value) => put!(self, at, dst, value),
            None => return Ok(false),
        }
        Ok(true)
    }

    // A method of the library, and its name (`Op::Library`).
    #[inline(never)]
    pub(super) fn library(
        &mut self,
        code: &Code,
        at: At,
        dst: u16,
        recv: Src,
        (lib, name): (Lib, u32),
        (first, n): (u16, u8),
    ) -> Result<(), Box<Stop>> {
        // A list, a map, or a set changed is the operand's to take, so one nothing else holds is changed where it is.
        if let Lib::Data(what @ (Ask::With | Ask::Without)) = lib {
            let recv = self.own(code, at, recv)?;
            let recv = if let Value::Personal(_) = recv { recv.reveal().clone() } else { recv };
            step!(self, walked(&recv, lib, self.revealed(at, first, n)));
            let made = match recv {
                Value::List(items) => lists::changed(items, self.revealed(at, first, n))?,
                recv => data::changed(recv, what, self.revealed(at, first, n))?,
            };
            match made {
                Some(value) => put!(self, at, dst, value),
                None => return Err(Stop::said(&*code.strs[name as usize]).into()),
            }
            return Ok(());
        }
        self.revealed(at, first, n);
        let recv = get!(self, code, at, recv).reveal();
        let first = at.base + usize::from(first);
        let args = &self.frames[first..first + usize::from(n)];
        step!(self, walked(recv, lib, args));
        let Some(value) = library(recv, lib, args, &mut self.left)? else {
            return Err(Stop::said(&*code.strs[name as usize]).into());
        };
        put!(self, at, dst, value);
        Ok(())
    }

    // A value kept when it goes before the one that is, with what each goes by, which is none before the first
    // (`Op::Best`).
    #[inline(never)]
    pub(super) fn best(
        &mut self,
        code: &Code,
        at: At,
        kept: u16,
        (value, key): (Src, Src),
        last: bool,
    ) -> Result<(), Box<Stop>> {
        let key = get!(self, code, at, key).clone();
        let kept = at.base + usize::from(kept);
        let before = &self.frames[kept + 1];
        let better = matches!(before, Value::None) || {
            step!(self, compared(&key, before));
            goes_before(&key, before, last)?
        };
        if better {
            self.frames[kept] = self.own(code, at, value)?;
            self.frames[kept + 1] = key;
        }
        Ok(())
    }

    // A value after a list (`Op::Append`).
    #[inline(never)]
    pub(super) fn append(&mut self, code: &Code, at: At, dst: u16, list: Src, item: Src) -> Result<(), Box<Stop>> {
        step!(self, 1);
        let item = self.own(code, at, item)?;
        match self.own(code, at, list)? {
            Value::List(items) => put!(self, at, dst, Value::List(items.pushed(item))),
            other => put!(self, at, dst, bin(Bin::Add, &other, &Value::List(vec![item].into()), &mut self.left)?),
        }
        Ok(())
    }

    // A record of the values in places one after another (`Op::Record`).
    #[inline(never)]
    pub(super) fn record(&mut self, run: &Run, at: At, dst: u16, record: u32, first: u16) -> Result<(), Box<Stop>> {
        let code = run.code;
        let made = &code.records[record as usize];
        step!(self, u64::from(made.given));
        let version = run.hooks.version(&made.name);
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
        let row = Value::Rec(Rec::of(shape, values));
        // Of a kind that holds its own, how deep it nests is found from what it holds, each of which says
        // its own depth.
        if made.nests && depth(&row, &mut self.left)? > VALUE_DEPTH {
            return Err(Stop::said(format!("{} {}", made.name, too_deep())).into());
        }
        put!(self, at, dst, row);
        Ok(())
    }

    // A record written from another (`Op::Copy`).
    #[inline(never)]
    pub(super) fn copy(
        &mut self,
        run: &Run,
        at: At,
        dst: u16,
        of: Src,
        copy: u32,
        first: u16,
    ) -> Result<(), Box<Stop>> {
        let code = run.code;
        let CopyCode { made, .. } = &code.copies[copy as usize];
        step!(self, made.fields.len() as u64);
        let version = run.hooks.version(&made.name);
        let of = self.own(code, at, of)?;
        let row = Value::Rec(self.copied(code, copy, version, of, at.base + usize::from(first))?);
        if made.nests && depth(&row, &mut self.left)? > VALUE_DEPTH {
            return Err(Stop::said(format!("{} {}", made.name, too_deep())).into());
        }
        put!(self, at, dst, row);
        Ok(())
    }

    // A text with holes (`Op::Interp`).
    #[inline(never)]
    pub(super) fn interp(&mut self, code: &Code, at: At, dst: u16, onto: Src, text: u32) -> Result<(), Box<Stop>> {
        // A text it begins with that nothing reads after it grows where it is.
        let (mut held, mut shown) = (0, 0);
        let mut out = if matches!((onto, get!(self, code, at, onto)), (Src::Take(_), Value::Text(_))) {
            let Value::Text(text) = self.own(code, at, onto)? else { unreachable!("a text") };
            held = if text.grows() { text.len() } else { 0 };
            text.into_string(0)
        } else {
            let mut out = String::new();
            shown += show_after(&mut out, get!(self, code, at, onto))?;
            out
        };
        for piece in &code.interps[text as usize] {
            match piece {
                Piece::Lit(lit) => out.push_str(&code.strs[*lit as usize]),
                Piece::Hole(src) => shown += show_after(&mut out, get!(self, code, at, *src))?,
            }
        }
        held_bytes(out.len())?;
        step!(self, steps_of(out.len() - held) + shown);
        put!(self, at, dst, Value::text(out));
        Ok(())
    }

    // One of these operations, of the function run at `at`, before `next`: the operation to go on at.
    #[allow(clippy::too_many_lines)]
    #[inline(never)]
    pub(super) fn rest(&mut self, run: &mut Run, at: At, op: &Op, next: usize) -> Result<usize, Box<Stop>> {
        let code = run.code;
        match *op {
            Op::Range { dst, from, to } => {
                let numbers = match (get!(self, code, at, from), get!(self, code, at, to)) {
                    (Value::Int(from), Value::Int(to)) => *from..*to,
                    (from, to) if unknown(&[from, to]) => 0..0,
                    _ => return Err(Stop::said("a range is between whole numbers").into()),
                };
                step!(self, if numbers.is_empty() { 0 } else { numbers.end.abs_diff(numbers.start) });
                put!(self, at, dst, Value::List(numbers.map(Value::Int).collect()));
            }
            Op::Is { dst, src, shape } => put!(self, at, dst, Value::Bool(is(code, get!(self, code, at, src), shape))),
            Op::BindErr { dst, src, to } => {
                if let Value::Err(inner) = get!(self, code, at, src) {
                    put!(self, at, dst, Value::clone(inner));
                } else {
                    return Ok(to as usize);
                }
            }
            Op::Index { dst, held, key } => {
                let found = at_key(get!(self, code, at, held), get!(self, code, at, key), &mut self.left)?;
                put!(self, at, dst, found.map_or(Value::None, |found| Value::Some(Arc::new(found))));
            }
            Op::FieldOr { dst, src, field, to } => {
                let held = get!(self, code, at, src);
                let value = field_ref(&mut self.places, held, code, field)?;
                // A forgotten value no longer counts, and reads as the code that follows says.
                if !matches!(value, Value::Forgotten) {
                    put!(self, at, dst, value.clone());
                    return Ok(to as usize);
                }
            }
            Op::Closure { dst, func, first, n } => {
                let function = Function::new(func, self.take_all(at, first, n));
                if function.depth() > VALUE_DEPTH {
                    return Err(Stop::said(format!("functions hold one another deeper than {VALUE_DEPTH}")).into());
                }
                put!(self, at, dst, Value::Func(Arc::new(function)));
            }
            Op::Leave { walks, gathers } => {
                self.walks.truncate(self.walks.len() - usize::from(walks));
                self.gathered.truncate(self.gathered.len() - usize::from(gathers));
            }
            // What is no list is said by the walk.
            Op::Under { found, list, field, key } => {
                if let Value::List(rows) = get!(self, code, at, list) {
                    let rows = rows.clone();
                    let under = rows.kept_under(&code.strs[field as usize], get!(self, code, at, key));
                    let held = &mut self.frames[at.base + usize::from(found)];
                    if let (Some(under), Value::List(now)) = (under, &*held)
                        && under.len() < now.len()
                    {
                        *held = Value::List(under);
                    }
                }
            }
            Op::Walk { src, text } => {
                let Value::List(rows) = get!(self, code, at, src) else {
                    return Err(Stop::said(&*code.strs[text as usize]).into());
                };
                self.walks.push(rows.cursor());
            }
            // What is not known of how many is none.
            Op::SkipRows { many } => {
                if let Value::Int(many) = get!(self, code, at, many) {
                    let many = usize::try_from(*many).unwrap_or(if *many < 0 { 0 } else { usize::MAX });
                    self.walks.last_mut().expect("a walk").skip(many);
                }
            }
            Op::List { dst, first, n } => {
                step!(self, u64::from(n));
                put!(self, at, dst, Value::List(self.take_all(at, first, n).into()));
            }
            Op::Held { dst, tag, first, n, nests } => {
                step!(self, u64::from(n));
                let tag = &code.strs[tag as usize];
                let first = at.base + usize::from(first);
                let given = &mut self.frames[first..first + usize::from(n)];
                let held = Value::Held(Held::new(tag.clone(), given.iter_mut().map(std::mem::take)));
                if nests && depth(&held, &mut self.left)? > VALUE_DEPTH {
                    return Err(Stop::said(format!("{tag} {}", too_deep())).into());
                }
                put!(self, at, dst, held);
            }
            Op::Tuple { dst, first, n } => {
                step!(self, u64::from(n));
                put!(self, at, dst, Value::Tuple(self.take_all(at, first, n).into()));
            }
            Op::Entries { dst, first, n } => {
                step!(self, u64::from(n));
                let mut all = self.take_all(at, first, n).into_iter();
                let mut entries = Vec::with_capacity(usize::from(n / 2));
                while let (Some(at), Some(value)) = (all.next(), all.next()) {
                    // What is at a forgotten key is at none.
                    if !unknown(&[&at]) {
                        entries.push((data::key(&at)?, value));
                    }
                }
                put!(self, at, dst, Value::Map(map_of(entries)));
            }
            Op::Name { dst, global, tag } => {
                let held = &code.globals()[global as usize];
                let name = &**held;
                run.hooks.read(Global { at: global, name });
                let value = run.names.value(Global { at: global, name });
                self.has_read(global, held, value);
                // Inside an organisation, anyone is anyone who belongs to it, so a guest's call or window reads it
                // false.
                put!(
                    self,
                    at,
                    dst,
                    match value {
                        Some(value) => value.clone(),
                        None if name == "anyone" => Value::Bool(true),
                        None if tag => Value::Tag(held.clone()),
                        None => return Err(Stop::said(format!("unknown name {name}")).into()),
                    }
                );
            }
            Op::Pending { dst, name, first, n } => {
                let given = self.take_all(at, first, n);
                self.has_asked();
                put!(self, at, dst, Value::Bool(run.hooks.pending(&code.strs[name as usize], &given)));
            }
            Op::Refusal { dst, name, first, n } => {
                let given = self.take_all(at, first, n);
                self.has_asked();
                put!(self, at, dst, run.hooks.refusal(&code.strs[name as usize], &given));
            }
            Op::Offline { dst } => {
                self.has_asked();
                put!(self, at, dst, Value::Bool(run.hooks.offline()));
            }
            Op::Once { dst, at: once } => {
                let value = self.once(run, at, once as usize)?;
                put!(self, at, dst, value);
            }
            Op::Rows { dst, name, first, n } => {
                let name: Arc<str> = rows_name(&code.strs[name as usize], &self.take_all(at, first, n)).into();
                step!(self, steps_of(name.len()));
                // A name no place of the code's says, which a window finds what it holds by.
                let rows = run.names.value(Global { at: u32::MAX, name: &name });
                self.has_read(u32::MAX, &name, rows);
                put!(self, at, dst, rows.cloned().unwrap_or_else(|| Value::List(Vec::new().into())));
            }
            Op::Phrase { dst, at: phrase } => {
                let phrase = &code.phrases[phrase as usize];
                let (mut out, mut shown) = (String::new(), 0);
                let name = &code.globals()[phrase.key as usize];
                let text = run.names.value(Global { at: phrase.key, name });
                self.has_read(phrase.key, name, text);
                let text = match text.cloned() {
                    // Of a text counted by an argument, the one of the form its number is counted in.
                    Some(Value::Rec(counted)) => {
                        let by = match counted.get("by") {
                            Some(Value::Int(by)) => usize::try_from(*by).ok().and_then(|by| phrase.args.get(by)),
                            _ => None,
                        };
                        let mut form = "other";
                        if let (Some(start), Some(Value::Text(language))) = (by, counted.get("language")) {
                            self.run_from(run, at, *start)?;
                            let mut number = String::new();
                            shown += show_after(&mut number, &self.frames[at.base + usize::from(phrase.arg)])?;
                            form = crate::plural::form(language, &number);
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
                                    self.run_from(run, at, *start)?;
                                    shown += show_after(&mut out, &self.frames[at.base + usize::from(phrase.arg)])?;
                                }
                            }
                            Value::Text(text) => out.push_str(text),
                            _ => {}
                        }
                    }
                }
                step!(self, steps_of(out.len()) + shown);
                put!(self, at, dst, Value::text(out));
                return Ok(phrase.after as usize);
            }
            Op::Forgotten { dst, who } => {
                self.has_asked();
                let held = run.hooks.forgotten(get!(self, code, at, who));
                put!(self, at, dst, Value::Bool(held));
            }
            Op::Related { dst, at: relation, first } => {
                let first = at.base + usize::from(first);
                let [rows, who, row] = &self.frames[first..first + 3] else { unreachable!("three places") };
                step!(self, whole(rows));
                put!(self, at, dst, Value::Bool(related(&code.relations[relation as usize], rows, who, row)));
            }
            Op::Some { dst, src } => put!(self, at, dst, Value::Some(Arc::new(self.own(code, at, src)?))),
            Op::Ok { dst, src } => put!(self, at, dst, Value::Ok(Arc::new(self.own(code, at, src)?))),
            Op::Err { dst, src } => put!(self, at, dst, Value::Err(Arc::new(self.own(code, at, src)?))),
            Op::One { dst, op, src } => put!(self, at, dst, one(op, get!(self, code, at, src))?),
            Op::Server(text) => {
                if !run.hooks.server() {
                    return Err(Stop::said(&*code.strs[text as usize]).into());
                }
            }
            Op::Declassify { dst, src, site, rows } => {
                let value = self.own(code, at, src)?;
                put!(self, at, dst, run.hooks.declassify(&code.sites[site as usize], rows as usize, value)?);
            }
            Op::Currency { dst, src, currency } => {
                let amount = match get!(self, code, at, src) {
                    Value::Int(amount) => Value::Money { amount: *amount, currency },
                    Value::Forgotten => Value::Forgotten,
                    _ => return Err(Stop::said("money suffix expects an int").into()),
                };
                put!(self, at, dst, amount);
            }
            Op::IfMessage { name, other } => {
                if !run.hooks.is_message(&code.strs[name as usize]) {
                    return Ok(other as usize);
                }
            }
            Op::Message { dst, name, first, n } => {
                let args = self.take_all(at, first, n);
                // Its `allow` is run by another machine, of the same steps.
                self.spend(run.hooks);
                let made = run.hooks.message(&code.strs[name as usize], args, run.names)?;
                self.left = self.left.min(run.hooks.steps());
                self.given = self.left;
                put!(self, at, dst, made);
            }
            Op::Least { dst, a, b, min } => {
                let (a, b) = (get!(self, code, at, a).reveal(), get!(self, code, at, b).reveal());
                step!(self, compared(a, b));
                // Of a forgotten value and another, the other.
                let first = match (a, b) {
                    (Value::Forgotten, _) => false,
                    (_, Value::Forgotten) => true,
                    _ => order(a, b)?.is_le() == min,
                };
                put!(self, at, dst, if first { a.clone() } else { b.clone() });
            }
            Op::ListOf { src, text } => {
                if !matches!(get!(self, code, at, src), Value::List(_)) {
                    return Err(Stop::said(&*code.strs[text as usize]).into());
                }
            }
            Op::Fail(text) => return Err(Stop::said(&*code.strs[text as usize]).into()),
            Op::Query { dst, at: query, first, n } => {
                let params = self.take_all(at, first + 1, n);
                let query = &code.queries[query as usize];
                let db = &self.frames[at.base + usize::from(first)];
                put!(self, at, dst, run.hooks.query(db, &code.strs[query.sql as usize], params, &query.read)?);
            }
            Op::SecretOr { src, text } => {
                if !matches!(get!(self, code, at, src), Value::Tag(name) if name.starts_with("secret:")) {
                    return Err(Stop::said(&*code.strs[text as usize]).into());
                }
            }
            Op::Outside { dst, at: asked, first, n } => {
                let args = self.take_all(at, first + 1, n);
                let asked = &code.outside[asked as usize];
                let system = &self.frames[at.base + usize::from(first)];
                let method = &code.strs[asked.method as usize];
                put!(self, at, dst, run.hooks.outside(system, method, args, asked.reads.as_deref(), asked.personal)?);
            }
            Op::Asked { dst, at: asked, first, n } => {
                let mut given = self.take_all(at, first, n).into_iter();
                let asked = &code.asked[asked as usize];
                let with: Vec<Option<Value>> =
                    asked.said.iter().map(|said| if *said { given.next() } else { None }).collect();
                let (system, method) = (&code.strs[asked.system as usize], &code.strs[asked.method as usize]);
                put!(self, at, dst, Value::Int(run.hooks.times_asked(system, method, &with)?));
            }
            Op::Verify { dst, secret, text } => {
                let (secret, text) = (get!(self, code, at, secret), get!(self, code, at, text));
                let Value::Text(text) = text else {
                    return Err(Stop::said("verify takes a Text").into());
                };
                step!(self, steps_of(text.len()));
                put!(self, at, dst, Value::Bool(run.hooks.verify(secret, text)?));
            }
            Op::Signed { dst, first, by } => {
                let first = at.base + usize::from(first);
                let [key, message, signature] = [0, 1, 2].map(|place| self.frames[first + place].reveal());
                let (message, signature) = (bytes_to_check(message)?, bytes_to_check(signature)?);
                let size = if let Value::Bytes(key) = key { key.len() } else { 0 };
                step!(self, by.steps(size) + hashed(message.len()));
                put!(self, at, dst, Value::Bool(run.hooks.signed(by, key, message, signature)?));
            }
            Op::IdNew { dst } => put!(self, at, dst, run.hooks.id_new()?),
            Op::IdParse { dst, src } => {
                step!(self, whole(get!(self, code, at, src).reveal()));
                let id = match get!(self, code, at, src).reveal() {
                    Value::Text(given) => Value::id_of_hex(&text::trim(given).to_lowercase()),
                    Value::Forgotten => None,
                    _ => return Err(Stop::said("Id.parse takes a Text").into()),
                };
                put!(self, at, dst, id.map_or(Value::None, |id| Value::Some(Arc::new(id))));
            }
            Op::ReadJson { dst, src, at: reads } => {
                let text = match get!(self, code, at, src).reveal() {
                    Value::Text(text) => Cow::Borrowed(&**text),
                    // What was forgotten is read as the empty text, which is no JSON.
                    Value::Forgotten => Cow::Borrowed(""),
                    // A part of a text of JSON, held as a `Json`, is read as the text that says it.
                    part @ (Value::Tag(_) | Value::Held(_)) => {
                        let line = line_of(part, self.left)?;
                        step!(self, written(line.len()));
                        Cow::Owned(line)
                    }
                    _ => return Err(Stop::said("Json.read takes a Text, or a Json").into()),
                };
                step!(self, taken_apart(text.len()));
                let version = |record: &str| run.hooks.version(record);
                let how = How { at: "the JSON", extra: Extra::Passed, shows: true, version: &version };
                let read = match code.reads[reads as usize].read(&text, how) {
                    Ok(value) => Value::Ok(Arc::new(value)),
                    Err(why) => Value::Err(Arc::new(Value::text(why))),
                };
                put!(self, at, dst, read);
            }
            Op::WriteJson { dst, src } => {
                let value = get!(self, code, at, src).reveal();
                if let Value::Forgotten | Value::Sealed = value {
                    let value = value.clone();
                    put!(self, at, dst, value);
                    return Ok(next);
                }
                let line = line_of(value, self.left)?;
                step!(self, written(line.len()));
                put!(self, at, dst, Value::text(line));
            }
            Op::OfKind { dst, kind, asks, src } => {
                step!(self, whole(get!(self, code, at, src).reveal()));
                put!(self, at, dst, of_kind(kind, asks, get!(self, code, at, src).reveal())?);
            }
            Op::Make { dst, make, first, n, name } => {
                step!(self, self.revealed(at, first, n).iter().map(whole).sum::<u64>());
                let Some(value) = data::make(make, self.revealed(at, first, n))? else {
                    return Err(Stop::said(&*code.strs[name as usize]).into());
                };
                put!(self, at, dst, value);
            }
            Op::Place { dst, src, at: place } => {
                let value = get!(self, code, at, src);
                let value = if let Value::Some(inner) = value { inner } else { value };
                let held = match value.reveal() {
                    Value::None => Value::None,
                    Value::Forgotten => Value::Forgotten,
                    Value::Tuple(items) if (place as usize) < items.len() => items[place as usize].reveal().clone(),
                    other => return Err(Stop::said(format!("{} has no {place}", other.kind_name())).into()),
                };
                put!(self, at, dst, held);
            }
            Op::Short { dst, src } => {
                let short = match get!(self, code, at, src) {
                    Value::Forgotten => Value::Forgotten,
                    id => Value::text(id.short().ok_or_else(|| Stop::said("short is asked of an Id"))?),
                };
                put!(self, at, dst, short);
            }
            Op::Contains { dst, whole: text, part } => {
                step!(self, whole(get!(self, code, at, text)) + whole(get!(self, code, at, part)));
                let held = match (get!(self, code, at, text), get!(self, code, at, part)) {
                    (Value::Text(whole), Value::Text(part)) => whole.contains(&**part),
                    (whole, part) if unknown(&[whole, part]) => false,
                    _ => return Err(Stop::said("contains expects text").into()),
                };
                put!(self, at, dst, Value::Bool(held));
            }
            Op::Of { dst, names, name } => {
                let (recv, name) = (get!(self, code, at, names), get!(self, code, at, name));
                let want = if let Value::Text(want) = name { &**want } else { "" };
                let Some(Value::List(names)) = recv.field("names") else {
                    return Err(Stop::said("of is not a value expression").into());
                };
                step!(self, names.len() as u64);
                let times = names.iter().filter(|item| matches!(item, Value::Text(text) if **text == *want)).count();
                put!(self, at, dst, Value::Int(i64::try_from(times).unwrap_or(i64::MAX)));
            }
            Op::Gather => self.gathered.push((Vec::new(), Vec::new())),
            Op::Tried { to } => self.tries_rows(at, to as usize),
            Op::TriedAll => self.tried_all()?,
            Op::Gathered { dst } => {
                let (_, each) = self.gathered.pop().expect("a map gathers");
                put!(self, at, dst, Value::List(each.into()));
            }
            Op::Settled { dst, how } => {
                let (keys, each) = self.gathered.pop().expect("a loop gathers");
                put!(self, at, dst, lists::settled(how, keys, each, &mut self.left)?);
            }
            Op::Match { dst, src, at: pattern, asks, with } => {
                let with =
                    (asks == Matching::Replace).then(|| self.frames[at.base + usize::from(with)].reveal().clone());
                let text = get!(self, code, at, src).reveal();
                let made = matched(text, &code.patterns[pattern as usize], asks, with.as_ref(), &mut self.left)?;
                put!(self, at, dst, made);
            }
            Op::Woven { dst, apart } => {
                let (_, each) = self.gathered.pop().expect("a map gathers");
                let made = woven(get!(self, code, at, apart).reveal(), &each, &mut self.left)?;
                put!(self, at, dst, made);
            }
            Op::Valued { dst, map } => {
                let (_, each) = self.gathered.pop().expect("a loop gathers");
                let Value::Map(map) = get!(self, code, at, map).reveal() else { unreachable!("a map walked") };
                let map = Tree::from_sorted(map.iter().map(|(key, _)| key.clone()).zip(each));
                put!(self, at, dst, Value::Map(map));
            }
            Op::Kept { dst, kept } => {
                let kept = at.base + usize::from(kept);
                let found = !matches!(self.frames[kept + 1], Value::None);
                let value = std::mem::take(&mut self.frames[kept]);
                put!(self, at, dst, if found { Value::Some(Arc::new(value)) } else { Value::None });
            }
            Op::Totalled(total) => {
                let (rows, each) = self.gathered.last().expect("a map gathers");
                run.hooks.on_aggregate(&code.totals[total as usize], rows, each);
            }
            Op::Count { dst } => {
                let (_, each) = self.gathered.pop().expect("a map gathers");
                let held = each.iter().filter(|value| value.is_truthy()).count();
                put!(self, at, dst, Value::Int(i64::try_from(held).unwrap_or(i64::MAX)));
            }
            Op::Mean { dst } => {
                let (_, mut each) = self.gathered.pop().expect("a map gathers");
                put!(self, at, dst, mean(&mut each)?);
            }
            Op::Sum { dst, start } => {
                let mut total = self.own(code, at, start)?;
                let (_, each) = self.gathered.pop().expect("a map gathers");
                for value in each.iter().filter(|value| !unknown(&[value])) {
                    total = bin(Bin::Add, &total, value, &mut self.left)?;
                }
                put!(self, at, dst, total);
            }
            Op::FieldTotal { dst, list, start, field, sum } => {
                let list = get!(self, code, at, list);
                let Value::List(rows) = list else { unreachable!("a list totalled") };
                step!(self, rows.len() as u64);
                let start = &code.consts[start as usize];
                let total = field_total(&mut self.places, code, rows, start, field, sum, &mut self.left)?;
                put!(self, at, dst, total);
            }
            Op::FieldsOf { dst, list, field } => {
                let list = get!(self, code, at, list);
                let Value::List(rows) = list else { unreachable!("a list mapped") };
                step!(self, rows.len() as u64);
                let mut fields = Fields::new(code, field);
                let mut each = Vec::with_capacity(rows.len());
                for row in rows.runs().flatten() {
                    each.push(fields.of(&mut self.places, row)?.clone());
                }
                put!(self, at, dst, Value::List(each.into()));
            }
            ref other => unreachable!("{other:?} is run by the machine itself"),
        }
        Ok(next)
    }
}

/// A value shown after the text a hole of one is in, as far as a text may go: what was forgotten shows nothing. It gives
/// the steps it takes besides those of the bytes it adds: a number or a date is written out digit by digit, and a text
/// is copied.
pub(super) fn show_after(out: &mut String, value: &Value) -> Result<u64, Stop> {
    let before = out.len();
    let mut steps = 0;
    match value {
        Value::Text(text) => out.push_str(text),
        Value::Int(n) => {
            let _ = write!(out, "{n}");
        }
        Value::Forgotten => {}
        other => {
            other.show_to(out, TEXT_BYTES_MOST);
            steps = written(out.len() - before);
        }
    }
    held_bytes(out.len())?;
    Ok(steps)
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

// The JSON of a value, which is no longer than the steps left are for.
fn line_of(value: &Value, left: u64) -> Result<String, Stop> {
    let most = usize::try_from(left.saturating_mul(16)).unwrap_or(usize::MAX);
    write_json(value, most.min(TEXT_BYTES_MOST), &mut |_| Private::Open)
        .ok_or_else(|| if most < TEXT_BYTES_MOST { Stop::out_of_steps() } else { Stop::said(Stop::too_long()) })
}

// A message or a signature that `verify` is given: what was forgotten is read as no bytes.
fn bytes_to_check(value: &Value) -> Result<&[u8], Stop> {
    match value {
        Value::Bytes(bytes) => Ok(bytes),
        Value::Forgotten => Ok(&[]),
        _ => Err(Stop::said("verify takes Bytes")),
    }
}

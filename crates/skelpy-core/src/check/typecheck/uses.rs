//! What is put in the places a declaration makes: an argument of a pure, a field of a record, a value a tag holds.
//!
//! A declaration that takes kinds, `pure first[T](xs: List[T]) -> Option[T]`, says none of them where it is used: what
//! is put in its places does. Each value is read, and what it is at a place that names `T` is what `T` stands for there.
//! A number written says it only where nothing else does, as it is of the kind its place asks for; and a function is
//! read last, as it is given values of the kinds that the others say, and what it gives says the rest. Each value is
//! then held to its place, with what each kind stands for put in it.

use super::super::given::Given;
use super::lines::unsaid;
use super::methods::said_of;
use super::{Checker, Scope, all_marks, compared, is_literal, refine, wide};
use crate::check::cases::miscounted;
use crate::check::library::library;
use crate::check::types::{Marks, Named, Ty, TyKind, alike, fits, join, show, unnumbered};
use crate::errors::{Span, foreign};
use crate::syntax::ast::{self, Expr, ExprKind, KindParam, Param, copied_from};
use crate::syntax::show::{asked_of, show_tag, show_written};
use std::collections::HashSet;

// A value, and the kind of the place it is put in, as the declaration says it.
pub(super) type Placed<'a> = (&'a Expr, Ty);

// The kind taken that would stand for a function or for a secret, with that, where a value of kind `got` is put in a
// place.
fn no_value<'t>(place: &'t Ty, got: &'t Ty) -> Option<(&'t str, &'t Ty)> {
    match (&place.kind, &got.kind) {
        (TyKind::Taken(kind), TyKind::Func(..) | TyKind::Secret) => Some((&kind.name, got)),
        (TyKind::Opt(of), kind) if !matches!(kind, TyKind::Opt(_) | TyKind::Any) => no_value(of, got),
        _ if alike(place, got) => place.holds().into_iter().zip(got.holds()).find_map(|(of, got)| no_value(of, got)),
        _ => None,
    }
}

// A call that names a method of what it is given first, `sum(prices)`, as it is asked: `prices.sum()`.
fn as_a_method(name: &str, args: &[&Expr], kinds: &[Ty]) -> Option<String> {
    let ((recv, given), kind) = (args.split_first()?, kinds.first()?);
    library(&kind.kind)?.named(name).find(|method| method.takes.len() == given.len())?;
    let given: Vec<String> = given.iter().map(|arg| show_written(arg)).collect();
    Some(format!("{name} is asked of {}: {}.{name}({})", show(kind), asked_of(recv), given.join(", ")))
}

impl<'a> Checker<'a> {
    // What a value that is not of the kind its place asks for is to be: made of the other, or, where the place names a kind
    // that the declaration takes, of the one kind that it stands for in this use of it.
    fn mended(&self, got: &Ty, want: &Ty, place: &Ty, said: &str, each: &str) -> Option<String> {
        fn taken(ty: &Ty) -> Option<&str> {
            if let TyKind::Taken(kind) = &ty.kind { Some(&kind.name) } else { ty.holds().into_iter().find_map(taken) }
        }
        let one = || taken(place).map(|kind| format!("{said} {}, and {kind} is one kind in each {each}", show(place)));
        one().or_else(|| self.turned(got, want))
    }

    /// What the kinds a declaration takes stand for where these values are put in its places, which are read, but for the
    /// one that was, by its expression; none of a declaration that takes no kind. What was known of them before no value
    /// changes, and one that says it more fully fills it.
    pub(super) fn find(
        &mut self,
        kinds: &'a [KindParam],
        places: &[Placed<'a>],
        read: Option<u32>,
        known: Option<Given<'a>>,
        scope: &mut Scope,
    ) -> Option<Given<'a>> {
        if kinds.is_empty() {
            return None;
        }
        let (functions, values): (Vec<&Placed>, Vec<&Placed>) =
            places.iter().partition(|(_, place)| matches!(place.kind, TyKind::Func(..)));
        let both = if known.is_some() { refine } else { join };
        let (mut given, mut written) = (known.unwrap_or_else(|| Given::open(kinds)), Given::open(kinds));
        for (value, place) in &values {
            let got = if read == Some(value.id) {
                self.types[&value.id].clone()
            } else {
                self.ask(value, &Ty::any());
                self.expr(value, scope)
            };
            if self.is_no_value(&value.span, place, &got) {
                continue;
            }
            if is_literal(value) {
                written.learn(place, &got, wide);
            } else {
                given.learn(place, &got, both);
            }
        }
        // The kinds that only numbers written say, which are of the kind that a function goes on with: the `0` of
        // `total(lines, 0, |sum, line| sum + line.price)`.
        let mut loose = Vec::new();
        for (at, said) in written.with.into_iter().enumerate() {
            let Some(said) = said else { continue };
            let known = &mut given.with[at];
            if known.is_none() && unnumbered(&said) != said {
                loose.push(at);
            }
            *known = known.as_ref().map_or(Some(said.clone()), |known| refine(known, &said).or(Some(known.clone())));
        }
        if !loose.is_empty() && !functions.is_empty() {
            let mut tried = given.clone();
            for at in &loose {
                tried.with[*at] = given.with[*at].as_ref().map(unnumbered);
            }
            let probing = std::mem::replace(&mut self.probing, true);
            self.functions(&mut tried, &functions, scope);
            self.probing = probing;
            let mut again = Given::open(kinds);
            let fit = values.into_iter().filter(|(value, _)| is_literal(value)).all(|(value, place)| {
                let want = tried.put(place, &Ty::any());
                let got = self.types[&value.id].clone();
                let got = self.settle(value, got, &want);
                again.learn(place, &got, wide);
                fits(&got, &want)
            });
            if fit {
                for at in loose {
                    let (tried, again) = (tried.with[at].as_ref(), again.with[at].clone());
                    given.with[at] =
                        tried.zip(again.as_ref()).and_then(|(tried, again)| refine(tried, again)).or(again);
                }
            }
            // Read for a value around this one, which asks no more than its kind, so uses in uses are read as often as
            // they are deep and not twice for each.
            if probing {
                return Some(given);
            }
        }
        self.functions(&mut given, &functions, scope);
        Some(given)
    }

    // Reads the functions put in places of a declaration, each asked with the kinds known before it, and learns the rest
    // from what each is.
    fn functions(&mut self, given: &mut Given, functions: &[&Placed<'a>], scope: &mut Scope) {
        for (value, place) in functions {
            let TyKind::Func(takes, ret) = &place.kind else { continue };
            let takes = takes.iter().map(|of| given.put(of, &unsaid())).collect();
            self.ask(value, &Ty::func(takes, given.put(ret, &Ty::any())));
            let got = self.expr(value, scope);
            if !self.is_no_value(&value.span, place, &got) {
                given.learn(place, &got, refine);
            }
        }
    }

    // Whether a kind that the declaration takes would stand for a function or for a secret here, which are no values to
    // keep: a mistake.
    fn is_no_value(&mut self, at: &Span, place: &Ty, got: &Ty) -> bool {
        let Some((name, stands)) = no_value(place, got) else { return false };
        let help = matches!(stands.kind, TyKind::Func(..))
            .then(|| format!("a pure that is given a function says so in its kind, f: {}", show(stands)));
        self.err(at, format!("{name} is the kind of a value, and here it would be {}", show(stands)), help);
        true
    }

    /// A value put in a place of a declaration: the kind it is of there, and the kind the place asks for.
    pub(super) fn placed(&mut self, given: Option<&Given>, (value, place): Placed<'a>, scope: &mut Scope) -> (Ty, Ty) {
        let (got, want) = if let Some(given) = given {
            let got = self.types[&value.id].clone();
            // What stands for no kind has its mistake already.
            if no_value(&place, &got).is_some() {
                return (got.clone(), got);
            }
            (got, given.put(&place, &Ty::any()))
        } else {
            self.ask(value, &place);
            (self.expr(value, scope), place)
        };
        (self.settle(value, got, &want), want)
    }

    // What the kinds a declaration takes stand for where the values put in its places, which were read, are put where
    // these are asked for; none when one of them is not of the kind its place then asks for.
    fn settled(&mut self, kinds: &'a [KindParam], places: Vec<Placed<'a>>, asked: &[Ty]) -> Option<Vec<Ty>> {
        let asked = Given::said(kinds, asked);
        let mut found = Given::open(kinds);
        for (value, place) in places {
            let want = asked.put(&place, &Ty::any());
            let got = self.types.get(&value.id).cloned().unwrap_or_else(Ty::any);
            let got = self.settle(value, got, &want);
            if !fits(&got, &want) {
                return None;
            }
            found.learn(&place, &got, join);
        }
        let both = found.args().into_iter().zip(asked.args());
        Some(both.map(|(found, asked)| refine(&found, &asked).unwrap_or(asked)).collect())
    }

    /// The kind of a tag, a record, or a call of a pure, whose declaration takes kinds, where one of kind `want` is asked
    /// for; none when it cannot be one.
    pub(super) fn settled_use(&mut self, e: &'a Expr, want: &Ty) -> Option<TyKind> {
        match (&e.kind, &want.kind) {
            (ExprKind::Tag { name, args }, TyKind::Tag(Some(of))) if self.prog.tags.get(name) == Some(&of.name) => {
                let places = args.iter().zip(self.places_of(name)).collect();
                let kinds = self.prog.kinds_of(&of.name);
                let args = self.settled(kinds, places, &of.args)?;
                self.used(e, &of.name, kinds, &args);
                Some(TyKind::Tag(Some(Named { name: of.name.clone(), args })))
            }
            (ExprKind::Record { name, fields, .. }, TyKind::Rec(of)) if *name == of.name => {
                let places = self.fields_put(name, fields);
                let kinds = self.prog.kinds_of(name);
                let args = self.settled(kinds, places, &of.args)?;
                self.used(e, name, kinds, &args);
                Some(TyKind::Rec(Named { name: name.clone(), args }))
            }
            (ExprKind::Call { .. } | ExprKind::Method { .. }, _) => {
                let (name, args) = match &e.kind {
                    ExprKind::Call { name, args, .. } => (name.clone(), args.iter().collect()),
                    ExprKind::Method { recv, args, .. } => {
                        (self.uses.get(&e.id)?.of.clone(), std::iter::once(&**recv).chain(args).collect::<Vec<_>>())
                    }
                    _ => return None,
                };
                let pure = self.prog.pure(&name).filter(|pure| !pure.kinds.is_empty())?;
                let gives = self.with_kinds(&pure.kinds, |checker| checker.taken(&pure.ret));
                let mut asked = Given::open(&pure.kinds);
                asked.learn(&gives, want, join);
                let places = args.into_iter().zip(&pure.params);
                let places = places
                    .map(|(arg, param)| (arg, self.with_kinds(&pure.kinds, |checker| checker.taken(&param.ty))))
                    .collect();
                let args = self.settled(&pure.kinds, places, &asked.args())?;
                self.used(e, &name, &pure.kinds, &args);
                Some(Given::said(&pure.kinds, &args).put(&gives, &Ty::any()).kind)
            }
            _ => None,
        }
    }

    // The kind of each place of a tag, as its enum says them.
    fn places_of(&mut self, tag: &str) -> Vec<Ty> {
        let prog = self.prog;
        let Some(of) = prog.tags.get(tag).and_then(|of| prog.enum_of(of)) else { return Vec::new() };
        let holds = of.tag(tag).map(|tag| tag.holds.as_slice()).unwrap_or_default();
        holds.iter().map(|ty| self.with_kinds(&of.kinds, |checker| checker.declared(ty))).collect()
    }

    // The values given to the fields that a record has, each with the kind the record says.
    fn fields_put(&mut self, record: &str, fields: &'a [ast::FieldValue]) -> Vec<Placed<'a>> {
        let prog = self.prog;
        let Some(record) = prog.record(record) else { return Vec::new() };
        let said = |field: &'a ast::FieldValue| Some((field, record.fields.iter().find(|one| one.name == field.name)?));
        let fields = fields.iter().filter_map(said);
        fields
            .map(|(field, said)| (&field.value, self.with_kinds(&record.kinds, |checker| checker.declared(&said.ty))))
            .collect()
    }

    /// `Rect(3.0, 4.0)`: a tag with a value of each kind it holds. It holds what they came from, so it is a person's, or
    /// a copy, when one of them is.
    pub(super) fn tag(&mut self, e: &'a Expr, name: &str, args: &'a [Expr], scope: &mut Scope) -> Ty {
        let prog = self.prog;
        let of = prog.tags.get(name).expect("a tag, as the linker found it");
        let holds = self.places_of(name);
        let places: Vec<Placed> = args.iter().zip(holds.iter().cloned()).collect();
        let kinds = prog.kinds_of(of);
        let given = self.find(kinds, &places, None, None, scope);
        let mut marks = Marks::default();
        for (arg, place) in places {
            let (got, want) = self.placed(given.as_ref(), (arg, place.clone()), scope);
            if !fits(&got, &want) {
                let message = format!("{name} holds {}, found {}", show(&want), show(&got));
                self.err(&arg.span, message, self.mended(&got, &want, &place, &format!("{name} holds"), of));
            }
            marks.add(&all_marks(&got));
        }
        for arg in args.iter().skip(holds.len()) {
            self.expr(arg, scope);
        }
        // One that holds nothing is a name, and is not called.
        let said = if holds.is_empty() { 1 } else { args.len() };
        if let Some((reason, _)) = miscounted(name, said, holds.len()) {
            let tag = prog.enum_of(of).and_then(|one| one.tag(name)).expect("a tag of its enum");
            self.err(&e.span, reason, Some(show_tag(tag)));
        }
        let args = given.map(|given| given.args()).unwrap_or_default();
        self.used(e, of, kinds, &args);
        Ty { kind: TyKind::Tag(Some(Named { name: of.clone(), args })), marks }
    }

    /// `Order { id: id, total: 3 }`: a record with a value for each of its fields.
    pub(super) fn record(&mut self, e: &'a Expr, name: &str, fields: &'a [ast::FieldValue], scope: &mut Scope) -> Ty {
        let prog = self.prog;
        let Some(record) = prog.record(name) else {
            for field in fields {
                self.expr(&field.value, scope);
            }
            self.err_name(&e.span, format!("unknown record {name}"), name, prog.records.keys());
            return Ty::any();
        };
        let given = if record.kinds.is_empty() {
            None
        } else {
            let places = self.fields_put(name, fields);
            self.find(&record.kinds, &places, None, None, scope)
        };
        let mut seen: HashSet<&str> = HashSet::new();
        let copied = copied_from(fields).is_none_or(|of| self.is_whole(of, name, scope));
        for field in fields {
            if field.copied && !copied {
                seen.insert(&field.name);
                continue;
            }
            let Some(declared) = record.fields.iter().find(|item| item.name == field.name) else {
                self.expr(&field.value, scope);
                let names: Vec<&str> = record.fields.iter().map(|item| item.name.as_str()).collect();
                self.err_name(
                    field.at.as_ref().unwrap_or(&field.value.span),
                    format!("{name} has no field {}", field.name),
                    &field.name,
                    names,
                );
                continue;
            };
            let place = self.with_kinds(&record.kinds, |checker| checker.declared(&declared.ty));
            let (got, want) = self.placed(given.as_ref(), (&field.value, place.clone()), scope);
            if field.copied {
                // A person's that was forgotten is copied as it is, and not as the empty value it is read as.
                self.found.blank.remove(&field.value.id);
            }
            if !seen.insert(&field.name) {
                self.err(&field.value.span, format!("{} is given twice", field.name), None);
            }
            if !fits(&got, &want) {
                self.err(
                    &field.value.span,
                    format!("{} of {name} is {}, found {}", field.name, show(&want), show(&got)),
                    self.mended(&got, &want, &place, &format!("{} is", field.name), name),
                );
            }
        }
        // A migration carries the field the compiler adds, the organisation of a row, from the row before.
        let missing: Vec<&str> = record
            .fields
            .iter()
            .filter(|field| !(seen.contains(field.name.as_str()) || field.implicit && self.migrating))
            .map(|field| field.name.as_str())
            .collect();
        if !missing.is_empty() {
            self.err(&e.span, format!("{name} needs {}", missing.join(", ")), None);
        }
        let args = given.map(|given| given.args()).unwrap_or_default();
        self.used(e, name, &record.kinds, &args);
        Ty::of(TyKind::Rec(Named { name: name.to_string(), args }))
    }

    // Whether what a record is written from, `order` of `Order { ..order, total: 3 }`, is one of its kind, whose other
    // fields it then has.
    fn is_whole(&mut self, of: &'a Expr, name: &str, scope: &mut Scope) -> bool {
        let got = self.expr(of, scope);
        if got.is_any() || matches!(&got.kind, TyKind::Rec(of) if of.name == name) {
            return !got.is_any();
        }
        let shown = show_written(of);
        let inside = matches!(&got.kind, TyKind::Opt(held) if matches!(&held.kind, TyKind::Rec(of) if of.name == name));
        let help = if inside {
            format!("if {shown} is some(found) {{ {name} {{ ..found, ... }} }}")
        } else {
            format!("say each field of {name}")
        };
        self.err(&of.span, format!("{name} is written from another {name}, and {shown} is {}", show(&got)), Some(help));
        false
    }

    /// `first(lines)`, a call of a pure, which gives what the pure says it does. `read` is the value that was read
    /// already, by its expression, the `x` of `x.area()`.
    pub(super) fn pure_call(
        &mut self,
        e: &'a Expr,
        name: &str,
        args: &[&'a Expr],
        read: Option<u32>,
        scope: &mut Scope,
    ) -> Ty {
        let (prog, span) = (self.prog, &e.span);
        let Some(pure) = prog.pure(name) else {
            let read = args.iter().map(|arg| {
                self.ask(arg, &Ty::any());
                self.expr(arg, scope)
            });
            let kinds: Vec<Ty> = read.collect();
            let of_a_value = prog.interfaces.asking(name).iter().find_map(|one| prog.interfaces.seen(one, span));
            let help = of_a_value
                .map(|one| format!("{name} is asked of a value that has {one}: x.{name}(), or {one}.{name}(x)"))
                .or_else(|| as_a_method(name, args, &kinds))
                .or_else(|| {
                    let own = kinds.first().and_then(|kind| said_of(&kind.kind, name));
                    own.or_else(|| foreign::method(name)).or_else(|| foreign::shown(name)).map(str::to_string)
                });
            if let Some(help) = help {
                self.err(span, format!("unknown pure {name}"), Some(help));
                return Ty::any();
            }
            // A view calls a flow as it does a pure.
            let flows = if self.flow_rows.is_empty() { None } else { Some(prog.flows.keys()) };
            let names = prog.pures.keys().chain(flows.into_iter().flatten());
            self.err_name(span, format!("unknown pure {name}"), name, names);
            return Ty::any();
        };
        let ret = self.with_kinds(&pure.kinds, |checker| checker.taken(&pure.ret));
        // What a method is asked of is no argument of it.
        let own = usize::from(read.is_some());
        if !self.as_many(name, &pure.params[own..].iter().collect::<Vec<_>>(), &args[own..], scope, span) {
            return Given::open(&pure.kinds).put(&ret, &Ty::any());
        }
        let places = args.iter().zip(&pure.params);
        let places: Vec<Placed> =
            places.map(|(arg, one)| (*arg, self.with_kinds(&pure.kinds, |checker| checker.taken(&one.ty)))).collect();
        let given = self.find(&pure.kinds, &places, read, None, scope);
        let functions: Vec<Placed> =
            places.iter().filter(|(_, place)| matches!(place.kind, TyKind::Func(..))).cloned().collect();
        let mut fit = true;
        // The kinds of the places that rows of a view are put in, where it takes those of the record.
        let mut rows: Vec<Option<Ty>> = Vec::new();
        for (placed, Param { name: param, .. }) in places.into_iter().zip(&pure.params) {
            let (value, place) = placed.clone();
            let (got, want) = self.placed(given.as_ref(), placed, scope);
            rows.push(None);
            if fits(&got, &want) {
                continue;
            }
            if let Some(stood) = self.standing_in(&got, &place) {
                let want = given.as_ref().map_or_else(|| stood.clone(), |given| given.put(&stood, &Ty::any()));
                let got = self.settle(value, got.clone(), &want);
                if fits(&got, &want) {
                    rows.pop();
                    rows.push(Some(stood));
                    continue;
                }
            }
            let message = format!("{param} of {name} is {}, found {}", show(&want), show(&got));
            let help = self.mended(&got, &want, &place, &format!("{param} is"), &format!("call of {name}"));
            self.err(&value.span, message, help);
            fit = false;
        }
        let ret = if fit && rows.iter().any(Option::is_some) {
            for (value, place) in functions {
                let at = args.iter().position(|arg| arg.id == value.id).expect("an argument");
                rows[at] = self.function_of_rows((value, &place), &rows, given.as_ref(), scope);
            }
            self.gives_of(pure, &rows, args, ret)
        } else {
            ret
        };
        let Some(mut given) = given else { return ret };
        // The mistake is said once: what the kinds stand for is not known.
        if fit {
            self.used(e, name, &pure.kinds, &given.args());
        } else {
            given = Given::open(&pure.kinds);
        }
        if let Some(from) = self.within.filter(|_| !self.silent()) {
            for (kind, with) in given.each().filter_map(|(kind, with)| Some((kind, with?))) {
                self.turns.given(from, name, kind, with, span);
            }
        }
        // What the pure compares whole is a person's here when what its kind stands for here is.
        let wholes = self.pure_marks(name).wholes;
        let stands = given.each().filter(|(kind, _)| wholes.contains(*kind)).filter_map(|(_, with)| with);
        let from: Vec<Marks> = stands.map(|with| compared(prog, with)).collect();
        given.put(&ret, &Ty::any()).with_marks(&from)
    }
}

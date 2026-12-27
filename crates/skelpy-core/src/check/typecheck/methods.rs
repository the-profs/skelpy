//! What a method is asked with, and what it gives: one of the library, of a secret, or of an interface.
//!
//! The library declares its methods as pures are declared (`library.rs`), so a call of one is read as a call of a pure
//! is (`uses.rs`): what it is asked of says the kinds that it holds, a function written there is given values of those,
//! and what it gives says the rest.

use super::super::each::{total_of, written};
use super::super::given::Given;
use super::super::library::{Asked, Method, Takes, asked, kinds_with, library, of_patterns};
use super::uses::Placed;
use super::{
    Checker, Scope, any_kind, asked_name, boolean, compared, id, int, is_literal, number, rec, refine, text, unnumbered,
};
use crate::check::types::{Ask, Ty, TyKind, fits, join, show};
use crate::errors::suggest::{Slip, nearest, slip};
use crate::errors::{Replace, Span, foreign};
use crate::pattern::Pattern;
use crate::signature::{Algorithm, in_a_token};
use crate::syntax::ast::{Expr, ExprKind, KindParam, Lambda, Source};
use crate::syntax::show::{asked_of, quoted_pattern, show_written};
use crate::value::json::JSON;
use crate::value::number::{Number, Width};
use crate::value::time::Date;
use crate::value::{Currency, Value};

// A call that says no rounding, with one, as its help writes it.
fn with_word(recv: &Expr, name: &str, args: &[Expr], word: &str) -> String {
    let given: Vec<String> = args.iter().take(args.len().saturating_sub(1)).map(show_written).collect();
    format!("{}.{name}({}, \"{word}\")", asked_of(recv), given.join(", "))
}

// Where what a function gives is said, or a value given in its place.
fn given_at(given: &Expr) -> &Span {
    match &given.kind {
        ExprKind::Lambda(it) => &it.body.span,
        _ => &given.span,
    }
}

/// What a `Map` or a `Set` of a kind is made of, `Set.of(items)`.
pub(super) fn made_of(want: &Ty) -> Option<Ty> {
    let kind = if matches!(want.kind, TyKind::Set(_)) { "Set" } else { "Map" };
    let Method { kinds, takes, gives, .. } = asked(kind)?.named("of").next()?;
    let mut known = Given::open(kinds);
    known.learn(gives, want, refine);
    Some(known.put(&takes[0].kind()?, &Ty::any()))
}

/// What a program writes for a method that another language gives a value of this kind.
pub(super) fn said_of(kind: &TyKind, name: &str) -> Option<&'static str> {
    match kind {
        TyKind::Map(..) => foreign::of_map(name),
        TyKind::Set(_) => foreign::of_set(name),
        TyKind::Number(_) => foreign::of_number(name),
        TyKind::Text => foreign::of_text(name),
        _ => None,
    }
}

// What makes a number of a value that is none, `Int.of(typed)`.
fn made_number(kind: Number, arg: &Expr, of: &TyKind) -> Option<String> {
    let (name, shown) = (kind.name(), show_written(arg));
    Some(match of {
        TyKind::Text => format!("{name}.parse({shown}) is an Option of the number that a text writes"),
        TyKind::Duration => format!("{} / 1.min is how many minutes it has, an Int", asked_of(arg)),
        TyKind::Money(cur) => {
            let cur = cur.as_deref().unwrap_or("EUR").to_lowercase();
            format!("{}.divide(1 {cur}, 0, \"down\") is the amount in the smallest part of its currency", asked_of(arg))
        }
        TyKind::Bool => format!("if {shown} {{ 1 }} else {{ 0 }}"),
        TyKind::Opt(_) => format!("name what it holds first: if {shown} is some(found)"),
        _ => return None,
    })
}

impl<'a> Checker<'a> {
    // `K.of(x)`, `K.holds(x)`, `K.parse(text)`, and `K.wrap(x)`, of a kind of number `K`: a number in the kind, whether
    // the kind holds it, the number a text writes, which a person may type anything in, and the bits that fit.
    fn of_kind(&mut self, e: &'a Expr, kind: Number, name: &str, args: &'a [Expr], scope: &mut Scope) -> Ty {
        let mut given: Vec<Ty> = args.iter().map(|arg| self.expr(arg, scope)).collect();
        let shown = kind.name();
        // A number written to be brought into a kind is of that kind at once; one that is asked about, or cut to its
        // bits, is of the kind it has by itself, or of the largest when an Int does not hold it.
        if let ([arg], [one]) = (args, given.as_mut_slice()) {
            if name == "of" {
                *one = self.settle(arg, one.clone(), &number(kind));
            } else if self.found.unheld.contains_key(&arg.id) {
                *one = self.settle(arg, one.clone(), &number(Number::Fixed(Width::U128)));
            }
        }
        let one = match given.as_slice() {
            [one] => Some(one.kind.clone()),
            // `Int.parse("ff", 16)`, of digits in another base.
            [one, base] if name == "parse" && kind.is_whole() && fits(base, &int()) => Some(one.kind.clone()),
            _ => None,
        };
        let is_number = matches!(one, Some(TyKind::Any | TyKind::Number(_)));
        let is_whole = match one {
            Some(TyKind::Any) => true,
            Some(TyKind::Number(one)) => one.is_whole(),
            _ => false,
        };
        let (fine, takes, result) = match name {
            "parse" => {
                let takes = if kind.is_whole() {
                    "the Text to read, and its base when it is not 10"
                } else {
                    "the Text to read"
                };
                (matches!(one, Some(TyKind::Any | TyKind::Text)), takes, Ty::opt(number(kind)))
            }
            "of" => (is_number, "one number", number(kind)),
            "holds" => (is_number, "one number", boolean()),
            "wrap" if kind.is_whole() => (is_whole, "one whole number", number(kind)),
            _ => {
                let has = if kind.is_whole() { "of, holds, parse, and wrap" } else { "of, holds, and parse" };
                let help = foreign::method(name).map_or_else(|| format!("{shown}.parse(text)"), str::to_string);
                self.err(&e.span, format!("{shown} has {has}, and not {name}"), Some(help));
                return Ty::any();
            }
        };
        if !fine {
            let help = match (args, &one) {
                ([arg], Some(one)) if name == "of" => made_number(kind, arg, one),
                _ => None,
            };
            let example = if name == "parse" { "typed" } else { "n" };
            let help = help.unwrap_or_else(|| format!("{shown}.{name}({example})"));
            self.err(&e.span, format!("{shown}.{name} takes {takes}"), Some(help));
        }
        result
    }

    // `Json.read[Order](text)`, what a text of JSON, or a part of it that is held as a `Json`, says as a kind, or what is
    // wrong of it, and `Json.write(value)`, the JSON of a value.
    fn of_json(&mut self, e: &'a Expr, scope: &mut Scope) -> Ty {
        let ExprKind::Method { name, args, kind, .. } = &e.kind else { unreachable!("what Json is asked") };
        let mut given = Vec::with_capacity(args.len());
        for arg in args {
            self.ask(arg, &Ty::any());
            given.push(self.expr(arg, scope));
        }
        let shown = args.iter().map(show_written).collect::<Vec<_>>().join(", ");
        match (name.as_str(), given.as_slice(), kind) {
            ("read", [of], Some(kind)) if fits(of, &text()) || is_json(of) => Ty::result(self.read_as(e, kind), text()),
            ("read", [_], None) => {
                let help = format!("Json.read[Order]({shown}), and Json.read[Json]({shown}) of JSON of any form");
                self.err(&e.span, "Json.read says the kind that it reads a text as", Some(help));
                Ty::any()
            }
            ("read", ..) => {
                self.err(&e.span, "Json.read takes the Text to read, or a Json", Some("Json.read[Order](text)".into()));
                Ty::any()
            }
            ("write", [of], _) => {
                if of.kind == TyKind::Secret {
                    self.err(&args[0].span, "a secret is never written", None);
                }
                self.read_whole(of, "written", &e.span);
                text().with_marks([&compared(self.prog, of)])
            }
            ("write", ..) => {
                self.err(&e.span, "Json.write takes the value to write", Some("Json.write(order)".into()));
                text()
            }
            (other, ..) => {
                let ours = match other {
                    "parse" | "loads" | "load" | "decode" | "deserialize" | "of" => "read",
                    "stringify" | "dumps" | "dump" | "encode" | "serialize" => "write",
                    _ => "",
                };
                let help = match ours {
                    "read" => format!("Json.read[Order]({shown})"),
                    "write" => format!("Json.write({shown})"),
                    _ => "Json.read[Order](text), and Json.write(order)".into(),
                };
                self.err(&e.span, format!("Json has read and write, and not {other}"), Some(help));
                Ty::any()
            }
        }
    }

    // `Date.of(2026, 12, 25)`, `Set.of(items)`: a value of a kind made of others, or read from a text.
    fn of_itself(
        &mut self,
        e: &'a Expr,
        (kind, methods): (&str, &'static Asked),
        args: &'a [Expr],
        scope: &mut Scope,
    ) -> Ty {
        let ExprKind::Method { name, .. } = &e.kind else { unreachable!("what a kind is asked") };
        let Some(method) = methods.method(name, args) else {
            for arg in args {
                self.ask(arg, &Ty::any());
                self.expr(arg, scope);
            }
            let help = match kind {
                "TimeOfDay" => Some("one that the program writes is a text, \"09:30\"".to_string()),
                "Zone" => Some("one that the program writes is a text, \"Europe/Rome\"".to_string()),
                _ => None,
            };
            self.err(&e.span, format!("{kind} has {}, and not {name}", listed(&methods.names())), help);
            return Ty::any();
        };
        let made = self.of_library(e, None, (methods, method), args, scope);
        if let ("Date", "of", [year, month, day]) = (kind, name.as_str(), args) {
            self.day_written(e, [year, month, day]);
        }
        made
    }

    // `Date.of(2026, 12, 25)`, a day of the program, which is known before it runs.
    fn day_written(&mut self, e: &Expr, parts: [&Expr; 3]) {
        let [ExprKind::Int(y), ExprKind::Int(m), ExprKind::Int(d)] = parts.map(|part| &part.kind) else {
            if parts.iter().all(|part| fits(self.types.get(&part.id).unwrap_or(&Ty::any()), &int())) {
                let [y, m, d] = parts.map(show_written);
                let help = format!("Date.of_parts({y}, {m}, {d}) is an Option of the day that they make");
                self.err(&e.span, "Date.of writes a day in numbers, and one of these is worked out", Some(help));
            }
            return;
        };
        let part = |n: &i128| i64::try_from(*n).ok();
        if let Some(day) = part(y).zip(part(m)).zip(part(d)).and_then(|((y, m), d)| Date::of(y, m, d)) {
            self.found.number.insert(e.id, Value::Date(day));
        } else {
            self.err(&e.span, format!("{y}-{m:02}-{d:02} is not a day of the calendar"), None);
        }
    }

    // What a method of the library gives, asked of `recv`, a value of kind `t`, or of a kind itself: what it is given is
    // held to what it takes, and a number written there is of the kind it takes.
    fn of_library(
        &mut self,
        e: &'a Expr,
        recv: Option<(&'a Expr, &Ty)>,
        (methods, method): (&'static Asked, &'static Method),
        args: &'a [Expr],
        scope: &mut Scope,
    ) -> Ty {
        let Method { name, kinds, of, takes, gives, .. } = method;
        let mut known = Given::open(kinds);
        if let Some((_, t)) = recv {
            // What a value holds came from where it did.
            known.learn(of, &t.each_held(|held| held.with_marks([&t.marks])), refine);
        }
        let is_pattern = |arg: &Expr| matches!(arg.kind, ExprKind::Pattern(_));
        let taken = |at: usize| takes.get(at) == Some(&Takes::Pattern);
        if let Some((_, arg)) = args.iter().enumerate().find(|(at, arg)| is_pattern(arg) && !taken(*at)) {
            self.no_pattern(name, recv.map(|(recv, _)| recv), arg);
            return known.put(gives, &Ty::any());
        }
        if args.len() != takes.len() {
            for arg in args.iter().filter(|arg| !is_pattern(arg)) {
                self.ask(arg, &Ty::any());
                self.expr(arg, scope);
            }
            self.not_so_many(e, recv.map(|(recv, _)| recv), methods, args, &known);
            return known.put(gives, &Ty::any());
        }
        if let ("fold", [start, each]) = (name.as_str(), args)
            && let ExprKind::Lambda(it) = &each.kind
            && it.params.len() == 2
        {
            return self.fold(start, (each, it), &known.put(&Ty::taken(&kinds[0]), &Ty::any()), scope);
        }
        if let ("sort_by" | "min_by" | "max_by", [by], Some((recv, _))) = (name.as_str(), args, recv)
            && self.compares_two(recv, name, by)
        {
            return known.put(gives, &Ty::any());
        }
        if let ("replace", [part, by], Some((recv, _))) = (name.as_str(), args, recv)
            && written(by).is_some()
        {
            self.replaced_by(recv, part, by);
            return known.put(gives, &Ty::any());
        }
        for (arg, _) in args.iter().zip(takes).filter(|(_, takes)| **takes == Takes::Pattern) {
            if let ExprKind::Pattern(written) = &arg.kind {
                let found = self.pattern(&arg.span, written);
                // What it finds came from where the text did.
                let found = recv.map_or(found.clone(), |(_, t)| found.with_marks([&t.marks]));
                if let Some(kind) = kinds.iter().find(|kind| kind.name == "Found") {
                    known.learn(&Ty::taken(kind), &found, refine);
                }
            }
        }
        let places = args.iter().zip(takes).filter_map(|(arg, takes)| Some((arg, takes.kind()?)));
        let places: Vec<Placed> = places.collect();
        let found = self.find(kinds, &places, None, Some(known), scope);
        for (at, (arg, takes)) in args.iter().zip(takes).enumerate() {
            let (got, want) = if let Some(place) = takes.kind() {
                self.placed(found.as_ref(), (arg, place), scope)
            } else if let (Takes::Pattern, ExprKind::Pattern(_)) = (takes, &arg.kind) {
                continue;
            } else {
                let got = self.expr(arg, scope);
                (got, Ty::any())
            };
            let fine = match takes {
                Takes::Rounding | Takes::Algorithm => takes.is_word(arg),
                Takes::Pattern => false,
                Takes::Share => fits(&got, &int()) || got.kind == TyKind::Number(Number::Decimal),
                Takes::Kind(_) => fits(&got, &want),
            };
            if !fine {
                self.not_taken(recv.map(|(recv, _)| recv), (method, args), at, (&got, &want), found.as_ref());
            }
        }
        let Some(given) = found else { return gives.clone() };
        let made = given.put(gives, &Ty::any());
        match name.as_str() {
            "sum" => self.sum(e, args.first().map_or(&e.span, given_at), made),
            "mean" => {
                self.mean(args.first().map_or(&e.span, given_at), made.inner().expect("an Option of what is added"));
                made
            }
            // Each value is compared whole with one, as `==` compares two.
            "has" | "index_of" if matches!(of.kind, TyKind::List(_)) => {
                let item = given.put(&Ty::taken(&kinds[0]), &Ty::any());
                self.read_whole(&item, "compared", &e.span);
                made.with_marks([&compared(self.prog, &item)])
            }
            _ => {
                let by = recv.and_then(|(recv, t)| self.by_a_part(recv, name, kinds, t));
                self.held_to(name, kinds, &given.args(), &e.span, by.as_deref());
                // A value made of others says what its keys are.
                if let TyKind::Set(of) | TyKind::Map(of, _) = &made.kind
                    && recv.is_none_or(|(_, t)| t.holds().first().is_some_and(|key| key.is_any()))
                {
                    self.key_kind(of, &e.span);
                }
                made
            }
        }
    }

    // Whether these are the rows of a flow, whose name nothing else takes.
    fn is_flow(&self, rows: &Expr) -> bool {
        match &rows.kind {
            ExprKind::Name(name) => self.prog.flow(name).is_some(),
            ExprKind::Rows { .. } => true,
            _ => false,
        }
    }

    // What is asked of the values of a list by what a function gives of each, where the values themselves are not of what
    // the method takes: `sort_by` for `sort`, with a field that is.
    fn by_a_part(&mut self, recv: &Expr, name: &str, kinds: &[KindParam], t: &Ty) -> Option<String> {
        let by = format!("{name}_by");
        let (TyKind::List(item), false) = (&t.kind, kinds_with(&by).is_empty()) else { return None };
        let ask = &kinds.first()?.asks.first()?.name;
        self.lack(item, ask)?;
        let mut part = "...".to_string();
        if let TyKind::Rec(of) = &item.kind {
            let fields = self.fields_of(&of.name);
            let fits = |field: &String| self.field_type(of, field).is_some_and(|t| self.lack(&t, ask).is_none());
            part = fields.into_iter().find(fits).map_or(part, |field| format!("x.{field}"));
        }
        Some(format!("{}.{by}(|x| {part}) goes by what its function gives of each", asked_of(recv)))
    }

    // Whether a function says how two values compare, as another language puts them in order, where one that says what each
    // goes by is asked for.
    fn compares_two(&mut self, recv: &Expr, by: &str, function: &Expr) -> bool {
        let Some([one, _]) = written(function).map(|it| it.params.as_slice()) else { return false };
        let help = format!("{}.{by}(|{one}| {one}), or what of {one} it goes by", asked_of(recv), one = one.name);
        let message = format!("{by} goes by what its function gives of one value, and this one is given two");
        self.err(&function.span, message, Some(help));
        true
    }

    // A function given to `replace`, which puts the same text in place of all that it finds.
    fn replaced_by(&mut self, recv: &Expr, part: &Expr, by: &Expr) {
        let message = "replace puts one Text in place of all it finds, and replace_by what a function gives of each";
        let part = match &part.kind {
            ExprKind::Text(text) => quoted_pattern(text),
            _ => show_written(part),
        };
        self.err(&by.span, message, Some(format!("{}.replace_by({part}, {})", asked_of(recv), show_written(by))));
    }

    // A pattern given to a method that takes none.
    fn no_pattern(&mut self, name: &str, recv: Option<&Expr>, arg: &Expr) {
        let help = match (name, &arg.kind, recv) {
            ("starts_with" | "ends_with", ExprKind::Pattern(written), Some(recv)) => {
                let one = if written.contains('|') { format!("(?:{written})") } else { written.clone() };
                let at_one_end = if name == "starts_with" { format!("^{one}") } else { format!("{one}$") };
                format!("{}.contains({})", asked_of(recv), quoted_pattern(&at_one_end))
            }
            _ => patterns_go(),
        };
        self.err(&arg.span, format!("{name} takes no pattern"), Some(help));
    }

    // A method given more or fewer values than it takes.
    fn not_so_many(&mut self, e: &Expr, recv: Option<&Expr>, methods: &Asked, args: &[Expr], known: &Given) {
        let ExprKind::Method { name, .. } = &e.kind else { unreachable!("what is asked by a name") };
        if let ("sort" | "min" | "max", [by], Some(recv)) = (name.as_str(), args, recv)
            && self.compares_two(recv, &format!("{name}_by"), by)
        {
            return;
        }
        // One that takes no function, for one that does, and the other way round.
        let meant = match (name.as_str(), args) {
            ("count", []) => Some(("length", "count says which it counts, and length how many there are")),
            ("length", [by]) if written(by).is_some() => {
                Some(("count", "length says how many there are, and count which it counts"))
            }
            ("first", [by]) if written(by).is_some() => {
                Some(("find", "first gives the first of all, and find the first that its function says yes of"))
            }
            ("sort", [by]) if written(by).is_some() => {
                Some(("sort_by", "sort puts values in their own order, and sort_by in that of what its function gives"))
            }
            ("min", [by]) if written(by).is_some() => {
                Some(("min_by", "min gives the least value, and min_by the one its function gives the least of"))
            }
            ("max", [by]) if written(by).is_some() => {
                Some(("max_by", "max gives the greatest value, and max_by the one its function gives the most of"))
            }
            ("unique", [by]) if written(by).is_some() => Some((
                "unique_by",
                "unique keeps one of each value, and unique_by one of those its function gives the same of",
            )),
            ("sort_by", []) => {
                Some(("sort", "sort_by goes by what its function gives, and sort by the values themselves"))
            }
            ("min_by", []) => Some(("min", "min_by goes by what its function gives, and min by the values themselves")),
            ("max_by", []) => Some(("max", "max_by goes by what its function gives, and max by the values themselves")),
            ("unique_by", []) => {
                Some(("unique", "unique_by goes by what its function gives, and unique by the values themselves"))
            }
            _ => None,
        };
        if let (Some((meant, message)), Some(recv)) = (meant, recv) {
            let given: Vec<String> = args.iter().map(show_written).collect();
            let shown = format!("{}.{meant}({})", asked_of(recv), given.join(", "));
            let mended =
                Replace::Text { span: e.span.clone(), old: name.clone(), text: meant.to_string(), short: None };
            self.err_edit(&e.span, message, Some(shown), vec![mended]);
            return;
        }
        let ways: Vec<String> = methods.named(name).map(|one| listed(&all_taken(one, Some(known)))).collect();
        let or = if ways.iter().any(|way| way.contains(" and ")) { ", or " } else { " or " };
        let takes = if ways.iter().all(String::is_empty) { "nothing".to_string() } else { ways.join(or) };
        let word = if args.len() == 1 { "argument" } else { "arguments" };
        let help = match (name.as_str(), args, recv) {
            ("last", [by], Some(recv)) if written(by).is_some() => {
                Some(format!("{}.filter({}).last()", asked_of(recv), show_written(by)))
            }
            _ => None,
        };
        self.err(&e.span, format!("{name} takes {takes}, found {} {word}", args.len()), help);
    }

    // A value that is not what a method takes at its place.
    fn not_taken(
        &mut self,
        recv: Option<&Expr>,
        (method, args): (&Method, &[Expr]),
        at: usize,
        (got, want): (&Ty, &Ty),
        given: Option<&Given>,
    ) {
        let (name, arg) = (&method.name, &args[at]);
        if method.takes[at] == Takes::Pattern {
            let help = match &arg.kind {
                ExprKind::Text(text) => quoted_pattern(&text.replace('\n', "\\n")),
                _ => "one is written where it is asked, r\"\\d+\", and a pure asks it in more places".to_string(),
            };
            self.err(&arg.span, format!("{name} takes a pattern, found {}", show(got)), Some(help));
            return;
        }
        if let (words @ [first, ..], Some(recv)) = (&*method.takes[at].words(), recv) {
            let rounds = method.takes[at] == Takes::Rounding;
            let says = if rounds { "it rounds" } else { "the message is signed" };
            // The one that is meant, by a slip or by the name a token has for it.
            let meant = match &arg.kind {
                ExprKind::Text(word) => {
                    in_a_token(word).filter(|_| !rounds).or_else(|| nearest(word, words.iter().copied()))
                }
                _ => None,
            };
            let all: Vec<String> = words.iter().map(|one| format!("\"{one}\"")).collect();
            let message = format!("{name} says how {says}, as one of {}", all.join(", "));
            self.err(&arg.span, message, Some(with_word(recv, name, args, meant.unwrap_or(first))));
            return;
        }
        if let ("replace", 1, TyKind::Func(..), Some(recv)) = (name.as_str(), at, &got.kind, recv) {
            self.replaced_by(recv, &args[0], arg);
            return;
        }
        // Of more than one, which of them is not.
        let all = all_taken(method, given);
        let place = if all.len() == 1 { String::new() } else { format!(": {} is {}", method.names[at], all[at]) };
        let message = format!("{name} takes {}{place}, found {}", listed(&all), show(got));
        self.err(&arg.span, message, self.turned(got, want));
    }

    // `pin.verify(code)`, a text that is the secret, or `key.verify(message, signature, "hmac_sha256")`, the code of a
    // message under it.
    fn by_a_secret(&mut self, e: &Expr, recv: &Expr, args: &[Expr], given: &[Ty]) {
        let bytes = Ty::of(TyKind::Bytes);
        let named = args.last().and_then(|how| match &how.kind {
            ExprKind::Text(name) => Some((name, Algorithm::of(name)?)),
            _ => None,
        });
        let (reason, help) = match (given, named) {
            ([code], _) if fits(code, &text()) => return,
            ([message, code, _], Some((name, how))) if fits(message, &bytes) && fits(code, &bytes) => {
                if how.is_shared() {
                    return;
                }
                (
                    format!("a signature of {name} is checked with the public key, which is Bytes and no secret"),
                    format!("{}, the code of a message under a secret", with_word(recv, "verify", args, "hmac_sha256")),
                )
            }
            ([_, _, ..], _) => (
                "verify takes the Bytes of a message, those of its code, and how it is made, \"hmac_sha256\" or \"hmac_sha512\"".into(),
                format!("{}.verify(body.bytes(), code, \"hmac_sha256\")", asked_of(recv)),
            ),
            _ => ("verify takes the Text to compare with the secret".into(), "allow pin.verify(code)".into()),
        };
        self.err(&e.span, reason, Some(help));
    }

    // What a pattern finds: its match, a Text, or what its groups take, the only one by itself and more as a tuple.
    fn pattern(&mut self, at: &Span, written: &str) -> Ty {
        let read = match Pattern::read(written, false) {
            Ok(read) => read,
            Err(wrong) => {
                let before: usize = written.chars().take(wrong.at).map(char::len_utf16).sum();
                // Past the `r` and the quote.
                let col = at.col + 2 + u32::try_from(before).unwrap_or_default();
                self.err(&at.to(at.line, col), wrong.reason, wrong.help);
                return Ty::any();
            }
        };
        let mut groups: Vec<Ty> =
            read.groups.iter().map(|missing| if *missing { Ty::opt(text()) } else { text() }).collect();
        match groups.len() {
            0 => text(),
            1 => groups.remove(0),
            _ => Ty::of(TyKind::Tuple(groups)),
        }
    }

    // What a sum gives, of what it adds: a number, an amount, or a length of time, from the zero of its kind.
    fn sum(&mut self, e: &'a Expr, at: &Span, adds: Ty) -> Ty {
        self.found.number.remove(&e.id);
        let zero = match &adds.kind {
            // What starts from an Int needs no start written in the program.
            TyKind::Any | TyKind::Number(Number::Int) => None,
            TyKind::Number(kind) => Some(kind.zero()),
            TyKind::Duration => Some(Value::Duration(0)),
            TyKind::Money(cur) => {
                cur.as_deref().and_then(Currency::of).map(|currency| Value::Money { amount: 0, currency })
            }
            // The version of the pure for each kind has the zero of its own.
            _ if adds.is_asked(Ask::Number) => None,
            _ => {
                self.err(at, format!("sum adds numbers, Money, or Durations, and this is {}", show(&adds)), None);
                return Ty::any();
            }
        };
        if let Some(zero) = zero {
            self.found.number.insert(e.id, zero);
        }
        adds
    }

    fn mean(&mut self, at: &Span, of: &Ty) {
        let (message, help) = match of.kind {
            TyKind::Any | TyKind::Money(_) | TyKind::Duration => return,
            TyKind::Number(kind) if kind != Number::Decimal => return,
            TyKind::Number(_) => (
                "a mean of Decimals is not exact, and does not say how it rounds".to_string(),
                Some(
                    "divide the sum by how many there are: rows.sum(|r| r.rate).divide(Decimal.of(rows.length()), 4, \"half_even\")"
                        .to_string(),
                ),
            ),
            _ => (format!("mean is of numbers, Money, or Durations, and this is {}", show(of)), None),
        };
        self.err(at, message, help);
    }

    // `rows.fold(0, |total, row| total + row.count)`: what it carries is what it starts from, as far as that says it, and
    // what its function goes on with.
    fn fold(&mut self, start: &'a Expr, (each, it): (&'a Expr, &'a Lambda), item: &Ty, scope: &mut Scope) -> Ty {
        let (first, carried) = (start, &it.params[0]);
        let mut start = self.expr(first, scope);
        let said = carried.ty.as_ref().map(|ty| self.taken(ty));
        if let Some(said) = &said {
            start = self.settle(first, start, said);
        }
        // What the function gives, given what is carried.
        let goes = |checker: &mut Self, carried: Ty, gives: Ty, scope: &mut Scope| {
            checker.ask(each, &Ty::func(vec![carried, item.clone()], gives));
            match checker.expr(each, scope).kind {
                TyKind::Func(_, gives) => *gives,
                _ => Ty::any(),
            }
        };
        // In lines read until nothing more is known of what they hold, what a fold carries is one of those.
        if self.lines.are_settled() {
            start = self.starts(&carried.name, first, start, said);
        } else {
            // A number written as the start is of the kind the function goes on with, and what is carried came from what
            // that is made from too: it is read once for these alone.
            let written = said.is_none() && is_literal(first);
            let open = if written { unnumbered(&start) } else { start.clone() };
            let probing = std::mem::replace(&mut self.probing, true);
            let next = goes(self, open, Ty::any(), scope);
            self.probing = probing;
            if written && !is_literal(&it.body) {
                start = self.settle(first, start, &next);
            }
            // An empty start says less than what it goes on with, which is what the function is given.
            let marks = start.marks.clone();
            let both = refine(&start, &next);
            if both.is_none() && !fits(&next, &start) && !fits(&start, &next) {
                let (at, next) = self.wrong_end(&it.body, &next, |of| fits(of, &start));
                let message = format!("a fold starts from {} and goes on with {}", show(&start), show(next));
                self.err(&at.span, message, None);
                return start;
            }
            start = both.unwrap_or(start).with_marks([&marks, &next.marks]);
            // Read for a fold around this one, which only asks what it goes on with, so folds in folds are read as often as
            // they are deep and not twice for each.
            if probing {
                return refine(&next, &start).unwrap_or(start);
            }
        }
        let got = goes(self, start.clone(), start.clone(), scope);
        self.put(&carried.name, &got);
        refine(&start, &got).unwrap_or(start)
    }

    // A method that no Option and no Result has: most often one of what it holds, which may be missing.
    fn of_what_may_be_missing(&mut self, e: &Expr, recv: &Expr, name: &str, t: &Ty) {
        let (own, held): (&[&str], _) =
            if let TyKind::Opt(_) = t.kind { (&["default", "or_err"], "some") } else { (&["default"], "ok") };
        let reason = format!("{} has no method {name}", show(t));
        let near = slip(&e.span, name, own.iter().copied());
        if !near.replace.is_empty() {
            return self.err_edit(&e.span, reason, near.help, near.replace);
        }
        let of = asked_of(recv);
        let instead = foreign::of_option(name).map_or_else(
            || {
                format!(
                    "name what it holds, if {of} is {held}(found), or say what stands for it when it holds none, \
                     {of}.default(...)"
                )
            },
            str::to_owned,
        );
        self.err(&e.span, reason, Some(self.not_had(t, name, &e.span).unwrap_or(instead)));
    }

    // `found.default(0)`, what an Option or a Result holds, or a value when it holds none; and `found.or_err("why")`, an
    // Option as a Result. What is given is worked out only when it is needed.
    fn instead(&mut self, e: &'a Expr, name: &str, of: &Ty, args: &'a [Expr], given: &[Ty]) -> Ty {
        let held = of.holds().first().map_or_else(Ty::any, |held| (*held).clone());
        let ([arg], [got]) = (args, given) else {
            self.err(&e.span, format!("{name} takes 1 argument, found {}", given.len()), None);
            return if name == "default" { held } else { Ty::result(held, Ty::any()) };
        };
        if name == "or_err" {
            if let TyKind::Result(..) = of.kind {
                self.err(&e.span, format!("or_err makes a Result of an Option, and this is {}", show(of)), None);
            }
            return Ty::result(held, got.clone());
        }
        let got = self.settle(arg, got.clone(), &held);
        // Also where neither kind says all, `xs.first().default([])`.
        join(&held, &got).filter(|_| fits(&got, &held)).unwrap_or_else(|| {
            self.err(
                &arg.span,
                format!("default is {}, as what {} holds, found {}", show(&held), show(of), show(&got)),
                None,
            );
            held
        })
    }

    // `history.of(orders.place)`, in a test: how many times an effect was called and committed, by its name.
    fn times_called(&mut self, e: &Expr, args: &'a [Expr], scope: &mut Scope) -> Ty {
        let named = match args {
            [Expr { kind: ExprKind::Name(name) | ExprKind::Call { name, .. }, .. }] => {
                self.prog.effect(name).map(|_| name)
            }
            _ => None,
        };
        let said = named.is_some() && matches!(args[0].kind, ExprKind::Name(_));
        // A name that is not there is told so, and is all that is wrong with it.
        let unknown = named.is_none() && args.iter().any(|arg| self.expr(arg, scope).is_any());
        if !said && !unknown {
            let help = named.map_or("history.of(name), of an effect".into(), |name| format!("history.of({name})"));
            self.err(&e.span, "history.of takes an effect, and is how many times it was called", Some(help));
        }
        int()
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn method(&mut self, e: &'a Expr, scope: &mut Scope) -> Ty {
        let ExprKind::Method { recv, name, args, kind, .. } = &e.kind else { unreachable!() };
        let prog = self.prog;
        let recv_name = match &recv.kind {
            ExprKind::Name(n) => Some(n.as_str()),
            _ => None,
        };
        if recv_name == Some("Id") && name == "new" {
            for arg in args {
                self.expr(arg, scope);
            }
            return id();
        }
        if recv_name == Some("Id") && !scope.has("Id") && name != "parse" {
            self.err(
                &e.span,
                format!("Id has new and parse, and not {name}"),
                Some("Id.new(), or Id.parse(text)".into()),
            );
            for arg in args {
                self.expr(arg, scope);
            }
            return Ty::any();
        }
        // `Id.parse(text)`: the identity a text writes in its 32 hex digits, as a person reads theirs, or none.
        if recv_name == Some("Id") && name == "parse" {
            let given: Vec<Ty> = args.iter().map(|arg| self.expr(arg, scope)).collect();
            if given.len() != 1 || !fits(&given[0], &text()) {
                self.err(&e.span, "Id.parse takes the Text to read", Some("Id.parse(typed)".into()));
            }
            return Ty::opt(id());
        }
        if recv_name == Some(JSON) {
            return self.of_json(e, scope);
        }
        if let Some(kind) = recv_name.filter(|name| !scope.has(name)).and_then(Number::of) {
            return self.of_kind(e, kind, name, args, scope);
        }
        if let Some(kind) = recv_name.filter(|name| !scope.has(name))
            && let Some(methods) = asked(kind)
        {
            return self.of_itself(e, (kind, methods), args, scope);
        }
        let t = self.expr(recv, scope);
        if name == "of" && t == rec("History") {
            return self.times_called(e, args, scope);
        }
        self.is_known(e, recv, name, &t);
        if let Some(interface) = self.of_interface(e, name, &t) {
            let args: Vec<&Expr> = std::iter::once(&**recv).chain(args).collect();
            return self.pure_call(e, &asked_name(interface, name), &args, Some(recv.id), scope);
        }
        let secret = t.kind == TyKind::Secret;
        let query = secret && (name == "query" || name == "one");
        if query && let Some((sql, params)) = args.split_first() {
            self.expr(sql, scope);
            self.sql_params(params, scope);
        }
        // Of a flow, all the rows that the window may see, which the server counts, and not the ones it has.
        if name == "count" && args.is_empty() && total_of(e).is_some_and(|total| self.is_flow(total.rows)) {
            return int();
        }
        let methods = if t.is_any() { None } else { library(&t.kind) };
        if t.kind == TyKind::Text {
            self.found.of_text.insert(e.id);
        } else {
            self.found.of_text.remove(&e.id);
        }
        if let Some((methods, method)) = methods.and_then(|all| Some((all, all.method(name, args)?))) {
            return self.of_library(e, Some((recv, &t)), (methods, method), args, scope);
        }
        let mut given: Vec<Ty> = Vec::new();
        for arg in args.iter().filter(|_| !query) {
            // The mistake is the method, which is of no text or is not there.
            if let ExprKind::Pattern(_) = arg.kind {
                given.push(Ty::any());
                continue;
            }
            self.ask(arg, &Ty::any());
            // What an Option or a Result has instead is worked out when it holds nothing.
            self.under(recv);
            given.push(self.expr(arg, scope));
            self.past();
        }
        let outside = if secret {
            recv_name.and_then(|n| prog.secret(n)).filter(|one| matches!(one.source, Source::Model | Source::Http))
        } else {
            None
        };
        if let Some(outside) = outside {
            return self.outside_call(e, name, kind.as_deref(), args, outside, &given);
        }
        if secret {
            if name == "exec" {
                let conn = recv_name.unwrap_or("db");
                self.err(
                    &e.span,
                    "a write to a database is a message, sent once the event is on disk, and not a value",
                    Some(format!("after 0.ms {conn}.exec(\"insert ...\", x) key x else failed(x)")),
                );
                return Ty::any();
            }
            if query && let Some(kind) = kind {
                let row = self.query_row(kind);
                return if name == "query" { Ty::list(row) } else { Ty::opt(row) };
            }

            if name == "verify" {
                self.by_a_secret(e, recv, args, &given);
                return boolean();
            }
            self.err(
                &e.span,
                format!("a secret is queried or verified, and {name} is neither"),
                Some("db.query(\"select ...\") or pin.verify(text)".into()),
            );
            return Ty::any();
        }
        if name == "contains" {
            if !t.is_any() {
                let has = matches!(t.kind, TyKind::List(_) | TyKind::Set(_) | TyKind::Map(..));
                let help = has.then(|| {
                    let given: Vec<String> = args.iter().map(show_written).collect();
                    format!("{}.has({})", asked_of(recv), given.join(", "))
                });
                self.err(&recv.span, format!("contains is asked of a Text, found {}", show(&t)), help);
            }
            return boolean();
        }
        if name == "short" {
            if !fits(&t, &id()) || !given.is_empty() {
                self.err(
                    &e.span,
                    format!("short is asked of an Id, with nothing, found {}", show(&t)),
                    Some("text \"{order.id.short()}\"".into()),
                );
            }
            return text();
        }
        if let TyKind::Opt(_) | TyKind::Result(..) = &t.kind
            && matches!(name.as_str(), "default" | "or_err")
        {
            return self.instead(e, name, &t, args, &given);
        }
        if t.is_any() {
            return Ty::any();
        }
        if let TyKind::Opt(_) | TyKind::Result(..) = &t.kind {
            self.of_what_may_be_missing(e, recv, name, &t);
            return Ty::any();
        }
        let mut names = methods.map(Asked::names).unwrap_or_default();
        names.extend(self.by_interfaces(&t, &e.span));
        let shown = show(&t);
        // What another kind has is no slip of the keys, and one of those has the edit; otherwise the help lists the methods
        // of the kind.
        let others = kinds_with(name);
        // What another language names so is said with what is written here, unless it is the same word written another way,
        // `indexOf`.
        let word = |name: &str| name.replace('_', "").to_lowercase();
        let same = names.iter().any(|ours| word(ours) == word(name));
        let own = said_of(&t.kind, name).filter(|_| !same);
        let ours = own.or_else(|| foreign::method(name).filter(|_| !same));
        // What is written of this kind is what is asked, and not that another kind has a method of the name.
        let others = if own.is_some() { Vec::new() } else { others };
        let near = if names.is_empty() || !others.is_empty() || ours.is_some() {
            Slip::default()
        } else {
            slip(&e.span, name, names.iter().copied())
        };
        if names.is_empty() {
            let help = if let TyKind::Taken(kind) = &t.kind { Some(any_kind(kind)) } else { ours.map(str::to_string) };
            self.err(&e.span, format!("{shown} has no methods"), self.not_had(&t, name, &e.span).or(help));
        } else if near.replace.is_empty() {
            let mut help: Vec<String> = ours.map(str::to_string).into_iter().collect();
            if t.kind == TyKind::Time && others.contains(&"Zoned") {
                help.push(format!("a Time is read in a zone, time.in_zone(\"Europe/Rome\"), which has {name}"));
            } else if t.kind == TyKind::Text && others == ["Bytes"] {
                let given: Vec<String> = args.iter().map(show_written).collect();
                help.push(format!(
                    "the bytes of a Text have it: {}.bytes().{name}({})",
                    asked_of(recv),
                    given.join(", ")
                ));
            } else if !others.is_empty() {
                help.push(format!("{name} is a method of {}", others.join(", ")));
            }
            // What is written here for it is all there is to know.
            if ours.is_none() && !(t.kind == TyKind::Text && others == ["Bytes"]) {
                help.push(format!("the methods of {shown} are {}", names.join(", ")));
            }
            if let TyKind::Taken(kind) = &t.kind {
                help.push(any_kind(kind));
            }
            let help = self.not_had(&t, name, &e.span).unwrap_or_else(|| help.join("; "));
            self.err(&e.span, format!("{shown} has no method {name}"), Some(help));
        } else {
            self.err_edit(&e.span, format!("{shown} has no method {name}"), near.help, near.replace);
        }
        Ty::any()
    }
}

// `Int and Text`, `Int, Text, and Text`.
fn listed(all: &[impl AsRef<str>]) -> String {
    let all: Vec<&str> = all.iter().map(AsRef::as_ref).collect();
    match all.as_slice() {
        [first @ .., last] if first.len() > 1 => format!("{}, and {last}", first.join(", ")),
        few => few.join(" and "),
    }
}

// Whether a kind is `Json`, JSON of any form.
fn is_json(ty: &Ty) -> bool {
    matches!(&ty.kind, TyKind::Tag(Some(of)) if of.name == JSON)
}

/// Where a pattern is given.
pub(super) fn patterns_go() -> String {
    format!("the methods of a Text that take one are {}", listed(&of_patterns()))
}

// Each thing that a method takes, as a mistake says it, with what is known of the kinds it takes.
fn all_taken(method: &Method, given: Option<&Given>) -> Vec<String> {
    let shown = |place: &Ty| show(&given.map_or_else(|| place.clone(), |given| given.put(place, &Ty::any())));
    method.takes.iter().map(|one| one.said(shown)).collect()
}

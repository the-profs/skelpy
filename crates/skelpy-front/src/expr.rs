//! The compiler of an expression: JavaScript that gives, for every value of the kinds the expression reads, the value
//! the evaluator gives (`skelpy_core::eval`), or that stops and leaves it to the evaluator. The list of what is
//! compiled is closed: a form, an operator of two kinds, a method, is on it only once it was read against the
//! evaluator and is held to it by the calls of `conformance/compiled`. Everything else is refused here, with the
//! reason (`Why`), so a build knows which expressions are the evaluator's before any page runs.
//!
//! A screen asks an expression with `asked_by_screen`. One that is refused here, and one that may stop as it runs, is
//! given to the engine too, which a page fetches when it first needs it (`reserve`): what JavaScript does not compute
//! exactly is never guessed, and never missing either. One that no value of its kinds can stop is written alone.
//!
//! Two things keep compiled code from guessing. The kinds, which the checker found for every expression
//! (`Program::types`), say what is compiled at all: a sum of two `Int` is, a sum of two `Decimal` is not. And what
//! compiled code computes with (`js/values.js`) reads only the values it is sure of, so one the kinds did not tell of,
//! a value that was forgotten, a number past 2^53, stops there.

use crate::js;
use crate::reserve::{self, Reserve};
use crate::screen::Left;
use skelpy_core::check::each::{Asked, Each, asked, written};
use skelpy_core::check::effects::pures_reached;
use skelpy_core::check::program::Program;
use skelpy_core::check::pure::pure_reads;
use skelpy_core::check::types::{self, Ty, TyKind};
use skelpy_core::check::walk::{free_names, tuple_place, walk_expr};
use skelpy_core::syntax::ast::{Base, Expr, ExprKind, Lambda, Part, Pattern, Unop};
use skelpy_core::value::number::Number;
use skelpy_engine::data::As;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

/// Why an expression is the evaluator's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Why(pub(crate) String);

pub(crate) type Made = Result<String, Why>;

pub(crate) fn no<T>(why: impl Into<String>) -> Result<T, Why> {
    Err(Why(why.into()))
}

// A pure as far as it was compiled.
enum Known {
    // Its body is being compiled: a pure that reaches itself is the evaluator's, which counts how deep its calls go.
    Doing,
    // The function of the module that is it, which is given what holds the names of the program, then its arguments.
    Done(usize),
    Engine(Why),
}

/// What an expression of a screen reads that may be another value the next time the screen is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reads {
    /// What its window holds: `=name` a value by its name, `*name` the rows of a flow by the name the window holds
    /// them by, `?effect` whether a call of an effect is on its way, `!effect` why one was refused, and `$variable`
    /// an own value by the variable that holds it.
    pub(crate) held: BTreeSet<String>,
    /// The outermost of the names bound around the expression that it reads, by its place in the scope.
    pub(crate) bound: Option<usize>,
}

/// What a screen asks of an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asks {
    /// Its value.
    Value,
    /// The text a page shows of it.
    Shown,
    /// What an attribute given it holds, or that it is not there; one of ARIA says `true` or `false`.
    Given { aria: bool },
    /// Whether it holds, with what it binds.
    Bound,
    /// Its rows.
    Rows,
    /// The key a row is kept by.
    Key,
}

impl Asks {
    // What is asked of the engine in its place: the key of a row is the text a page shows of it.
    fn of_engine(self) -> As {
        match self {
            Asks::Value => As::Value,
            Asks::Shown | Asks::Key => As::Shown,
            Asks::Given { aria } => As::Given { aria },
            Asks::Bound => As::Bound,
            Asks::Rows => As::Rows,
        }
    }
}

// What a module held when an expression was started (`Compiler::back_to`).
struct Written {
    values: BTreeSet<&'static str>,
    kinds: BTreeSet<&'static str>,
    front: BTreeSet<&'static str>,
    tags: usize,
    functions: usize,
}

/// What the function being written holds.
#[derive(Clone, Default)]
pub(crate) struct Body {
    /// The names bound around the expression, the innermost last, each with the variable that holds it.
    pub(crate) scope: Vec<(String, String)>,
    /// The variables the function declares for what its conditions bind.
    pub(crate) declared: Vec<String>,
    /// How many expressions it is made of, which its steps are counted from.
    pub(crate) nodes: u64,
    // How many functions written inside it were given a variable.
    given: usize,
    // The number its variables are named from: a function written inside another starts after those the other
    // declared, so it declares none of a name the other holds a value in.
    first: usize,
    // Of an expression of a screen: what it reads so far, and how many names were bound around it where it starts. A
    // name no one binds is then one its window holds.
    window: Option<(Reads, usize)>,
    // The variables of the scope that hold an own value, each with whether it may not be there yet: one the engine is
    // asked for.
    owns: BTreeMap<String, bool>,
}

impl Body {
    /// The body of a function of a screen, which holds the names bound around it and declares its variables after
    /// those the functions around it declared.
    pub(crate) fn of_screen(scope: Vec<(String, String)>, owns: BTreeMap<String, bool>, first: usize) -> Body {
        let around = scope.len();
        Body { scope, first, owns, window: Some((Reads::default(), around)), ..Body::default() }
    }

    /// A part of the screen starts: what is read from here is its own.
    pub(crate) fn begin(&mut self) {
        self.window = Some((Reads::default(), self.scope.len()));
    }

    /// What the part read.
    pub(crate) fn read(&mut self) -> Reads {
        self.window.as_mut().map(|(reads, _)| std::mem::take(reads)).unwrap_or_default()
    }

    /// The number the variables of a function written inside this one are named from.
    pub(crate) fn next(&self) -> usize {
        self.first + self.declared.len()
    }

    /// A variable that holds an own value, under its name, and whether it may be read before it is there (`there`, in
    /// `values.js`).
    pub(crate) fn own(&mut self, name: &str, variable: &str, late: bool) {
        self.scope.push((name.to_string(), variable.to_string()));
        self.owns.insert(variable.to_string(), late);
    }

    /// The variables that hold an own value.
    pub(crate) fn owns(&self) -> &BTreeMap<String, bool> {
        &self.owns
    }

    fn reads(&mut self, what: String) {
        if let Some((reads, _)) = &mut self.window {
            reads.held.insert(what);
        }
    }

    // The variable that holds a name bound around the expression, which is read.
    fn bound(&mut self, name: &str) -> Option<String> {
        let at = self.scope.iter().rposition(|(known, _)| known == name)?;
        let held = self.scope[at].1.clone();
        // Of a screen, what is bound around the expression may be another value the next time it is drawn.
        if let Some((reads, around)) = &mut self.window
            && at < *around
        {
            if self.owns.contains_key(&held) {
                reads.held.insert(format!("${held}"));
            } else {
                reads.bound = Some(reads.bound.map_or(at, |outer| outer.min(at)));
            }
        }
        Some(held)
    }

    fn fresh(&mut self) -> String {
        let name = format!("x{}", self.first + self.declared.len());
        self.declared.push(name.clone());
        name
    }

    // A variable for what a function written inside the function is given, which that one declares.
    fn fresh_given(&mut self) -> String {
        self.given += 1;
        format!("g{}", self.given - 1)
    }
}

/// How many steps compiled code counts for each expression a function is made of, when it is entered. The evaluator
/// counts one for the first sixteen of the smallest operations on the longest way through a function and one more for
/// each sixteen after (`eval::cost`), and an expression is a few operations, the largest of them sixteen of the
/// smallest. Four for each is more than it counts for any, which the calls of the suite are held to.
const STEPS_OF_ONE: u64 = 4;

/// Where a module imports what it computes and is drawn with from.
#[derive(Clone, Copy)]
pub(crate) enum From<'a> {
    /// The folder of the sources as they are written: `values.js`, `kinds.js`, and `front.js`.
    Sources(&'a str),
    /// The one module they were joined to (`link`), by its address.
    Joined(&'a str),
}

/// The compiler of the expressions of one program, and the module they are written into.
pub(crate) struct Compiler<'p> {
    prog: &'p Program,
    // What the module imports of `values.js`, of `kinds.js` and of `front.js`.
    values: BTreeSet<&'static str>,
    kinds: BTreeSet<&'static str>,
    front: BTreeSet<&'static str>,
    // The tags the module names, each made once.
    tags: Vec<String>,
    pures: HashMap<String, Known>,
    functions: Vec<String>,
    // Whether what was written since it was last asked may stop as it runs, for what it is given: it is then the
    // engine's to work out.
    stops: bool,
    // Whether what was written since it was last asked may stop at all, for what is not there yet too.
    halts: bool,
    /// Whether what a screen asks now is asked as soon as the screen is drawn, whatever it shows.
    pub(crate) at_once: bool,
    // What a screen gives the engine.
    pub(crate) reserve: Reserve,
}

impl<'p> Compiler<'p> {
    pub(crate) fn new(prog: &'p Program) -> Self {
        Compiler {
            prog,
            values: BTreeSet::new(),
            kinds: BTreeSet::new(),
            front: BTreeSet::new(),
            tags: Vec::new(),
            pures: HashMap::new(),
            functions: Vec::new(),
            stops: false,
            halts: false,
            at_once: false,
            reserve: Reserve::default(),
        }
    }

    /// What the module imports, by the names the sources give.
    pub(crate) fn imports(&self) -> BTreeSet<&'static str> {
        self.values.iter().chain(&self.kinds).chain(&self.front).copied().collect()
    }

    /// The module as far as it was written: what it imports, the tags it names, and its functions.
    pub(crate) fn module(&self, from: From) -> String {
        let mut out = String::new();
        let mut import = |names: &BTreeSet<&'static str>, file: &str| {
            if !names.is_empty() {
                let names: Vec<&str> = names.iter().copied().collect();
                let _ = writeln!(out, "import {{ {} }} from {}", names.join(", "), js::text(file));
            }
        };
        match from {
            From::Sources(folder) => {
                import(&self.values, &format!("{folder}/values.js"));
                import(&self.kinds, &format!("{folder}/kinds.js"));
                import(&self.front, &format!("{folder}/front.js"));
            }
            From::Joined(module) => import(&self.imports(), module),
        }
        for (at, tag) in self.tags.iter().enumerate() {
            let _ = writeln!(out, "const c{at} = new Tag({})", js::text(tag));
        }
        for function in &self.functions {
            out.push_str(function);
            out.push('\n');
        }
        out
    }

    pub(crate) fn value(&mut self, name: &'static str) -> &'static str {
        self.halts = true;
        self.values.insert(name);
        name
    }

    /// Whether what a screen was written since this was last asked may stop: a part that may keeps what it showed then
    /// (`w.x`, in `front.js`), and one that may not is not guarded.
    pub(crate) fn may_halt(&mut self) -> bool {
        std::mem::take(&mut self.halts)
    }

    // What of `values.js` may stop, for a value the kinds of an expression do not tell of: a number past 2^53, a value
    // that was forgotten, more steps than there are.
    fn stopping(&mut self, name: &'static str) -> &'static str {
        self.stops = true;
        self.value(name)
    }

    // What of `values.js` reads a part of a value, and stops only at a value of another kind: where the kind is sure it
    // is not one the engine is asked for, and the part that holds it is on its guard all the same.
    fn part_of(&mut self, name: &'static str, sure: bool) -> &'static str {
        self.stops |= !sure;
        self.value(name)
    }

    pub(crate) fn kind(&mut self, name: &'static str) -> &'static str {
        self.kinds.insert(name);
        name
    }

    /// What a screen is drawn with (`js/front.js`), by its name there.
    pub(crate) fn front(&mut self, name: &'static str) -> &'static str {
        self.halts |= matches!(name, "S" | "G" | "K" | "V" | "W");
        self.front.insert(name);
        name
    }

    fn tag(&mut self, name: &str) -> String {
        self.kind("Tag");
        let at = self.tags.iter().position(|known| known == name).unwrap_or_else(|| {
            self.tags.push(name.to_string());
            self.tags.len() - 1
        });
        format!("c{at}")
    }

    pub(crate) fn ty(&self, e: &Expr) -> Option<&'p Ty> {
        self.prog.types.get(&e.id)
    }

    // The kind of an expression as a program writes it, where a build says what is not compiled.
    fn said(&self, e: &Expr) -> String {
        self.ty(e).map_or_else(|| "a kind that is not known".to_string(), |ty| format!("`{}`", types::show(ty)))
    }

    pub(crate) fn is(&self, e: &Expr, asked: impl Fn(&TyKind) -> bool) -> bool {
        self.ty(e).is_some_and(|ty| asked(&ty.kind))
    }

    /// A pure of the program as a function of the module, written once.
    pub(crate) fn pure(&mut self, name: &str) -> Made {
        match self.pures.get(name) {
            Some(Known::Done(at)) => return Ok(format!("p{at}")),
            Some(Known::Engine(why)) => return Err(why.clone()),
            Some(Known::Doing) => return no(format!("the pure {name}, which reaches itself")),
            None => {}
        }
        let Some(pure) = self.prog.pure(name) else { return no(format!("the pure {name}, which the program has not")) };
        self.pures.insert(name.to_string(), Known::Doing);
        let made = (|| {
            if !pure.kinds.is_empty() {
                return no(format!("the pure {name}, which takes kinds"));
            }
            let mut body = Body::default();
            for (at, param) in pure.params.iter().enumerate() {
                body.scope.push((param.name.clone(), format!("a{at}")));
            }
            let params: Vec<String> = (0..pure.params.len()).map(|at| format!("a{at}")).collect();
            let value = self.ex(&pure.body, &mut body)?;
            let at = self.functions.len();
            let cost = self.value("cost");
            let vars =
                if body.declared.is_empty() { String::new() } else { format!("let {}; ", body.declared.join(", ")) };
            let steps = STEPS_OF_ONE * body.nodes + STEPS_OF_ONE;
            let given = std::iter::once("e".to_string()).chain(params).collect::<Vec<_>>().join(", ");
            self.functions.push(format!("function p{at}({given}) {{ {cost}({steps}); {vars}return {value} }}"));
            Ok(at)
        })();
        let known = match &made {
            Ok(at) => Known::Done(*at),
            Err(why) => Known::Engine(why.clone()),
        };
        self.pures.insert(name.to_string(), known);
        made.map(|at| format!("p{at}"))
    }

    // An expression as JavaScript. What its conditions bind is added to the scope where it holds: the caller takes the
    // scope back to where it was once what reads it is written.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn ex(&mut self, e: &Expr, body: &mut Body) -> Made {
        body.nodes += 1;
        match &e.kind {
            ExprKind::Int(n) => match i64::try_from(*n) {
                Ok(n) if n.unsigned_abs() <= SAFE => Ok(n.to_string()),
                _ => no("a number past 2^53 written in the program"),
            },
            ExprKind::Text(text) => Ok(js::text(text)),
            ExprKind::Bool(held) => Ok(held.to_string()),
            ExprKind::None => Ok("null".to_string()),
            ExprKind::Name(name) => self.name(name, body),
            ExprKind::Interp(parts) => self.interp(parts, body),
            ExprKind::Unop { op: Unop::Not, a } if self.is(a, bool) => {
                let not = if self.sure(&[a], body) { "!" } else { self.stopping("not") };
                Ok(format!("{not}({})", self.ex(a, body)?))
            }
            ExprKind::Unop { op: Unop::Neg, a } if self.is(a, int) => {
                Ok(format!("{}({})", self.stopping("neg"), self.ex(a, body)?))
            }
            ExprKind::Unop { op, a } => no(format!("`{}` of {}", unop(*op), self.said(a))),
            ExprKind::Binop { op, a, b } if op == "and" || op == "or" => {
                // What the first of an `and` binds holds in the second, and after both.
                let first = self.condition(a, body)?;
                let names = body.scope.len();
                let second = self.condition(b, body)?;
                if op == "or" {
                    body.scope.truncate(names);
                }
                Ok(format!("({first} {} {second})", if op == "and" { "&&" } else { "||" }))
            }
            ExprKind::Binop { op, a, b } => {
                let Some(with) = self.operator(op, a, b) else {
                    return no(format!("`{op}` of {} and {}", self.said(a), self.said(b)));
                };
                let sign = match with {
                    "eq" => "===",
                    "ne" => "!==",
                    "lt" | "le" | "gt" | "ge" => op.as_str(),
                    _ => "",
                };
                if sign.is_empty() || !self.sure(&[a, b], body) {
                    return Ok(format!("{}({}, {})", self.stopping(with), self.ex(a, body)?, self.ex(b, body)?));
                }
                // Two of a kind that JavaScript compares as the evaluator does are compared by it, whatever they are:
                // whole numbers past 2^53 too, which are its large ones.
                Ok(format!("({}{sign}{})", self.comparable(a, body)?, self.comparable(b, body)?))
            }
            ExprKind::If { cond, then, els } => {
                let names = body.scope.len();
                let cond = self.condition(cond, body)?;
                let then = self.ex(then, body)?;
                body.scope.truncate(names);
                Ok(format!("({cond} ? {then} : {})", self.ex(els, body)?))
            }
            ExprKind::Is { .. } => {
                let names = body.scope.len();
                let asked = self.asked(e, body)?;
                body.scope.truncate(names);
                Ok(asked)
            }
            ExprKind::Some(value) => Ok(format!("new {}({})", self.kind("Some"), self.ex(value, body)?)),
            ExprKind::Ok(value) => Ok(format!("new {}({})", self.kind("Ok"), self.ex(value, body)?)),
            ExprKind::Err(value) => Ok(format!("new {}({})", self.kind("Err"), self.ex(value, body)?)),
            ExprKind::List(items) => Ok(format!("[{}]", self.all(items, body)?)),
            ExprKind::Tuple(items) => Ok(format!("new {}([{}])", self.kind("Tuple"), self.all(items, body)?)),
            ExprKind::Field { a, name, blank, base: Base::There, .. } => {
                let of = self.ex(a, body)?;
                let written = name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
                match (tuple_place(name), blank) {
                    (Some(at), None) => {
                        let sure = self.sure(&[a], body) && self.is(a, |kind| matches!(kind, TyKind::Tuple(_)));
                        Ok(format!("{}({of}, {at})", self.part_of("place", sure)))
                    }
                    // A field of a record that holds no person's value is where JavaScript has it.
                    (None, None)
                        if written && self.sure(&[a, e], body) && self.is(a, record) && !self.reaches_some(a, name) =>
                    {
                        Ok(format!("{of}.{name}"))
                    }
                    (None, None) => {
                        let sure = self.sure(&[a], body) && self.is(a, record);
                        Ok(format!("{}({of}, {})", self.part_of("field", sure), js::text(name)))
                    }
                    // A person's field, and what it reads as once the person is forgotten, which is a value written
                    // out: nothing is worked out to make it.
                    (None, Some(blank)) => {
                        let blank = self.ex(blank, body)?;
                        let sure = self.sure(&[a], body) && self.is(a, record);
                        Ok(format!("{}({of}, {}, {blank})", self.part_of("fieldOr", sure), js::text(name)))
                    }
                    (Some(_), Some(_)) => no("a place of a tuple that is a person's"),
                }
            }
            ExprKind::Field { .. } => no("a field of what may be missing"),
            // A preview of a pure is a call of it.
            ExprKind::Call { name, args, as_: None, in_: None } | ExprKind::Preview { name, args } => {
                let function = self.pure(name)?;
                // A function counts its steps, which may be more than there are.
                self.stops = true;
                // What a pure reads of the program, a screen that calls it reads.
                for shared in pure_reads(self.prog, name) {
                    body.reads(format!("={shared}"));
                }
                let args = self.all(args, body)?;
                Ok(format!("{function}(e{}{args})", if args.is_empty() { "" } else { ", " }))
            }
            ExprKind::Range { from, to } if self.is(from, int) && self.is(to, int) => {
                Ok(format!("{}({}, {})", self.stopping("range"), self.ex(from, body)?, self.ex(to, body)?))
            }
            ExprKind::Method { .. } => self.method(e, body),
            // What a window knows of the calls it made (`skelpy_client::calls`): whether one of an effect is on its
            // way, and why the last was refused, of those given these values first.
            ExprKind::Pending { name, args } if body.window.is_some() => {
                body.reads(format!("?{name}"));
                Ok(format!("w.q({}, [{}])", js::text(name), self.all(args, body)?))
            }
            ExprKind::Refusal { name, args, err: false } if body.window.is_some() => {
                body.reads(format!("!{name}"));
                Ok(format!("w.f({}, [{}])", js::text(name), self.all(args, body)?))
            }
            other => no(format!("an expression that is {}", form(other))),
        }
    }

    // A method, of those on the list. What the evaluator makes of one turns on its name, and on the value it is asked
    // of as it runs (`eval::build`, `Builder::method`): each is compiled for the kinds the checker found, and what
    // runs asks the value again.
    fn method(&mut self, e: &Expr, body: &mut Body) -> Made {
        let ExprKind::Method { recv, name, args, .. } = &e.kind else { unreachable!("a method") };
        // What is asked of each value of a list. The evaluator makes one loop of all that is asked one after the other
        // (`eval::build::chain`), and compiled code makes each list: the same values, and more steps counted.
        if let Some(Asked { what, list, by, .. }) = asked(e) {
            return match (what, by.and_then(written)) {
                (Each::Map, Some(by)) => self.mapped(list, by, body),
                _ => no(format!("`{name}` of each value of a list")),
            };
        }
        let with = match (name.as_str(), args.as_slice()) {
            ("contains", [part]) if self.is(recv, text) && self.is(part, text) => self.stopping("contains"),
            ("length", []) if self.sure(&[recv], body) && self.is(recv, list) => {
                return Ok(format!("{}.length", self.ex(recv, body)?));
            }
            ("length", []) if self.is(recv, counted) => self.part_of("length", self.sure(&[recv], body)),
            ("has", [_]) if self.is(recv, |kind| keyed(kind, key_of)) => self.stopping("has"),
            _ => return no(format!("the method `{name}` of {}", self.said(recv))),
        };
        let of = self.ex(recv, body)?;
        let args = self.all(args, body)?;
        Ok(format!("{with}({of}{}{args})", if args.is_empty() { "" } else { ", " }))
    }

    // `list.map(|value| made)`: a list of what the function gives of each value of a list, or of each whole number of
    // a range, which is a name in the function like another, the text of its shape when it has one
    // (`syntax::parser`, `unpack`).
    fn mapped(&mut self, list: &Expr, by: &Lambda, body: &mut Body) -> Made {
        let [given] = by.params.as_slice() else { return no("a map by a function of more than one value") };
        let (with, over) = match &list.kind {
            ExprKind::Range { from, to } if self.is(from, int) && self.is(to, int) => {
                body.nodes += 1;
                ("mapUpTo", format!("{}, {}", self.ex(from, body)?, self.ex(to, body)?))
            }
            _ if self.is(list, |kind| matches!(kind, TyKind::List(_))) => ("map", self.ex(list, body)?),
            _ => return no("a map of what is no list"),
        };
        let (value, before, names) = (body.fresh_given(), body.nodes, body.scope.len());
        body.scope.push((given.name.clone(), value.clone()));
        let made = self.ex(&by.body, body);
        body.scope.truncate(names);
        let steps = STEPS_OF_ONE * (body.nodes - before) + STEPS_OF_ONE;
        Ok(format!("{}({over}, {steps}, ({value}) => {})", self.stopping(with), made?))
    }

    // Whether each of these expressions of a screen is of the kind the checker found, whatever it is when it is read:
    // none holds a person's value, which may be one that was forgotten. What a pure is given says nothing of whose it
    // is, so nothing in one is sure.
    fn sure(&self, of: &[&Expr], body: &Body) -> bool {
        body.window.is_some() && of.iter().all(|e| self.ty(e).is_some_and(|ty| ty.marks.personal.is_none()))
    }

    // Whether a field of a row reaches some people and no others, as its view says (`secret to keeper`): it comes as
    // a value that is theirs, or sealed.
    fn reaches_some(&self, row: &Expr, field: &str) -> bool {
        let Some(TyKind::Rec(name)) = self.ty(row).map(|ty| &ty.kind) else { return false };
        self.prog.view(&name.name).is_some_and(|view| view.owned.iter().any(|owned| owned.name == field))
    }

    // What JavaScript compares of a value as the evaluator compares the value: a tag by its name, an identity by its
    // digits, and any other as it is.
    fn comparable(&mut self, e: &Expr, body: &mut Body) -> Made {
        match &e.kind {
            ExprKind::Name(name) if tag_like(name) => {
                body.nodes += 1;
                Ok(js::text(name))
            }
            _ if self.is(e, tag) => Ok(format!("{}.name", self.ex(e, body)?)),
            _ if self.is(e, id) => Ok(format!("{}.hex", self.ex(e, body)?)),
            _ => self.ex(e, body),
        }
    }

    /// An expression as a screen asks it: JavaScript that gives what is asked of it. Where that may stop as it runs,
    /// and where the expression is not compiled at all, the window asks the engine (`V` and `W`, in `front.js`),
    /// which the screen gives the same expression (`reserve`). None when only a page not compiled yet knows what the
    /// expression asks.
    pub(crate) fn asked_by_screen(&mut self, e: &Expr, what: Asks, body: &mut Body) -> Made {
        let (around, written) = (body.clone(), self.written());
        body.nodes = 0;
        self.stops = false;
        let computed = match self.computed(e, what, body) {
            Ok(js) if !self.stops => return Ok(js),
            Ok(js) => format!("()=>{js},{}", STEPS_OF_ONE * body.nodes + STEPS_OF_ONE),
            Err(why) if !reserve::takes(self.prog, e) => return Err(why),
            Err(Why(what)) => {
                self.reserve.left.push(Left { line: e.span.line, what });
                // What was written of it is taken back, and what it reads is found without it.
                *body = around;
                self.back_to(written);
                self.read_by(e, body);
                "0,0".to_string()
            }
        };
        self.stops = true;
        let mut given: Vec<(String, String)> = Vec::new();
        for name in free_names(e, &BTreeSet::new()) {
            if let Some((_, held)) = body.scope.iter().rev().find(|(known, _)| *known == name)
                && !given.iter().any(|(known, _)| *known == name)
            {
                given.push((name, held.clone()));
            }
        }
        let names: Vec<&str> = given.iter().map(|(name, _)| name.as_str()).collect();
        // What a condition binds, which the engine gives beside its answer.
        let binds = if what == Asks::Bound { skelpy_engine::binds(e, &names) } else { Vec::new() };
        let binds: Vec<String> = binds
            .into_iter()
            .map(|name| {
                if let Some((_, held)) = body.scope.iter().rev().find(|(known, _)| *known == name) {
                    return held.clone();
                }
                let held = body.fresh();
                body.scope.push((name, held.clone()));
                held
            })
            .collect();
        // One the page computes is the engine's only if it stops.
        let at_once = self.at_once && !computed.starts_with("()");
        let at = self.reserve.ask(what.of_engine(), &names, e, at_once);
        let held: String = given.iter().flat_map(|(_, held)| [",", held.as_str()]).collect();
        Ok(if binds.is_empty() {
            format!("{}(w,{computed},{at}{held})", self.front("V"))
        } else {
            format!("{}(w,(b)=>{{[{}]=b}},{computed},{at}{held})", self.front("W"), binds.join(","))
        })
    }

    /// Whether the expression a screen asked last may stop, so that the engine is asked.
    pub(crate) fn may_stop(&self) -> bool {
        self.stops
    }

    // What a screen asks of an expression, computed by the page.
    fn computed(&mut self, e: &Expr, what: Asks, body: &mut Body) -> Made {
        match what {
            Asks::Value => self.ex(e, body),
            Asks::Bound => self.condition(e, body),
            Asks::Rows if self.is(e, list) => self.ex(e, body),
            Asks::Rows => no("an `s-for` over what is no list"),
            // A text, a number, and an identity that hold no person's value are shown, and told apart, as JavaScript does.
            Asks::Shown | Asks::Key | Asks::Given { .. }
                if self.sure(&[e], body) && self.is(e, |kind| int(kind) || text(kind) || id(kind)) =>
            {
                self.comparable(e, body)
            }
            Asks::Key if self.is(e, key_of) => Ok(format!("{}({})", self.front("K"), self.ex(e, body)?)),
            Asks::Key => no(format!("a key of the kind {}", self.said(e))),
            Asks::Shown | Asks::Given { .. } => {
                let Some(shows) = self.ty(e).and_then(|ty| shows(&ty.kind)) else {
                    return no(format!("a hole of the kind {}", self.said(e)));
                };
                // An amount past 2^53 is the engine's.
                self.stops |= shows != SHOWN;
                let value = self.ex(e, body)?;
                let by = self.by(shows);
                Ok(match what {
                    Asks::Given { aria: true } => format!("{}({value},1{by})", self.front("G")),
                    Asks::Given { .. } if by.is_empty() => format!("{}({value})", self.front("G")),
                    Asks::Given { .. } => format!("{}({value},0{by})", self.front("G")),
                    _ => format!("{}({value}{by})", self.front("S")),
                })
            }
        }
    }

    // What an expression that is not compiled reads, itself and through the pures it calls: what `ex` finds as it
    // writes one that is.
    fn read_by(&mut self, e: &Expr, body: &mut Body) {
        for name in free_names(e, &BTreeSet::new()) {
            if body.bound(&name).is_none() && !tag_like(&name) && !self.prog.pures.contains(&name) {
                body.reads(format!("={name}"));
            }
        }
        for name in pures_reached(self.prog, [e]) {
            for shared in pure_reads(self.prog, &name) {
                body.reads(format!("={shared}"));
            }
        }
        walk_expr(e, &mut |inside| match &inside.kind {
            ExprKind::Pending { name, .. } => body.reads(format!("?{name}")),
            ExprKind::Refusal { name, .. } => body.reads(format!("!{name}")),
            ExprKind::Rows { held, .. } => body.reads(format!("*{held}")),
            _ => {}
        });
    }

    // How far the module was written, and the module taken back to there: what an expression that turned out to be the
    // engine's had written of it is of no use to the page.
    fn written(&self) -> Written {
        Written {
            values: self.values.clone(),
            kinds: self.kinds.clone(),
            front: self.front.clone(),
            tags: self.tags.len(),
            functions: self.functions.len(),
        }
    }

    fn back_to(&mut self, written: Written) {
        let Written { values, kinds, front, tags, functions } = written;
        (self.values, self.kinds, self.front) = (values, kinds, front);
        self.tags.truncate(tags);
        self.pures.retain(|_, known| !matches!(known, Known::Done(at) if *at >= functions));
        self.functions.truncate(functions);
    }

    // A name: the one bound around the expression, the tag it names when it is written as one, which no other name
    // is (`Op::Name`), or a shared of the program, which what the function is given first holds. The checker lets no
    // name hide another, so which of them a name is does not turn on where it is read.
    pub(crate) fn name(&mut self, name: &str, body: &mut Body) -> Made {
        if let Some(held) = body.bound(name) {
            let late = body.owns.get(&held) == Some(&true);
            return Ok(if late { format!("{}({held})", self.value("there")) } else { held });
        }
        if tag_like(name) {
            return Ok(self.tag(name));
        }
        if self.prog.pures.contains(name) {
            return no(format!("the pure {name} as a value"));
        }
        // A screen reads what its window holds by a name: a shared, a view, a local of its own.
        if self.prog.shared.contains(name) || body.window.is_some() {
            body.reads(format!("={name}"));
            return Ok(format!("{}(e, {})", self.value("N"), js::text(name)));
        }
        no(format!("the name {name}, which is no shared and is not bound here"))
    }

    pub(crate) fn all(&mut self, items: &[Expr], body: &mut Body) -> Made {
        let made: Result<Vec<String>, Why> = items.iter().map(|item| self.ex(item, body)).collect();
        Ok(made?.join(", "))
    }

    // A text with holes: each value as a hole shows it, and the whole no longer than a text may be.
    fn interp(&mut self, parts: &[Part], body: &mut Body) -> Made {
        let mut pieces = Vec::new();
        let mut holes = false;
        for part in parts {
            pieces.push(match part {
                Part::Lit(text) => js::text(text),
                Part::Expr(hole) => {
                    let Some(by) = self.ty(hole).and_then(|ty| shows(&ty.kind)) else {
                        return no(format!("a hole of the kind {}", self.said(hole)));
                    };
                    holes = true;
                    let by = self.by(by);
                    format!("{}({}{by})", self.value("H"), self.ex(hole, body)?)
                }
            });
        }
        if pieces.is_empty() {
            return Ok("\"\"".to_string());
        }
        // The first is a text whatever it is, so what is put after it is put after a text.
        let text = format!("\"\" + {}", pieces.join(" + "));
        Ok(if holes { format!("{}({text})", self.stopping("made")) } else { format!("({text})") })
    }

    // The function of `values.js` that is an operator of two expressions of these kinds; none when it is not compiled.
    fn operator(&self, op: &str, a: &Expr, b: &Expr) -> Option<&'static str> {
        let both = |asked: fn(&TyKind) -> bool| self.is(a, asked) && self.is(b, asked);
        Some(match op {
            "+" if both(int) => "add",
            "+" if both(text) => "cat",
            "-" if both(int) => "sub",
            "*" if both(int) => "mul",
            "/" if both(int) => "div",
            "%" if both(int) => "rem",
            "<" if both(int) || both(text) => "lt",
            "<=" if both(int) || both(text) => "le",
            ">" if both(int) || both(text) => "gt",
            ">=" if both(int) || both(text) => "ge",
            "==" if self.compared(a, b) => "eq",
            "!=" if self.compared(a, b) => "ne",
            _ => return None,
        })
    }

    // Whether `==` of two expressions is compiled: of two of one kind that JavaScript tells apart as the evaluator
    // does. The checker takes no `==` of an `Option`, which is asked its shape.
    fn compared(&self, a: &Expr, b: &Expr) -> bool {
        let both = |asked: fn(&TyKind) -> bool| self.is(a, asked) && self.is(b, asked);
        both(int) || both(text) || both(bool) || both(id) || both(tag)
    }

    /// The rows of a flow that the window of a screen holds by a name (`R`, in `front.js`).
    pub(crate) fn rows(&mut self, held: &str, body: &mut Body) -> String {
        body.reads(format!("*{held}"));
        format!("{}(w.r,{})", self.front("R"), js::text(held))
    }

    // What is given after a value to what shows it, `H` in a text and `S` in a page: nothing for the kinds `shown`
    // shows, which they take when they are given nothing, and else what of `values.js` shows the kind.
    fn by(&mut self, shows: &'static str) -> String {
        if shows == SHOWN { String::new() } else { format!(",{}", self.value(shows)) }
    }

    /// A condition: an expression that is true or false, and nothing else where it is read.
    pub(crate) fn condition(&mut self, e: &Expr, body: &mut Body) -> Made {
        match &e.kind {
            ExprKind::Is { .. } => {
                body.nodes += 1;
                self.asked(e, body)
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                body.nodes += 1;
                let first = self.condition(a, body)?;
                let second = self.condition(b, body)?;
                Ok(format!("({first} && {second})"))
            }
            _ if self.is(e, bool) && self.sure(&[e], body) => self.ex(e, body),
            _ if self.is(e, bool) => Ok(format!("{}({})", self.stopping("B"), self.ex(e, body)?)),
            _ => no("a condition that is no Bool"),
        }
    }

    // `a is some(name)` and the other shapes: whether the value is of the shape, and what it holds bound to the name
    // in the scope, which the caller keeps for as long as it holds.
    fn asked(&mut self, e: &Expr, body: &mut Body) -> Made {
        let ExprKind::Is { a, pattern } = &e.kind else { unreachable!("an is") };
        // What may be missing is found where it is, and makes no `Option` on the way (`Builder::found`).
        if matches!(&a.kind, ExprKind::Index { .. } | ExprKind::Field { base: Base::Maybe | Base::Must, .. }) {
            return no("a shape asked of what may be missing");
        }
        let of = self.ex(a, body)?;
        let (class, name) = match pattern {
            Pattern::None => return Ok(format!("{}({of})", self.value("isNone"))),
            Pattern::Some(name) if self.is(a, |kind| matches!(kind, TyKind::Opt(_))) => ("Some", name),
            Pattern::Ok(name) if self.is(a, |kind| matches!(kind, TyKind::Result(..))) => ("Ok", name),
            Pattern::Err(name) if self.is(a, |kind| matches!(kind, TyKind::Result(..))) => ("Err", name),
            Pattern::Tag(name, names) if names.is_empty() && self.is(a, tag) && self.sure(&[a], body) => {
                return Ok(format!("({of}.name==={})", js::text(name)));
            }
            Pattern::Tag(tag, names) if names.is_empty() => {
                return Ok(format!("{}({of}, {})", self.value("isTag"), js::text(tag)));
            }
            _ => return no(format!("a shape asked of {}", self.said(a))),
        };
        let class = self.kind(class);
        if name.is_empty() {
            return Ok(format!("({of} instanceof {class})"));
        }
        let (seen, held) = (body.fresh(), body.fresh());
        body.scope.push((name.clone(), held.clone()));
        Ok(format!("(({seen} = {of}) instanceof {class} && ({held} = {seen}.value, true))"))
    }
}

// The whole numbers JavaScript holds exactly are those up to 2^53 - 1, either way.
const SAFE: u64 = (1 << 53) - 1;
fn int(kind: &TyKind) -> bool {
    matches!(kind, TyKind::Number(Number::Int))
}

fn text(kind: &TyKind) -> bool {
    matches!(kind, TyKind::Text)
}

fn bool(kind: &TyKind) -> bool {
    matches!(kind, TyKind::Bool)
}

fn id(kind: &TyKind) -> bool {
    matches!(kind, TyKind::Id)
}

fn tag(kind: &TyKind) -> bool {
    matches!(kind, TyKind::Tag(Some(_)))
}

fn record(kind: &TyKind) -> bool {
    matches!(kind, TyKind::Rec(_))
}

fn list(kind: &TyKind) -> bool {
    matches!(kind, TyKind::List(_))
}

// A kind whose values `length` counts.
fn counted(kind: &TyKind) -> bool {
    matches!(kind, TyKind::Text | TyKind::List(_) | TyKind::Map(..) | TyKind::Set(_))
}

// A map or a set, with keys of a kind that is asked.
fn keyed(kind: &TyKind, asked: fn(&TyKind) -> bool) -> bool {
    match kind {
        TyKind::Map(key, _) | TyKind::Set(key) => asked(&key.kind),
        _ => false,
    }
}

// A kind whose values compiled code finds among the keys of a map or a set (`keyOf`, in `values.js`).
fn key_of(kind: &TyKind) -> bool {
    match kind {
        TyKind::Tuple(parts) => parts.iter().all(|part| key_of(&part.kind)),
        kind => int(kind) || text(kind) || bool(kind) || id(kind) || tag(kind),
    }
}

// What of `values.js` shows the kinds most holes are of.
const SHOWN: &str = "shown";

/// What of `values.js` shows a value of this kind in a hole of a text as the evaluator does, or none when nothing
/// compiled does. The checker takes no hole of an `Option`, which may be missing.
pub(crate) fn shows(kind: &TyKind) -> Option<&'static str> {
    if matches!(kind, TyKind::Money(_)) {
        return Some("priced");
    }
    (int(kind) || text(kind) || bool(kind) || id(kind) || tag(kind)).then_some(SHOWN)
}

// Whether a name is written as a tag is, `Paid` or `orders.Paid` (`eval::build`, `tag_like`).
fn tag_like(name: &str) -> bool {
    let last = name.rsplit('.').next().unwrap_or(name);
    last.starts_with(|c: char| c.is_ascii_uppercase()) && last.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn unop(op: Unop) -> &'static str {
    match op {
        Unop::Not => "not",
        Unop::Neg => "-",
        Unop::Bits => "~",
    }
}

// What a form that is not compiled is called where a build says so.
fn form(kind: &ExprKind) -> &'static str {
    match kind {
        ExprKind::Literal(_) | ExprKind::Number(_) => "a number that is no Int",
        ExprKind::Pattern(_) => "a pattern",
        ExprKind::Money { .. } | ExprKind::Currency { .. } => "an amount",
        ExprKind::Call { .. } => "a call as someone, or in an organisation",
        ExprKind::Index { .. } => "a value at a key or a place",
        ExprKind::Method { .. } => "a method",
        ExprKind::Entries(_) => "a map",
        ExprKind::Tag { .. } => "a tag that holds values",
        ExprKind::Try(_) => "a `?`",
        ExprKind::Match(_) | ExprKind::Unmatched => "a match",
        ExprKind::Declassify { .. } => "a declassify",
        ExprKind::Pending { .. } | ExprKind::Refusal { .. } | ExprKind::Offline => "what only a window knows",
        ExprKind::Asked(_) => "what a test asks",
        ExprKind::Rows { .. } => "the rows of a flow",
        ExprKind::Phrase { .. } => "a text of a language",
        ExprKind::Forgotten(_) => "whether a person was forgotten",
        ExprKind::Related { .. } => "a relation",
        ExprKind::Record { .. } => "a record",
        ExprKind::Block(_) => "lines",
        ExprKind::Lambda(_) | ExprKind::Apply { .. } => "a function",
        ExprKind::Range { .. } => "a range of these kinds",
        _ => "of a form that is not compiled",
    }
}

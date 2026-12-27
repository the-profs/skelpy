//! A program compiled once for the world that runs it: each expression of an effect, a test, an invariant, a job of
//! `every`, a screen's start values, and a message's `allow` to a function of the evaluator's code, and each statement
//! to a step whose names are places in a frame, so a call reads its names without looking them up.

use super::tried::WithCode;
use skelpy_core::check::effects::Touched;
use skelpy_core::check::personal::{personal_locks, shortest_keep};
use skelpy_core::check::program::{Program, QueueNeed};
use skelpy_core::check::walk::{children, stmt_exprs, walk_expr, walk_item};
use skelpy_core::errors::Span;
use skelpy_core::eval::code::Code;
use skelpy_core::syntax::ast::{self, CallRef, Expr, ExprKind, ItemKind, Param, Path, Reply, Step, Stmt, StmtKind};
use skelpy_core::syntax::show::{show_written, written_name};
use skelpy_core::value::personal::Mark;
use std::collections::HashMap;
use std::sync::Arc;

/// An expression of the code, and the places of the frame whose values it is given, in the order of its parameters.
#[derive(Debug)]
pub(crate) struct Ex {
    pub(crate) func: usize,
    pub(crate) args: Box<[u16]>,
}

/// A condition and the places of the frame the names it binds go to, in the order the code gives their values.
#[derive(Debug)]
pub(crate) struct Cond {
    pub(crate) ex: Ex,
    pub(crate) binds: Box<[u16]>,
}

/// A call of an effect a line makes: `place(3) as anna in acme`.
#[derive(Debug)]
pub(crate) struct Invoke {
    pub(crate) name: Arc<str>,
    pub(crate) args: Vec<Ex>,
    pub(crate) as_: Option<By>,
    pub(crate) in_: Option<Ex>,
}

/// Who a line of a test makes a call as: the window of a name, or the person whose `Id` a place of the frame holds.
#[derive(Debug)]
pub(crate) enum By {
    Window(Arc<str>),
    Person(u16),
}

/// How a call before a line of a test ended, as the line says it: a refusal with texts that are written, or worked out,
/// and any other between two of them.
#[derive(Debug)]
pub(crate) enum End {
    Done,
    Failure(String),
    Refused(Vec<String>),
    RefusedWith(Vec<Ex>),
}

impl End {
    /// Whether all of these are said by the line alone, and none reads a value.
    pub(crate) fn are_written(ends: &[End]) -> bool {
        !ends.iter().any(|end| matches!(end, End::RefusedWith(_)))
    }
}

/// What a write changes of a shared name: a field of a row, a row, the whole of it, or a field of a record.
#[derive(Debug)]
pub(crate) enum Shape {
    RowField { key: Ex, field: Arc<str> },
    Row { key: Ex },
    Whole,
    Field { field: Arc<str> },
    // A path the checker refuses, said as it is written.
    Other(String),
}

/// `name <- value`.
#[derive(Debug)]
pub(crate) struct Write {
    pub(crate) root: usize,
    pub(crate) shape: Shape,
    pub(crate) value: Ex,
}

/// A message named by `then` or `else`, with its arguments.
#[derive(Debug)]
pub(crate) struct Follow {
    pub(crate) name: Arc<str>,
    pub(crate) args: Vec<Ex>,
}

/// When a message is due, or what a test moves its clock to: milliseconds from now, or what an expression gives.
#[derive(Debug)]
pub(crate) enum Wait {
    Ms(i64),
    Worked(Ex),
}

/// `after wait name(args) in org key k then done(k) else undone(k)`.
#[derive(Debug)]
pub(crate) struct After {
    pub(crate) wait: Wait,
    pub(crate) name: Arc<str>,
    pub(crate) args: Vec<Ex>,
    pub(crate) in_: Option<Ex>,
    pub(crate) key: Option<Ex>,
    /// The connection of a write to a database: its name, and its place in the frame when the frame holds it.
    pub(crate) exec: Option<(String, Option<u16>)>,
    pub(crate) then: Option<Follow>,
    /// The effect that runs when a message with a key is refused; none when it is done then.
    pub(crate) undo: Option<Follow>,
}

/// A statement, with where it is.
#[derive(Debug)]
pub(crate) struct St {
    pub(crate) span: Span,
    pub(crate) kind: Sk,
    /// In a test, what each `?` of the line asks, to say which held nothing.
    pub(crate) asked: Box<[Looked]>,
}

/// What a test says a model or a service answers.
#[derive(Debug)]
pub(crate) enum Replied {
    Value(Ex),
    Status(u16),
    Nothing,
}

/// The forms of a statement as the world runs it.
#[derive(Debug)]
pub(crate) enum Sk {
    Let {
        slot: u16,
        value: Ex,
    },
    LetCall {
        slot: u16,
        name: Arc<str>,
        call: Invoke,
    },
    Call(Invoke),
    Session {
        name: Arc<str>,
        slot: u16,
    },
    /// `database shop "create ..."`: a database of SQLite of the test's own, made by its statements.
    Database {
        name: String,
        sql: String,
    },
    /// `pin = "1234"`, in a test: what a secret of the environment holds.
    Hold {
        secret: String,
        value: Ex,
    },
    /// `bank.post("/charge", _) -> "paid"`: what a model or a service answers the test when it is asked so.
    Answers {
        system: String,
        method: String,
        args: Vec<Option<Ex>>,
        reply: Replied,
    },
    Close(Arc<str>),
    QueueFull {
        name: String,
        body: Vec<St>,
    },
    /// `name = value`: a name of the caller's window, or in a test the start of a shared name, which a later line reads
    /// from the state and not from the frame.
    Assign {
        name: Arc<str>,
        slot: Option<u16>,
        value: Ex,
        shared: Option<usize>,
    },
    Forget(Ex),
    Write(Box<Write>),
    Reject(Ex),
    Result(Ex),
    /// What an effect ends with before its last line, when it gives something.
    Return(Option<Ex>),
    After(Box<After>),
    Stop {
        name: Arc<str>,
        args: Vec<Ex>,
    },
    Drop {
        root: usize,
        key: Option<Ex>,
    },
    At {
        wait: Wait,
        body: Vec<St>,
    },
    /// `at once { ... }`: the calls, each a line of its own or in the block of its gate's message.
    AtOnce(Vec<St>),
    /// `measure { ... }`: the lines whose time a bench takes.
    Measure(Vec<St>),
    GateCall {
        name: Arc<str>,
        key: String,
        body: Vec<St>,
    },
    /// `expect value`.
    Expect {
        value: Ex,
        shown: String,
        looked: Box<[Looked]>,
        // The two sides of an `==`.
        sides: Option<Box<(Ex, Ex)>>,
    },
    /// `expect done or reject "too low"`.
    ExpectEnd(Vec<End>),
    Tell {
        op: String,
        arg: String,
        args: Vec<Ex>,
        in_: Option<Ex>,
    },
    For {
        item: u16,
        name: String,
        list: Ex,
        limit: i64,
        shown: String,
        body: Vec<St>,
    },
    /// `for move in moves { ... }`, in a test.
    Each {
        item: u16,
        name: Arc<str>,
        list: Ex,
        body: Vec<St>,
    },
    If {
        cond: Cond,
        then: Vec<St>,
        els: Vec<St>,
    },
}

/// A parameter of an effect, as a call reads it.
#[derive(Debug)]
pub(crate) struct ParamOf {
    pub(crate) name: Arc<str>,
    pub(crate) personal: Option<String>,
    pub(crate) secret: bool,
}

/// An effect: its declaration, by its place among the program's items, its parameters, its `allow`, its other
/// statements, how many places its frame has, the first its parameters, and what it holds while it runs.
#[derive(Debug)]
pub(crate) struct EffectCode {
    pub(crate) item: usize,
    pub(crate) name: Arc<str>,
    pub(crate) params: Vec<ParamOf>,
    pub(crate) allow: Option<Ex>,
    pub(crate) body: Vec<St>,
    pub(crate) slots: usize,
    pub(crate) needs: Vec<QueueNeed>,
    // The domain it works in: the place of the collection of its roots, and of the parameter that names its root.
    pub(crate) domain: Option<(usize, usize)>,
    // How many bytes its commit writes at most, and how long a call of it waits behind another.
    pub(crate) commit_bytes: usize,
    /// How many steps a call of it takes at most.
    pub(crate) steps: u64,
    pub(crate) wait_ms: i64,
    // The system it first asks and waits for, when it asks one.
    pub(crate) asks: Option<Arc<str>>,
    // The shortest time a person's field it writes, or an effect it runs writes, is kept, when one is kept for a time.
    pub(crate) keep: Option<i64>,
}

/// A test or a bench: its name, what it is tried with, its lines, and how many places its frame has.
#[derive(Debug)]
pub(crate) struct TestCode {
    pub(crate) name: String,
    pub(crate) with: Option<WithCode>,
    pub(crate) body: Vec<St>,
    pub(crate) slots: usize,
}

/// A job of `every`.
#[derive(Debug)]
pub(crate) struct EveryCode {
    pub(crate) name: Arc<str>,
    pub(crate) args: Vec<Ex>,
    pub(crate) ms: i64,
    pub(crate) daily: Option<ast::Daily>,
}

/// A screen: its `allow`, over its parameters, and whether it shows anything of who else is there.
#[derive(Debug)]
pub(crate) struct ScreenCode {
    pub(crate) name: Arc<str>,
    pub(crate) allow: Option<Ex>,
    pub(crate) shows_presence: bool,
}

/// A message: its record, the fields it carries, and its `allow` over the fields of the row it is made of.
#[derive(Debug)]
pub(crate) struct MessageCode {
    pub(crate) of: String,
    pub(crate) fields: Vec<String>,
    pub(crate) allow: Option<Ex>,
}

/// A step of `migrate`: the record, the version it goes from, the one it goes to, and its body as a function of the
/// names it reads, each a field of the row it is given.
#[derive(Debug)]
pub(crate) struct MigrateCode {
    pub(crate) record: String,
    pub(crate) from: i64,
    pub(crate) to: i64,
    pub(crate) func: usize,
    pub(crate) fields: Vec<String>,
    // The kind of each field the first step says it reads, which a row is held to before the step runs.
    pub(crate) kinds: Vec<Option<skelpy_core::syntax::ast::SType>>,
    // The fields that may hold a person's value, which the checker followed into what the step makes.
    pub(crate) theirs: Vec<String>,
}

/// A program compiled for the world.
pub(crate) struct Compiled {
    pub(crate) code: Code,
    pub(crate) shared: Vec<Arc<str>>,
    pub(crate) shared_at: HashMap<Arc<str>, usize>,
    pub(crate) collection: Vec<bool>,
    pub(crate) starts: Vec<Ex>,
    pub(crate) effects: Vec<EffectCode>,
    pub(crate) effect_at: HashMap<Arc<str>, usize>,
    pub(crate) tests: Vec<TestCode>,
    pub(crate) benches: Vec<TestCode>,
    pub(crate) invariants: Vec<InvariantCode>,
    pub(crate) everies: Vec<EveryCode>,
    pub(crate) screens: Vec<ScreenCode>,
    pub(crate) screen_at: HashMap<Arc<str>, usize>,
    pub(crate) messages: HashMap<String, MessageCode>,
    pub(crate) migrates: Vec<MigrateCode>,
    /// What the program says of each field of each record, as sealing a value asks it, and whether any value of the
    /// program can be a person's.
    pub(crate) marks: HashMap<String, Vec<(String, skelpy_core::value::personal::Mark)>>,
    pub(crate) personal: bool,
    /// What each name the code reads and does not make is, by its place among them.
    pub(crate) sources: Vec<super::scope::Source>,
    /// What windows read of the program.
    pub(crate) window: super::flow::WindowCode,
}

impl Compiled {
    pub(crate) fn new(prog: &Program) -> Compiled {
        let mut code = Code::new(prog);
        let shared: Vec<Arc<str>> = prog.shared.keys().map(Arc::from).collect();
        let shared_at = shared.iter().enumerate().map(|(at, name)| (name.clone(), at)).collect();
        let decls: Vec<&ast::Shared> = prog.shared.keys().filter_map(|name| prog.shared_of(name)).collect();
        let collection = decls.iter().map(|decl| matches!(decl.init.kind, ExprKind::List(_))).collect();
        let starts = decls.iter().map(|decl| constant(&mut code, &decl.init)).collect();
        let mut compiled = Compiled {
            code,
            shared,
            shared_at,
            collection,
            starts,
            effects: Vec::new(),
            effect_at: HashMap::new(),
            tests: Vec::new(),
            benches: Vec::new(),
            invariants: Vec::new(),
            everies: Vec::new(),
            screens: Vec::new(),
            screen_at: HashMap::new(),
            messages: HashMap::new(),
            migrates: Vec::new(),
            marks: HashMap::new(),
            personal: false,
            sources: Vec::new(),
            window: super::flow::WindowCode::new(prog),
        };
        let mut touched = Touched::new(prog);
        for name in prog.effects.keys() {
            let Some(effect) = prog.effect(name) else { continue };
            let at = compiled.effects.len();
            let made = compiled.effect(prog, effect, &mut touched);
            compiled.effect_at.insert(made.name.clone(), at);
            compiled.effects.push(made);
        }
        for at in prog.tests.iter().chain(&prog.benches) {
            if let ItemKind::Test(test) = &prog.item(*at).kind {
                compiled.test(prog, test);
            }
        }
        for at in &prog.invariants {
            if let ItemKind::Invariant(rule) = &prog.item(*at).kind {
                let ex = constant(&mut compiled.code, &rule.expr);
                let looked = told_by(&rule.expr)
                    .into_iter()
                    .map(|read| Looked { ex: constant(&mut compiled.code, read), shown: show_written(read) })
                    .collect();
                let span = prog.item(*at).span.clone();
                compiled.invariants.push(InvariantCode { ex, text: rule.text.clone(), looked, span });
            }
        }
        for at in &prog.everies {
            if let ItemKind::Every(job) = &prog.item(*at).kind {
                let args = job.args.iter().map(|arg| constant(&mut compiled.code, arg)).collect();
                #[allow(clippy::cast_possible_truncation)]
                let ms = job.ms as i64;
                compiled.everies.push(EveryCode { name: job.name.as_str().into(), args, ms, daily: job.daily.clone() });
            }
        }
        for name in prog.screens.keys() {
            let Some(screen) = prog.screen(name) else { continue };
            let mut made = compiled.screen(screen);
            if let Some(at) = prog.screens.get(name) {
                walk_item(prog.item(*at), &mut |e| {
                    made.shows_presence |= matches!(&e.kind, ExprKind::Name(read) if read == "presence");
                });
            }
            compiled.screen_at.insert(made.name.clone(), compiled.screens.len());
            compiled.screens.push(made);
        }
        for name in prog.messages.keys() {
            let Some(message) = prog.message(name) else { continue };
            let fields: Vec<String> = prog
                .record(&message.of.name)
                .map(|record| record.fields.iter().map(|field| field.name.clone()).collect())
                .unwrap_or_default();
            let params: Vec<&str> = fields.iter().map(String::as_str).collect();
            let allow = message.allow.as_ref().map(|allow| Ex {
                func: compiled.code.add(allow, &params),
                args: (0..params.len()).map(slot_of).collect(),
            });
            compiled.messages.insert(
                name.to_string(),
                MessageCode {
                    of: message.of.name.clone(),
                    fields: message.fields.iter().map(|field| field.name.clone()).collect(),
                    allow,
                },
            );
        }
        compiled.migrates = migrates_of(prog, &mut compiled.code);
        compiled.marks = marks_of(prog);
        compiled.personal = compiled.marks.values().flatten().any(|(_, mark)| matches!(mark, Mark::Personal { .. }))
            || compiled.effects.iter().any(|effect| effect.params.iter().any(|param| param.personal.is_some()));
        compiled.sources = super::scope::sources(prog, &compiled);
        compiled
    }

    // A test, or a bench, whose lines are compiled as those of a test are.
    fn test(&mut self, prog: &Program, test: &ast::Test) {
        let mut scope = Scope::default();
        let with = test.with.as_ref().map(|with| WithCode::new(prog, with, self, &mut scope));
        let body = self.block(prog, &test.body, &mut scope, true);
        let code = TestCode { name: test.name.clone(), with, body, slots: scope.max };
        let all = if test.bench { &mut self.benches } else { &mut self.tests };
        all.push(code);
    }

    fn effect<'p>(&mut self, prog: &'p Program, effect: &'p ast::Effect, touched: &mut Touched<'p>) -> EffectCode {
        let mut scope = Scope::default();
        for param in &effect.params {
            scope.bind(&param.name);
        }
        let allow = effect.body.iter().find_map(|stmt| match &stmt.kind {
            StmtKind::Allow(expr) => Some(expr),
            _ => None,
        });
        let allow = allow.map(|expr| self.ex(expr, &scope));
        let body = self.block(prog, &effect.body, &mut scope, false);
        let mut needs = touched.of(effect).needs.clone();
        needs.extend(personal_locks(prog, effect));
        needs.extend(skelpy_core::check::domain::nested_domain_needs(prog, effect));
        // Each key once, the first of it kept, as a call takes them.
        let mut seen: Vec<String> = Vec::new();
        needs.retain(|need| {
            let fresh = !seen.contains(&need.key);
            seen.push(need.key.clone());
            fresh
        });
        super::queue::sort_needs(&mut needs);
        EffectCode {
            item: *prog.effects.get(&effect.name).unwrap_or(&usize::MAX),
            name: effect.name.as_str().into(),
            params: effect.params.iter().map(param_of).collect(),
            allow,
            body,
            slots: scope.max,
            needs,
            commit_bytes: usize::try_from(effect.commit_bytes()).unwrap_or(usize::MAX),
            steps: effect.steps().unsigned_abs(),
            wait_ms: effect.wait_ms(),
            asks: skelpy_core::check::expr::asks_first(prog, &effect.name).map(|on| on.name.as_str().into()),
            keep: shortest_keep(prog, &effect.name),
            domain: effect.domain.as_ref().and_then(|domain| {
                let roots = *self.shared_at.get(domain.collection.as_str())?;
                Some((roots, effect.params.iter().position(|param| param.name == domain.param)?))
            }),
        }
    }

    fn screen(&mut self, screen: &ast::Screen) -> ScreenCode {
        let params: Vec<&str> = screen.params.iter().map(|param| param.name.as_str()).collect();
        let allow = screen
            .allow
            .as_ref()
            .map(|allow| Ex { func: self.code.add(allow, &params), args: (0..params.len()).map(slot_of).collect() });
        // A `presence` shows something of who else is there, and so does `presence.count`, which its nodes may read.
        ScreenCode { name: screen.name.as_str().into(), allow, shows_presence: !screen.presence.is_empty() }
    }

    /// An expression, given the names of the frame it reads.
    pub(super) fn ex(&mut self, expr: &Expr, scope: &Scope) -> Ex {
        let (params, args) = scope.read_by(expr);
        Ex { func: self.code.add(expr, &params), args }
    }

    fn cond(&mut self, expr: &Expr, scope: &mut Scope) -> (Cond, usize) {
        let (params, args) = scope.read_by(expr);
        let func = self.code.add_bound(expr, &params);
        let names: Vec<String> = self.code.binds(func).into_iter().map(str::to_string).collect();
        let mark = scope.names.len();
        let binds = names.iter().map(|name| scope.fresh(name)).collect();
        (Cond { ex: Ex { func, args }, binds }, mark)
    }

    fn invoke(
        &mut self,
        name: &str,
        args: &[Expr],
        as_: Option<&ast::As>,
        in_: Option<&Expr>,
        scope: &Scope,
    ) -> Invoke {
        let by = |who: &ast::As| match who {
            ast::As::Window(name) => By::Window(name.as_str().into()),
            ast::As::Person(who) => {
                let ExprKind::Name(name) = &who.kind else { unreachable!("a person is said by a name of the test") };
                By::Person(scope.slot(name).expect("a name that the test holds"))
            }
        };
        Invoke {
            name: name.into(),
            args: args.iter().map(|arg| self.ex(arg, scope)).collect(),
            as_: as_.map(by),
            in_: in_.map(|expr| self.ex(expr, scope)),
        }
    }

    fn wait(&mut self, wait: &ast::Wait, scope: &Scope) -> Wait {
        #[allow(clippy::cast_possible_truncation)]
        match wait {
            ast::Wait::Ms(ms) => Wait::Ms(*ms as i64),
            ast::Wait::Worked(wait) => Wait::Worked(self.ex(wait, scope)),
        }
    }

    fn end(&mut self, end: &ast::End, scope: &Scope) -> End {
        match end {
            ast::End::Done => End::Done,
            ast::End::Failure(name) => End::Failure(name.clone()),
            ast::End::Reject(texts) => {
                let written = |text: &Expr| if let ExprKind::Text(s) = &text.kind { Some(s.clone()) } else { None };
                texts.iter().map(written).collect::<Option<_>>().map_or_else(
                    || End::RefusedWith(texts.iter().map(|text| self.ex(text, scope)).collect()),
                    End::Refused,
                )
            }
        }
    }

    fn follow(&mut self, call: &CallRef, scope: &Scope) -> Follow {
        Follow { name: call.name.as_str().into(), args: call.args.iter().map(|arg| self.ex(arg, scope)).collect() }
    }

    fn root(&self, path: &Path) -> usize {
        *self.shared_at.get(path.root.as_str()).unwrap_or(&usize::MAX)
    }

    // The statements of a block. A name a `let` binds is there after the block, as the first build keeps one; the
    // item of a `for` and the names a condition binds are there only inside it.
    #[allow(clippy::too_many_lines)]
    fn block(&mut self, prog: &Program, stmts: &[Stmt], scope: &mut Scope, in_test: bool) -> Vec<St> {
        let mut out = Vec::new();
        for stmt in stmts {
            let asked = if in_test { self.looked(asked_by(stmt), scope) } else { Box::default() };
            let kind = match &stmt.kind {
                StmtKind::Allow(_)
                | StmtKind::Local { .. }
                | StmtKind::Presence { .. }
                | StmtKind::Own { .. }
                | StmtKind::Derived { .. }
                // The `if`s after it are what is run of a `match`.
                | StmtKind::Cases { .. } => continue,
                StmtKind::Var { .. }
                | StmtKind::While { .. }
                | StmtKind::Break
                | StmtKind::Continue => unreachable!("a line of a pure, which the checker keeps out of an effect"),
                StmtKind::Let { name, expr, .. } => match &expr.kind {
                    ExprKind::Call { name: called, args, as_, in_ } if prog.effects.contains(called) => {
                        let call = self.invoke(called, args, as_.as_ref(), in_.as_deref(), scope);
                        Sk::LetCall { slot: scope.bind(name), name: written_name(name).into(), call }
                    }
                    _ => {
                        let value = self.ex(expr, scope);
                        Sk::Let { slot: scope.bind(name), value }
                    }
                },
                StmtKind::Call { name, args, as_, in_ } => {
                    Sk::Call(self.invoke(name, args, as_.as_ref(), in_.as_ref(), scope))
                }
                StmtKind::Session(name) => Sk::Session { name: name.as_str().into(), slot: scope.bind(name) },
                StmtKind::Close(name) => Sk::Close(name.as_str().into()),
                StmtKind::Database { name, sql, .. } => {
                    Sk::Database { name: name.clone(), sql: sql.clone().unwrap_or_default() }
                }
                StmtKind::Answers(answers) => Sk::Answers {
                    system: answers.asked.system.clone(),
                    method: answers.asked.method.clone(),
                    args: answers.asked.args.iter().map(|arg| arg.as_ref().map(|arg| self.ex(arg, scope))).collect(),
                    reply: match &answers.reply {
                        Reply::Value(value) => Replied::Value(self.ex(value, scope)),
                        Reply::Status(status) => Replied::Status(u16::try_from(*status).unwrap_or(500)),
                        Reply::Nothing => Replied::Nothing,
                    },
                },
                StmtKind::QueueFull { name, body } => {
                    Sk::QueueFull { name: name.clone(), body: self.block(prog, body, scope, in_test) }
                }
                StmtKind::Assign { name, expr } if in_test && prog.secret(name).is_some() => {
                    Sk::Hold { secret: name.clone(), value: self.ex(expr, scope) }
                }
                StmtKind::Assign { name, expr } => {
                    let value = self.ex(expr, scope);
                    let shared = if in_test { self.shared_at.get(name.as_str()).copied() } else { None };
                    let slot = if shared.is_some() { None } else { Some(scope.bind(name)) };
                    Sk::Assign { name: name.as_str().into(), slot, value, shared }
                }
                StmtKind::Forget(expr) => Sk::Forget(self.ex(expr, scope)),
                StmtKind::Write { path, expr } => {
                    let index = path.steps.iter().find_map(|step| match step {
                        Step::Index(key) => Some(key),
                        Step::Field { .. } => None,
                    });
                    let named = path.steps.iter().find_map(|step| match step {
                        Step::Field { name, .. } => Some(name),
                        Step::Index(_) => None,
                    });
                    let shape = match (index, named) {
                        (Some(key), Some(field)) => {
                            Shape::RowField { key: self.ex(key, scope), field: field.as_str().into() }
                        }
                        (Some(key), None) if path.steps.len() == 1 => Shape::Row { key: self.ex(key, scope) },
                        _ if path.steps.is_empty() => Shape::Whole,
                        (None, Some(field)) if path.steps.len() == 1 => Shape::Field { field: field.as_str().into() },
                        _ => Shape::Other(skelpy_core::syntax::show::show_path_written(path)),
                    };
                    let value = self.ex(expr, scope);
                    Sk::Write(Box::new(Write { root: self.root(path), shape, value }))
                }
                // Only what a `forget` cleared is of none of the shapes of its kind.
                StmtKind::Unmatched => {
                    let said = ExprKind::Text("what is asked about was forgotten".into());
                    Sk::Reject(self.ex(&Expr::new(stmt.span.clone(), said), scope))
                }
                StmtKind::Reject(expr) => Sk::Reject(self.ex(expr, scope)),
                StmtKind::Result(expr) => Sk::Result(self.ex(expr, scope)),
                StmtKind::Return(expr) => Sk::Return(expr.as_ref().map(|expr| self.ex(expr, scope))),
                StmtKind::After(after) => {
                    Sk::After(Box::new(After {
                        wait: self.wait(&after.wait, scope),
                        name: after.name.as_str().into(),
                        args: after.args.iter().map(|arg| self.ex(arg, scope)).collect(),
                        in_: after.in_.as_ref().map(|expr| self.ex(expr, scope)),
                        key: after.key.as_ref().map(|expr| self.ex(expr, scope)),
                        exec: after.exec.as_ref().map(|conn| (conn.clone(), scope.slot(conn))),
                        then: after.then.as_ref().map(|call| self.follow(call, scope)),
                        undo: after.undo().map(|call| self.follow(call, scope)),
                    }))
                }
                StmtKind::Stop { name, args } => {
                    Sk::Stop { name: name.as_str().into(), args: args.iter().map(|arg| self.ex(arg, scope)).collect() }
                }
                StmtKind::Drop(path) => {
                    let key = path.steps.iter().find_map(|step| match step {
                        Step::Index(key) => Some(key),
                        Step::Field { .. } => None,
                    });
                    Sk::Drop { root: self.root(path), key: key.map(|key| self.ex(key, scope)) }
                }
                StmtKind::At { wait, body } => {
                    let wait = self.wait(wait, scope);
                    Sk::At { wait, body: self.block(prog, body, scope, in_test) }
                }
                StmtKind::AtOnce { body } => Sk::AtOnce(self.block(prog, body, scope, in_test)),
                StmtKind::Measure { body } => Sk::Measure(self.block(prog, body, scope, in_test)),
                StmtKind::GateCall { name, key, body } => Sk::GateCall {
                    name: name.as_str().into(),
                    key: key.clone(),
                    body: self.block(prog, body, scope, in_test),
                },
                StmtKind::Expect(expr) => {
                    let looked = self.looked(told_by(expr), scope);
                    let sides = match &expr.kind {
                        ExprKind::Binop { op, a, b } if op == "==" => {
                            Some(Box::new((self.ex(a, scope), self.ex(b, scope))))
                        }
                        _ => None,
                    };
                    Sk::Expect { value: self.ex(expr, scope), shown: show_written(expr), looked, sides }
                }
                StmtKind::ExpectEnd(ends) => Sk::ExpectEnd(ends.iter().map(|end| self.end(end, scope)).collect()),
                StmtKind::Tell { op, arg, args, in_ } => Sk::Tell {
                    op: op.clone(),
                    arg: arg.clone(),
                    args: args.iter().map(|arg| self.ex(arg, scope)).collect(),
                    in_: in_.as_ref().map(|expr| self.ex(expr, scope)),
                },
                StmtKind::For { item, list, limit, body, .. } => {
                    let list_ex = self.ex(list, scope);
                    let mark = scope.names.len();
                    let slot = scope.fresh(item);
                    let body = self.block(prog, body, scope, in_test);
                    scope.unbind(mark, 1);
                    Sk::For {
                        item: slot,
                        name: written_name(item).to_string(),
                        list: list_ex,
                        limit: *limit,
                        shown: show_written(list),
                        body,
                    }
                }
                StmtKind::Each { item, list, body, .. } => {
                    let list = self.ex(list, scope);
                    let mark = scope.names.len();
                    let slot = scope.fresh(item);
                    let body = self.block(prog, body, scope, in_test);
                    scope.unbind(mark, 1);
                    Sk::Each { item: slot, name: written_name(item).into(), list, body }
                }
                StmtKind::If { cond, then, els } => {
                    let (cond, mark) = self.cond(cond, scope);
                    let bound = cond.binds.len();
                    let then = self.block(prog, then, scope, in_test);
                    scope.unbind(mark, bound);
                    let els = self.block(prog, els, scope, in_test);
                    Sk::If { cond, then, els }
                }
            };
            out.push(St { span: stmt.span.clone(), kind, asked });
        }
        out
    }

    fn looked(&mut self, read: Vec<&Expr>, scope: &mut Scope) -> Box<[Looked]> {
        read.into_iter().map(|read| Looked { ex: self.ex(read, scope), shown: show_written(read) }).collect()
    }
}

impl Compiled {
    /// What the program says of a field of a record, as sealing a value asks it; with no field, whether the record is
    /// the program's.
    pub(crate) fn mark(&self, record: &str, field: &str) -> Mark {
        let Some(fields) = self.marks.get(record) else { return Mark::NoRecord };
        fields.iter().find(|(name, _)| *name == field).map_or(Mark::Plain, |(_, mark)| mark.clone())
    }
}

// The steps of `migrate`, each a function of the fields of the row it is given.
fn migrates_of(prog: &Program, code: &mut Code) -> Vec<MigrateCode> {
    let mut out = Vec::new();
    for at in &prog.migrates {
        if let ItemKind::Migrate(step) = &prog.item(*at).kind {
            // The names a step reads are the fields of the row it is given: those the first says, or those it reads that
            // are not a tag, nor a name it binds itself, as a map binds its item or `is some(found)` what it found.
            let mut fields: Vec<String> = match &step.reads {
                Some(reads) => reads.iter().map(|param| param.name.clone()).collect(),
                None => Vec::new(),
            };
            if step.reads.is_none() {
                for name in skelpy_core::check::walk::free_names(&step.body, &std::collections::BTreeSet::new()) {
                    if !prog.tags.contains(&name) && !fields.contains(&name) {
                        fields.push(name);
                    }
                }
            }
            let params: Vec<&str> = fields.iter().map(String::as_str).collect();
            let func = code.add(&step.body, &params);
            let kinds = match &step.reads {
                Some(reads) => reads.iter().map(|param| Some(param.ty.clone())).collect(),
                None => vec![None; fields.len()],
            };
            // A later step reads what the first made, which the checker followed.
            let theirs = match &step.reads {
                Some(reads) => reads.iter().filter(|p| p.personal.is_some()).map(|p| p.name.clone()).collect(),
                None => fields.clone(),
            };
            let (record, from, to) = (step.record.clone(), step.from, step.to);
            out.push(MigrateCode { record, from, to, func, fields, kinds, theirs });
        }
    }
    out
}

// What the program says of each field of each record, as sealing a value asks it.
fn marks_of(prog: &Program) -> HashMap<String, Vec<(String, Mark)>> {
    let mut out = HashMap::new();
    for name in prog.records.keys() {
        let Some(record) = prog.record(name) else { continue };
        let marks = record
            .fields
            .iter()
            .map(|field| {
                let mark = match &field.personal {
                    #[allow(clippy::cast_possible_truncation)]
                    Some(subject) => {
                        Mark::Personal { subject: subject.clone(), keep: field.keep.map(|keep| keep as i64) }
                    }
                    None => Mark::Plain,
                };
                (field.name.clone(), mark)
            })
            .collect();
        out.insert(name.to_string(), marks);
    }
    out
}

fn param_of(param: &Param) -> ParamOf {
    ParamOf { name: param.name.as_str().into(), personal: param.personal.clone(), secret: param.secret }
}

fn slot_of(at: usize) -> u16 {
    u16::try_from(at).expect("a frame of fewer than 65536 names")
}

// An expression that reads no name of a frame.
/// An `invariant`: its rule, how it is written, what it reads, and where it is.
#[derive(Debug)]
pub(crate) struct InvariantCode {
    pub(crate) ex: Ex,
    pub(crate) text: String,
    pub(crate) looked: Box<[Looked]>,
    pub(crate) span: Span,
}

/// A value a condition reads, to say what it was when the condition does not hold: `stock` of `stock == 3`.
#[derive(Debug)]
pub(crate) struct Looked {
    pub(crate) ex: Ex,
    pub(crate) shown: String,
}

// What each `?` on a line asks, but for those of the lines that work a value out, which read names of their own.
fn asked_by(stmt: &Stmt) -> Vec<&Expr> {
    fn walk<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
        match &e.kind {
            ExprKind::Lambda(_) | ExprKind::Block(_) | ExprKind::Match(_) => return,
            ExprKind::Try(of) => out.push(of),
            _ => {}
        }
        for part in children(e) {
            walk(part, out);
        }
    }
    let mut out = Vec::new();
    for e in stmt_exprs(stmt) {
        walk(e, &mut out);
    }
    out
}

// The values that tell why a condition does not hold: the two sides of a comparison, what a pattern is held against,
// and what a call is given, each once, but those that say themselves what they are.
fn told_by(condition: &Expr) -> Vec<&Expr> {
    fn says_itself(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::Literal(_)
            | ExprKind::Number(_)
            | ExprKind::Text(_)
            | ExprKind::Bool(_)
            | ExprKind::Money { .. }
            | ExprKind::None
            | ExprKind::Lambda(_) => true,
            ExprKind::Tag { args, .. } | ExprKind::List(args) | ExprKind::Tuple(args) => args.iter().all(says_itself),
            ExprKind::Some(a) | ExprKind::Ok(a) | ExprKind::Err(a) | ExprKind::Unop { a, .. } => says_itself(a),
            _ => false,
        }
    }
    fn names_some(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Is { pattern, .. } => pattern.named().next().is_some(),
            ExprKind::Binop { op, a, b } if op == "and" => names_some(a) || names_some(b),
            _ => false,
        }
    }
    fn walk<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
        match &e.kind {
            ExprKind::Binop { op, a, b } if op == "and" || op == "or" => {
                walk(a, out);
                // What the right side reads may be a name that the left one gives, which it does not when it fails.
                if !names_some(a) {
                    walk(b, out);
                }
            }
            ExprKind::Unop { a, .. } => walk(a, out),
            ExprKind::Binop { a, b, .. } => out.extend([&**a, &**b]),
            ExprKind::Is { a, .. } => out.push(a),
            ExprKind::Call { args, .. } => out.extend(args),
            ExprKind::Method { recv, args, .. } => {
                out.push(recv);
                out.extend(args);
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(condition, &mut out);
    let mut seen = std::collections::HashSet::new();
    out.retain(|e| !says_itself(e) && seen.insert(show_written(e)));
    out
}

fn constant(code: &mut Code, expr: &Expr) -> Ex {
    Ex { func: code.add(expr, &[]), args: Box::new([]) }
}

/// The names of a frame while a body is compiled: each with its place, the last of a name the one it reads.
#[derive(Default)]
pub(super) struct Scope {
    names: Vec<(String, u16)>,
    next: u16,
    max: usize,
}

impl Scope {
    /// A name bound by `let`, `=`, or `session`: the place it has, or a new one.
    pub(super) fn bind(&mut self, name: &str) -> u16 {
        if let Some((_, slot)) = self.names.iter().rev().find(|(held, _)| held == name) {
            return *slot;
        }
        self.fresh(name)
    }

    // A name bound inside a block alone, which covers a name of the same spelling until the block ends.
    fn fresh(&mut self, name: &str) -> u16 {
        let slot = self.next;
        self.next += 1;
        self.max = self.max.max(usize::from(self.next));
        self.names.push((name.to_string(), slot));
        slot
    }

    // The place of a name, when the frame holds it.
    fn slot(&self, name: &str) -> Option<u16> {
        self.names.iter().rev().find(|(held, _)| held == name).map(|(_, slot)| *slot)
    }

    // The `count` names bound at `mark` taken away, and those bound after them, by `let`, kept.
    fn unbind(&mut self, mark: usize, count: usize) {
        self.names.drain(mark..mark + count);
    }

    // The names of the frame an expression reads, as parameters, and their places.
    fn read_by(&self, expr: &Expr) -> (Vec<&str>, Box<[u16]>) {
        let mut params: Vec<&str> = Vec::new();
        let mut args: Vec<u16> = Vec::new();
        walk_expr(expr, &mut |e| {
            if let ExprKind::Name(name) = &e.kind
                && !params.contains(&name.as_str())
                && let Some((held, slot)) = self.names.iter().rev().find(|(held, _)| held == name)
            {
                params.push(held.as_str());
                args.push(*slot);
            }
        });
        (params, args.into_boxed_slice())
    }
}

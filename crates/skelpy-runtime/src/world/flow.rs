//! The flows of a window (docs/design/foundation.md, "Sessions"): of a collection, the rows a window may see, by the
//! flow's `where`, its view's `allow`, and in a program with a tenant its organisation, in the flow's order, the window
//! of them it scrolled to, each row as its view shows it; and the totals of a flow, over every row it may see. What a
//! window reads is worked out from its names, an environment: the shared state, and what the window keeps.

use super::compile::Compiled;
use super::rows::{Among, Kept, paged, rows_of, sorted_upto};
use super::tenant::kept;
use skelpy_core::bounds::READ_STEPS;
use skelpy_core::check::draws::{Around, Draw, Draws};
use skelpy_core::check::given::Said;
use skelpy_core::check::program::Program;
use skelpy_core::check::pure::read_by_pures;
use skelpy_core::check::told;
use skelpy_core::check::walk::{free_names, walk_expr, walk_ui};
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Global, Hooks, Names, Stop};
use skelpy_core::map::{Map, Set};
use skelpy_core::syntax::ast::{self, Aggregate, Expr, ExprKind};
use skelpy_core::value::personal::holds_personal;
use skelpy_core::value::{Personal, Rec, Text, Value};
use skelpy_core::wire::rows_name;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// What a window reads: the shared state as windows read it, by its places, and the window's own names over it.
#[derive(Clone, Default)]
pub(crate) struct Env {
    pub(crate) shared: Vec<Value>,
    pub(crate) vars: Map<Arc<str>, Value>,
}

impl Env {
    /// A name's value.
    pub(crate) fn get<'e>(&'e self, c: &Compiled, name: &str) -> Option<&'e Value> {
        self.vars.get(name).or_else(|| c.shared_at.get(name).map(|at| &self.shared[*at]))
    }

    pub(crate) fn set(&mut self, name: &str, value: Value) {
        self.vars.insert(name.into(), value);
    }

    /// Every name and its value, the window's over the shared state's.
    pub(crate) fn each<'e>(&'e self, c: &'e Compiled) -> impl Iterator<Item = (&'e str, &'e Value)> {
        let shared = c
            .shared
            .iter()
            .zip(&self.shared)
            .filter(|(name, _)| !self.vars.contains_key(&***name))
            .map(|(name, value)| (&**name, value));
        shared.chain(self.vars.iter().map(|(name, value)| (&**name, value)))
    }
}

/// The names of an evaluation in a window: some of its own first, then the window's.
pub(crate) struct Scope<'a> {
    pub(crate) c: &'a Compiled,
    pub(crate) env: &'a Env,
    pub(crate) over: &'a [(Arc<str>, Value)],
}

impl Names for Scope<'_> {
    fn value(&self, name: Global<'_>) -> Option<&Value> {
        self.over
            .iter()
            .rev()
            .find(|(held, _)| **held == *name.name)
            .map(|(_, value)| value)
            .or_else(|| self.env.get(self.c, name.name))
    }
}

/// What a window's evaluation is given besides names: the versions of the records.
struct WindowHooks<'r> {
    prog: &'r Program,
    left: &'r mut u64,
}

impl Hooks for WindowHooks<'_> {
    fn steps(&self) -> u64 {
        *self.left
    }

    fn spent(&mut self, taken: u64) {
        *self.left = self.left.saturating_sub(taken);
    }

    fn version(&self, record: &str) -> Option<i64> {
        self.prog.version.get(record).copied()
    }
}

/// The condition a row must meet to be in a flow's window, compiled over the row's fields.
#[derive(Debug)]
pub(crate) struct Condition {
    pub(crate) func: usize,
    /// The fields the condition reads of the row, in the order of its parameters.
    pub(crate) fields: Vec<Arc<str>>,
    /// How the rows that may meet it are found without reading the others, each on its own.
    pub(crate) plans: Vec<Plan>,
    /// Whether it is its one plan and nothing besides.
    pub(crate) alone: bool,
}

/// How a condition that holds `field == something` finds its rows through the index of the field: `probe` is what the
/// field must hold, and reads no field of the row, so it has one value for a window. The rows found are still tested
/// against the whole condition.
#[derive(Debug)]
pub(crate) struct Plan {
    pub(crate) field: Arc<str>,
    pub(crate) probe: usize,
}

// The plans of a condition, each a part of it that is a field of the row equal to what reads no field of the row; and
// whether it has no other part.
fn plans_of(code: &mut Code, condition: &Expr, row_fields: &[Arc<str>]) -> (Vec<Plan>, bool) {
    let of_row = |name: &str| row_fields.iter().any(|field| **field == *name);
    let parts = skelpy_core::check::walk::conjuncts(condition);
    let mut plans = Vec::new();
    for part in &parts {
        let ExprKind::Binop { op, a, b } = &part.kind else { continue };
        if op != "==" {
            continue;
        }
        for (left, right) in [(a, b), (b, a)] {
            let ExprKind::Name(field) = &left.kind else { continue };
            if !of_row(field) || free_names(right, &BTreeSet::new()).iter().any(|name| of_row(name)) {
                continue;
            }
            plans.push(Plan { field: field.as_str().into(), probe: code.add(right, &[]) });
            break;
        }
    }
    let alone = parts.len() == 1 && plans.len() == 1;
    (plans, alone)
}

/// A flow, as windows read it.
#[derive(Debug)]
pub(crate) struct FlowCode {
    pub(crate) name: Arc<str>,
    pub(crate) decl: ast::Flow,
    /// The condition inside an organisation, or in a program without one, and outside any.
    pub(crate) conditions: [Option<Condition>; 2],
    /// The names its conditions read.
    pub(crate) names: Vec<String>,
    /// The shared names they read through a pure, whatever a field of the row is called.
    pub(crate) by_pures: Vec<String>,
    /// What its rows are made from.
    pub(crate) sources: Vec<Arc<str>>,
    /// The fields of its record, when its view is of one.
    pub(crate) fields: Option<BTreeSet<String>>,
    /// The tags of the kind of the field it sorts by, in the order the kind declares them.
    pub(crate) tags: Vec<String>,
}

/// The rows of a flow a screen draws, as windows read them (`check::draws`).
#[derive(Debug)]
pub(crate) struct DrawCode {
    /// The name the window holds them by, or that its names for them start with.
    pub(crate) name: Arc<str>,
    /// The flow, by its place.
    pub(crate) flow: usize,
    pub(crate) args: Vec<usize>,
    /// The arguments that read a row the node is drawn inside, and what gives those rows, the outermost first.
    pub(crate) by: Vec<usize>,
    pub(crate) around: Vec<AroundCode>,
    /// The draws whose rows its arguments read: those it is drawn inside, and those of a flow named alone.
    pub(crate) needs: Vec<usize>,
    /// The names its arguments read besides.
    pub(crate) reads: Vec<String>,
    /// Whether the rows are the same for every window at the same place: nothing of who is looking is read.
    pub(crate) same: bool,
}

/// What gives a name the arguments of a flow read.
#[derive(Debug)]
pub(crate) enum AroundCode {
    /// Each row of a draw, by its place.
    Rows { item: Arc<str>, draw: usize },
    /// Each item of a list.
    Items { item: Arc<str>, list: usize },
    /// What a condition found.
    Found { name: Arc<str>, cond: usize, at: usize },
}

/// Whether something holds of a draw, or of one whose rows its arguments read.
pub(crate) fn reaches(draws: &[DrawCode], at: usize, holds: &dyn Fn(&DrawCode) -> bool) -> bool {
    holds(&draws[at]) || draws[at].needs.iter().any(|one| reaches(draws, *one, holds))
}

/// A total of a flow that a screen shows.
#[derive(Clone, Debug)]
pub(crate) struct TotalCode {
    /// The name the screen reads it by.
    pub(crate) name: Arc<str>,
    pub(crate) flow: usize,
    /// The arguments of the flow.
    pub(crate) args: Vec<usize>,
    /// Its expression, over the rows of the flow.
    pub(crate) func: usize,
    /// The names it reads besides the rows, itself and by the pures it calls.
    pub(crate) reads: Vec<String>,
    /// Whether it adds up what each row gives, as a sum and a count do, and a mean does not.
    pub(crate) adds: bool,
}

/// A name a screen keeps for its window, a `local` or a `presence`, and its start, over the window's names.
#[derive(Debug)]
pub(crate) struct Start {
    pub(crate) name: Arc<str>,
    pub(crate) func: usize,
    /// Whether its start reads something, so it may be another at another time.
    pub(crate) reads: bool,
    /// Whether it is a presence the windows on every place of the screen read, `across`.
    pub(crate) across: bool,
}

/// A screen, as windows read it: each name it keeps, the rows it draws, and its totals.
#[derive(Debug, Default)]
pub(crate) struct ScreenWindow {
    pub(crate) locals: Vec<Start>,
    pub(crate) presence: Vec<Start>,
    /// Of those, the ones the window tells the server as they change.
    pub(crate) told: Vec<Arc<str>>,
    /// The `local`s that each show a dialog, an inner one after the one it is in.
    pub(crate) layers: Vec<Arc<str>>,
    /// The `local` that says the language of the texts.
    pub(crate) language: Option<Arc<str>>,
    /// The places of the shared values that the starts of what it keeps read.
    pub(crate) starts_read: Vec<usize>,
    /// What it reads of `presence`, `count` or the name of one, or nothing when it reads it whole.
    pub(crate) presence_read: Option<BTreeSet<String>>,
    /// Each draw after those whose rows its arguments read.
    pub(crate) draws: Vec<DrawCode>,
    pub(crate) totals: Vec<TotalCode>,
    /// The shared names its conditions read, which a window in an organisation reads of its organisation alone.
    pub(crate) condition_reads: Vec<String>,
}

/// What windows read of a program, compiled once.
pub(crate) struct WindowCode {
    pub(crate) code: Code,
    pub(crate) flows: Vec<FlowCode>,
    pub(crate) screens: HashMap<Arc<str>, ScreenWindow>,
}

impl WindowCode {
    pub(crate) fn new(prog: &Program) -> WindowCode {
        let mut code = Code::new(prog);
        let mut flows = Vec::new();
        for name in prog.flows.keys() {
            let Some(decl) = prog.flow(name) else { continue };
            flows.push(flow_code(prog, &mut code, decl));
        }
        let mut screens = HashMap::new();
        for name in prog.screens.keys() {
            let Some(screen) = prog.screen(name) else { continue };
            screens.insert(Arc::from(name), screen_window(prog, &mut code, screen, &flows));
        }
        WindowCode { code, flows, screens }
    }
}

fn name_expr(n: &str, span: &skelpy_core::errors::Span) -> Expr {
    Expr::new(span.clone(), ExprKind::Name(n.to_string()))
}

fn binop(op: &str, a: Expr, b: Expr) -> Expr {
    let span = a.span.clone();
    Expr::new(span, ExprKind::Binop { op: op.to_string(), a: Box::new(a), b: Box::new(b) })
}

// What a row must meet to be in a window of a flow of a kept collection: inside an organisation, to be of it; outside
// any, to be the caller's row of the members, or of a relation across organisations, and no row else.
fn kept_to(prog: &Program, collection: &str, span: &skelpy_core::errors::Span, outside: bool) -> Option<Expr> {
    let tenant = prog.tenant.as_ref()?;
    if !kept(tenant, collection) {
        return None;
    }
    let is = |a: &str, b: &str| binop("==", name_expr(a, span), name_expr(b, span));
    if !outside {
        return Some(is(if tenant.organisations.contains(collection) { "id" } else { &tenant.field }, "tenant"));
    }
    let guests = prog.relations.values().any(|relation| relation.across && relation.collection == collection);
    if collection == tenant.members_collection || guests {
        Some(is("person", "caller"))
    } else {
        Some(Expr::new(span.clone(), ExprKind::Bool(false)))
    }
}

/// The condition a row must meet to be in a flow's window: the flow's `where`, the `allow` of its view, and in a program
/// with a tenant its organisation.
pub(crate) fn row_condition(prog: &Program, flow: &ast::Flow, outside: bool) -> Option<Expr> {
    let span = flow.where_.as_ref().map_or_else(skelpy_core::errors::Span::default, |e| e.span.clone());
    let allow = prog.view(&flow.view).and_then(|view| view.allow.clone());
    let open = allow.as_ref().is_none_or(|allow| matches!(&allow.kind, ExprKind::Name(n) if n == "anyone"));
    let parts: Vec<Expr> =
        [kept_to(prog, &flow.collection, &span, outside), flow.where_.clone(), if open { None } else { allow }]
            .into_iter()
            .flatten()
            .collect();
    parts.into_iter().reduce(|a, b| binop("and", a, b))
}

fn record_fields(prog: &Program, flow: &ast::Flow) -> Option<Vec<String>> {
    let view = prog.view(&flow.view)?;
    let record = prog.record(&view.of.name)?;
    Some(record.fields.iter().map(|field| field.name.clone()).collect())
}

fn flow_code(prog: &Program, code: &mut Code, decl: &ast::Flow) -> FlowCode {
    let fields = record_fields(prog, decl);
    let params: BTreeSet<&str> = decl.params.iter().map(|param| param.name.as_str()).collect();
    let compile = |code: &mut Code, outside: bool| -> Option<Condition> {
        let condition = row_condition(prog, decl, outside)?;
        // A name stands for the row's field when the row has it, except `caller` and the parameters.
        let read: Vec<Arc<str>> = fields
            .iter()
            .flatten()
            .filter(|field| *field != "caller" && !params.contains(field.as_str()))
            .map(|field| Arc::from(field.as_str()))
            .collect();
        let names: Vec<&str> = read.iter().map(|field| &**field).collect();
        let func = code.add(&condition, &names);
        let (plans, alone) = plans_of(code, &condition, &read);
        Some(Condition { func, fields: read, plans, alone })
    };
    let conditions = [compile(code, false), compile(code, true)];
    let mut names: Vec<String> = Vec::new();
    let mut by_pures: BTreeSet<&str> = BTreeSet::new();
    for outside in [false, true] {
        if let Some(condition) = row_condition(prog, decl, outside) {
            by_pures.extend(read_by_pures(prog, &condition));
            for name in free_names(&condition, &BTreeSet::new()) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    let field_set: Option<BTreeSet<String>> = fields.as_ref().map(|fields| fields.iter().cloned().collect());
    let view = prog.view(&decl.view);
    let mut sources: Vec<Arc<str>> = vec![Arc::from(decl.collection.as_str())];
    let mut add = |name: &str| {
        if !sources.iter().any(|held| **held == *name) {
            sources.push(name.into());
        }
    };
    for lookup in view.map(|view| view.lookups.as_slice()).unwrap_or_default() {
        add(&lookup.replica);
    }
    for name in &names {
        if prog.shared.contains(name) && !field_set.as_ref().is_some_and(|fields| fields.contains(name)) {
            add(name);
        }
    }
    by_pures.iter().copied().for_each(&mut add);
    for owned in view.map(|view| view.owned.as_slice()).unwrap_or_default() {
        if let Some(relation) = owned.relation.as_ref() {
            add(prog.relations.get(relation).map_or("", |relation| relation.collection.as_str()));
        }
    }
    let tags = decl
        .sort
        .as_ref()
        .and_then(|sort| {
            let view = view?;
            let record = prog.record(&view.of.name)?;
            let used = Said::new(&view.of).used(&record.kinds);
            let said = used.place(&record.fields.iter().find(|field| field.name == sort.name)?.ty);
            let of = if said.ty.name == "Option" { said.args().next()? } else { said };
            prog.enum_of(&of.ty.name).map(|kind| kind.names().map(str::to_string).collect())
        })
        .unwrap_or_default();
    FlowCode {
        name: decl.name.as_str().into(),
        decl: decl.clone(),
        conditions,
        names,
        by_pures: by_pures.into_iter().map(str::to_string).collect(),
        sources,
        fields: field_set,
        tags,
    }
}

// A draw of a flow that takes arguments, among all the screen's and after `made`, those its arguments may read rows of.
fn draw_code(
    prog: &Program,
    code: &mut Code,
    drawn: &[Draw],
    draw: &Draw,
    flow: usize,
    flows: &[FlowCode],
    made: &[DrawCode],
) -> DrawCode {
    let none = BTreeSet::new();
    let mut names: Vec<String> = draw.args.iter().flat_map(|arg| free_names(arg, &none)).collect();
    let mut by_pures: BTreeSet<&str> = draw.args.iter().flat_map(|arg| read_by_pures(prog, arg)).collect();
    let around: Vec<AroundCode> = draw
        .around
        .iter()
        .map(|one| match one {
            Around::Rows { item, draw } => {
                let name = &drawn[*draw].name;
                let draw = made.iter().position(|held| *held.name == **name).unwrap_or(0);
                AroundCode::Rows { item: (*item).into(), draw }
            }
            Around::Items { item, source } => {
                names.extend(free_names(source, &none));
                by_pures.extend(read_by_pures(prog, source));
                AroundCode::Items { item: (*item).into(), list: code.add(source, &[]) }
            }
            Around::Found { name, cond } => {
                names.extend(free_names(cond, &none));
                by_pures.extend(read_by_pures(prog, cond));
                let cond = code.add_bound(cond, &[]);
                let at = code.binds(cond).iter().position(|bound| bound == name).expect("a name the condition binds");
                AroundCode::Found { name: (*name).into(), cond, at }
            }
        })
        .collect();
    let mut needs: Vec<usize> = Vec::new();
    for one in &around {
        let (given, inside) = match one {
            AroundCode::Rows { item, draw } => (item, Some(*draw)),
            AroundCode::Items { item, .. } | AroundCode::Found { name: item, .. } => (item, None),
        };
        names.retain(|name| **given != **name);
        needs.extend(inside);
    }
    let made_at = |name: &str| made.iter().position(|held| *held.name == *name);
    names.retain(|name| {
        let of = made_at(name);
        needs.extend(of);
        of.is_none()
    });
    let read = draw.around.iter().filter_map(|one| match one {
        Around::Rows { .. } => None,
        Around::Items { source: e, .. } | Around::Found { cond: e, .. } => Some(*e),
    });
    for e in draw.args.iter().chain(read) {
        walk_expr(e, &mut |node| {
            if let ExprKind::Rows { held, .. } = &node.kind {
                needs.extend(made_at(held));
            }
        });
    }
    names.extend(by_pures.into_iter().map(str::to_string));
    let same = names.is_empty() && needs.iter().all(|at| made[*at].same) && same_for_all(&flows[flow]);
    DrawCode {
        name: draw.name.as_str().into(),
        flow,
        args: draw.args.iter().map(|arg| code.add(arg, &[])).collect(),
        by: draw.by.clone(),
        around,
        needs,
        reads: names,
        same,
    }
}

fn screen_window(prog: &Program, code: &mut Code, screen: &ast::Screen, flows: &[FlowCode]) -> ScreenWindow {
    let mut out = ScreenWindow::default();
    for stmt in screen.locals.iter().chain(&screen.presence) {
        let (into, name, expr, across) = match &stmt.kind {
            ast::StmtKind::Local { name, expr, .. } => (&mut out.locals, name, expr, false),
            ast::StmtKind::Presence { name, expr, across, .. } => (&mut out.presence, name, expr, *across),
            _ => continue,
        };
        let reads = !free_names(expr, &BTreeSet::new()).is_empty() || !read_by_pures(prog, expr).is_empty();
        into.push(Start { name: name.as_str().into(), func: code.add(expr, &[]), reads, across });
    }
    out.told = told::told(prog, screen).into_iter().map(Arc::from).collect();
    out.layers = told::layers(screen).into_iter().map(Arc::from).collect();
    out.language = told::language(prog, screen).map(Arc::from);
    let read = prog.starts.get(&screen.name);
    let places =
        prog.shared.keys().enumerate().filter(|(_, name)| read.is_some_and(|read| read.iter().any(|one| one == name)));
    out.starts_read = places.map(|(at, _)| at).collect();
    out.presence_read = presence_read(screen);
    let reads = prog.reads.get(&screen.name);
    let drawn = Draws::of(&screen.ui).list;
    // The flows without arguments first, whose rows the arguments of the others may read, among them each the screen
    // reads by its name alone, in a value; and then the others, each after those it is drawn inside.
    for (at, flow) in flows.iter().enumerate() {
        if flow.decl.params.is_empty() && reads.is_some_and(|reads| reads.contains(&flow.name)) {
            out.draws.push(DrawCode {
                name: flow.name.clone(),
                flow: at,
                args: Vec::new(),
                by: Vec::new(),
                around: Vec::new(),
                needs: Vec::new(),
                reads: Vec::new(),
                same: same_for_all(flow),
            });
        }
    }
    for draw in &drawn {
        let given = |at: &usize| !flows[*at].decl.params.is_empty();
        if let Some(flow) = flows.iter().position(|flow| *flow.name == *draw.flow).filter(given) {
            out.draws.push(draw_code(prog, code, &drawn, draw, flow, flows, &out.draws));
        }
    }
    if out.draws.iter().any(|draw| flows[draw.flow].names.iter().any(|name| name == "presence")) {
        out.presence_read = None;
    }
    for total in prog.totals.values().filter(|total| total.screen == screen.name) {
        let Some(flow) = flows.iter().position(|flow| *flow.name == *total.flow) else { continue };
        let own = free_names(&total.expr, &BTreeSet::new()).into_iter().filter(|name| *name != total.flow);
        let args: &[Expr] = match &total.expr.kind {
            ExprKind::Map { list, .. } => match &list.kind {
                ExprKind::Rows { args, .. } => args,
                _ => &[],
            },
            _ => &[],
        };
        let by_pures = read_by_pures(prog, &total.expr).into_iter().map(str::to_string);
        out.totals.push(TotalCode {
            name: total.name.as_str().into(),
            flow,
            args: args.iter().map(|arg| code.add(arg, &[])).collect(),
            func: code.add(&total.expr, &[]),
            reads: own.chain(by_pures).collect(),
            adds: matches!(&total.expr.kind, ExprKind::Map { agg: Some(Aggregate::Sum | Aggregate::Count), .. }),
        });
    }
    // The shared names the conditions of a screen's flows read, and the rows of a relation its views show a field to.
    for flow in flows {
        if !reads.is_some_and(|reads| reads.contains(&flow.name)) {
            continue;
        }
        for name in flow.names.iter().chain(&flow.by_pures) {
            if prog.shared.contains(name) && !out.condition_reads.contains(name) {
                out.condition_reads.push(name.clone());
            }
        }
        for owned in prog.view(&flow.decl.view).map(|view| view.owned.as_slice()).unwrap_or_default() {
            if let Some(relation) = owned.relation.as_ref().and_then(|relation| prog.relations.get(relation))
                && !out.condition_reads.contains(&relation.collection)
            {
                out.condition_reads.push(relation.collection.clone());
            }
        }
    }
    out
}

// What a screen reads of its `presence`: the fields it names, or none when it reads it whole.
fn presence_read(screen: &ast::Screen) -> Option<BTreeSet<String>> {
    let is_presence = |e: &Expr| matches!(&e.kind, ExprKind::Name(name) if name == "presence");
    let (mut fields, mut named) = (BTreeSet::new(), 0);
    let mut whole = 0;
    walk_ui(&screen.ui, &mut |e| {
        if let ExprKind::Field { a, name, .. } = &e.kind
            && is_presence(a)
        {
            fields.insert(name.clone());
            named += 1;
        }
        whole += usize::from(is_presence(e));
    });
    (whole == named).then_some(fields)
}

/// The rows of a draw for a window: the name it holds them by, and the arguments of the flow.
pub(crate) type Given = (Arc<str>, Vec<Value>);

/// The rows a draw is made of for a window: the name the window holds each by, and the arguments of its flow, once for
/// each value of the arguments that read a row, in the order of those rows. The rows of the draws it is inside are in
/// `env` already, as the window sees them.
pub(crate) fn given(r: &mut Reader, draws: &[DrawCode], at: usize, env: &Env) -> Result<Vec<Given>, Stop> {
    let (c, draw) = (r.c, &draws[at]);
    let run = |r: &mut Reader, funcs: &[usize], over: &[(Arc<str>, Value)]| -> Result<Vec<Value>, Stop> {
        funcs.iter().map(|func| r.run(*func, Vec::new(), &Scope { c, env, over })).collect()
    };
    if draw.by.is_empty() {
        return Ok(vec![(draw.name.clone(), run(r, &draw.args, &[])?)]);
    }
    let mut places: Vec<Vec<(Arc<str>, Value)>> = vec![Vec::new()];
    for one in &draw.around {
        let mut next = Vec::new();
        for place in places {
            let (item, rows) = match one {
                AroundCode::Rows { item, draw } => {
                    let outer = &draws[*draw];
                    let held = if outer.by.is_empty() {
                        env.get(c, &outer.name)
                    } else {
                        let by: Vec<usize> = outer.by.iter().map(|at| outer.args[*at]).collect();
                        env.get(c, &rows_name(&outer.name, &run(r, &by, &place)?))
                    };
                    (item, held.map(Value::items).cloned().unwrap_or_default())
                }
                AroundCode::Items { item, list } => {
                    (item, r.run(*list, Vec::new(), &Scope { c, env, over: &place })?.items().clone())
                }
                AroundCode::Found { name, cond, at } => {
                    let mut binds = Vec::new();
                    let names = Scope { c, env, over: &place };
                    let mut hooks = WindowHooks { prog: r.prog, left: &mut r.left };
                    r.machine.run_bound(&c.window.code, *cond, [], &mut hooks, &names, &mut binds)?;
                    (name, binds.into_iter().skip(*at).take(1).collect())
                }
            };
            for row in rows.iter() {
                let mut place = place.clone();
                place.push((item.clone(), row.clone()));
                next.push(place);
            }
        }
        places = next;
    }
    let mut out: Vec<Given> = Vec::new();
    let mut seen: Set<Arc<str>> = Set::default();
    for place in places {
        let args = run(r, &draw.args, &place)?;
        let by: Vec<Value> = draw.by.iter().map(|at| args[*at].clone()).collect();
        let name: Arc<str> = rows_name(&draw.name, &by).into();
        if seen.insert(name.clone()) {
            out.push((name, args));
        }
    }
    Ok(out)
}

/// What the windows are worked out with, kept from one to the next.
#[derive(Default)]
pub(crate) struct Working {
    machine: Machine,
    kept: Kept,
}

impl Working {
    /// None of the rows it was given is kept, as when a person in them is forgotten.
    pub(crate) fn let_go_of_rows(&mut self) {
        self.kept = Kept::default();
    }
}

/// What works out what a window reads: a machine, the program with its code, and the steps left of those that one thing
/// it reads takes, every row of a flow or a total together.
pub(crate) struct Reader<'r> {
    machine: &'r mut Machine,
    pub(crate) kept: &'r mut Kept,
    pub(crate) prog: &'r Program,
    pub(crate) c: &'r Compiled,
    left: u64,
}

impl<'r> Reader<'r> {
    pub(crate) fn new(working: &'r mut Working, prog: &'r Program, c: &'r Compiled) -> Reader<'r> {
        let Working { machine, kept } = working;
        Reader { machine, kept, prog, c, left: READ_STEPS }
    }

    /// Goes on to another thing the window reads, which has steps of its own.
    pub(crate) fn next(&mut self) {
        self.left = READ_STEPS;
    }

    /// The steps taken since it went on to this thing.
    pub(crate) fn taken(&self) -> u64 {
        READ_STEPS - self.left
    }

    /// Runs a function of the window's code.
    pub(crate) fn run(&mut self, func: usize, args: Vec<Value>, names: &dyn Names) -> Result<Value, Stop> {
        let mut hooks = WindowHooks { prog: self.prog, left: &mut self.left };
        self.machine.run(&self.c.window.code, func, args, &mut hooks, names)
    }
}

/// Whether a change of these names of the state reaches the rows of the flow.
pub(crate) fn flow_changed(flow: &FlowCode, changed: &[Arc<str>]) -> bool {
    flow.sources.iter().any(|name| changed.contains(name))
}

/// Of these rows of a flow's collection, those a window may see.
pub(crate) fn seen_of<'v>(
    r: &mut Reader,
    flow: &FlowCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
    rows: impl Iterator<Item = &'v Value>,
) -> Result<Vec<Value>, Stop> {
    let (prog, c) = (r.prog, r.c);
    let Some(condition) = &flow.conditions[usize::from(outside(prog, c, env))] else {
        return Ok(rows.cloned().collect());
    };
    let names = Scope { c, env, over };
    let mut out = Vec::new();
    for row in rows {
        if meets(r, condition, row, &names)? {
            out.push(row.clone());
        }
    }
    Ok(out)
}

/// Whether a row meets a condition: the row sets its fields, and what it does not have is read as the window reads it.
pub(crate) fn meets(r: &mut Reader, condition: &Condition, row: &Value, names: &Scope) -> Result<bool, Stop> {
    let args: Vec<Value> = condition
        .fields
        .iter()
        .map(|field| match row.field(field) {
            Some(value) => value.reveal().clone(),
            None => names.value(Global { at: 0, name: field }).cloned().unwrap_or(Value::None),
        })
        .collect();
    Ok(r.run(condition.func, args, names)?.is_truthy())
}

/// Whether a window's names are those of a screen outside any organisation: its `tenant` is none.
pub(crate) fn outside(prog: &Program, c: &Compiled, env: &Env) -> bool {
    prog.tenant.is_some() && matches!(env.get(c, "tenant"), Some(Value::None))
}

/// A value a window's names may hold, as a key of the windows worked out once for every window that holds the same:
/// a value of one word or a text, and no list or record, whose likeness would cost as much as the window.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Print {
    Missing,
    None,
    Bool(bool),
    Int(i64),
    Text(Text),
    Tag(Arc<str>),
    Money(i64, Arc<str>),
    Id([u8; 16]),
}

pub(crate) fn print(value: Option<&Value>) -> Option<Print> {
    Some(match value {
        None => Print::Missing,
        Some(Value::None) => Print::None,
        Some(Value::Bool(held)) => Print::Bool(*held),
        Some(Value::Int(n)) => Print::Int(*n),
        Some(Value::Text(text)) => Print::Text(text.clone()),
        Some(Value::Tag(tag)) => Print::Tag(tag.clone()),
        Some(Value::Money { amount, currency }) => Print::Money(*amount, currency.as_str().into()),
        Some(Value::Id(bytes)) => Print::Id(*bytes),
        Some(_) => return None,
    })
}

/// What a window of a flow is worked out from besides the state: where it starts, whether it is outside any
/// organisation, and each name its conditions read that is not a field of the row, the parameters among them. Two
/// windows of the same state with the same are the same window. None when a name holds what has no print.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct WindowKey {
    pub(crate) flow: usize,
    pub(crate) offset: Option<i64>,
    pub(crate) outside: bool,
    pub(crate) inputs: Vec<Print>,
}

pub(crate) fn window_key(
    prog: &Program,
    c: &Compiled,
    at: usize,
    flow: &FlowCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
    offset: Option<i64>,
) -> Option<WindowKey> {
    let names = Scope { c, env, over };
    let is_param = |name: &str| flow.decl.params.iter().any(|param| param.name == name);
    let mut inputs = Vec::new();
    for param in &flow.decl.params {
        inputs.push(print(names.value(Global { at: 0, name: &param.name }))?);
    }
    for name in &flow.names {
        if is_param(name) {
            continue;
        }
        let of_row = name != "caller" && flow.fields.as_ref().is_some_and(|fields| fields.contains(name));
        if of_row {
            continue;
        }
        if flow.fields.is_none() && name != "caller" {
            return None;
        }
        inputs.push(print(names.value(Global { at: 0, name }))?);
    }
    for name in &flow.by_pures {
        inputs.push(print(env.get(c, name))?);
    }
    Some(WindowKey { flow: at, offset, outside: outside(prog, c, env), inputs })
}

/// A window of a flow: its rows, sorted, from the row it scrolled to, at most its limit, each as its view shows it;
/// and the row it starts at. `offset` is the first row a window scrolled to, or none for one that did not: it shows the
/// first rows, or the last for a flow `from end`, and goes on showing the last as rows come. A row its view showed
/// before is taken as it was shown, when `shown` keeps it. And whether a row holds a person's value.
pub(crate) fn window(
    r: &mut Reader,
    flow: &FlowCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
    offset: Option<i64>,
    among: &Among,
    mut shown: Option<&mut Shown>,
) -> Result<(Value, i64, bool), Stop> {
    let (prog, c) = (r.prog, r.c);
    let mut personal = false;
    let mut show = |row: &Value| {
        let (row, mine) = if let Some(shown) = shown.as_deref_mut() {
            shown.of(row, || project(prog, c, flow, row, env))
        } else {
            let row = project(prog, c, flow, row, env);
            let mine = holds_personal(&row);
            (row, mine)
        };
        personal |= mine;
        row
    };
    // The rows its limit says, which the checker holds to what a window holds at once.
    let take = flow.decl.rows().clamp(0, skelpy_core::bounds::FLOW_ROWS_MOST);
    if let Some((rows, start)) = paged(r, flow, env, over, offset, usize::try_from(take).unwrap_or(0), among)? {
        let rows: Vec<Value> = rows.iter().map(&mut show).collect();
        return Ok((Value::List(rows.into()), start, personal));
    }
    let rows = rows_of(r, flow, env, over, among)?;
    let total = i64::try_from(rows.len()).unwrap_or(i64::MAX);
    let last = (total - take).max(0);
    let start = match offset {
        None if flow.decl.from_end => last,
        None => 0,
        Some(at) => at.max(0).min(last),
    };
    let from = usize::try_from(start).unwrap_or(0);
    let upto = from.saturating_add(usize::try_from(take).unwrap_or(0)).min(rows.len());
    let rows: Vec<Value> = match &flow.decl.sort {
        None => rows[from..upto].iter().map(&mut show).collect(),
        Some(sort) => sorted_upto(&rows, &sort.name, &flow.tags, flow.decl.desc, upto)[from..]
            .iter()
            .map(|at| show(&rows[*at]))
            .collect(),
    };
    Ok((Value::List(rows.into()), start, personal))
}

/// The rows of a collection as a flow's view showed them, by the row: a row the collection still holds, unchanged, is
/// shown as it was, the same value, which a window's delta compares at the cost of a pointer. Only for a view that
/// shows a row by the row alone, with no field of a replica or of a relation, which change apart from it.
#[derive(Default)]
pub(crate) struct Shown {
    now: Map<usize, (Rec, Value, bool)>,
    before: Map<usize, (Rec, Value, bool)>,
}

/// So many rows a flow's view keeps as it showed them, four windows of the most rows, and as many again of before.
const SHOWN: usize = 4096;

impl Shown {
    // A row as the view shows it, and whether that holds a person's value.
    fn of(&mut self, row: &Value, show: impl FnOnce() -> Value) -> (Value, bool) {
        let Value::Rec(rec) = row else {
            let shown = show();
            let personal = holds_personal(&shown);
            return (shown, personal);
        };
        let at = rec.addr();
        if let Some((held, shown, personal)) = self.now.get(&at)
            && Rec::ptr_eq(held, rec)
        {
            return (shown.clone(), *personal);
        }
        let (shown, personal) = match self.before.remove(&at) {
            Some((held, shown, personal)) if Rec::ptr_eq(&held, rec) => (shown, personal),
            _ => {
                let shown = show();
                let personal = holds_personal(&shown);
                (shown, personal)
            }
        };
        if self.now.len() >= SHOWN {
            self.before = std::mem::take(&mut self.now);
        }
        self.now.insert(at, (rec.clone(), shown.clone(), personal));
        (shown, personal)
    }
}

fn option_of(value: &Value) -> Value {
    match value {
        Value::Some(_) | Value::None => value.clone(),
        other => Value::Some(Arc::new(other.clone())),
    }
}

/// A row as it reaches a window: the fields its view lists, and no other, and those it reads from a row of a replica as
/// an `Option`; a field that reaches only its owner, or the people a relation ties to the row, marked as theirs.
pub(crate) fn project(prog: &Program, c: &Compiled, flow: &FlowCode, row: &Value, env: &Env) -> Value {
    let Some(view) = prog.view(&flow.decl.view) else { return Value::Rec(Rec::empty()) };
    let Value::Rec(fields) = row else { return Value::Rec(Rec::empty()) };
    let mut shown: Vec<(Arc<str>, Value)> = fields
        .iter()
        .filter(|(key, _)| ast::is_named(&view.fields, key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    for lookup in &view.lookups {
        let found = match (env.get(c, &lookup.replica), row.field(&lookup.key)) {
            (Some(Value::List(replica)), Some(key)) => {
                replica.find(key).and_then(|slot| replica.row(slot)).filter(|found| {
                    // A copy of an organisation's rows gives the row of the same organisation only.
                    prog.tenant.as_ref().is_none_or(|tenant| {
                        same_organisation(tenant, &flow.decl.collection, row, &lookup.replica, found)
                    })
                })
            }
            _ => None,
        };
        let value = found.and_then(|found| found.field(&lookup.field)).map_or(Value::None, option_of);
        shown.push((lookup.name.as_str().into(), value));
    }
    for owned in &view.owned {
        let Some(at) = shown.iter().position(|(key, _)| **key == *owned.name) else { continue };
        let value = shown[at].1.clone();
        let marked = |readers: Vec<Value>, subject: Value| match &value {
            Value::Personal(personal) => Value::Personal(Arc::new(Personal { readers, ..(**personal).clone() })),
            Value::Sealed | Value::Forgotten => value.clone(),
            other => Value::Personal(Arc::new(Personal { subject, value: option_of(other), until: None, readers })),
        };
        if let Some(relation) = &owned.relation {
            let readers = tied_to(prog, c, relation, row.field(&owned.to), env);
            shown[at].1 = marked(readers, Value::None);
            continue;
        }
        let Some(subject) = row.field(&owned.to).map(|subject| subject.reveal().clone()) else { continue };
        // A person's value keeps its subject, and the person the field names reads it too.
        shown[at].1 = match &value {
            Value::Personal(_) => marked(vec![subject], Value::None),
            _ => marked(Vec::new(), subject),
        };
    }
    shown.sort_by(|a, b| skelpy_core::text::order(&a.0, &b.0));
    Value::Rec(Rec::new(shown, None))
}

// Whether a row read from a copy, for a row of a flow, is of the same organisation, or of the whole program.
fn same_organisation(
    tenant: &skelpy_core::check::program::Tenant,
    source: &str,
    row: &Value,
    replica: &str,
    found: &Value,
) -> bool {
    if !kept(tenant, replica) {
        return true;
    }
    let of = |name: &str, row: &Value| -> Option<Value> {
        let by = if tenant.organisations.contains(name) { "id" } else { tenant.field.as_str() };
        row.field(by).cloned()
    };
    let theirs = of(replica, found);
    let ours = if kept(tenant, source) { of(source, row) } else { None };
    matches!((theirs, ours), (Some(a), Some(b)) if a == b)
}

// The people a relation ties to the row an Id names.
fn tied_to(prog: &Program, c: &Compiled, name: &str, id: Option<&Value>, env: &Env) -> Vec<Value> {
    let Some(relation) = prog.relations.get(name) else { return Vec::new() };
    let Some(Value::List(rows)) = env.get(c, &relation.collection) else { return Vec::new() };
    let Some(row) = id.map(Value::reveal) else { return Vec::new() };
    let mut out = Vec::new();
    for tie in rows.found(&relation.by, row).rows.iter() {
        let by = tie.field(&relation.by).map(Value::reveal);
        let person = tie.field("person").map(Value::reveal);
        if let (Some(by), Some(person)) = (by, person)
            && by == row
        {
            out.push(person.clone());
        }
    }
    out
}

/// Whether the rows of a flow are the same for every window that gives it the same arguments: its conditions read the
/// row and the arguments alone, not who is looking.
pub(crate) fn same_for_all(flow: &FlowCode) -> bool {
    let of_flow = |name: &str| {
        flow.fields.as_ref().is_some_and(|fields| fields.contains(name))
            || flow.decl.params.iter().any(|param| param.name == name)
    };
    flow.by_pures.is_empty() && flow.names.iter().all(|name| name != "caller" && of_flow(name))
}

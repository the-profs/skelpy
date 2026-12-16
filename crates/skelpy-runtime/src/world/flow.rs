//! The flows of a window (docs/design/foundation.md, "Sessions"): of a collection, the rows a window may see, by the
//! flow's `where`, its view's `allow`, and in a program with a tenant its organisation, in the flow's order, the window
//! of them it scrolled to, each row as its view shows it; and the totals of a flow, over every row it may see. What a
//! window reads is worked out from its names, an environment: the shared state, and what the window keeps.

use super::compile::Compiled;
use super::tenant::kept;
use skelpy_core::check::program::{Program, Total};
use skelpy_core::check::walk::{each_ui, free_names};
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Global, Hooks, Names, Stop};
use skelpy_core::syntax::ast::{self, Expr, ExprKind, Ui, UiKind};
use skelpy_core::value::order::compare_for_sort;
use skelpy_core::value::{Personal, Rec, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// The rows a window shows of a flow at most, whatever its limit.
pub(crate) const FLOW_CAP: i64 = 100;

/// What a window reads: the shared state as windows read it, by its places, and the window's own names over it.
#[derive(Clone, Default)]
pub(crate) struct Env {
    pub(crate) shared: Vec<Value>,
    pub(crate) vars: HashMap<Arc<str>, Value>,
}

impl Env {
    /// A name's value.
    pub(crate) fn get<'e>(&'e self, c: &Compiled, name: &str) -> Option<&'e Value> {
        self.vars.get(name).or_else(|| c.shared_at.get(name).map(|at| &self.shared[*at]))
    }

    pub(crate) fn has(&self, c: &Compiled, name: &str) -> bool {
        self.get(c, name).is_some()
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
pub(crate) struct WindowHooks<'p>(pub(crate) &'p Program);

impl Hooks for WindowHooks<'_> {
    fn version(&self, record: &str) -> Option<i64> {
        self.0.version.get(record).copied()
    }
}

/// The condition a row must meet to be in a flow's window, compiled over the row's fields.
#[derive(Debug)]
pub(crate) struct Condition {
    pub(crate) func: usize,
    /// The fields the condition reads of the row, in the order of its parameters.
    pub(crate) fields: Vec<Arc<str>>,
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
    /// What its rows are made from.
    pub(crate) sources: Vec<Arc<str>>,
    /// The fields of its record, when its view is of one.
    pub(crate) fields: Option<BTreeSet<String>>,
    /// The tags of the kind of the field it sorts by, in the order the kind declares them.
    pub(crate) tags: Vec<String>,
}

/// A screen, as windows read it: each name it keeps and its start, over the window's names, its flows and the
/// arguments it gives each, and its totals.
#[derive(Debug, Default)]
pub(crate) struct ScreenWindow {
    pub(crate) locals: Vec<(Arc<str>, usize)>,
    pub(crate) presence: Vec<(Arc<str>, usize, bool)>,
    pub(crate) calls: Vec<(Arc<str>, Vec<usize>)>,
    pub(crate) totals: Vec<(usize, usize)>,
    /// The shared names its conditions read, which a window in an organisation reads of its organisation alone.
    pub(crate) condition_reads: Vec<String>,
}

/// What windows read of a program, compiled once.
pub(crate) struct WindowCode {
    pub(crate) code: Code,
    pub(crate) flows: Vec<FlowCode>,
    pub(crate) flow_at: HashMap<Arc<str>, usize>,
    pub(crate) screens: HashMap<Arc<str>, ScreenWindow>,
}

impl WindowCode {
    pub(crate) fn new(prog: &Program) -> WindowCode {
        let mut code = Code::new(prog);
        let mut flows = Vec::new();
        let mut flow_at = HashMap::new();
        for name in prog.flows.keys() {
            let Some(decl) = prog.flow(name) else { continue };
            flow_at.insert(Arc::from(name), flows.len());
            flows.push(flow_code(prog, &mut code, decl));
        }
        let mut screens = HashMap::new();
        for name in prog.screens.keys() {
            let Some(screen) = prog.screen(name) else { continue };
            screens.insert(Arc::from(name), screen_window(prog, &mut code, screen, &flows));
        }
        WindowCode { code, flows, flow_at, screens }
    }

    pub(crate) fn flow(&self, name: &str) -> Option<&FlowCode> {
        self.flow_at.get(name).map(|at| &self.flows[*at])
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
    let record = prog.record(&view.of)?;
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
        Some(Condition { func: code.add(&condition, &names), fields: read })
    };
    let conditions = [compile(code, false), compile(code, true)];
    let mut names: Vec<String> = Vec::new();
    for outside in [false, true] {
        if let Some(condition) = row_condition(prog, decl, outside) {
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
            let record = prog.record(&view.of)?;
            let mut ty = &record.fields.iter().find(|field| field.name == *sort)?.ty;
            if ty.name == "Option"
                && let Some(arg) = &ty.arg
            {
                ty = arg;
            }
            prog.enum_of(&ty.name).map(|kind| kind.tags.clone())
        })
        .unwrap_or_default();
    FlowCode {
        name: decl.name.as_str().into(),
        decl: decl.clone(),
        conditions,
        names,
        sources,
        fields: field_set,
        tags,
    }
}

fn screen_window(prog: &Program, code: &mut Code, screen: &ast::Screen, flows: &[FlowCode]) -> ScreenWindow {
    let mut out = ScreenWindow::default();
    for stmt in &screen.locals {
        if let ast::StmtKind::Local { name, expr } = &stmt.kind {
            out.locals.push((name.as_str().into(), code.add(expr, &[])));
        }
    }
    for stmt in &screen.presence {
        if let ast::StmtKind::Presence { name, expr, across } = &stmt.kind {
            out.presence.push((name.as_str().into(), code.add(expr, &[]), *across));
        }
    }
    // The flows the screen draws, each with the arguments of the last node that draws it.
    let mut calls: Vec<(Arc<str>, Vec<Expr>)> = Vec::new();
    each_ui(&screen.ui, &mut |node: &Ui| {
        if let UiKind::For { head, .. } = &node.kind
            && !head.flow.is_empty()
        {
            match calls.iter_mut().find(|(name, _)| **name == *head.flow) {
                Some(slot) => slot.1.clone_from(&head.args),
                None => calls.push((head.flow.as_str().into(), head.args.clone())),
            }
        }
    });
    out.calls =
        calls.into_iter().map(|(name, args)| (name, args.iter().map(|arg| code.add(arg, &[])).collect())).collect();
    for (at, total) in prog.totals.values().enumerate() {
        if total.screen == screen.name {
            out.totals.push((at, code.add(&total.expr, &[])));
        }
    }
    // The shared names the conditions of a screen's flows read, and the rows of a relation its views show a field to.
    let reads = prog.reads.get(&screen.name);
    for flow in flows {
        if !reads.is_some_and(|reads| reads.contains(&flow.name)) {
            continue;
        }
        for name in &flow.names {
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

/// What works out what a window reads: a machine, and the program with its code.
pub(crate) struct Reader<'r> {
    pub(crate) machine: &'r mut Machine,
    pub(crate) prog: &'r Program,
    pub(crate) c: &'r Compiled,
}

impl Reader<'_> {
    /// Runs a function of the window's code.
    pub(crate) fn run(&mut self, func: usize, args: Vec<Value>, names: &dyn Names) -> Result<Value, Stop> {
        self.machine.run(&self.c.window.code, func, args, &mut WindowHooks(self.prog), names)
    }
}

/// Whether what changed reaches the rows of the flow.
pub(crate) fn flow_changed(flow: &FlowCode, changed: &[(Arc<str>, Value)]) -> bool {
    flow.sources.iter().any(|name| changed.iter().any(|(held, _)| held == name))
}

/// The rows of a flow a window may see, in the collection's order.
pub(crate) fn rows_of(
    r: &mut Reader,
    flow: &FlowCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
) -> Result<Vec<Value>, Stop> {
    let (prog, c) = (r.prog, r.c);
    let rows = match env.get(c, &flow.decl.collection) {
        Some(Value::List(rows)) => rows.clone(),
        _ => return Ok(Vec::new()),
    };
    let outside = prog.tenant.is_some() && matches!(env.get(c, "tenant"), Some(Value::None));
    let Some(condition) = &flow.conditions[usize::from(outside)] else { return Ok(rows.iter().cloned().collect()) };
    let names = Scope { c, env, over };
    let mut out = Vec::new();
    for row in rows.iter() {
        // A row sets its fields; what it does not have is read as the window reads it.
        let args: Vec<Value> = condition
            .fields
            .iter()
            .map(|field| match row.field(field) {
                Some(value) => value.reveal().clone(),
                None => names.value(Global { at: 0, name: field }).cloned().unwrap_or(Value::None),
            })
            .collect();
        if r.run(condition.func, args, &names)?.is_truthy() {
            out.push(row.clone());
        }
    }
    Ok(out)
}

/// A window of a flow: its rows, sorted, from the row it scrolled to, at most its limit, each as its view shows it;
/// and the row it starts at. `offset` is the first row a window scrolled to, or none for one that did not: it shows the
/// first rows, or the last for a flow `from end`, and goes on showing the last as rows come.
pub(crate) fn window(
    r: &mut Reader,
    flow: &FlowCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
    offset: Option<i64>,
    cap: i64,
) -> Result<(Value, i64), Stop> {
    let mut rows = rows_of(r, flow, env, over)?;
    let (prog, c) = (r.prog, r.c);
    if let Some(sort) = &flow.decl.sort {
        // The sort is stable: rows of the same value keep the collection's order, which way it goes.
        rows.sort_by(|a, b| {
            let order = compare_for_sort(a.field(sort), b.field(sort), &flow.tags);
            if flow.decl.desc { order.reverse() } else { order }
        });
    }
    let take = flow.decl.limit.min(cap).max(0);
    let total = i64::try_from(rows.len()).unwrap_or(i64::MAX);
    let last = (total - take).max(0);
    let start = match offset {
        None if flow.decl.from_end => last,
        None => 0,
        Some(at) => at.max(0).min(last),
    };
    let from = usize::try_from(start).unwrap_or(0);
    let shown: Vec<Value> = rows
        .iter()
        .skip(from)
        .take(usize::try_from(take).unwrap_or(0))
        .map(|row| project(prog, c, flow, row, env))
        .collect();
    Ok((Value::List(shown.into()), start))
}

/// A total of a flow for a window: its expression over every row of the flow the window may see, each as the view shows
/// it; over none for a guest's of a flow it is sent none of.
pub(crate) fn total(
    r: &mut Reader,
    total: &Total,
    func: usize,
    env: &Env,
    over: &[(Arc<str>, Value)],
    none: bool,
) -> Result<Value, Stop> {
    let (prog, c) = (r.prog, r.c);
    let Some(flow) = c.window.flow(&total.flow) else { return Ok(Value::None) };
    let view = prog.view(&flow.decl.view);
    let found = if none { Vec::new() } else { rows_of(r, flow, env, over)? };
    // The checker held the total to fields the view shows, so a row is read as it is, unless the view reads a field
    // from a replica, which only the view's row holds.
    let rows: Vec<Value> = if view.is_some_and(|view| !view.lookups.is_empty()) {
        found.iter().map(|row| project(prog, c, flow, row, env)).collect()
    } else {
        found
    };
    let mut scope: Vec<(Arc<str>, Value)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for name in free_names(&total.expr, &BTreeSet::new()) {
        if seen.contains(&name) {
            continue;
        }
        if let Some(value) = env.get(c, &name) {
            scope.push((name.as_str().into(), value.clone()));
        }
        seen.push(name);
    }
    scope.push((flow.name.clone(), Value::List(rows.into())));
    let empty = Env::default();
    let names = Scope { c, env: &empty, over: &scope };
    r.run(func, Vec::new(), &names)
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
    let Some(view) = prog.view(&flow.decl.view) else { return Value::Rec(Arc::new(Rec::default())) };
    let Value::Rec(fields) = row else { return Value::Rec(Arc::new(Rec::default())) };
    let mut shown: Vec<(Arc<str>, Value)> =
        fields.fields.iter().filter(|(key, _)| view.fields.iter().any(|field| **field == **key)).cloned().collect();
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
    Value::Rec(Arc::new(Rec { fields: shown, ty: None }))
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
    for slot in rows.rows_with(&relation.by, row) {
        let Some(tie) = rows.row(slot) else { continue };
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

/// The flows a screen reads whose rows are the same for every window: no parameters, and conditions that read the row
/// alone, not who is looking.
pub(crate) fn same_for_all(flow: &FlowCode) -> bool {
    flow.decl.params.is_empty()
        && flow
            .names
            .iter()
            .all(|name| name != "caller" && flow.fields.as_ref().is_some_and(|fields| fields.contains(name)))
}

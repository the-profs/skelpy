//! The rows of flows a screen draws, in an `s-for` and in an expression, `named(search).length()`. A window holds the rows
//! of a flow by a name: the flow's own, one more for each other set of arguments the screen reads it with, and, when an
//! argument reads a row the flow is read inside, one for each value of the arguments that do, since each row has rows of
//! its own. The server works these out as the window does, by walking what is around: the rows of the flows and lists it
//! is inside, and the conditions that found a value.

use super::program::Program;
use super::walk::{
    action_exprs, conjuncts, free_names, free_places, inner_uis, part_exprs, ui_exprs, walk_expr, walk_ui_mut,
};
use crate::bounds::NESTED_ROWS_MOST;
use crate::errors::{Result, Span, fail_help};
use crate::syntax::ast::{El, Expr, ExprKind, Flow, Ui, UiKind};
use crate::syntax::show::show_expr;
use crate::value::Value;
use crate::wire::expr_value;
use std::collections::{BTreeSet, HashMap, HashSet};

/// The rows of a flow a screen draws, once for each set of arguments.
#[derive(Clone, Debug)]
pub struct Draw<'u> {
    /// Where they are read first.
    pub span: &'u Span,
    /// The flow.
    pub flow: &'u str,
    /// The name the window holds them by, or that its names for them start with.
    pub name: String,
    /// The arguments.
    pub args: &'u [Expr],
    /// The arguments, by their place, that read a row the node is drawn inside.
    pub by: Vec<usize>,
    /// What gives those rows, the outermost first.
    pub around: Vec<Around<'u>>,
    apart: Option<Apart>,
}

// What an argument reads that the server does not have.
#[derive(Clone, Debug)]
enum Apart {
    // An own value or a state of the window, on the device alone.
    Device(String),
    // A name of the expression that reads the rows, `day` of `map(days) { day in by_day(day).length() }`.
    Inside(String),
}

/// What a node is drawn inside that gives a name its arguments read.
#[derive(Clone, Debug)]
pub enum Around<'u> {
    /// Each row of a flow, by its place among the draws.
    Rows {
        /// The name of the row.
        item: &'u str,
        /// The draw whose rows they are.
        draw: usize,
    },
    /// Each item of a list.
    Items {
        /// The name of the item.
        item: &'u str,
        /// The list.
        source: &'u Expr,
    },
    /// What a condition found, `r.day is some(day)`.
    Found {
        /// The name.
        name: &'u str,
        /// The condition.
        cond: &'u Expr,
    },
}

// What a node is inside, as the walk goes down.
enum Binder<'u> {
    Around(Around<'u>),
    Own(&'u str),
}

/// The draws of a screen, each before those whose arguments read its rows, and the one of each node and expression.
#[derive(Default)]
pub struct Draws<'u> {
    /// The draws.
    pub list: Vec<Draw<'u>>,
    at: HashMap<usize, usize>,
    // What tells each draw from another.
    signs: Vec<Value>,
}

fn place_of<T>(node: &T) -> usize {
    std::ptr::from_ref(node) as usize
}

/// The flow a name a window holds rows by is of.
#[must_use]
pub fn flow_of(name: &str) -> &str {
    name.split(['@', '=']).next().unwrap_or(name)
}

impl<'u> Draws<'u> {
    /// The draws of a screen's nodes.
    #[must_use]
    pub fn of(ui: &'u [Ui]) -> Draws<'u> {
        let mut out = Draws::default();
        out.walk(ui, &mut Vec::new());
        out
    }

    /// The draw of a node that repeats an element for each row of a flow.
    #[must_use]
    pub fn at(&self, node: &Ui) -> Option<&Draw<'u>> {
        self.at.get(&place_of(node)).map(|at| &self.list[*at])
    }

    /// The draw whose window an element with `s-scroll` is: the one inside it, or else the screen's. None when it is
    /// not one draw.
    #[must_use]
    pub fn scrolled(&self, el: &El) -> Option<&Draw<'u>> {
        fn inside(ui: &[Ui], draws: &Draws, flow: &str, found: &mut BTreeSet<usize>) {
            for node in ui {
                if let Some(at) = draws.at.get(&place_of(node))
                    && draws.list[*at].flow == flow
                {
                    found.insert(*at);
                }
                for inner in inner_uis(node) {
                    inside(inner, draws, flow, found);
                }
            }
        }
        let flow = el.scroll.as_deref()?;
        let mut found = BTreeSet::new();
        inside(&el.children, self, flow, &mut found);
        if found.is_empty() {
            found = (0..self.list.len()).filter(|at| self.list[*at].flow == flow).collect();
        }
        let mut found = found.into_iter();
        let one = found.next()?;
        found.next().is_none().then(|| &self.list[one])
    }

    fn walk(&mut self, ui: &'u [Ui], inside: &mut Vec<Binder<'u>>) {
        for node in ui {
            let depth = inside.len();
            match &node.kind {
                UiKind::For { head, children } => {
                    for e in head.source.iter().chain(&head.args) {
                        self.read(e, inside);
                    }
                    let binder = if let Some(source) = &head.source {
                        Around::Items { item: &head.item, source }
                    } else {
                        let at = (place_of(node), &node.span);
                        Around::Rows { item: &head.item, draw: self.draw(at, &head.flow, &head.args, inside) }
                    };
                    inside.push(Binder::Around(binder));
                    self.read_all(&head.key, inside);
                    self.walk(children, inside);
                }
                UiKind::If { cond, then, els } => {
                    for part in conjuncts(cond) {
                        self.read(part, inside);
                        if let ExprKind::Is { pattern, .. } = &part.kind {
                            let found = pattern.named().map(|name| Around::Found { name, cond: part });
                            inside.extend(found.map(Binder::Around));
                        }
                    }
                    self.walk(then, inside);
                    inside.truncate(depth);
                    self.walk(els, inside);
                }
                // What a component is given stands where its nodes read it.
                UiKind::Given { owns, children, .. } => {
                    self.read_all(owns.iter().map(|(_, start)| start), inside);
                    inside.extend(owns.iter().map(|(name, _)| Binder::Own(name)));
                    self.walk(children, inside);
                }
                UiKind::Widget(widget) => {
                    self.read_all(widget.props.iter().map(|prop| &prop.expr), inside);
                    for on in &widget.on {
                        inside.extend(on.params.iter().map(|param| Binder::Own(&param.name)));
                        self.read_all(action_exprs(&on.action), inside);
                        inside.truncate(depth);
                    }
                    self.read_all(widget.attrs.iter().flat_map(|attr| part_exprs(&attr.parts)), inside);
                }
                _ => {
                    self.read_all(ui_exprs(node), inside);
                    for inner in inner_uis(node) {
                        self.walk(inner, inside);
                    }
                }
            }
            inside.truncate(depth);
        }
    }

    fn read_all(&mut self, exprs: impl IntoIterator<Item = &'u Expr>, inside: &[Binder<'u>]) {
        for e in exprs {
            self.read(e, inside);
        }
    }

    // The rows of flows an expression reads by their arguments, those that the arguments of others read before them.
    fn read(&mut self, e: &'u Expr, inside: &[Binder<'u>]) {
        let mut read = Vec::new();
        walk_expr(e, &mut |node| {
            if let ExprKind::Rows { flow, args, .. } = &node.kind {
                read.push((node, flow.as_str(), args.as_slice()));
            }
        });
        if read.is_empty() {
            return;
        }
        let none = BTreeSet::new();
        let free: HashSet<*const u8> = free_places(e, &none).into_iter().map(|(name, _)| name.as_ptr()).collect();
        for (node, flow, args) in read.into_iter().rev() {
            let at = self.draw((place_of(node), &node.span), flow, args, inside);
            let mut names = args.iter().flat_map(|arg| free_places(arg, &none));
            if let Some((name, _)) = names.find(|(name, _)| !free.contains(&name.as_ptr())) {
                self.list[at].apart.get_or_insert_with(|| Apart::Inside(name.to_string()));
            }
        }
    }

    // The draws whose rows an expression reads by their arguments.
    fn read_in(&self, e: &Expr) -> Vec<usize> {
        let mut out = Vec::new();
        walk_expr(e, &mut |node| {
            if matches!(node.kind, ExprKind::Rows { .. }) {
                out.extend(self.at.get(&place_of(node)));
            }
        });
        out
    }

    // The draw of a node or an expression, a new one when the screen reads no rows with the same arguments from the same
    // places yet.
    fn draw(
        &mut self,
        (place, span): (usize, &'u Span),
        flow: &'u str,
        args: &'u [Expr],
        inside: &[Binder<'u>],
    ) -> usize {
        let unbound = BTreeSet::new();
        let reads: Vec<BTreeSet<String>> =
            args.iter().map(|arg| free_names(arg, &unbound).into_iter().collect()).collect();
        let mut names: BTreeSet<String> = reads.iter().flatten().cloned().collect();
        let mut device = args.iter().find_map(on_device);
        let mut given: BTreeSet<&str> = BTreeSet::new();
        let mut around: Vec<Around<'u>> = Vec::new();
        for binder in inside.iter().rev() {
            match binder {
                Binder::Own(name) if names.contains(*name) => device = device.or_else(|| Some((*name).to_string())),
                Binder::Around(one) if names.contains(one.name()) => {
                    given.insert(one.name());
                    // What gives this one is needed too: the rows its own arguments read, or what its expression does.
                    let from: Vec<&Expr> = match one {
                        Around::Rows { draw, .. } => self.list[*draw].args.iter().collect(),
                        Around::Items { source: e, .. } | Around::Found { cond: e, .. } => vec![e],
                    };
                    for e in from {
                        names.extend(free_names(e, &unbound));
                        device = device.or_else(|| on_device(e));
                    }
                    around.push(one.clone());
                }
                _ => {}
            }
        }
        around.reverse();
        let by: Vec<usize> =
            (0..args.len()).filter(|at| reads[*at].iter().any(|name| given.contains(name.as_str()))).collect();
        let sign = Value::List(
            [Value::text(flow)]
                .into_iter()
                .chain(args.iter().map(|arg| self.sign_of(arg)))
                .chain(around.iter().map(|one| self.sign_around(one)))
                .collect(),
        );
        let at = self.signs.iter().position(|held| *held == sign).unwrap_or(self.list.len());
        if at == self.list.len() {
            self.signs.push(sign);
            let before = self.list.iter().filter(|draw| draw.flow == flow).count();
            let name = if before == 0 { flow.to_string() } else { format!("{flow}@{}", before + 1) };
            self.list.push(Draw { span, flow, name, args, by, around, apart: device.map(Apart::Device) });
        }
        self.at.insert(place, at);
        at
    }

    // What tells an expression from another, wherever each is written: what it says, and the rows it reads.
    fn sign_of(&self, e: &Expr) -> Value {
        let read = self.read_in(e).into_iter().map(count);
        Value::List([expr_value(e)].into_iter().chain(read).collect())
    }

    fn sign_around(&self, one: &Around) -> Value {
        let from = match one {
            Around::Rows { draw, .. } => count(*draw),
            Around::Items { source: e, .. } | Around::Found { cond: e, .. } => self.sign_of(e),
        };
        Value::List([Value::text(one.name()), from].into_iter().collect())
    }
}

fn count(n: usize) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

/// Says in each expression of a screen that reads the rows of a flow by its arguments the name the window holds them by.
pub fn name_rows(ui: &mut [Ui]) {
    let draws = Draws::of(ui);
    let named = |at: &usize| (draws.list[*at].name.clone(), draws.list[*at].by.clone());
    let named: HashMap<usize, (String, Vec<usize>)> = draws.at.iter().map(|(place, at)| (*place, named(at))).collect();
    walk_ui_mut(ui, &mut |e| {
        let place = place_of(e);
        if let ExprKind::Rows { held, by, .. } = &mut e.kind
            && let Some(named) = named.get(&place)
        {
            (*held, *by) = named.clone();
        }
    });
}

impl Around<'_> {
    fn name(&self) -> &str {
        match self {
            Around::Rows { item, .. } | Around::Items { item, .. } => item,
            Around::Found { name, .. } => name,
        }
    }
}

/// Whether what an expression reads is known to the window alone, whatever it holds.
pub(super) fn is_on_device(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Pending(_) | ExprKind::Refusal(_) | ExprKind::Offline | ExprKind::Phrase { .. })
}

// What an expression reads that only the window knows.
fn on_device(e: &Expr) -> Option<String> {
    let mut found = None;
    walk_expr(e, &mut |node| {
        if is_on_device(node) {
            found.get_or_insert_with(|| show_expr(node));
        }
    });
    found
}

/// Checks the rows of flows a screen draws: that the server can work out the arguments of each, and that the rows it
/// keeps for a window have a bound, however many rows they are drawn inside.
///
/// # Errors
///
/// The first draw that does not.
pub fn check_draws(prog: &Program, ui: &[Ui]) -> Result<()> {
    let draws = Draws::of(ui);
    for draw in &draws.list {
        if let Some(apart) = &draw.apart {
            let (what, help) = match apart {
                Apart::Device(name) => (
                    format!("{name}, which is on the device"),
                    "a local of the screen, which the server keeps for the window",
                ),
                Apart::Inside(name) => (
                    format!("{name}, a name of the expression it is in"),
                    "an s-for around it, or an s-if that finds the value, which the server walks as the window does",
                ),
            };
            return fail_help(
                draw.span,
                format!("{} is given {what}, and the server that finds its rows does not have it", draw.flow),
                help,
            );
        }
        // How many times it is made at most, once for each value of the arguments that read a row.
        let mut made: i64 = 1;
        for one in &draw.around {
            let most = match one {
                Around::Rows { draw, .. } => prog.flow(draws.list[*draw].flow).map_or(1, Flow::rows),
                Around::Items { source, .. } => match &source.kind {
                    ExprKind::List(items) => i64::try_from(items.len()).unwrap_or(i64::MAX),
                    _ => {
                        return fail_help(
                            draw.span,
                            format!(
                                "{} is drawn for each item of {}, a list with no bound, and the server would keep rows for each",
                                draw.flow,
                                show_expr(source)
                            ),
                            "draw it for each row of a flow, whose limit is the bound, or for a list the view writes, ['mon', 'tue']",
                        );
                    }
                },
                Around::Found { .. } => 1,
            };
            made = made.saturating_mul(most);
        }
        let rows = prog.flow(draw.flow).map_or(1, Flow::rows);
        if !draw.by.is_empty() && made.saturating_mul(rows) > NESTED_ROWS_MOST {
            return fail_help(
                draw.span,
                format!(
                    "{} is drawn up to {made} times, with up to {rows} rows each, and a window holds at most {NESTED_ROWS_MOST} rows drawn inside others",
                    draw.flow
                ),
                format!("a lower limit of {}, or of the flow around it", draw.flow),
            );
        }
    }
    check_scrolls(ui, &draws)
}

// An element with `s-scroll` is the window of one draw, and stands where its arguments can be read.
fn check_scrolls(ui: &[Ui], draws: &Draws) -> Result<()> {
    fn walk<'u>(ui: &'u [Ui], draws: &Draws, inside: &mut Vec<&'u str>) -> Result<()> {
        for node in ui {
            let depth = inside.len();
            match &node.kind {
                UiKind::El(el) if el.scroll.is_some() => {
                    let flow = el.scroll.as_deref().unwrap_or_default();
                    if draws.list.iter().any(|draw| draw.flow == flow) {
                        let Some(draw) = draws.scrolled(el) else {
                            return fail_help(
                                &node.span,
                                format!(
                                    "{flow} is drawn with other arguments too, and s-scroll does not say which rows it moves"
                                ),
                                format!("s-scroll=\"{flow}\" on an element around one s-for of {flow}"),
                            );
                        };
                        let reads = |name: &str| {
                            draw.by
                                .iter()
                                .any(|at| free_names(&draw.args[*at], &BTreeSet::new()).iter().any(|read| read == name))
                        };
                        if let Some(one) =
                            draw.around.iter().find(|one| reads(one.name()) && !inside.contains(&one.name()))
                        {
                            return fail_help(
                                &node.span,
                                format!("{flow} has rows for each {}, and s-scroll is around all of them", one.name()),
                                format!("s-scroll=\"{flow}\" on an element inside the row of {}", one.name()),
                            );
                        }
                    }
                }
                UiKind::For { head, .. } => inside.push(&head.item),
                UiKind::If { cond, then, els } => {
                    for part in conjuncts(cond) {
                        if let ExprKind::Is { pattern, .. } = &part.kind {
                            inside.extend(pattern.named().map(String::as_str));
                        }
                    }
                    walk(then, draws, inside)?;
                    inside.truncate(depth);
                    walk(els, draws, inside)?;
                    continue;
                }
                _ => {}
            }
            for inner in inner_uis(node) {
                walk(inner, draws, inside)?;
            }
            inside.truncate(depth);
        }
        Ok(())
    }
    walk(ui, draws, &mut Vec::new())
}

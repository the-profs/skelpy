//! The rows of flows a screen draws. A window holds the rows of a flow by a name: the flow's own, one more for each
//! other set of arguments the screen draws it with, and, when an argument reads a row the flow is drawn inside, one for
//! each value of the arguments that do, since each row has rows of its own. The server works these out as the window
//! does, by walking what is around the node: the rows of the flows and lists it is inside, and the conditions that
//! found a value.

use super::program::Program;
use super::walk::{conjuncts, free_names, inner_uis, walk_expr};
use crate::bounds::NESTED_ROWS_MOST;
use crate::errors::{Result, fail, fail_help};
use crate::syntax::ast::{El, Expr, ExprKind, Flow, Ui, UiKind};
use crate::syntax::show::show_expr;
use crate::value::Value;
use crate::wire::expr_value;
use std::collections::{BTreeSet, HashMap};

/// The rows of a flow a screen draws, once for each set of arguments.
#[derive(Clone, Debug)]
pub struct Draw<'u> {
    /// The node that draws them first.
    pub node: &'u Ui,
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
    /// What an argument reads that is on the device alone, an own value or a state of the window.
    device: Option<String>,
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

/// The draws of a screen, each before those drawn inside its rows, and the one of each node.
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
                    let binder = match &head.source {
                        Some(source) => Around::Items { item: &head.item, source },
                        None => {
                            Around::Rows { item: &head.item, draw: self.draw(node, &head.flow, &head.args, inside) }
                        }
                    };
                    inside.push(Binder::Around(binder));
                    self.walk(children, inside);
                }
                UiKind::If { cond, then, els } => {
                    for part in conjuncts(cond) {
                        if let ExprKind::Is { pattern, .. } = &part.kind {
                            let found = pattern.named().map(|name| Around::Found { name, cond: part });
                            inside.extend(found.map(Binder::Around));
                        }
                    }
                    self.walk(then, inside);
                    inside.truncate(depth);
                    self.walk(els, inside);
                }
                UiKind::Given { owns, children, .. } => {
                    inside.extend(owns.iter().map(|(name, _)| Binder::Own(name)));
                    self.walk(children, inside);
                }
                _ => {
                    for inner in inner_uis(node) {
                        self.walk(inner, inside);
                    }
                }
            }
            inside.truncate(depth);
        }
    }

    // The draw of a node, a new one when the screen draws no rows with the same arguments from the same places yet.
    fn draw(&mut self, node: &'u Ui, flow: &'u str, args: &'u [Expr], inside: &[Binder<'u>]) -> usize {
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
                .chain(args.iter().map(expr_value))
                .chain(around.iter().map(Around::sign))
                .collect(),
        );
        let at = self.signs.iter().position(|held| *held == sign).unwrap_or(self.list.len());
        if at == self.list.len() {
            self.signs.push(sign);
            let before = self.list.iter().filter(|draw| draw.flow == flow).count();
            let name = if before == 0 { flow.to_string() } else { format!("{flow}@{}", before + 1) };
            self.list.push(Draw { node, flow, name, args, by, around, device });
        }
        self.at.insert(place_of(node), at);
        at
    }
}

impl Around<'_> {
    fn name(&self) -> &str {
        match self {
            Around::Rows { item, .. } | Around::Items { item, .. } => item,
            Around::Found { name, .. } => name,
        }
    }

    // What tells it from another, wherever each is written.
    fn sign(&self) -> Value {
        let from = match self {
            Around::Rows { draw, .. } => Value::Int(i64::try_from(*draw).unwrap_or(i64::MAX)),
            Around::Items { source: e, .. } | Around::Found { cond: e, .. } => expr_value(e),
        };
        Value::List([Value::text(self.name()), from].into_iter().collect())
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
        if let Some(name) = &draw.device {
            return fail_help(
                &draw.node.span,
                format!(
                    "{} is given {name}, which is on the device, and the server that finds its rows does not have it",
                    draw.flow
                ),
                "a local of the screen, which the server keeps for the window",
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
                            &draw.node.span,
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
                &draw.node.span,
                format!(
                    "{} is drawn up to {made} times, with up to {rows} rows each, and a window holds at most {NESTED_ROWS_MOST} rows drawn inside others",
                    draw.flow
                ),
                format!("a lower limit of {}, or of the flow around it", draw.flow),
            );
        }
    }
    check_scrolls(ui, &draws)?;
    check_reads(prog, ui, &draws)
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

// A name alone reads the rows of a flow the window holds by it: of one that takes arguments, the rows of the one draw,
// and none in the arguments of another, which are worked out before.
fn check_reads(prog: &Program, ui: &[Ui], draws: &Draws) -> Result<()> {
    let mut found = Ok(());
    let mut given: BTreeSet<u32> = BTreeSet::new();
    for draw in &draws.list {
        let conds = draw.around.iter().filter_map(|one| match one {
            Around::Rows { .. } => None,
            Around::Items { source: e, .. } | Around::Found { cond: e, .. } => Some(*e),
        });
        for e in draw.args.iter().chain(conds) {
            walk_expr(e, &mut |node| {
                given.insert(node.id);
            });
        }
    }
    super::walk::walk_ui(ui, &mut |e| {
        let ExprKind::Name(name) = &e.kind else { return };
        if found.is_err() || prog.flow(name).is_none_or(|flow| flow.params.is_empty()) {
            return;
        }
        let mut of = draws.list.iter().filter(|draw| draw.flow == name);
        let one = of.next().filter(|draw| draw.by.is_empty() && of.next().is_none() && !given.contains(&e.id));
        if one.is_none() {
            found = fail(&e.span, format!("{name} takes arguments, and {name} alone does not say which rows it reads"));
        }
    });
    found
}

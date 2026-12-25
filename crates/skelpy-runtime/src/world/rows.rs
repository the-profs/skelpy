//! The rows of a flow a window shows, found without reading the others: those of the key a condition asks for, by an
//! index of the field; read in the flow's order, by an index of the order, until the window is full; and, for a window of
//! the last ones, how many come before them, counted once and then followed. So a window costs the rows it shows, those
//! its condition passes over on the way, and what a change wrote, and not the rows there are.

use super::compile::Compiled;
use super::flow::{Condition, Env, FlowCode, Reader, Scope, WindowKey, meets, outside, seen_of};
use skelpy_core::bounds::READ_STEPS;
use skelpy_core::eval::Stop;
use skelpy_core::map::Map;
use skelpy_core::value::Value;
use skelpy_core::value::list::{Found, Joined, List, Mark, RowKey, Stamp};
use skelpy_core::value::order::{SortKey, sort_key};
use std::sync::Arc;

/// What is kept of the rows of windows from one change to the next, each brought to what the next one wrote.
#[derive(Default)]
pub(crate) struct Kept {
    /// The rows a plan found that windows read in an order, with the index of the order, by the collection, the field, and
    /// the key.
    ordered: Map<(Arc<str>, Arc<str>, RowKey), Joined>,
    /// How many rows the windows of the last ones may see.
    counted: Map<WindowKey, Counted>,
}

/// How many rows a window may see, those it was counted among, and the steps it takes to test them all, which are
/// bounded, however few it took to bring it here.
struct Counted {
    rows: List,
    seen: usize,
    steps: u64,
}

/// So many of each are kept, at most; past it they are made again.
const KEPT: usize = 10_000;

impl Kept {
    fn ordered(&mut self, collection: &Arc<str>, field: &Arc<str>, key: RowKey, rows: &List) -> List {
        let at = (collection.clone(), field.clone(), key);
        if self.ordered.len() >= KEPT && !self.ordered.contains_key(&at) {
            self.ordered.clear();
        }
        self.ordered.entry(at).or_default().of(&[rows])
    }
}

/// Below this many rows a pass over them is cheaper than their order.
const FEW: usize = 64;

/// How the rows of a window are found among those of a long collection: by the field of a plan of its condition, and the
/// key it asks for.
pub(crate) struct Planned {
    field: Arc<str>,
    key: Value,
}

/// The plan that finds the fewest rows for a window: none for a short collection, a condition without a plan, and a probe
/// that is no key, or that stops, as the condition does when the first row is tested, which says it.
pub(crate) fn planned(r: &mut Reader, flow: &FlowCode, env: &Env, over: &[(Arc<str>, Value)]) -> Option<Planned> {
    let (prog, c) = (r.prog, r.c);
    let Some(Value::List(rows)) = env.get(c, &flow.decl.collection) else { return None };
    let condition = flow.conditions[usize::from(outside(prog, c, env))].as_ref().filter(|_| rows.len() >= FEW)?;
    let mut found = condition.plans.iter().filter_map(|plan| {
        let key = r.run(plan.probe, Vec::new(), &Scope { c, env, over }).ok()?.reveal().clone();
        RowKey::of_field(&key)?;
        Some(Planned { field: plan.field.clone(), key })
    });
    let first = found.next()?;
    if condition.plans.len() == 1 {
        return Some(first);
    }
    std::iter::once(first).chain(found).min_by_key(|plan| rows.many(&plan.field, &plan.key))
}

/// The rows of its collection that a window of a flow is worked out from: every one, or those its plan finds.
pub(crate) struct Among<'p> {
    pub(crate) rows: List,
    by: Option<&'p Planned>,
    /// Whether each is known to be one the window may see.
    every: bool,
    /// What the window is worked out from besides, when it can be told from another's.
    pub(crate) key: Option<&'p WindowKey>,
}

pub(crate) fn among<'p>(
    r: &mut Reader,
    flow: &FlowCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
    by: Option<&'p Planned>,
) -> Result<Among<'p>, Stop> {
    let (prog, c) = (r.prog, r.c);
    let Some(Value::List(rows)) = env.get(c, &flow.decl.collection) else {
        return Ok(Among { rows: List::new(), by: None, every: true, key: None });
    };
    let condition = flow.conditions[usize::from(outside(prog, c, env))].as_ref();
    let (Some(condition), Some(plan)) = (condition, by) else {
        return Ok(Among { rows: rows.clone(), by: None, every: condition.is_none(), key: None });
    };
    let Found { mut rows, alike } = rows.found(&plan.field, &plan.key);
    // Rows of which one field alone is asked, and that hold the same in it, meet it all or none.
    let every = alike && condition.alone;
    if every
        && let Some(first) = rows.first()
        && !meets(r, condition, first, &Scope { c, env, over })?
    {
        rows = List::new();
    }
    Ok(Among { rows, by, every, key: None })
}

/// What the rows of a window are at, which stays while none of them comes, leaves, or is written.
#[derive(PartialEq)]
pub(crate) enum Source {
    /// Those a plan finds.
    Plan(Stamp),
    /// The whole of a collection.
    Rows(Mark),
}

/// What a window's rows are at: none when its plan's were not yet asked for.
pub(crate) fn source(c: &Compiled, flow: &FlowCode, env: &Env, by: Option<&Planned>) -> Option<Source> {
    let Some(Value::List(rows)) = env.get(c, &flow.decl.collection) else { return None };
    match by {
        Some(plan) => rows.stamp(&plan.field, &plan.key).map(Source::Plan),
        None => Some(Source::Rows(rows.mark())),
    }
}

/// The rows of a flow a window may see, in the collection's order.
pub(crate) fn rows_of(
    r: &mut Reader,
    flow: &FlowCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
    among: &Among,
) -> Result<Vec<Value>, Stop> {
    if among.every { Ok(among.rows.to_vec()) } else { seen_of(r, flow, env, over, among.rows.iter()) }
}

// How many of these rows a window may see: each is tested the first time, and then those that a change wrote alone, unless
// it wrote many, or testing them all would take more steps than a window may, which doing it says.
fn seen_count(
    r: &mut Reader,
    condition: &Condition,
    names: &Scope,
    rows: &List,
    key: &WindowKey,
) -> Result<usize, Stop> {
    let count = |r: &mut Reader, rows: &mut dyn Iterator<Item = &Value>| -> Result<(usize, u64), Stop> {
        let before = r.taken();
        let mut seen = 0;
        for row in rows {
            seen += usize::from(meets(r, condition, row, names)?);
        }
        Ok((seen, r.taken() - before))
    };
    if let Some(kept) = r.kept.counted.remove(key)
        && let Some(changed) = rows.changes_from(&kept.rows, rows.len() / 4)
    {
        let (gone, before) = count(r, &mut changed.iter().filter_map(|(_, was, _)| was.as_ref()))?;
        let (came, after) = count(r, &mut changed.iter().filter_map(|(_, _, now)| now.as_ref()))?;
        let (seen, steps) = ((kept.seen + came).saturating_sub(gone), (kept.steps + after).saturating_sub(before));
        if steps <= READ_STEPS {
            r.kept.counted.insert(key.clone(), Counted { rows: rows.clone(), seen, steps });
            return Ok(seen);
        }
    }
    let (seen, steps) = count(r, &mut rows.iter())?;
    if r.kept.counted.len() >= KEPT {
        r.kept.counted.clear();
    }
    r.kept.counted.insert(key.clone(), Counted { rows: rows.clone(), seen, steps });
    Ok(seen)
}

/// How many rows of the order a page reads at least, as a window's rows are looked for among a long collection.
const PAGE: usize = 64;

/// The window of many rows, read in the flow's order page by page until it holds the window, from the first row, or from the
/// last for a window of the last ones: its rows and where it starts. None when the rows are few, and for the last ones of
/// a window that cannot be told from another, which would be counted each time.
pub(crate) fn paged(
    r: &mut Reader,
    flow: &FlowCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
    offset: Option<i64>,
    take: usize,
    among: &Among,
) -> Result<Option<(Vec<Value>, i64)>, Stop> {
    let (prog, c) = (r.prog, r.c);
    let last = offset.is_none() && flow.decl.from_end;
    if among.rows.len() < FEW || (last && !among.every && among.key.is_none()) {
        return Ok(None);
    }
    let rows = match (&among.by, &flow.decl.sort) {
        (Some(plan), Some(_)) => {
            let key = RowKey::of_field(&plan.key).expect("rows are found by a key");
            r.kept.ordered(&flow.sources[0], &plan.field, key, &among.rows)
        }
        _ => among.rows.clone(),
    };
    let page = |from: usize, count: usize| -> Vec<Value> {
        let Some(sort) = &flow.decl.sort else {
            return (from..from.saturating_add(count).min(rows.len())).filter_map(|at| rows.get(at).cloned()).collect();
        };
        let slots = rows.in_order(&sort.name, &flow.tags, flow.decl.desc, from, count);
        slots.into_iter().filter_map(|slot| rows.row(slot).cloned()).collect()
    };
    let at = offset.map_or(0, |at| usize::try_from(at.max(0)).unwrap_or(usize::MAX));
    let condition = flow.conditions[usize::from(outside(prog, c, env))].as_ref().filter(|_| !among.every);
    let Some(condition) = condition else {
        // Every row is in the window: where it starts is known from how many there are.
        let total = rows.len();
        let end = total.saturating_sub(take);
        let start = match offset {
            None if flow.decl.from_end => end,
            None => 0,
            Some(_) => at.min(end),
        };
        return Ok(Some((page(start, take), i64::try_from(start).unwrap_or(i64::MAX))));
    };
    let names = Scope { c, env, over };
    if let Some(key) = among.key.filter(|_| last) {
        let seen = seen_count(r, condition, &names, &among.rows, key)?;
        let mut met: Vec<Value> = Vec::new();
        let mut to = rows.len();
        while met.len() < take && to > 0 {
            let from = to.saturating_sub((take - met.len()).max(PAGE));
            for row in page(from, to - from).into_iter().rev() {
                if met.len() < take && meets(r, condition, &row, &names)? {
                    met.push(row);
                }
            }
            to = from;
        }
        met.reverse();
        let start = seen.saturating_sub(met.len());
        return Ok(Some((met, i64::try_from(start).unwrap_or(i64::MAX))));
    }
    let need = at.saturating_add(take);
    let mut met: Vec<Value> = Vec::new();
    let mut from = 0;
    while met.len() < need && from < rows.len() {
        let count = (need - met.len()).max(PAGE);
        for row in page(from, count) {
            if met.len() < need && meets(r, condition, &row, &names)? {
                met.push(row);
            }
        }
        from += count;
    }
    // Fewer rows met it than the window ends at: they are all of them, and the window is their last.
    let start = if met.len() < need { at.min(met.len().saturating_sub(take)) } else { at };
    let shown = met.into_iter().skip(start).take(take).collect();
    Ok(Some((shown, i64::try_from(start).unwrap_or(i64::MAX))))
}

/// The places of the first `upto` rows in the flow's order: each row's key worked out once, and only the rows that
/// come first put in order. The order is stable: rows of the same value keep the collection's order, which way it goes.
pub(crate) fn sorted_upto(rows: &[Value], sort: &str, tags: &[String], desc: bool, upto: usize) -> Vec<usize> {
    let mut keyed: Vec<(SortKey, usize)> =
        rows.iter().enumerate().map(|(at, row)| (sort_key(row.field(sort), tags), at)).collect();
    let order = |a: &(SortKey, usize), b: &(SortKey, usize)| {
        let by = if desc { b.0.cmp(&a.0) } else { a.0.cmp(&b.0) };
        by.then(a.1.cmp(&b.1))
    };
    if upto == 0 {
        return Vec::new();
    }
    if upto < keyed.len() {
        keyed.select_nth_unstable_by(upto - 1, order);
        keyed.truncate(upto);
    }
    keyed.sort_unstable_by(order);
    keyed.into_iter().map(|(_, at)| at).collect()
}

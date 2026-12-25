//! The totals a screen shows of its flows: a sum, a count, or a mean over every row of a flow a window may see, which no
//! window is sent. A window that asks for one after a change is given the one it was, brought to the rows there are now
//! by those that changed: so a total costs what a commit wrote, and not the rows it is over, and the windows that read
//! the same share it.

use super::flow::{Env, Print, Reader, Scope, TotalCode, WindowKey};
use super::flow::{print, project, seen_of, window_key};
use super::rows::{among, planned, rows_of};
use skelpy_core::bounds::READ_STEPS;
use skelpy_core::eval::{Global, Names, Stop};
use skelpy_core::map::Map;
use skelpy_core::value::Value;
use skelpy_core::value::list::List;
use std::sync::Arc;

/// So many totals are kept past a change, at most; past it they are worked out again.
const KEPT: usize = 10_000;

/// Fewer rows than this are read again, which costs less than to say how they changed.
const FEW: usize = 64;

/// The totals worked out last, by what each is worked out from besides the rows.
#[derive(Default)]
pub(crate) struct Totals(Map<Key, Total>);

/// Which total, the rows of its flow a window may see, and what it reads besides them.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    name: Arc<str>,
    rows: WindowKey,
    reads: Vec<Print>,
}

struct Total {
    /// The rows it was worked out from: those the flow's plan finds, or the whole of its collection.
    rows: List,
    value: Value,
    /// The steps it takes to work it out from every row, which are bounded, however few it took to bring it here.
    steps: u64,
}

impl Totals {
    /// A total of a flow for a window: its expression over every row of the flow the window may see, each as the view
    /// shows it; over none for a guest's of a flow it is sent none of.
    pub(crate) fn of(
        &mut self,
        r: &mut Reader,
        total: &TotalCode,
        env: &Env,
        over: &[(Arc<str>, Value)],
        none: bool,
    ) -> Result<Value, Stop> {
        let c = r.c;
        let flow = &c.window.flows[total.flow];
        let mut given: Vec<(Arc<str>, Value)> = Vec::with_capacity(total.args.len() + over.len());
        for (param, arg) in flow.decl.params.iter().zip(&total.args) {
            given.push((param.name.as_str().into(), r.run(*arg, Vec::new(), &Scope { c, env, over })?));
        }
        given.extend_from_slice(over);
        if none {
            return worked_out(r, total, env, over, Vec::new());
        }
        // The rows are kept with the total: a plan's are a list the collection shares, so what is kept is theirs alone, and
        // not the whole of the collection as it was.
        let plan = planned(r, flow, env, &given);
        let among = among(r, flow, env, &given, plan.as_ref())?;
        // The checker held the total to fields the view shows each window, so a row is read as it is, unless the view
        // reads a field from a replica, or shows one to some, an `Option`, which only the view's row holds.
        if r.prog.view(&flow.decl.view).is_some_and(|view| !view.lookups.is_empty() || !view.owned.is_empty()) {
            let (prog, found) = (r.prog, rows_of(r, flow, env, &given, &among)?);
            let rows = found.iter().map(|row| project(prog, c, flow, row, env)).collect();
            return worked_out(r, total, env, over, rows);
        }
        let Some(key) = key_of(r, total, env, over, &given) else {
            let rows = rows_of(r, flow, env, &given, &among)?;
            return worked_out(r, total, env, over, rows);
        };
        let rows = &among.rows;
        if let Some(kept) = self.0.get_mut(&key)
            && (kept.rows.same(rows) || (total.adds && kept.follow(r, total, env, over, &given, rows)?))
        {
            kept.rows = rows.clone();
            return Ok(kept.value.clone());
        }
        r.next();
        let found = rows_of(r, flow, env, &given, &among)?;
        let value = worked_out(r, total, env, over, found)?;
        if self.0.len() >= KEPT {
            self.0.clear();
        }
        self.0.insert(key, Total { rows: among.rows, value: value.clone(), steps: r.taken() });
        Ok(value)
    }

    /// None is kept, nor the rows it was worked out from, as when a person in them is forgotten.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

impl Total {
    // Brought to what it is over these rows, by those that changed: what they gave is taken away, and what they give put
    // in. False when it is to be worked out again: when many changed, when it is of numbers that do not add up to the same
    // in any order, and when it would take more steps than a total may, which working it out says.
    fn follow(
        &mut self,
        r: &mut Reader,
        total: &TotalCode,
        env: &Env,
        over: &[(Arc<str>, Value)],
        given: &[(Arc<str>, Value)],
        rows: &List,
    ) -> Result<bool, Stop> {
        if rows.len() < FEW {
            return Ok(false);
        }
        let Some(changed) = rows.changes_from(&self.rows, rows.len() / 4) else { return Ok(false) };
        let (was, now): (Vec<_>, Vec<_>) = changed.into_iter().map(|(_, was, now)| (was, now)).unzip();
        let mut worth = |rows: Vec<Option<Value>>| -> Result<(Value, u64), Stop> {
            r.next();
            let flow = &r.c.window.flows[total.flow];
            let shown = seen_of(r, flow, env, given, rows.iter().flatten())?;
            let value = worked_out(r, total, env, over, shown)?;
            Ok((value, r.taken()))
        };
        let ((gone, before), (came, after)) = (worth(was)?, worth(now)?);
        let steps = (self.steps + after).saturating_sub(before);
        let Some(value) = moved(&self.value, &gone, &came).filter(|_| steps <= READ_STEPS) else { return Ok(false) };
        (self.value, self.steps) = (value, steps);
        Ok(true)
    }
}

// A total with what some of its rows gave taken away, and what they give now put in: none for what does not add up to
// the same in any order, as `Float`s, for a kind that is seldom added up, and past what its kind holds.
fn moved(total: &Value, gone: &Value, came: &Value) -> Option<Value> {
    let sum = |total: i64, gone: i64, came: i64| total.checked_sub(gone)?.checked_add(came);
    match (total, gone, came) {
        (Value::Int(total), Value::Int(gone), Value::Int(came)) => sum(*total, *gone, *came).map(Value::Int),
        (Value::Duration(total), Value::Duration(gone), Value::Duration(came)) => {
            sum(*total, *gone, *came).map(Value::Duration)
        }
        (Value::Decimal(total), Value::Decimal(gone), Value::Decimal(came)) => {
            total.add(&gone.neg())?.add(came).map(Value::Decimal)
        }
        (
            Value::Money { amount: total, currency },
            Value::Money { amount: gone, currency: a },
            Value::Money { amount: came, currency: b },
        ) if currency == a && currency == b => {
            sum(*total, *gone, *came).map(|amount| Value::Money { amount, currency: *currency })
        }
        _ => None,
    }
}

// A total of these rows.
fn worked_out(
    r: &mut Reader,
    total: &TotalCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
    rows: Vec<Value>,
) -> Result<Value, Stop> {
    let c = r.c;
    let mut names = over.to_vec();
    names.push((c.window.flows[total.flow].name.clone(), Value::List(rows.into())));
    r.run(total.func, Vec::new(), &Scope { c, env, over: &names })
}

// What a total is worked out from besides the rows, when it can be told from another's.
fn key_of(
    r: &Reader,
    total: &TotalCode,
    env: &Env,
    over: &[(Arc<str>, Value)],
    given: &[(Arc<str>, Value)],
) -> Option<Key> {
    let flow = &r.c.window.flows[total.flow];
    let names = Scope { c: r.c, env, over };
    Some(Key {
        name: total.name.clone(),
        rows: window_key(r.prog, r.c, total.flow, flow, env, given, None)?,
        reads: total.reads.iter().map(|name| print(names.value(Global { at: 0, name }))).collect::<Option<_>>()?,
    })
}

#[cfg(test)]
mod tests {
    use super::moved;
    use skelpy_core::value::number::{Decimal, Float};
    use skelpy_core::value::{Currency, Value};

    #[test]
    fn a_total_is_brought_on_where_it_adds_up_to_the_same_in_any_order() {
        let money =
            |amount: i64, code: &str| Value::Money { amount, currency: Currency::of(code).expect("a currency") };
        assert_eq!(moved(&Value::Int(10), &Value::Int(3), &Value::Int(5)), Some(Value::Int(12)));
        assert_eq!(moved(&Value::Duration(10), &Value::Duration(3), &Value::Duration(0)), Some(Value::Duration(7)));
        assert_eq!(moved(&money(10, "EUR"), &money(3, "EUR"), &money(5, "EUR")), Some(money(12, "EUR")));
        let decimal = |text: &str| Value::Decimal(Decimal::parse(text).expect("a number"));
        assert_eq!(moved(&decimal("10.50"), &decimal("0.5"), &decimal("2.25")), Some(decimal("12.25")));
        // Past 64 bits, of two currencies, and of floats, which add up to another number in another order, it is worked
        // out again.
        assert_eq!(moved(&Value::Int(i64::MAX), &Value::Int(0), &Value::Int(1)), None);
        assert_eq!(moved(&money(10, "EUR"), &money(3, "USD"), &money(5, "EUR")), None);
        let float = |n: f64| Value::Float(Float::of(n).expect("a number"));
        assert_eq!(moved(&float(1.0), &float(0.0), &float(2.0)), None);
    }
}

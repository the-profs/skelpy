//! Which reads of a name are its last: after it the machine may give the value away, so a list or a map that a fold
//! carries is changed where it is, and not copied for each row.

use crate::syntax::ast::{Expr, ExprKind};
use std::collections::HashSet;

/// The reads found, each by where its expression is.
#[derive(Default)]
pub(super) struct Last(HashSet<usize>);

fn place(e: &Expr) -> usize {
    std::ptr::from_ref(e).addr()
}

/// Whether an operation reads this operand where it is kept, as it runs, and not into a place of its own before: a
/// name, or a field of one.
pub(super) fn read_in_place(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Name(name) => Some(name),
        ExprKind::Field { a, name, blank: None, maybe: false, .. }
            if !name.starts_with(|c: char| c.is_ascii_digit()) =>
        {
            match &a.kind {
                ExprKind::Name(held) => Some(held),
                _ => None,
            }
        }
        _ => None,
    }
}

impl Last {
    /// Whether this read of a name is its last.
    pub(super) fn has(&self, e: &Expr) -> bool {
        self.0.contains(&place(e))
    }

    /// Finds the last reads of a name in what gives a value and is run once, `after` when it may be read again after
    /// that. Whether it is read there at all.
    pub(super) fn find(&mut self, e: &Expr, name: &str, after: bool) -> bool {
        match &e.kind {
            ExprKind::Name(read) => {
                if read != name {
                    return false;
                }
                if !after {
                    self.0.insert(place(e));
                }
                true
            }
            ExprKind::Binop { op, a, b } if op == "and" || op == "or" => self.in_turn(&[a, b], name, after),
            ExprKind::Binop { a, b, .. } => self.together(a, &[b], name, after),
            ExprKind::Index { a, i } => self.together(a, &[i], name, after),
            ExprKind::Call { name: called, args, .. } if called == "append" => match &args[..] {
                [list, item] => self.together(list, &[item], name, after),
                _ => self.in_turn(&args.iter().collect::<Vec<_>>(), name, after),
            },
            // What `default` and `or_err` are given is worked out after what they are asked of, when that holds nothing.
            ExprKind::Method { recv, name: called, args, .. } if matches!(called.as_str(), "default" | "or_err") => {
                self.in_turn(&std::iter::once(&**recv).chain(args).collect::<Vec<_>>(), name, after)
            }
            ExprKind::Method { recv, args, .. } => self.together(recv, &args.iter().collect::<Vec<_>>(), name, after),
            ExprKind::If { cond, then, els } => {
                let (then, els) = (self.find(then, name, after), self.find(els, name, after));
                self.find(cond, name, after || then || els) || then || els
            }
            // What a loop runs is run again, so no read there is the last.
            ExprKind::Fold { list, init, acc, item, body } => {
                let inside = acc != name && item != name && self.find(body, name, true);
                self.in_turn(&[list, init], name, after || inside) || inside
            }
            ExprKind::Map { list, item, body, init, where_, .. } => {
                let mut inside = item != name && self.find(body, name, true);
                for other in where_.iter().filter(|_| item != name).chain(init) {
                    inside |= self.find(other, name, true);
                }
                self.find(list, name, after || inside) || inside
            }
            ExprKind::Field { a, blank, .. } => {
                let blank = blank.as_ref().is_some_and(|blank| self.find(blank, name, true));
                self.find(a, name, after || blank) || blank
            }
            // Read by the operation itself, or as often as a text asks for them.
            ExprKind::Related { .. } | ExprKind::Phrase { .. } | ExprKind::Interp(_) => {
                let mut read = false;
                for e in crate::check::walk::children(e) {
                    read |= self.find(e, name, true);
                }
                read
            }
            _ => self.in_turn(&crate::check::walk::children(e), name, after),
        }
    }

    // Each worked out whole, one after another.
    fn in_turn(&mut self, all: &[&Expr], name: &str, after: bool) -> bool {
        let mut read = false;
        for e in all.iter().rev() {
            read |= self.find(e, name, after || read);
        }
        read
    }

    // A value asked something of others by one operation: those not read in place are worked out before it, in turn, and
    // the others are read as it runs.
    fn together(&mut self, value: &Expr, others: &[&Expr], name: &str, after: bool) -> bool {
        let at_once = |e: &Expr| read_in_place(e) == Some(name);
        let held = others.iter().any(|e| at_once(e));
        let mut read = false;
        if at_once(value) {
            self.find(value, name, after || held);
            read = true;
        }
        for other in others.iter().rev() {
            // Another read in place may be of the value given away, and is never the one that gives it.
            let later = after || read || held;
            read |= self.find(other, name, later);
        }
        if at_once(value) { true } else { self.find(value, name, after || read) || read }
    }
}

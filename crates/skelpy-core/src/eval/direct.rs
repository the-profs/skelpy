//! The operators written as the machine works them out fastest: one of two values that are in places of the frame, or of
//! one there and a constant, says the places themselves, so the machine does not ask of each operand what it is.

use super::code::{Code, Op, Src};
use super::library::Bin;
use crate::value::Value;

// The operator that gives of `b` and `a` what this one gives of `a` and `b`, when they are numbers: none for one that is
// not the same either way.
fn turned(op: Bin) -> Option<Bin> {
    Some(match op {
        Bin::Add | Bin::Mul | Bin::Eq | Bin::Ne | Bin::BitAnd | Bin::BitOr | Bin::BitXor => op,
        Bin::Lt => Bin::Gt,
        Bin::Gt => Bin::Lt,
        Bin::Le => Bin::Ge,
        Bin::Ge => Bin::Le,
        _ => return None,
    })
}

// The place an operand is, and whether it is the operation's to take.
fn placed(src: Src) -> Option<(u16, bool)> {
    match src {
        Src::Slot(slot) => Some((slot, false)),
        Src::Take(slot) => Some((slot, true)),
        _ => None,
    }
}

// The operands with a constant number second, when it was first and the operator allows it.
fn ordered(code: &Code, op: Bin, a: Src, b: Src) -> (Bin, Src, Src) {
    match (a, turned(op)) {
        (Src::Const(n), Some(turned)) if matches!(code.consts[n as usize], Value::Int(_) | Value::Float(_)) => {
            (turned, b, a)
        }
        _ => (op, a, b),
    }
}

/// Writes each operator of operands in places, or in one and a constant, as the operation that says them.
pub(super) fn settle(code: &Code, ops: &mut [Op]) {
    for op in ops {
        match *op {
            Op::Bin { dst, op: bin, a, b } => {
                let (bin, a, b) = ordered(code, bin, a, b);
                *op = match (placed(a), placed(b), b) {
                    (Some((a, taken)), Some((b, _)), _) => Op::MathOf { dst, op: bin, a, b, taken },
                    (Some((a, taken)), _, Src::Const(by)) => Op::MathBy { dst, op: bin, a, by, taken },
                    _ => continue,
                };
            }
            Op::UnlessBin { op: bin, a, b, to } => {
                let (bin, a, b) = ordered(code, bin, a, b);
                *op = match (placed(a), placed(b), b) {
                    (Some((a, _)), Some((b, _)), _) => Op::UnlessOf { op: bin, a, b, to },
                    (Some((a, _)), _, Src::Const(by)) => Op::UnlessBy { op: bin, a, by, to },
                    _ => continue,
                };
            }
            _ => {}
        }
    }
}

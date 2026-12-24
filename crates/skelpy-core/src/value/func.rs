//! A function as a value: which one of the code that is running, and what it holds of the names around where it was
//! written, each as it was then. It lives as long as a program computes, and is never stored, sent, or shown.

use super::Value;

/// A function.
#[derive(Clone, Debug)]
pub struct Func {
    /// Its place among the functions of the code.
    pub(crate) at: u32,
    /// The values it holds, which it is given after its arguments.
    pub(crate) held: Box<[Value]>,
    depth: usize,
}

impl Func {
    /// A function of the code that holds these values.
    pub(crate) fn new(at: u32, held: Vec<Value>) -> Func {
        let within = |value: &Value| if let Value::Func(func) = value { func.depth } else { 0 };
        let depth = 1 + held.iter().map(within).max().unwrap_or(0);
        Func { at, held: held.into(), depth }
    }

    /// How many functions hold one another in it, itself one. No other value holds one.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.depth
    }
}

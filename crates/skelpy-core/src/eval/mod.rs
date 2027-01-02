//! The evaluator (docs/design/foundation.md, "Compiled code"): the expressions of a program compiled once, each pure
//! and each expression a server or a window asks for, to the code of a virtual machine (`code`), which the machine
//! runs as often as it is asked (`machine`), with what the caller gives it through `Hooks` and `Names`. It computes
//! what the first build's evaluator computed, to the same value and the same words when it stops, and
//! conformance/spec/eval.jsonl holds it to that.

mod build;
pub mod code;
pub mod constants;
mod cost;
mod data;
mod direct;
mod library;
mod lists;
mod live;
pub mod machine;
mod once;
mod read;
mod rest;
mod stopped;
mod texts;

pub(crate) use build::{places, places_of};

use crate::errors::Span;
use crate::signature::Algorithm;
use crate::syntax::ast::SType;
use crate::value::Value;
use crate::value::json::Reads;
use std::collections::HashMap;
use std::hash::BuildHasher;

/// Why an evaluation stopped.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// A mistake met as the program runs, said: `* gives a number outside 64 bits`, `division by zero`. One met in a
    /// pure says after it where the run was (`stopped`), `division by zero, in mean at math.sky:3`.
    Said(String),
    /// A hook ended the call with an outcome, `forbidden` or `too_few`, and what the server's log says of it.
    Halt {
        /// The outcome.
        failure: String,
        /// What the server's log says, which the caller is not told.
        detail: Option<String>,
    },
    /// A hook asked another system, a database, a model, or a service, and the call waits for its answer, which comes
    /// off the evaluation: the call is run again once it is there.
    Wait,
    /// A `?` of an expression of an effect found nothing to go on with, and the effect ends with what it gives back:
    /// `none`, or `err` of a mistake. One of a pure ends the pure, and stops nothing.
    Gave(Value),
    /// It took all the steps it had (`Hooks::steps`), and where the run was when it took the last, as a mistake says
    /// it, when that is in a pure: `, in walk at maze.sky:12`.
    Spent(String),
}

// What reads a value gives a mistake by its address, so what it gives when there is none, as most do, is small.
impl From<Box<Stop>> for Stop {
    fn from(stop: Box<Stop>) -> Stop {
        *stop
    }
}

impl Stop {
    /// What is said of a reading that took every step it may (`bounds::READ_STEPS`), with where it was, as
    /// `Stop::Spent` holds it.
    #[must_use]
    pub fn spent(at: &str) -> String {
        format!("it takes more than {} steps{at}", crate::bounds::written_count(crate::bounds::STEPS))
    }

    /// All the steps taken, by what does not know where the run is.
    #[must_use]
    pub fn out_of_steps() -> Stop {
        Stop::Spent(String::new())
    }

    /// What is said of a text, or of bytes, too long to be made (`bounds::TEXT_BYTES_MOST`).
    #[must_use]
    pub fn too_long() -> String {
        #[allow(clippy::cast_possible_wrap)]
        let most = crate::bounds::written_size(crate::bounds::TEXT_BYTES_MOST as i64);
        format!("a Text or a Bytes is at most {most}")
    }

    /// A mistake, said.
    #[must_use]
    pub fn said(text: impl Into<String>) -> Stop {
        Stop::Said(text.into())
    }

    /// Why an expression of a screen stopped, as its window says it.
    #[must_use]
    pub fn in_a_screen(&self) -> String {
        match self {
            Stop::Said(why) => why.clone(),
            Stop::Halt { failure, .. } => failure.clone(),
            Stop::Wait => "an expression of a screen waits for another system, which only the server reaches".into(),
            Stop::Gave(_) => "an expression of a screen has nothing a ? or a return ends".into(),
            Stop::Spent(at) => Stop::spent(at),
        }
    }
}

/// An expression as a hook is told of it: which one, by the number the parser gave it, and where it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// The expression's number.
    pub id: u32,
    /// Where it is.
    pub span: Span,
}

/// A sum, a count, or a mean as a hook is told of it, for a `declassify` of it to know its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Totalled {
    /// The aggregate.
    pub site: Site,
    /// The collection it reads, or nothing when the list is not a name.
    pub collection: String,
    /// What it adds up, as the program writes it, whatever line it is on.
    pub shown: String,
    /// Whether it is a mean, which every row it reads moves.
    pub mean: bool,
}

/// What a query asks its rows to be read as: a record, and whether it gives one row or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    /// The record, `Row`, with the kinds it is given.
    pub kind: SType,
    /// Whether it gives one row or none, `one[Kind]`.
    pub one: bool,
    /// Whether it is sent a person's data, as a call that says what for is.
    pub personal: bool,
}

/// The names an evaluation reads that it did not make: the shared state, and what the server or the window gives,
/// `caller`, `now`, a window's locals, the texts of its language under `t:`, why its calls were refused under
/// `refusal:`.
pub trait Names {
    /// The value of a name, when it has one.
    fn value(&self, name: Global<'_>) -> Option<&Value>;
}

/// A name the code reads: its place among the names the code reads (`Code::globals`), by which a host that keeps
/// their values in that order finds one at once, and the name itself, by which any other host finds it.
#[derive(Clone, Copy, Debug)]
pub struct Global<'n> {
    /// Its place among the code's names.
    pub at: u32,
    /// The name.
    pub name: &'n str,
}

impl<S: BuildHasher> Names for HashMap<String, Value, S> {
    fn value(&self, name: Global<'_>) -> Option<&Value> {
        self.get(name.name)
    }
}

/// No names: what the start of a shared reads.
pub struct NoNames;

impl Names for NoNames {
    fn value(&self, _name: Global<'_>) -> Option<&Value> {
        None
    }
}

/// What the one who runs an expression gives it besides names: a server, what an effect may do, and a window, what
/// only it knows. Each has what an evaluation that has none of it gets.
pub trait Hooks {
    /// How many steps an evaluation may take now: a turn of a loop, a call of a pure or of a function, or an item of what an
    /// operation walks is one. What an effect does in one call takes them from the same ones, which `spent` tells of.
    fn steps(&self) -> u64 {
        crate::bounds::READ_STEPS
    }

    /// How many steps were taken since `steps` was last asked.
    fn spent(&mut self, _steps: u64) {}

    /// Whether this runs on the server, in an effect: whether it may declassify, make an identity, and reach a
    /// database, a model, a service, and a secret.
    fn server(&self) -> bool {
        false
    }

    /// A name the code does not make was read: of the program's state, or of the call.
    fn read(&mut self, _name: Global<'_>) {}

    /// The version a record is made at.
    fn version(&self, _record: &str) -> i64 {
        1
    }

    /// A new identity, `Id.new()`.
    ///
    /// # Errors
    /// When there is none to give.
    fn id_new(&mut self) -> Result<Value, Stop> {
        Err(Stop::said("Id.new is only available inside an effect"))
    }

    /// A sum, a count, or a mean read these rows, and each gave this.
    fn on_aggregate(&mut self, _total: &Totalled, _rows: &[Value], _each: &[Value]) {}

    /// What `declassify(value)` gives of what the expression at `site` computed, which counts at least `rows` rows, and
    /// differs by as many from each release before it.
    ///
    /// # Errors
    /// When it may not be published, or there is no server to publish it.
    fn declassify(&mut self, _site: &Site, _rows: usize, _value: Value) -> Result<Value, Stop> {
        Err(Stop::said("declassify is only available inside an effect"))
    }

    /// Whether a call of an effect of this name is on its way from the window, `pending name`, one that was given these
    /// first.
    fn pending(&self, _name: &str, _first: &[Value]) -> bool {
        false
    }

    /// Why the window's last call of an effect of this name was refused, `refusal name`, of those that were given these
    /// first: an `Option` of it.
    fn refusal(&self, _name: &str, _first: &[Value]) -> Value {
        Value::None
    }

    /// Whether the window lost the server, `offline`.
    fn offline(&self) -> bool {
        false
    }

    /// Whether a person was forgotten, `forgotten who`.
    fn forgotten(&self, _who: &Value) -> bool {
        false
    }

    /// The rows a database gives of a query, `db.query("...", params)`.
    ///
    /// # Errors
    /// When the database refuses, or there is none here.
    fn query(&mut self, _db: &Value, _sql: &str, _params: Vec<Value>, _read: &Read) -> Result<Value, Stop> {
        Err(Stop::said("query is only available on the server"))
    }

    /// Whether a text is a secret, `key.verify(text)`.
    ///
    /// # Errors
    /// When there is no secret here.
    fn verify(&mut self, _secret: &Value, _text: &str) -> Result<bool, Stop> {
        Err(Stop::said("verify is only available on the server"))
    }

    /// Whether this is the signature of a message by a key, `key.verify(message, signature, "ed25519")`: a secret, or the
    /// bytes of one.
    ///
    /// # Errors
    /// When none is checked here.
    fn signed(&mut self, _by: Algorithm, _key: &Value, _message: &[u8], _signature: &[u8]) -> Result<bool, Stop> {
        Err(Stop::said("verify is only available on the server"))
    }

    /// What a model or a service answers, `helper.ask(prompt)`, `crm.get(path)`, `crm.post(path, value)`: a text, or the
    /// JSON of one read as a kind.
    ///
    /// # Errors
    /// When it does not answer, or there is none here.
    fn outside(
        &mut self,
        _system: &Value,
        method: &str,
        _args: Vec<Value>,
        _reads: Option<&Reads>,
        _personal: bool,
    ) -> Result<Value, Stop> {
        Err(Stop::said(format!("{method} is only available on the server")))
    }

    /// How many times a model or a service was asked so, `history.of(bank.post("/charges", _))`, with none for what may be
    /// anything.
    ///
    /// # Errors
    /// When there is no test here, or what it was asked with is not sent.
    fn times_asked(&self, _system: &str, _method: &str, _with: &[Option<Value>]) -> Result<i64, Stop> {
        Err(Stop::said("history is only available in a test"))
    }

    /// Whether a name is a message's, which a call projects.
    fn is_message(&self, _name: &str) -> bool {
        false
    }

    /// A message made of a row, `Shipped(order)`.
    ///
    /// # Errors
    /// When its `allow` does not hold, or the row is not one.
    fn message(&mut self, _name: &str, _args: Vec<Value>, _names: &dyn Names) -> Result<Value, Stop> {
        Ok(Value::None)
    }
}

/// An evaluation that is given nothing, as a test of the evaluator is.
pub struct NoHooks;

impl Hooks for NoHooks {}

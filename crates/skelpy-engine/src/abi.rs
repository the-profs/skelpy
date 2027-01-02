//! What a page calls of the module, and what the module asks of the page. The page writes what it gives into the room
//! `input` makes, calls a function with how long that is, and reads what the engine answers from where `output` says.
//! Everything given and answered is a value as its bytes (docs/spec/values.md). What only the page knows is asked of
//! it as an evaluation runs (`asked`): the question is at `output`, and what the page answers with a value it writes
//! into `input`. The functions are named for the page, and the one the page gives is not Rust's, which Rust counts
//! unsafe; nothing else here is.
#![allow(unsafe_code)]

use crate::{Engine, Page};
use skelpy_core::eval::Stop;
use skelpy_core::value::Value;
use skelpy_core::value::codec::{decode, encode_into};
use std::cell::RefCell;

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::new(Engine::new());
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

// What the page is asked: whether a call is on its way, why one was refused, whether the window lost its server,
// whether a person was forgotten.
const PENDING: u32 = 0;
const REFUSAL: u32 = 1;
const OFFLINE: u32 = 2;
const FORGOTTEN: u32 = 3;

#[link(wasm_import_module = "page")]
unsafe extern "C" {
    // The page is asked something, said at `output` in `len` bytes: what it answers, or how many bytes of `input` the
    // value it answers with is.
    fn asked(what: u32, len: u32) -> u32;
}

// The value the page gave, none when what it gave is no value.
fn given(len: u32) -> Value {
    INPUT.with_borrow(|input| decode(&input[..(len as usize).min(input.len())]).unwrap_or(Value::None))
}

// A value written where the page reads: how long it is, or none when it is too long to be written.
fn answer(value: &Value) -> Option<u32> {
    OUTPUT.with_borrow_mut(|output| {
        output.clear();
        encode_into(value, output).ok()?;
        u32::try_from(output.len()).ok()
    })
}

// The page is asked, with the values the question is of. Nothing of the engine's is held while it answers, so it may
// make room in `input` for what it answers with.
fn ask(what: u32, of: Vec<Value>) -> u32 {
    // What is asked of was made within the steps of the evaluation, and so is never too long to be written.
    let len = answer(&Value::List(of.into())).unwrap_or(0);
    unsafe { asked(what, len) }
}

struct Asking;

impl Page for Asking {
    fn pending(&self, name: &str, first: &[Value]) -> bool {
        ask(PENDING, vec![Value::text(name), Value::List(first.to_vec().into())]) != 0
    }

    fn refusal(&self, name: &str, first: &[Value]) -> Value {
        given(ask(REFUSAL, vec![Value::text(name), Value::List(first.to_vec().into())]))
    }

    fn offline(&self) -> bool {
        ask(OFFLINE, Vec::new()) != 0
    }

    fn forgotten(&self, who: &Value) -> bool {
        ask(FORGOTTEN, vec![who.clone()]) != 0
    }
}

/// Room for what the page gives, `len` bytes: where it is.
#[unsafe(no_mangle)]
pub extern "C" fn input(len: u32) -> usize {
    INPUT.with_borrow_mut(|input| {
        input.resize(len as usize, 0);
        input.as_ptr() as usize
    })
}

/// Where what the engine answered, or asks, is.
#[unsafe(no_mangle)]
pub extern "C" fn output() -> usize {
    OUTPUT.with_borrow(|output| output.as_ptr() as usize)
}

/// What a screen asks of the engine, given once: the number its expressions are asked by.
#[unsafe(no_mangle)]
pub extern "C" fn load(len: u32) -> u32 {
    let data = given(len);
    ENGINE.with_borrow_mut(|engine| u32::try_from(engine.load(&data)).unwrap_or(u32::MAX))
}

/// The names of its window that what a screen gave reads, as a list of texts: how long it is, at `output`.
#[unsafe(no_mangle)]
pub extern "C" fn names(load: u32) -> u32 {
    let names = ENGINE.with_borrow(|engine| {
        Value::List(engine.names(load as usize).iter().map(|name| Value::text(&**name)).collect())
    });
    answer(&names).unwrap_or(0)
}

/// A window holds a name with a value, given as a list of the two, or no more, given as a list of the name alone.
#[unsafe(no_mangle)]
pub extern "C" fn set(window: u32, len: u32) {
    let told = given(len);
    let Some(Value::Text(name)) = told.items().get(0) else { return };
    ENGINE.with_borrow_mut(|engine| engine.set(window, name, told.items().get(1).cloned()));
}

/// A window is gone, or shows another screen.
#[unsafe(no_mangle)]
pub extern "C" fn clear(window: u32) {
    ENGINE.with_borrow_mut(|engine| engine.clear(window));
}

/// An expression is asked, with the values of the names bound around it as a list, and the steps it may take: how
/// long the answer is, at `output`. The answer is a list: the steps taken, why it stopped or none, what was asked of
/// it, and what it bound; the first two alone when it stopped and there is nothing to give.
#[unsafe(no_mangle)]
pub extern "C" fn ask_of(window: u32, load: u32, expr: u32, len: u32, left: f64) -> u32 {
    let bound: Vec<Value> = given(len).items().iter().cloned().collect();
    // The steps a page counts are whole and few, far below what a double holds exactly.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let left = left.max(0.0) as u64;
    let answered =
        ENGINE.with_borrow_mut(|engine| engine.ask(window, load as usize, expr as usize, bound, left, &Asking));
    let spent = Value::Int(i64::try_from(answered.spent).unwrap_or(i64::MAX));
    let stopped = answered.stopped.map_or(Value::None, Value::text);
    let whole = |stopped, value: Option<Value>, binds: Vec<Value>| {
        let given = value.map(|value| [value, Value::List(binds.into())]);
        answer(&Value::List([spent.clone(), stopped].into_iter().chain(given.into_iter().flatten()).collect()))
    };
    // A value too long to be written is one a window is not given: the expression stops there, as one does whose
    // value is too long for a frame.
    whole(stopped, answered.value, answered.binds)
        .or_else(|| whole(Value::text(Stop::too_long()), None, Vec::new()))
        .unwrap_or(0)
}

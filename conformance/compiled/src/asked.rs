//! What holds the engine to the evaluator (docs/design/compiled.md, "The engine as a reserve"). Each pure of a
//! program, compiled or not, is asked of the engine as a screen would ask it: an expression that calls it, given to
//! the engine with the pures of the program as a screen gives them (`skelpy_engine::data`), and asked with the values
//! of its arguments. What the evaluator gives of the same expression in the program itself is written beside it, a
//! value, or why it stops as a window says it, and the steps it counts. `asked.js`, beside this, asks the engine each
//! in Node and in a browser, and says each it answers otherwise: the engine never leaves an expression to another.
//!
//! A value of many bytes is one the engine is to give too, and is not written here whole: how long it is and two
//! sums of its bytes are, which the page works out of what the engine gives.
//!
//! Two more things are asked. Some calls are asked again of a window that holds no name, which the engine is to be
//! told: the evaluator is given none. And what a page asks of an expression besides its value, the text it shows,
//! what an attribute holds, whether it holds and what it binds, its rows, and what only a page knows, a call on its
//! way, a refusal, a lost server, a person forgotten, is asked of a few expressions written here (`page`): the
//! engine as Rust calls it answers first, and the module a page reads is to answer the same.

use crate::{Call, Server, Values, edges, shared};
use serde_json::{Value as Json, json};
use skelpy_core::bounds::READ_STEPS;
use skelpy_core::check::program::Program;
use skelpy_core::errors::Span;
use skelpy_core::eval::code::{Code, Kinds};
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, Names, NoNames};
use skelpy_core::package::MapTree;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::ast::{Expr, ExprKind, SType};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::syntax::parser::{parse_condition_at, parse_expr_at};
use skelpy_core::value::{Value, base64, codec, hex, unhex};
use skelpy_engine::data::{As, Asked, Given, Pure};
use skelpy_engine::{Engine, Page};
use std::collections::BTreeMap;

// A value of more bytes than these is written as how long it is and the sums of its bytes.
const WHOLE_MOST: usize = 16 * 1024;
// The calls of a program asked again of a window that holds no name, at most: those the evaluator answers otherwise
// without the names.
const BARE: usize = 8;
// A call of more steps than these takes the engine up to two seconds, so a pure is called so at most `LONG_MOST` times:
// one that never ends is told from the others by its first calls.
const LONG: u64 = 1_000_000;
const LONG_MOST: usize = 2;

// Two sums of bytes, each of 32 bits, which a page works out as this does (`asked.js`, `sums`): one that is told
// apart from another by the two together.
fn sums(bytes: &[u8]) -> (u32, u32) {
    bytes.iter().fold((0x811c_9dc5, 5381), |(a, b): (u32, u32), byte| {
        ((a ^ u32::from(*byte)).wrapping_mul(0x0100_0193), b.wrapping_mul(33) ^ u32::from(*byte))
    })
}

// What is given of an expression, as it is written beside a call: a value by its place among those of the program,
// or, of one of many bytes, how long it is and the sums of its bytes. None of a value too long to be written, which
// is none a window is given.
fn given_of(value: &Value, values: &mut Values) -> Option<Json> {
    let bytes = codec::encode(value).ok()?;
    Some(if bytes.len() > WHOLE_MOST {
        let (a, b) = sums(&bytes);
        json!([bytes.len(), a, b])
    } else {
        json!(values.of(hex(&bytes)))
    })
}

// What the evaluator gives of an expression of the program's own code, given values read from their bytes, as the
// engine is given them, and so held by nothing else, which a text that grows where it is, or a record that is
// copied, takes fewer steps for: what it gives, or the words it stops with as a window says them, and the steps.
fn evaluated(
    prog: &Program,
    (machine, code, func): (&mut Machine, &Code, usize),
    bytes: &[Vec<u8>],
    names: &dyn Names,
    values: &mut Values,
) -> Option<(Json, u64)> {
    let args: Option<Vec<Value>> = bytes.iter().map(|bytes| codec::decode(bytes).ok()).collect();
    let mut server = Server { prog, spent: 0 };
    let gives = match machine.run(code, func, args?, &mut server, names) {
        Ok(value) => given_of(&value, values)?,
        Err(stop) => json!(stop.in_a_screen()),
    };
    Some((gives, server.spent))
}

/// What the engine is asked of a program: what a screen would give it, as the text a module carries, the names its
/// pures read, and each call, the recorded ones and those made of the edges of the kinds, at most `most` of a pure,
/// with what the evaluator gives of it. With it, how many calls those are. None when it has no pure.
pub(crate) fn program(
    file: &str,
    prog: &Program,
    recorded: &[Call],
    most: usize,
) -> Result<Option<(Json, usize)>, String> {
    if prog.pures.is_empty() {
        return Ok(None);
    }
    let mut machine = Machine::new();
    let mut code = Code::new(prog);
    let shared = shared(prog, &mut code, &mut machine);
    let names: BTreeMap<&String, String> =
        shared.iter().filter_map(|(name, value)| Some((name, hex(&codec::encode(value).ok()?)))).collect();
    let bodies = prog.pures.keys().filter_map(|name| prog.pure(name)).map(|pure| &pure.body);
    let mut given = Given { kinds: Kinds::of(prog, bodies), ..Given::default() };
    let mut values = Values::default();
    let (mut calls, mut bare) = (Vec::new(), Vec::new());
    let mut called = Vec::new();
    for name in prog.pures.keys() {
        let Some(pure) = prog.pure(name) else { continue };
        let params: Vec<String> = pure.params.iter().map(|param| param.name.clone()).collect();
        given.pures.push(Pure { name: name.to_string(), params, body: pure.body.clone() });
        // The expression a screen would write to call it: its name, given each of the names bound around it. A pure
        // of a package, or of an interface, has a name that is not written so, and is called by it all the same.
        let bound: Vec<String> = (0..pure.params.len()).map(|at| format!("a{at}")).collect();
        let written = format!("called({})", bound.join(", "));
        let Ok(mut call) = parse_expr_at(&written, &Span::default()) else {
            return Err(format!("{file}: {written} is no expression"));
        };
        let ExprKind::Call { name: called_by, .. } = &mut call.kind else {
            return Err(format!("{file}: {written} is no call"));
        };
        *called_by = name.to_string();
        let func = code.add(&call, &bound.iter().map(String::as_str).collect::<Vec<_>>());
        let at = given.exprs.len();
        given.exprs.push(Asked { asked: As::Value, params: bound, body: call });
        called.push(name.to_string());
        let mut all: Vec<Vec<Value>> = Vec::new();
        for (_, args) in recorded.iter().filter(|(of, _)| of == name) {
            let args: Option<Vec<Value>> =
                args.iter().map(|arg| unhex(arg).and_then(|bytes| codec::decode(&bytes).ok())).collect();
            all.push(args.ok_or_else(|| format!("{file}: an argument of {name} is no value"))?);
        }
        let kinds: Vec<&SType> = pure.params.iter().map(|param| &param.ty).collect();
        all.extend(edges::calls(prog, &kinds, most, edges::seed_of(file) ^ edges::seed_of(name)));
        let mut long = 0;
        for args in all {
            let bytes: Option<Vec<Vec<u8>>> = args.iter().map(|arg| codec::encode(arg).ok()).collect();
            let Some(bytes) = bytes else { continue };
            let said: Vec<usize> = bytes.iter().map(|bytes| values.of(hex(bytes))).collect();
            let Some(with) = evaluated(prog, (&mut machine, &code, func), &bytes, &shared, &mut values) else {
                continue;
            };
            if with.1 > LONG {
                long += 1;
                if long > LONG_MOST {
                    continue;
                }
            }
            if bare.len() < BARE
                && !shared.is_empty()
                && let Some(without) = evaluated(prog, (&mut machine, &code, func), &bytes, &NoNames, &mut values)
                && without != with
            {
                bare.push(json!([at, said, without.0, without.1]));
            }
            calls.push(json!([at, said, with.0, with.1]));
        }
    }
    let data = codec::encode(&skelpy_engine::data::write(&given)).map_err(|_| format!("{file}: too long to give"))?;
    let count = calls.len() + bare.len();
    let said = json!({
        "file": file, "names": names, "data": base64(&data), "pures": called, "values": values.bytes,
        "calls": calls, "bare": bare,
    });
    Ok(Some((said, count)))
}

// What only a page knows, as `Server` answers it of every window: the engine as Rust calls it is asked the same.
struct Knows<'p>(Server<'p>);

impl Page for Knows<'_> {
    fn pending(&self, name: &str, first: &[Value]) -> bool {
        self.0.pending(name, first)
    }

    fn refusal(&self, name: &str, first: &[Value]) -> Value {
        self.0.refusal(name, first)
    }

    fn offline(&self) -> bool {
        self.0.offline()
    }

    fn forgotten(&self, who: &Value) -> bool {
        self.0.forgotten(who)
    }
}

/// What a page asks of an expression besides its value, and what only a page knows, asked of expressions written
/// here, each given one value: what the engine as Rust calls it answers of each, which the module a page reads is to
/// answer too. A call is the place of the expression, its argument, what is given, the steps, and what it binds.
pub(crate) fn page() -> Result<(Json, usize), String> {
    let written = |text: &str| parse_expr_at(text, &Span::default()).map_err(|_| format!("{text} is no expression"));
    let held = written("a0")?;
    let offline = Expr { kind: ExprKind::Offline, ..held.clone() };
    let some = parse_condition_at("a0 is some(found)", &Span::default()).map_err(|_| "no condition".to_string())?;
    let exprs = vec![
        (As::Value, written("pending save(a0)")?),
        (As::Value, written("refusal save(a0)")?),
        (As::Value, offline),
        (As::Value, written("forgotten a0")?),
        (As::Shown, held.clone()),
        (As::Given { aria: false }, held.clone()),
        (As::Given { aria: true }, held.clone()),
        (As::Bound, some),
        (As::Rows, held),
    ];
    let exprs = exprs.into_iter().map(|(asked, body)| Asked { asked, params: vec!["a0".to_string()], body });
    let given = Given { exprs: exprs.collect(), ..Given::default() };
    let data = skelpy_engine::data::write(&given);
    let one_two: Value = Value::List(vec![Value::Int(1), Value::Int(2)].into());
    let some = Value::Some(Value::text("found").into());
    let args = [
        Value::Int(1),
        Value::Int(2),
        Value::Bool(true),
        Value::Bool(false),
        Value::None,
        some,
        Value::text("t"),
        one_two,
    ];
    // A program that says nothing, for what the evaluator is given of one.
    let Ok(prog) = resolve_program(&read_source(""), &MapTree::default(), "page.sky", false).0 else {
        return Err("a program that says nothing does not compile".to_string());
    };
    let knows = Knows(Server { prog: &prog, spent: 0 });
    let mut engine = Engine::new();
    let load = engine.load(&data);
    let mut values = Values::default();
    let mut calls = Vec::new();
    for at in 0..given.exprs.len() {
        for arg in &args {
            let bytes = codec::encode(arg).map_err(|_| "too long".to_string())?;
            let answer = engine.ask(1, load, at, vec![arg.clone()], READ_STEPS, &knows);
            let result = match (&answer.stopped, &answer.value) {
                (None, Some(value)) => given_of(value, &mut values).ok_or("too long")?,
                (stopped, _) => json!(stopped),
            };
            let binds: Option<Vec<Json>> = answer.binds.iter().map(|bound| given_of(bound, &mut values)).collect();
            calls.push(json!([at, [values.of(hex(&bytes))], result, answer.spent, binds.ok_or("too long")?]));
        }
    }
    let data = codec::encode(&data).map_err(|_| "too long".to_string())?;
    let count = calls.len();
    let pures: Vec<String> = (0..given.exprs.len()).map(|at| format!("asked {at}")).collect();
    let names = BTreeMap::<String, String>::new();
    let said = json!({
        "file": "what a page asks", "names": names, "data": base64(&data), "pures": pures, "values": values.bytes,
        "calls": calls, "bare": [],
    });
    Ok((said, count))
}

//! A name made again (rule 11): every name a declaration binds is one local of its own, whether the one of the same
//! spelling before it can be seen or ended with its block, so the rules that read the locals of a whole effect by name,
//! what `declassify` publishes, a crossing key, the rows an effect must lock, read the one each line means. What a
//! person reads says each name as the program wrote it, and each text the program wrote as it is.

use skelpy_core::check::compile::compile;
use skelpy_core::check::place::{self, Route};
use skelpy_core::errors::{CompileError, Replace};
use skelpy_core::syntax::parser::parse;
use skelpy_core::syntax::show::{AGAIN, as_written};

fn checked(source: &str) -> Result<(), CompileError> {
    parse(source, None).and_then(compile).map(|_| ())
}

fn compiles(source: &str) -> Result<(), String> {
    checked(source).map_err(|err| err.reason)
}

// `s` of the `if` is a sum, and its block ended; the `s` that `declassify` reads is 7, which is no sum.
#[test]
fn declassify_reads_the_local_its_line_means_and_not_one_of_a_block_that_ended() {
    let source = "record Guest {
  id: Id
  personal name of id: Text
}

shared guests: List[Guest] = []
shared total = 0

effect sum_up(flag: Bool) locks guests {
  allow anyone
  if flag {
    let s = guests.sum(|g| g.name.length())
    total <- 1
  }
  let s = 7
  total <- declassify(s)
}
";
    assert_eq!(compiles(source), Err("declassify publishes a sum, a count, or a mean".to_string()));
}

// The `k` of the `if` was `Id.new()`, and its block ended; the `k` the key reads is a text the caller picks.
#[test]
fn a_crossing_key_is_fresh_only_when_the_local_it_reads_is() {
    let source = "shared done = 0

effect place(n: Int, flag: Bool) {
  allow anyone
  if flag {
    let k = Id.new()
    done <- 1
  }
  let k = if n > 0 { \"a\" } else { \"b\" }
  after 0.ms settle(n) key k else undo(n)
}

effect settle(n: Int) {
  allow caller == clock
  done <- n
}

effect undo(n: Int) {
  allow caller == clock
  done <- 0 - n
}
";
    let refused = compiles(source).err().unwrap_or_default();
    assert!(refused.starts_with("a crossing key is a literal Text or Int"), "accepted: {refused:?}");
}

// Two branches each make their own `k` with `Id.new()` and send one message with it: two keys, never both sent by one
// call.
#[test]
fn a_key_made_in_each_branch_is_two_keys() {
    let source = "shared done = 0

effect place(n: Int, flag: Bool) {
  allow anyone
  if flag {
    let k = Id.new()
    after 0.ms settle(n) key k else undo(n)
  } else {
    let k = Id.new()
    after 0.ms settle(n) key k else undo(n)
  }
}

effect settle(n: Int) {
  allow caller == clock
  done <- n
}

effect undo(n: Int) {
  allow caller == clock
  done <- 0 - n
}
";
    assert_eq!(compiles(source), Ok(()));
}

// The `o` of the `for` was `Id.new()`; the `o` the `if` writes is a row the caller names, which is locked.
#[test]
fn a_row_the_caller_names_is_locked_though_a_block_that_ended_made_a_fresh_local_of_the_same_name() {
    let source = "record Order {
  id: Id
  qty: Int
}

shared orders: List[Order] = []

effect bump(t: Text) {
  allow anyone
  for i in [1] limit 1 {
    let o = Id.new()
    orders[o] <- Order { id: o, qty: i }
  }
  if Id.parse(t) is some(p) {
    let o = p
    orders[o] <- Order { id: o, qty: 99 }
  }
}
";
    assert_eq!(compiles(source), Err("effect bump must lock orders".to_string()));
}

const PARTS: &str = "record Part { id: Id  left: Int }
record Move { part: Id  many: Int }
shared parts: List[Part] = []
";

// A row is known before the effect runs by what a call says of it: a parameter, what an `Option` holds, a field, a place
// of a tuple, or a name for one of these. Its collection is not held whole, and the call goes to the node of the row.
#[test]
fn a_row_is_found_by_a_part_of_what_a_call_gives() {
    for (params, lines, row) in [
        ("part: Id", "let same = part\n parts[same].left <- 1", "part"),
        ("part: Option[Id]", "let some(id) = part else { reject \"which\" }\n parts[id].left <- 1", "part?"),
        ("part: Option[Id]", "if part is some(id) { parts[id].left <- 1 }", "part?"),
        ("part: Option[Id]", "match part { some(id) -> { parts[id].left <- 1 }\n none -> {} }", "part?"),
        ("move: Move", "parts[move.part].left <- move.many", "move.part"),
        ("move: Move", "let Move { part, many } = move\n parts[part].left <- many", "move.part"),
        ("pair: (Int, Id)", "let (n, id) = pair\n parts[id].left <- n", "pair.1"),
        ("moves: Option[Move]", "if moves is some(Move { part }) { parts[part].left <- 1 }", "moves?.part"),
        ("part: Id", "one(some(part))\n two((3, part))\n three(Move { part: part, many: 1 })\n one(none)", "part"),
        ("move: Move", "one(some(move.part))\n three(move)", "move.part"),
    ] {
        let source = format!(
            "{PARTS}effect one(part: Option[Id]) {{ allow anyone\n if part is some(id) {{ parts[id].left <- 1 }} }}
effect two(pair: (Int, Id)) {{ allow anyone\n parts[pair.1].left <- pair.0 }}
effect three(move: Move) {{ allow anyone\n parts[move.part].left <- move.many }}
effect e({params}) {{\n allow anyone\n {lines}\n}}
"
        );
        let prog = parse(&source, None).and_then(compile).unwrap_or_else(|why| panic!("{why}\n{source}"));
        let Some(Route::Row(0, found)) = place::plan(&prog).routes.get("e").cloned() else { panic!("{source}") };
        assert_eq!(found.to_string(), row, "{lines}");
    }
}

// What an `is` names ends with what it is asked for, and a name of a list's item, or of a row read, is no part of a call.
#[test]
fn a_name_that_ended_finds_no_row() {
    let locks = "effect e must lock parts";
    for (params, lines, says) in [
        (
            "part: Option[Id], ids: List[Id]",
            "if part is some(id) { parts[id].left <- 1 }\n let left = ids.sum(|id| if parts[id] is some(one) { one.left } else { 0 })\n if part is some(id) { parts[id].left <- left }",
            locks,
        ),
        (
            "part: Id",
            "let some(one) = parts[part] else { return }\n let other = one.id\n parts[other].left <- 1",
            locks,
        ),
        ("ids: List[Id]", "let id = ids[0].default(Id.new())\n parts[id].left <- 1", locks),
        (
            "pair: (Id, Id)",
            "parts[pair.0].left <- 1\n parts[pair.1].left <- 1",
            "effect e touches parts[pair.0] and parts[pair.1]",
        ),
        (
            "part: Option[Id], other: Option[Id]",
            "if part is some(id) { parts[id].left <- 1 }\n if other is some(id) { parts[id].left <- 2 }",
            "effect e touches parts[other?] and parts[part?]",
        ),
    ] {
        let source = format!("{PARTS}effect e({params}) {{\n allow anyone\n {lines}\n}}\n");
        assert_eq!(compiles(&source), Err(says.to_string()), "{lines}");
    }
}

// Two loops of one row's name, each with a `let` of one name, and a test of an option in each branch: each its own.
#[test]
fn blocks_that_do_not_hold_each_other_use_one_name_each_for_its_own_local() {
    let source = "shared total = 0

effect add(a: Option[Int], b: Option[Int]) {
  allow anyone
  for i in [1, 2] limit 2 {
    let step = i * 2
    total <- total + step
  }
  for i in [3] limit 1 {
    let step = i + 1
    total <- total + step
  }
  if a is some(x) and x > 0 {
    total <- total + x
  } else if b is some(x) {
    total <- total + x
  }
  let step = [1, 2].sum()
  total <- total + step
}
";
    assert_eq!(compiles(source), Ok(()));
}

// A row of a `for` does not take the place of a local that can be seen, also one declared again over a local of a block
// that ended.
#[test]
fn a_row_does_not_hide_a_local_declared_again() {
    let source = "shared total = 0

effect add(flag: Bool) {
  allow anyone
  if flag {
    let x = 1
    total <- x
  }
  let x = 2
  for x in [1] limit 1 {
    total <- x
  }
}
";
    assert_eq!(
        compiles(source),
        Err("x is already made here, and a loop variable of that name would hide it".to_string())
    );
}

// A `let` declares a local again, and not a session of a test, also after a block that ended made a local of its name.
#[test]
fn a_let_does_not_hide_a_session_though_a_block_that_ended_made_a_local_of_its_name() {
    let source = "shared total = 0

effect add(n: Int) {
  allow anyone
  total <- total + n
}

test \"a session keeps its name\" {
  if true {
    let anna = 1
  }
  session anna
  let anna = 2
}
";
    let refused = compiles(source).err().unwrap_or_default();
    assert!(refused.starts_with("anna is already made here"), "accepted: {refused:?}");
}

// A slip of the keys near a local and the local declared again over it: one name, said and written as the program wrote
// it, and the edit of `check --fix` made.
#[test]
fn a_slip_near_a_local_declared_again_is_said_and_fixed_by_the_name_as_written() {
    let source = "shared total = 0

effect add(n: Int) {
  allow anyone
  let sum_up = n
  let sum_up = sum_up + 1
  total <- sum_upp
}
";
    let err = checked(source).expect_err("an unknown name");
    assert_eq!(err.reason, "unknown name sum_upp");
    assert_eq!(err.help.as_deref(), Some("did you mean `sum_up`?"));
    assert!(
        matches!(err.replace.as_slice(), [Replace::Text { old, text, .. }] if old == "sum_upp" && text == "sum_up"),
        "{:?}",
        err.replace
    );
}

// What a person reads is said as written: a text the program wrote keeps its apostrophes and digits, and only the
// marker of a name declared again, which a text shows escaped, is taken away with its number.
#[test]
fn a_text_the_program_wrote_is_shown_as_written() {
    let a = AGAIN;
    assert_eq!(as_written("expected label == \"5'11\""), "expected label == \"5'11\"");
    assert_eq!(as_written(&format!("x{a}1 == \"item'2\"")), "x == \"item'2\"");
}

// A mistake says the name of a row bound again as the program wrote it, and a text of the program as it is.
#[test]
fn a_mistake_says_a_name_bound_again_as_written_and_a_text_of_the_program_as_it_is() {
    let source = "shared total = 0

effect add(n: Int) {
  allow anyone
  for x in [1] limit 1 {
    total <- x
  }
  for x in [\"5'11\"] limit 500 {
    total <- n
  }
}
";
    let err = checked(source).expect_err("a limit past the most");
    assert_eq!(err.reason, "limit 500 of a for is from 1 to 100");
    assert_eq!(err.help.as_deref(), Some("for x in [\"5'11\"] limit 100 { ... }"));
}

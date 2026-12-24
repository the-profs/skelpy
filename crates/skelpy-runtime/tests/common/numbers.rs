//! What the tests of the databases share of the kinds of numbers: a number of a kind by its digits, and a row of one
//! column read as a kind, as a query of a program reads it.

#![allow(dead_code)]

use skelpy_core::check::given::Said;
use skelpy_core::value::Value;
use skelpy_core::value::number::Number;
use skelpy_runtime::outside::rows::{Cell, Cells, cell_value};

/// The number of a kind that these digits write.
pub fn number(kind: &str, digits: &str) -> Value {
    Number::of(kind).and_then(|kind| kind.parse(digits)).expect("a number of the kind")
}

/// The one column of the first of the rows, read as a kind, or what is wrong with it.
pub fn number_read(kind: &str, rows: &[Vec<(String, Cell)>]) -> Result<Value, String> {
    let source = skelpy_core::syntax::lexer::read_source(&format!("record Row {{\n  n: {kind}\n}}\n"));
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let ty = &prog.record("Row").expect("the record").fields[0].ty;
    let [(_, cell)] = rows.first().expect("a row").as_slice() else { panic!("one column: {rows:?}") };
    cell_value(&prog, Said::new(ty), cell, &|| "n".into(), Cells::default())
}

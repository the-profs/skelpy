//! Each kind of number between a program and another system (docs/design/numbers.md): read from what a database, a
//! model, or a service gives, given to a database, sent to a service, and held by `skelpy check --db` to the columns of
//! each database. No number is changed on the way without a word: one a kind does not hold is refused, by its digits.

#[path = "common/numbers.rs"]
mod numbers;

use numbers::number;
use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::SType;
use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, json_of};
use skelpy_runtime::outside::check::{Column, Description, Dialect, problems_of, statements_of};
use skelpy_runtime::outside::rows::{Cell, Cells, answer_value, cell_value};
use skelpy_runtime::outside::{memory, mysql, postgres, sqlite};

const KINDS: [&str; 12] = ["Int", "i8", "i16", "i32", "i128", "u8", "u16", "u32", "u64", "u128", "Decimal", "Float"];

fn program(source: &str) -> Program {
    let source = skelpy_core::syntax::lexer::read_source(source);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles")
}

// A program with a field of each kind, `Option`s among them, from which a kind is taken as the parser reads it.
fn kinds() -> Program {
    let fields: Vec<String> =
        KINDS.iter().map(|kind| format!("  {0}_: {kind}\n  o{0}: Option[{kind}]\n", low(kind))).collect();
    program(&format!("record Held {{\n{}  cents: Money[eur]\n  truth: Bool\n}}\n", fields.concat()))
}

fn low(kind: &str) -> String {
    kind.to_ascii_lowercase()
}

fn kind_of(prog: &Program, field: &str) -> SType {
    let record = prog.record("Held").expect("the record");
    record.fields.iter().find(|held| held.name == field).expect("the field").ty.clone()
}

// What a cell reads as in a kind: the value, or what is wrong with it.
fn read(prog: &Program, kind: &str, cell: &Cell) -> Result<Value, String> {
    cell_value(prog, &kind_of(prog, &format!("{}_", low(kind))), cell, &|| "x".into(), Cells::default())
}

fn answer(prog: &Program, kind: &str, json: &str) -> Result<Value, String> {
    answer_value(prog, &kind_of(prog, &format!("{}_", low(kind))), json, "x")
}

fn text(digits: &str) -> Cell {
    Cell::Text(digits.into())
}

#[test]
fn the_digits_of_a_numeric_are_read_whole_and_refused_past_the_kind() {
    let prog = kinds();
    for (kind, digits, want) in [
        ("Decimal", "12.50", "12.5"),
        ("Decimal", "1.0000000000000000000000000000000000000000000000", "1"),
        ("Decimal", "-0.00", "0"),
        ("Decimal", "99999999999999999999999999999999999999", "99999999999999999999999999999999999999"),
        ("Decimal", "0.00000000000000000000000000000000000001", "0.00000000000000000000000000000000000001"),
        ("u8", "42.00", "42"),
        ("u64", "18446744073709551615", "18446744073709551615"),
        ("u128", "340282366920938463463374607431768211455", "340282366920938463463374607431768211455"),
        ("i128", "-170141183460469231731687303715884105728", "-170141183460469231731687303715884105728"),
        ("Float", "0.1", "0.1"),
        ("Float", "12.50", "12.5"),
        // A double holds this one, though it is shown with other digits.
        ("Float", "1152921504606846976", "1152921504606847000"),
        ("Float", "1152921504606847000", "1152921504606847000"),
    ] {
        assert_eq!(read(&prog, kind, &text(digits)).map(|value| value.show()), Ok(want.into()), "{digits} in {kind}");
    }
    for (kind, digits) in [
        ("u8", "300"),
        ("u8", "-1"),
        ("i8", "-129"),
        ("u8", "2.5"),
        ("u64", "18446744073709551616"),
        ("i128", "170141183460469231731687303715884105728"),
        ("Decimal", "123456789012345678901234567890123456789"),
        // What a double holds only nearly is not a Float in silence.
        ("Float", "9007199254740993"),
        ("Float", "0.33333333333333333333"),
    ] {
        let wrong = format!("x is the number {digits}, which {kind} does not hold, where {kind} is asked for");
        assert_eq!(read(&prog, kind, &text(digits)), Err(wrong));
    }
    for strange in ["NaN", "Infinity", "-Infinity", "", "tea", "1.", ".5", "+1", " 1", "1e"] {
        for kind in ["Decimal", "Float", "u64"] {
            let wrong = format!("x is \"{strange}\", where {kind} is asked for");
            assert_eq!(read(&prog, kind, &text(strange)), Err(wrong));
        }
    }
}

#[test]
fn an_integer_is_read_in_any_kind_that_holds_it() {
    let prog = kinds();
    for kind in KINDS {
        assert_eq!(read(&prog, kind, &Cell::Integer(100)), Ok(number(kind, "100")), "{kind}");
        assert_eq!(read(&prog, kind, &Cell::Number(Json::Int(0))), Ok(number(kind, "0")), "{kind}");
    }
    assert_eq!(read(&prog, "Decimal", &Cell::Integer(i64::MIN)), Ok(number("Decimal", "-9223372036854775808")));
    assert_eq!(read(&prog, "Float", &Cell::Integer(i64::MIN)), Ok(number("Float", "-9223372036854775808")));
    assert_eq!(read(&prog, "Float", &Cell::Integer(1 << 53)), Ok(number("Float", "9007199254740992")));
    for (kind, integer) in
        [("Float", (1 << 53) + 1), ("Float", i64::MAX), ("u8", 256), ("u64", -1), ("i32", 1 << 31), ("u32", 1 << 32)]
    {
        let wrong = format!("x is the number {integer}, which {kind} does not hold, where {kind} is asked for");
        assert_eq!(read(&prog, kind, &Cell::Integer(integer)), Err(wrong));
    }
}

#[test]
fn a_float_of_a_database_is_an_exact_number_only_where_a_double_keeps_its_digits() {
    let prog = kinds();
    assert_eq!(read(&prog, "Float", &Cell::Float(0.1)), Ok(number("Float", "0.1")));
    assert_eq!(read(&prog, "Float", &Cell::Float(f64::from(0.1f32))), Ok(number("Float", "0.10000000149011612")));
    assert_eq!(read(&prog, "Float", &Cell::Float(1e300)), Ok(number("Float", "1e300")));
    for kind in KINDS {
        assert_eq!(read(&prog, kind, &Cell::Float(-0.0)), Ok(number(kind, "0")), "one zero in {kind}");
    }
    assert_eq!(read(&prog, "Decimal", &Cell::Float(-12.5)), Ok(number("Decimal", "-12.5")));
    assert_eq!(read(&prog, "Decimal", &Cell::Float(1.5e-7)), Ok(number("Decimal", "0.00000015")));
    assert_eq!(read(&prog, "u64", &Cell::Float(9_007_199_254_740_991.0)), Ok(number("u64", "9007199254740991")));
    // SQLite makes these of 9223372036854775809 and of 0.12345678901234567890, which they are not.
    for (kind, float, shown) in [
        ("u64", 9_223_372_036_854_775_809.0, "9223372036854776000"),
        ("Int", 9_007_199_254_740_992.0, "9007199254740992"),
        ("Decimal", 12_345_678_901_234_567_890.0, "12345678901234567000"),
        ("Decimal", 0.123_456_789_012_345_68, "0.12345678901234568"),
    ] {
        let wrong = format!("x is the number {shown}, a float, which is not exact, where {kind} is asked for");
        assert_eq!(read(&prog, kind, &Cell::Float(float)), Err(wrong));
    }
    assert_eq!(
        read(&prog, "u8", &Cell::Float(2.5)),
        Err("x is the number 2.5, which u8 does not hold, where u8 is asked for".into())
    );
    assert_eq!(
        read(&prog, "Int", &Cell::Float(2.5)),
        Err("x is the number 2.5, which is not a whole one, where Int is asked for".into())
    );
    for kind in KINDS {
        for (float, said) in [
            (f64::NAN, "NaN, which is no number"),
            (f64::INFINITY, "Infinity, which is not finite"),
            (f64::NEG_INFINITY, "-Infinity, which is not finite"),
        ] {
            assert_eq!(read(&prog, kind, &Cell::Float(float)), Err(format!("x is {said}, where {kind} is asked for")));
        }
    }
}

#[test]
fn an_option_of_each_kind_is_null_or_its_number() {
    let prog = kinds();
    for kind in KINDS {
        let option = kind_of(&prog, &format!("o{}", low(kind)));
        let read_option = |cell: &Cell| cell_value(&prog, &option, cell, &|| "x".into(), Cells::default());
        assert_eq!(read_option(&Cell::Null), Ok(Value::None));
        assert_eq!(read_option(&Cell::Integer(7)), Ok(Value::Some(number(kind, "7").into())));
        assert_eq!(read_option(&Cell::Value(number(kind, "7"))), Ok(Value::Some(number(kind, "7").into())));
        // The stand-in is held to the kind inside an Option too.
        assert!(read_option(&Cell::Value(Value::text("7"))).is_err_and(|why| why.contains("x is a text")));
        assert_eq!(read(&prog, kind, &Cell::Null), Err("x is NULL, and is not an Option".into()));
    }
}

#[test]
fn a_number_of_json_is_read_by_its_digits() {
    let prog = kinds();
    for (kind, json, want) in [
        ("Decimal", "0.1", "0.1"),
        ("Decimal", "12.50", "12.5"),
        ("Decimal", "\"12.50\"", "12.5"),
        ("Decimal", "1e3", "1000"),
        ("Decimal", "9007199254740993", "9007199254740993"),
        ("Decimal", "1.23456789012345678901E+5", "123456.789012345678901"),
        ("Decimal", "12345678901234567890e-22", "0.001234567890123456789"),
        ("Decimal", "1e23", "100000000000000000000000"),
        ("Float", "0.1", "0.1"),
        ("Float", "12.50", "12.5"),
        ("Float", "1e3", "1000"),
        ("Float", "-0", "0"),
        ("Float", "-0.0", "0"),
        // JSON writes a double, and a Float takes the nearest, as a text of its digits does.
        ("Float", "0.10000000000000001", "0.1"),
        ("Float", "9007199254740993", "9007199254740992"),
        ("Float", "\"0.10000000000000001\"", "0.1"),
        ("Int", "1e3", "1000"),
        ("Int", "9007199254740993", "9007199254740993"),
        ("Int", "\"9007199254740993\"", "9007199254740993"),
        ("Int", "9007199254740993.0", "9007199254740993"),
        ("Int", "1e18", "1000000000000000000"),
        ("u64", "1e3", "1000"),
        ("u64", "9007199254740993", "9007199254740993"),
        ("u64", "\"18446744073709551615\"", "18446744073709551615"),
        ("u64", "1.8446744073709551615e19", "18446744073709551615"),
        // The double nearest to it is 99999999999999991611392, which is not what the answer says.
        ("u128", "1e23", "100000000000000000000000"),
        ("u8", "42.0", "42"),
    ] {
        assert_eq!(answer(&prog, kind, json).map(|value| value.show()), Ok(want.into()), "{json} in {kind}");
    }
    for (kind, json, said) in [
        ("u8", "300", "the number 300, which u8 does not hold"),
        ("u8", "\"300\"", "the number 300, which u8 does not hold"),
        ("u64", "-1", "the number -1, which u64 does not hold"),
        ("u64", "0.5", "the number 0.5, which u64 does not hold"),
        ("Int", "0.5", "the number 0.5, which is not a whole one"),
        ("Int", "9223372036854775808", "outside 64 bits"),
        ("Float", "1e400", "the number 1e400, which Float does not hold"),
        ("Decimal", "1e99999999999", "the number 1e99999999999, which Decimal does not hold"),
        ("Decimal", "true", "a boolean"),
        ("Float", "\"NaN\"", "\"NaN\""),
    ] {
        assert_eq!(answer(&prog, kind, json), Err(format!("x is {said}, where {kind} is asked for")), "{json}");
    }
}

#[test]
fn a_service_is_sent_a_number_as_who_reads_doubles_keeps_it() {
    let prog = kinds();
    for (kind, digits, want) in [
        ("Float", "0.1", "0.1"),
        ("Float", "1e21", "1e+21"),
        ("Decimal", "12.50", "\"12.5\""),
        ("Decimal", "5", "\"5\""),
        ("u8", "255", "255"),
        ("u64", "9007199254740991", "9007199254740991"),
        ("u64", "9007199254740993", "\"9007199254740993\""),
        ("i128", "-9007199254740993", "\"-9007199254740993\""),
    ] {
        let value = number(kind, digits);
        let sent = json_of(&value, &mut |_| Json::Null).line();
        assert_eq!(sent, want, "{digits} of {kind}");
        assert_eq!(answer(&prog, kind, &sent), Ok(value), "{sent} comes back as it went");
    }
}

#[test]
fn each_database_is_given_a_number_as_it_keeps_it() {
    use rusqlite::types::Value as Sql;
    let sqlite_of = |kind: &str, digits: &str| sqlite::param(&number(kind, digits)).expect("a parameter");
    assert_eq!(sqlite_of("Float", "0.1"), Sql::Real(0.1));
    assert_eq!(sqlite_of("Decimal", "12.50"), Sql::Text("12.5".into()));
    assert_eq!(sqlite_of("u64", "9223372036854775807"), Sql::Integer(i64::MAX));
    assert_eq!(sqlite_of("u64", "9223372036854775808"), Sql::Text("9223372036854775808".into()));
    let mysql_of = |kind: &str, digits: &str| mysql::param(&number(kind, digits)).expect("a parameter");
    assert_eq!(mysql_of("Float", "0.1"), mysql::Param::Double(0.1));
    assert_eq!(mysql_of("Decimal", "12.50"), mysql::Param::Decimal("12.5".into()));
    assert_eq!(mysql_of("i8", "-128"), mysql::Param::Int(-128));
    assert_eq!(mysql_of("u64", "18446744073709551615"), mysql::Param::Unsigned(u64::MAX));
    assert_eq!(mysql_of("u128", "18446744073709551616"), mysql::Param::Decimal("18446744073709551616".into()));
    assert_eq!(mysql_of("i128", "-9223372036854775809"), mysql::Param::Decimal("-9223372036854775809".into()));
    let postgres_of = |kind: &str, digits: &str| postgres::param(&number(kind, digits)).expect("a parameter");
    assert_eq!(postgres_of("Float", "1e21"), Some("1e+21".into()));
    assert_eq!(postgres_of("Decimal", "-12.50"), Some("-12.5".into()));
    assert_eq!(postgres_of("u128", "18446744073709551616"), Some("18446744073709551616".into()));
    for kind in KINDS {
        let some = Value::Some(number(kind, "7").into());
        assert_eq!(sqlite::param(&some), sqlite::param(&number(kind, "7")));
        assert_eq!(mysql::param(&some), mysql::param(&number(kind, "7")));
        assert_eq!(postgres::param(&some), Ok(Some("7".into())));
    }
}

#[test]
fn the_stand_in_keeps_what_an_option_holds_as_a_database_does() {
    let prog = kinds();
    let mut db = memory::Database::new();
    let insert = "insert into t (id, rate, mask) values ($1, $2, $3)";
    let rate = number("Decimal", "0.22");
    memory::run_query(&mut db, insert, &[Value::Int(1), Value::Some(rate.clone().into()), Value::None], true)
        .expect("it writes");
    let rows =
        memory::run_query(&mut db, "select rate, mask from t where rate = $1", std::slice::from_ref(&rate), false)
            .expect("it reads");
    let Some(Value::Rec(row)) = rows.items().iter().next().cloned() else { panic!("one row: {rows:?}") };
    let cell = |name: &str| Cell::Value(row.iter().find(|(held, _)| &***held == name).expect("a column").1.clone());
    assert_eq!(read(&prog, "Decimal", &cell("rate")), Ok(rate));
    assert_eq!(
        read(&prog, "Float", &cell("rate")),
        Err("x is a decimal, where Float is asked for".into()),
        "a row of the stand-in holds values of the program's kinds"
    );
    let option = cell_value(&prog, &kind_of(&prog, "ou8"), &cell("mask"), &|| "x".into(), Cells::default());
    assert_eq!(option, Ok(Value::None));
}

// What `check --db` says of a column of a type, read as a kind: nothing when it is right.
fn checked(kind: &str, type_: &str, dialect: Dialect) -> Vec<String> {
    let prog = program(&format!(
        "record Row {{\n  c: {kind}\n}}\nsecret shop = sqlite(\"shop.db\")\neffect all(shop: secret) -> List[Row] {{\n  allow anyone\n  shop.query[Row](\"select c from t\")\n}}\n"
    ));
    let column = Column { name: "c".into(), type_: type_.into(), nullable: None, labels: None };
    let description = Description { columns: vec![column], dialect, ..Description::default() };
    problems_of(&prog, &statements_of(&prog)[0], &description)
}

const POSTGRES: Dialect = Dialect::Postgres;
const MYSQL: Dialect = Dialect::Mysql;
const SQLITE: Dialect = Dialect::Sqlite;

#[test]
fn check_takes_the_columns_a_kind_is_read_from() {
    let right: &[(&str, &[&str], Dialect)] = &[
        ("Decimal", &["numeric", "bigint", "integer"], POSTGRES),
        ("Decimal", &["numeric", "bigint"], MYSQL),
        ("Decimal", &["text", "bigint"], SQLITE),
        ("Float", &["double precision", "real", "integer", "smallint"], POSTGRES),
        ("Float", &["double precision", "integer"], MYSQL),
        ("Float", &["double precision", "numeric"], SQLITE),
        ("u8", &["smallint", "bigint", "numeric"], POSTGRES),
        ("u64", &["bigint", "numeric"], MYSQL),
        ("u64", &["bigint", "text", "numeric"], SQLITE),
        ("i128", &["bigint", "text"], SQLITE),
        ("Option[u128]", &["bigint", "text"], SQLITE),
        ("Int", &["bigint"], SQLITE),
    ];
    for (kind, types, database) in right {
        for type_ in *types {
            assert_eq!(checked(kind, type_, *database), Vec::<String>::new(), "{kind} from {type_}");
        }
    }
    for (kind, type_, database, said) in [
        ("Decimal", "double precision", POSTGRES, "c is double precision, which is not exact; read it as a Float"),
        ("Decimal", "text", MYSQL, "a Decimal is read from a numeric, and c is text"),
        ("Decimal", "numeric", SQLITE, "SQLite keeps c, a NUMERIC, as a float; keep a Decimal in a text column"),
        (
            "Float",
            "numeric",
            POSTGRES,
            "c is numeric, which a Float holds only nearly; read it as a Decimal, or as cast(c as double precision)",
        ),
        (
            "Float",
            "bigint",
            MYSQL,
            "c is bigint, which a Float holds only nearly; read it as a Decimal, or as cast(c as double)",
        ),
        ("Float", "text", SQLITE, "a Float is read from a double precision, and c is text"),
        ("u8", "text", SQLITE, "a u8 is read from an integer, and c is text"),
        ("i16", "real", POSTGRES, "an i16 is read from an integer, and c is real"),
        ("u64", "text", POSTGRES, "a u64 is read from an integer, and c is text"),
        ("Int", "text", POSTGRES, "an Int is read from an integer, and c is text"),
        ("Int", "numeric", POSTGRES, "a numeric may hold a fraction; read it as a whole number, cast(c as bigint)"),
        ("Int", "numeric", MYSQL, "a numeric may hold a fraction; read it as a whole number, cast(c as signed)"),
        ("Text", "integer", POSTGRES, "a Text is read from text, and c is integer; read it as cast(c as text)"),
        ("Text", "integer", MYSQL, "a Text is read from text, and c is integer; read it as cast(c as char)"),
        ("Int", "numeric", SQLITE, "a numeric may hold a fraction; read it as a whole number, cast(c as integer)"),
    ] {
        assert_eq!(checked(kind, type_, database), [said], "{kind} from {type_}");
    }
}

#[test]
fn check_holds_each_value_to_what_the_statement_asks_for() {
    let prog = program(
        "secret shop = postgres(env(\"SHOP\"))\neffect put(shop: secret, d: Decimal, f: Float, w: u64, o: Option[Float], id: Int) {\n  allow anyone\n  after 0.ms shop.exec(\"insert into t values ($1, $2, $3, $4)\", d, f, w, o) key id else no(id)\n}\neffect no(id: Int) {\n  allow caller == clock\n}\n",
    );
    let said = |types: [&str; 4]| {
        let params = types.iter().map(ToString::to_string).collect();
        problems_of(&prog, &statements_of(&prog)[0], &Description { params, ..Description::default() })
    };
    assert_eq!(said(["numeric", "double precision", "bigint", "real"]), Vec::<String>::new());
    assert_eq!(said(["numeric", "real", "numeric", "double precision"]), Vec::<String>::new());
    assert_eq!(
        said(["double precision", "numeric", "text", "integer"]),
        [
            "$1: a Decimal is given where double precision is asked for",
            "$2: a Float is given where numeric is asked for",
            "$3: a whole number is given where text is asked for",
            "$4: a Float is given where integer is asked for",
        ]
    );
}

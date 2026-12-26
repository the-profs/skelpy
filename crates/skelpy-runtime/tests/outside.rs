//! Each kind of number and of data between a program and another system (docs/design/numbers.md, data.md): read from
//! what a database, a model, or a service gives, given to a database, sent to a service, and held by `skelpy check --db`
//! to the columns of each database. Nothing is changed on the way without a word: a number a kind does not hold is
//! refused by its digits, and a day that is none by what the database writes. The tests of a server run when
//! `SKELPY_TEST_POSTGRES` or `SKELPY_TEST_MYSQL` names one.

#[path = "common/numbers.rs"]
mod numbers;

use numbers::number;
use skelpy_core::check::given::Said;
use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::SType;
use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, json_of};
use skelpy_core::value::time::{Date, TimeOfDay, Zoned};
use skelpy_core::zones::Zone;
use skelpy_runtime::outside::check::{Column, Description, Dialect, problems_of, statements_of};
use skelpy_runtime::outside::rows::{Cell, Cells, answer_value, cell_value};
use skelpy_runtime::outside::{Again, Fault, Link, Written, memory, mysql, postgres, sqlite};

const KINDS: [&str; 12] = ["Int", "i8", "i16", "i32", "i128", "u8", "u16", "u32", "u64", "u128", "Decimal", "Float"];

/// The kinds of data a column and an answer hold beside the numbers.
const DATA: [&str; 6] = ["Time", "Duration", "Date", "TimeOfDay", "Zone", "Bytes"];

fn program(source: &str) -> Program {
    let source = skelpy_core::syntax::lexer::read_source(source);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles")
}

// A program with a field of each kind, `Option`s among them, from which a kind is taken as the parser reads it.
fn kinds() -> Program {
    let fields: Vec<String> =
        KINDS.iter().chain(&DATA).map(|kind| format!("  {0}_: {kind}\n  o{0}: Option[{kind}]\n", low(kind))).collect();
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
    cell_value(prog, Said::new(&kind_of(prog, &format!("{}_", low(kind)))), cell, &|| "x".into(), Cells::default())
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
        let read_option = |cell: &Cell| cell_value(&prog, Said::new(&option), cell, &|| "x".into(), Cells::default());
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
    let option = cell_value(&prog, Said::new(&kind_of(&prog, "ou8")), &cell("mask"), &|| "x".into(), Cells::default());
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

/// 2026-12-23T11:12:00Z.
const AT: i64 = 1_798_024_320_000;

fn day(text: &str) -> Value {
    Value::Date(Date::parse(text).expect("a day"))
}

fn clock(text: &str) -> Value {
    Value::TimeOfDay(TimeOfDay::parse(text).expect("a time of day"))
}

fn zone(name: &str) -> Value {
    Value::Zone(Zone::of(name).expect("a zone"))
}

fn bytes(held: &[u8]) -> Value {
    Value::Bytes(held.into())
}

#[test]
fn a_time_is_read_from_a_time_its_milliseconds_or_a_text_with_its_zone() {
    let prog = kinds();
    for cell in [
        Cell::Time(AT),
        Cell::Integer(AT),
        Cell::Number(Json::Int(AT)),
        // An amount of milliseconds in a column of floats, as SQLite may keep it, and in a numeric.
        Cell::Float(1_798_024_320_000.0),
        text("1798024320000"),
        text("2026-12-23T11:12:00Z"),
        text("2026-12-23T11:12Z"),
        text("2026-12-23T11:12:00.000Z"),
        text("2026-12-23T12:12:00+01:00"),
        text("2026-12-23T05:42:00-0530"),
    ] {
        assert_eq!(read(&prog, "Time", &cell), Ok(Value::Time(AT)), "{cell:?}");
    }
    assert_eq!(read(&prog, "Time", &Cell::Integer(-1)), Ok(Value::Time(-1)));
    // A text that says no zone is of no instant, and a day has no hour.
    for strange in ["2026-12-23T11:12:00", "2026-12-23 11:12:00", "2026-12-23", "2026-02-30T11:12:00Z", "tea", ""] {
        let wrong = format!("x is \"{strange}\", which is no instant with its zone, where Time is asked for");
        assert_eq!(read(&prog, "Time", &text(strange)), Err(wrong));
    }
    for (cell, said) in [
        (Cell::Date(Date::FIRST), "a day"),
        (Cell::Bool(true), "a boolean"),
        (Cell::Bytes(vec![1]), "bytes"),
        (Cell::Float(0.5), "the number 0.5, which is not a whole one"),
        (text("9223372036854775808"), "outside 64 bits"),
        (Cell::no_instant("infinity"), "the time infinity, which is no instant"),
    ] {
        assert_eq!(read(&prog, "Time", &cell), Err(format!("x is {said}, where Time is asked for")));
    }
    // A time is no number, and no text.
    assert_eq!(read(&prog, "Int", &Cell::Time(AT)), Err("x is a time, where Int is asked for".into()));
}

#[test]
fn a_duration_is_read_from_a_whole_number_of_milliseconds() {
    let prog = kinds();
    for cell in [Cell::Integer(90_000), Cell::Number(Json::Int(90_000)), Cell::Float(90_000.0), text("90000")] {
        assert_eq!(read(&prog, "Duration", &cell), Ok(Value::Duration(90_000)), "{cell:?}");
    }
    assert_eq!(read(&prog, "Duration", &Cell::Integer(i64::MIN)), Ok(Value::Duration(i64::MIN)));
    for (cell, said) in [
        (Cell::Float(1.5), "the number 1.5, which is not a whole one"),
        (text("00:01:30"), "a string"),
        (Cell::Time(90_000), "a time"),
    ] {
        assert_eq!(read(&prog, "Duration", &cell), Err(format!("x is {said}, where Duration is asked for")));
    }
}

#[test]
fn a_date_is_read_from_a_day_or_its_text() {
    let prog = kinds();
    assert_eq!(read(&prog, "Date", &Cell::Date(Date::LAST)), Ok(day("9999-12-31")));
    assert_eq!(read(&prog, "Date", &text("2024-02-29")), Ok(day("2024-02-29")));
    for strange in ["2026-02-29", "0000-01-01", "10000-01-01", "2026-12-25 00:00:00", "25/12/2026", "20261225"] {
        let wrong = format!("x is \"{strange}\", which is no day, where Date is asked for");
        assert_eq!(read(&prog, "Date", &text(strange)), Err(wrong));
    }
    for (cell, said) in [
        // A time is on one day here and on another there.
        (Cell::Time(AT), "a time"),
        (Cell::Integer(20_261_225), "a bigint"),
        (Cell::no_day("0000-00-00"), "the day 0000-00-00, which is no day of the years 1 to 9999"),
    ] {
        assert_eq!(read(&prog, "Date", &cell), Err(format!("x is {said}, where Date is asked for")));
    }
}

#[test]
fn a_time_of_day_and_a_zone_are_read_from_what_a_column_of_them_holds() {
    let prog = kinds();
    for (cell, shown) in [
        (text("09:30"), "09:30"),
        (text("23:59:59.999"), "23:59:59.999"),
        // As a column of a time writes it, to the millionth of a second.
        (Cell::time_of_day("09:30:00"), "09:30"),
        (Cell::time_of_day("09:30:00.25"), "09:30:00.250"),
        (Cell::time_of_day("09:30:00.000999"), "09:30"),
    ] {
        assert_eq!(read(&prog, "TimeOfDay", &cell), Ok(clock(shown)), "{cell:?}");
    }
    for (cell, said) in [
        (text("9:30"), "\"9:30\", which is no time of day"),
        (text("09:30:00.25"), "\"09:30:00.25\", which is no time of day"),
        (Cell::time_of_day("24:00:00"), "the time 24:00:00, which is no time of day"),
        (Cell::time_of_day("-101:02:03.004567"), "the time -101:02:03.004567, which is no time of day"),
        (Cell::Integer(34_200_000), "a bigint"),
        (Cell::Time(AT), "a time"),
    ] {
        assert_eq!(read(&prog, "TimeOfDay", &cell), Err(format!("x is {said}, where TimeOfDay is asked for")));
    }
    for name in ["Europe/Rome", "+05:45"] {
        assert_eq!(read(&prog, "Zone", &text(name)), Ok(zone(name)));
    }
    assert_eq!(read(&prog, "Zone", &text("europe/rome")), Ok(zone("Europe/Rome")));
    for (cell, said) in [
        (text("Atlantis/Centre"), "\"Atlantis/Centre\", which is no time zone"),
        (Cell::time_of_day("09:30:00"), "a time of day"),
    ] {
        assert_eq!(read(&prog, "Zone", &cell), Err(format!("x is {said}, where Zone is asked for")));
    }
}

#[test]
fn bytes_are_read_from_bytes_alone() {
    let prog = kinds();
    for held in [&[][..], &[0, 255, 128], &[7; 16]] {
        assert_eq!(read(&prog, "Bytes", &Cell::Bytes(held.to_vec())), Ok(bytes(held)));
    }
    for (cell, said) in [
        (text("00ff"), "a string"),
        (Cell::Integer(1), "a bigint"),
        (Cell::Strange("a JSON value".into()), "a JSON value"),
    ] {
        assert_eq!(read(&prog, "Bytes", &cell), Err(format!("x is {said}, where Bytes is asked for")));
    }
    assert_eq!(read(&prog, "Int", &Cell::Bytes(vec![1])), Err("x is bytes, where Int is asked for".into()));
}

#[test]
fn an_option_of_each_kind_of_data_is_null_or_what_it_holds() {
    let prog = kinds();
    for (kind, cell, value) in [
        ("Time", Cell::Time(AT), Value::Time(AT)),
        ("Duration", Cell::Integer(5), Value::Duration(5)),
        ("Date", text("2026-12-25"), day("2026-12-25")),
        ("TimeOfDay", Cell::time_of_day("09:30:00"), clock("09:30")),
        ("Zone", text("Europe/Rome"), zone("Europe/Rome")),
        ("Bytes", Cell::Bytes(vec![1, 2]), bytes(&[1, 2])),
    ] {
        let option = kind_of(&prog, &format!("o{}", low(kind)));
        let read_option = |cell: &Cell| cell_value(&prog, Said::new(&option), cell, &|| "x".into(), Cells::default());
        assert_eq!(read_option(&Cell::Null), Ok(Value::None));
        assert_eq!(read_option(&cell), Ok(Value::Some(value.into())));
        // A day that is none is not one that is missing.
        assert!(read_option(&Cell::no_day("0000-00-00")).is_err());
        assert_eq!(read(&prog, kind, &Cell::Null), Err("x is NULL, and is not an Option".into()));
    }
}

#[test]
fn an_answer_is_read_as_each_kind_of_data() {
    let prog = kinds();
    for (kind, json, want) in [
        ("Time", "1798024320000", Value::Time(AT)),
        ("Time", "1.79802432e12", Value::Time(AT)),
        ("Time", "\"1798024320000\"", Value::Time(AT)),
        ("Time", "\"2026-12-23T12:12:00+01:00\"", Value::Time(AT)),
        ("Duration", "-1500", Value::Duration(-1500)),
        ("Duration", "\"9223372036854775807\"", Value::Duration(i64::MAX)),
        ("Date", "\"2026-12-25\"", day("2026-12-25")),
        ("TimeOfDay", "\"09:30\"", clock("09:30")),
        ("Zone", "\"Europe/Rome\"", zone("Europe/Rome")),
        ("Bytes", "\"AP+A\"", bytes(&[0, 255, 128])),
        ("Bytes", "\"AP8=\"", bytes(&[0, 255])),
        ("Bytes", "\"\"", bytes(&[])),
    ] {
        assert_eq!(answer(&prog, kind, json), Ok(want), "{json} in {kind}");
    }
    for (kind, json, said) in [
        ("Time", "\"2026-12-23T11:12:00\"", "\"2026-12-23T11:12:00\", which is no instant with its zone"),
        ("Time", "0.5", "the number 0.5, which is not a whole one"),
        ("Duration", "\"1h\"", "a string"),
        ("Date", "1798024320000", "a number"),
        ("TimeOfDay", "34200000", "a number"),
        ("TimeOfDay", "\"half past nine\"", "\"half past nine\", which is no time of day"),
        ("Zone", "\"CEST\"", "\"CEST\", which is no time zone"),
        ("Date", "\"2026-12-23T11:12:00Z\"", "\"2026-12-23T11:12:00Z\", which is no day"),
        // A text cut short, one without its padding, one with bits past its last byte, and that of addresses.
        ("Bytes", "\"A\"", "a text that is not base64"),
        ("Bytes", "\"AP8\"", "a text that is not base64"),
        ("Bytes", "\"AP9=\"", "a text that is not base64"),
        ("Bytes", "\"AP-A\"", "a text that is not base64"),
        ("Bytes", "7", "a number"),
    ] {
        assert_eq!(answer(&prog, kind, json), Err(format!("x is {said}, where {kind} is asked for")), "{json}");
    }
}

#[test]
fn a_service_gives_back_each_kind_of_data_it_was_sent() {
    let prog = program(
        "record Visit {\n  at: Time\n  took: Option[Duration]\n  day: Date\n  photo: Bytes\n}\nrecord Held {\n  visits: List[Visit]\n}\n",
    );
    let json = r#"[{"at":1798024320000,"took":90000,"day":"2026-12-25","photo":"AP8="},{"at":-1,"took":null,"day":"0001-01-01","photo":""}]"#;
    let read = answer_value(&prog, &kind_of(&prog, "visits"), json, "x").expect("two visits");
    let fields = |at: i64, took: Option<i64>, on: &str, photo: &[u8]| {
        let took = took.map_or(Value::None, |ms| Value::Some(Value::Duration(ms).into()));
        [("at", Value::Time(at)), ("took", took), ("day", day(on)), ("photo", bytes(photo))]
    };
    let want = [fields(AT, Some(90_000), "2026-12-25", &[0, 255]), fields(-1, None, "0001-01-01", &[])];
    for (visit, want) in read.items().iter().zip(want) {
        for (name, value) in want {
            assert_eq!(visit.field(name), Some(&value), "{name}");
        }
    }
    let sent = json_of(&read, &mut |_| Json::Null).line();
    assert_eq!(answer_value(&prog, &kind_of(&prog, "visits"), &sent, "x"), Ok(read), "{sent} comes back as it went");
    let wrong = r#"[{"at":0,"took":null,"day":"2026-13-01","photo":""}]"#;
    assert_eq!(
        answer_value(&prog, &kind_of(&prog, "visits"), wrong, "x"),
        Err("day of item 1 of x is \"2026-13-01\", which is no day, where Date is asked for".into())
    );
}

#[test]
fn a_tag_that_holds_values_is_an_object_of_its_name() {
    let prog = program(
        "enum Shape { Circle(Float), Rect(Int, Int), Of(List[Shape]), Named(Option[Text]), Dot }
enum Seat { Row(Int, Int), Standing }
record Held {
  shape: Shape
  by: Map[Seat, Int]
}
",
    );
    let shape = kind_of(&prog, "shape");
    let read = |json: &str| answer_value(&prog, &shape, json, "x");
    for (json, shown) in [
        (r#"{"Circle":1.5}"#, "Circle(1.5)"),
        (r#"{"Rect":[3,4]}"#, "Rect(3, 4)"),
        (r#""Dot""#, "Dot"),
        (r#"{"Named":null}"#, "Named(none)"),
        (r#"{"Named":"a"}"#, "Named(some(a))"),
        // One value is what is there, so one that is a list is that list.
        (r#"{"Of":["Dot",{"Of":[]},{"Rect":[1,2]}]}"#, "Of([Dot, Of([]), Rect(1, 2)])"),
    ] {
        let value = read(json).unwrap_or_else(|why| panic!("{json}: {why}"));
        assert_eq!(value.show(), shown, "{json}");
        assert_eq!(json_of(&value, &mut |_| Json::Null).line(), json, "it goes as it came");
    }
    for (json, said) in [
        (
            r#""Circle""#,
            "x is \"Circle\", which holds one value, and is written {\"Circle\": ...}, where Shape is asked for",
        ),
        (r#"{"Rect":[3]}"#, "x is Rect, which holds 2 values, and is written {\"Rect\": [..., ...]}"),
        (r#"{"Rect":3}"#, "x is Rect, which holds 2 values, and is written {\"Rect\": [..., ...]}"),
        (r#"{"Rect":[3,"a"]}"#, "item 2 of Rect of x is a string, where Int is asked for"),
        (r#"{"Circle":[1]}"#, "Circle of x is a list, which no field of a row holds"),
        (r#"{"Dot":null}"#, "x is Dot, which holds nothing, and is written \"Dot\""),
        (r#"{"Disc":1}"#, "x is Disc, which is not a tag of Shape"),
        (r#"{"Circle":1,"Dot":null}"#, "x is not an object of one tag alone, which Shape is read from"),
        ("{}", "x is not an object of one tag alone, which Shape is read from"),
    ] {
        assert_eq!(read(json), Err(said.to_string()), "{json}");
    }
    // A key of a map is a text, which is the JSON of what the key is.
    let by = kind_of(&prog, "by");
    let json = r#"{"{\"Row\":[1,2]}":3,"Standing":4}"#;
    let map = answer_value(&prog, &by, json, "x").expect("a map");
    assert_eq!(map.show(), "[Row(1, 2): 3, Standing: 4]");
    assert_eq!(answer_value(&prog, &by, &json_of(&map, &mut |_| Json::Null).line(), "x"), Ok(map));
}

#[test]
fn each_database_is_given_a_kind_of_data_as_it_keeps_it() {
    use rusqlite::types::Value as Sql;
    let noel = day("2026-12-25");
    for (value, sqlite_is, mysql_is, postgres_is) in [
        (Value::Time(AT), Sql::Integer(AT), mysql::Param::Int(AT), "1798024320000"),
        (Value::Duration(-1500), Sql::Integer(-1500), mysql::Param::Int(-1500), "-1500"),
        (
            noel.clone(),
            Sql::Text("2026-12-25".into()),
            mysql::Param::Date(Date::parse("2026-12-25").expect("a day")),
            "2026-12-25",
        ),
        (
            clock("09:30"),
            Sql::Text("09:30".into()),
            mysql::Param::TimeOfDay(TimeOfDay::parse("09:30").expect("a time of day")),
            "09:30",
        ),
        (zone("utc"), Sql::Text("UTC".into()), mysql::Param::Text("UTC".into()), "UTC"),
        (bytes(&[0, 255]), Sql::Blob(vec![0, 255]), mysql::Param::Bytes(vec![0, 255]), "\\x00ff"),
        (bytes(&[]), Sql::Blob(vec![]), mysql::Param::Bytes(vec![]), "\\x"),
    ] {
        for given in [value.clone(), Value::Some(value.into())] {
            assert_eq!(sqlite::param(&given), Ok(sqlite_is.clone()));
            assert_eq!(mysql::param(&given), Ok(mysql_is.clone()));
            assert_eq!(postgres::param(&given), Ok(Some(postgres_is.into())));
        }
    }
    let zoned = Value::Zoned(Zoned { at: AT, zone: Zone::UTC });
    let pair = Value::Tuple([Value::Int(1), noel].into());
    for (value, kind) in [
        (zoned, "zoned"),
        (pair, "tuple"),
        (Value::Map(skelpy_core::value::key::map_of(Vec::new())), "map"),
        (Value::Set(skelpy_core::value::key::set_of(Vec::new())), "set"),
    ] {
        let wrong = format!("a {kind} is not a parameter of a query");
        assert_eq!(sqlite::param(&value), Err(wrong.clone()));
        assert_eq!(mysql::param(&value), Err(wrong.clone()));
        assert_eq!(postgres::param(&value), Err(wrong));
    }
}

#[test]
fn the_stand_in_keeps_each_kind_of_data_as_a_database_does() {
    let prog = kinds();
    let mut db = memory::Database::new();
    let held = [
        Value::Time(AT),
        Value::Duration(90_000),
        day("2026-12-25"),
        clock("09:30"),
        zone("Europe/Rome"),
        bytes(&[0, 255]),
    ];
    let insert = "insert into t (time, duration, date, timeofday, zone, bytes) values ($1, $2, $3, $4, $5, $6)";
    memory::run_query(&mut db, insert, &held, true).expect("it writes");
    let row = |db: &mut memory::Database, column: &str, value: &Value| {
        let sql = format!("select time, duration, date, timeofday, zone, bytes from t where {column} = $1");
        memory::run_query(db, &sql, std::slice::from_ref(value), false)
            .expect("it reads")
            .items()
            .iter()
            .next()
            .cloned()
    };
    for (kind, value) in DATA.iter().zip(&held) {
        let column = low(kind);
        let Some(found) = row(&mut db, &column, value) else { panic!("{kind} is found by its value") };
        let cell = Cell::Value(found.field(&column).expect("a column").clone());
        assert_eq!(read(&prog, kind, &cell), Ok(value.clone()));
        let some = Value::Some(value.clone().into());
        assert_eq!(row(&mut db, &column, &some), Some(found), "and by it in an Option");
    }
    // A time is kept as its milliseconds, as a column of a database keeps it: a number finds it, and reads from it.
    let found = row(&mut db, "time", &Value::Int(AT)).expect("a row");
    let cell = Cell::Value(found.field("time").expect("a column").clone());
    assert_eq!(read(&prog, "Int", &cell), Ok(Value::Int(AT)));
    assert_eq!(read(&prog, "Date", &cell), Err("x is a int, where Date is asked for".into()));
    assert_eq!(row(&mut db, "date", &day("2026-12-26")), None);
}

#[test]
fn check_takes_the_columns_a_kind_of_data_is_read_from() {
    let right: &[(&str, &[&str], Dialect)] = &[
        ("Time", &["timestamp with time zone", "bigint"], POSTGRES),
        ("Time", &["timestamp with time zone", "bigint"], MYSQL),
        ("Time", &["bigint", "timestamp", "text"], SQLITE),
        ("Duration", &["smallint", "integer", "bigint"], POSTGRES),
        ("Duration", &["bigint"], MYSQL),
        ("Option[Duration]", &["bigint"], SQLITE),
        ("Date", &["date"], POSTGRES),
        ("Option[Date]", &["date"], MYSQL),
        ("Date", &["date", "text"], SQLITE),
        ("TimeOfDay", &["time without time zone"], POSTGRES),
        ("TimeOfDay", &["time"], MYSQL),
        ("Option[TimeOfDay]", &["time", "text"], SQLITE),
        ("Zone", &["text"], POSTGRES),
        ("Zone", &["text"], MYSQL),
        ("Option[Zone]", &["text"], SQLITE),
        ("Bytes", &["bytea"], POSTGRES),
        ("Bytes", &["bytea"], MYSQL),
        ("Option[Bytes]", &["bytea"], SQLITE),
    ];
    for (kind, types, database) in right {
        for type_ in *types {
            assert_eq!(checked(kind, type_, *database), Vec::<String>::new(), "{kind} from {type_}");
        }
    }
    for (kind, type_, database, said) in [
        ("Time", "integer", POSTGRES, "a Time is read from a timestamptz or from milliseconds, and c is integer"),
        ("Time", "date", MYSQL, "a Time is read from a TIMESTAMP or from milliseconds, and c is date"),
        ("Time", "numeric", POSTGRES, "a numeric may hold a fraction; read it as a whole number, cast(c as bigint)"),
        ("Time", "date", SQLITE, "a Time is read from milliseconds or from its text with its zone, and c is date"),
        (
            "Duration",
            "interval",
            POSTGRES,
            "c is an interval; read it as cast(extract(epoch from c) * 1000 as bigint), its milliseconds, or keep them",
        ),
        (
            "Duration",
            "time",
            MYSQL,
            "c is a TIME; read it as timestampdiff(microsecond, time '00:00', c) div 1000, its milliseconds, or keep them",
        ),
        ("Duration", "numeric", MYSQL, "a numeric may hold a fraction; read it as a whole number, cast(c as signed)"),
        ("Duration", "text", SQLITE, "a Duration is read from a whole number of milliseconds, and c is text"),
        (
            "Date",
            "timestamp with time zone",
            POSTGRES,
            "c is a time, and a Date is a day; read it as cast(c as date), its day in UTC",
        ),
        ("Date", "text", MYSQL, "a Date is read from a date, and c is text"),
        ("Date", "bigint", SQLITE, "a Date is read from its text, 2026-12-25, and c is bigint"),
        (
            "TimeOfDay",
            "timestamp with time zone",
            POSTGRES,
            "a TimeOfDay is read from a time, and c is timestamp with time zone",
        ),
        ("TimeOfDay", "text", MYSQL, "a TimeOfDay is read from a time, and c is text"),
        ("TimeOfDay", "bigint", SQLITE, "a TimeOfDay is read from its text, 09:30, and c is bigint"),
        ("Zone", "integer", POSTGRES, "a Zone is read from its name, a text, and c is integer"),
        ("Bytes", "text", POSTGRES, "Bytes are read from a bytea, and c is text"),
        ("Bytes", "bit", MYSQL, "Bytes are read from a BLOB or a VARBINARY, and c is bit"),
        ("Bytes", "text", SQLITE, "Bytes are read from a BLOB, and c is text"),
        ("Text", "date", POSTGRES, "a Text is read from text, and c is date; read it as cast(c as text)"),
    ] {
        assert_eq!(checked(kind, type_, database), [said], "{kind} from {type_}");
    }
}

#[test]
fn check_holds_each_kind_of_data_to_what_the_statement_asks_for() {
    let prog = program(
        "secret shop = postgres(env(\"SHOP\"))\neffect put(shop: secret, t: Time, d: Duration, on: Date, b: Bytes, o: Option[Date], id: Int) {\n  allow anyone\n  after 0.ms shop.exec(\"insert into t values ($1, $2, $3, $4, $5)\", t, d, on, b, o) key id else no(id)\n}\neffect no(id: Int) {\n  allow caller == clock\n}\n",
    );
    let said = |types: [&str; 5]| {
        let params = types.iter().map(ToString::to_string).collect();
        problems_of(&prog, &statements_of(&prog)[0], &Description { params, ..Description::default() })
    };
    assert_eq!(said(["bigint", "integer", "date", "bytea", "date"]), Vec::<String>::new());
    // `to_timestamp($1 / 1000.0)`, which a mistake says to write, asks for a numeric.
    assert_eq!(said(["numeric", "numeric", "text", "bytea", "character varying"]), Vec::<String>::new());
    assert_eq!(
        said(["timestamp with time zone", "interval", "timestamp with time zone", "text", "bigint"]),
        [
            "$1: a Time is given as milliseconds; write to_timestamp($1 / 1000.0)",
            "$2: a Duration is given as milliseconds; write make_interval(secs => $2 / 1000.0)",
            "$3: a Date is given where timestamp with time zone is asked for; write cast($3 as date)",
            "$4: Bytes are given where text is asked for",
            "$5: a Date is given where bigint is asked for",
        ]
    );
    assert_eq!(
        said(["text", "text", "date", "uuid", "date"]),
        [
            "$1: a Time is given as milliseconds, where text is asked for",
            "$2: a Duration is given as milliseconds, where text is asked for",
            "$4: Bytes are given where uuid is asked for",
        ]
    );
}

// The database of a statement and of a test, and how its columns read.
struct Reached {
    prog: Program,
    link: Link,
    table: String,
    writes: usize,
}

impl Reached {
    fn new(link: Link, name: &str) -> Reached {
        Reached { prog: kinds(), link, table: format!("data_{name}_{}", std::process::id()), writes: 0 }
    }

    // A statement that writes, `T` in it the table of the test.
    fn write(&mut self, sql: &str, values: &[Value]) -> Result<Written, Fault> {
        self.writes += 1;
        let key = format!("{}-{}", self.table, self.writes);
        self.link.exec(&sql.replace('T', &self.table), values, &key, "h")
    }

    // What the first row has of an expression, read as a kind.
    fn read(&mut self, kind: &str, column: &str, condition: &str, values: &[Value]) -> Result<Value, String> {
        let sql = format!("select {column} as x from {} where {condition}", self.table);
        let rows = self.link.read(&sql, values, 10).map_err(|fault| fault.why)?;
        let [(_, cell)] = rows.first().ok_or("no row")?.as_slice() else { panic!("one column: {rows:?}") };
        let field = kind
            .strip_prefix("Option[")
            .map_or(format!("{}_", low(kind)), |kind| format!("o{}", low(kind.trim_end_matches(']'))));
        cell_value(&self.prog, Said::new(&kind_of(&self.prog, &field)), cell, &|| "x".into(), self.link.cells())
    }

    // The type `check --db` says of a column.
    fn type_of(&mut self, column: &str) -> String {
        let sql = format!("select {column} as x from {}", self.table);
        self.link.describe(&sql, false).expect("it is analyzed").columns[0].type_.clone()
    }
}

// Each value written to the column that keeps its kind, found by its value, and read back the same; and NULL.
fn there_and_back(db: &mut Reached) {
    for (kind, column, given) in [
        ("Time", "ms", [Value::Time(AT), Value::Time(-1), Value::Time(i64::MAX)]),
        ("Duration", "ms", [Value::Duration(0), Value::Duration(-1500), Value::Duration(i64::MIN)]),
        ("Date", "born", [day("2026-12-25"), day("1000-01-01"), day("9999-12-31")]),
        ("TimeOfDay", "opens", [clock("00:00"), clock("09:30:15"), clock("23:59:59.999")]),
        ("Zone", "place", [zone("UTC"), zone("Europe/Rome"), zone("-03:30")]),
        ("Bytes", "raw", [bytes(&[]), bytes(&[0, 255, 39, 92]), bytes(b"tea")]),
    ] {
        for value in given {
            let one = std::slice::from_ref(&value);
            assert_eq!(db.write(&format!("insert into T ({column}) values ($1)"), one), Ok(Written::Done));
            assert_eq!(db.read(kind, column, &format!("{column} = $1"), one), Ok(value.clone()), "{kind}");
            let some = Value::Some(value.into());
            let option =
                db.read(&format!("Option[{kind}]"), column, &format!("{column} = $1"), std::slice::from_ref(&some));
            assert_eq!(option, Ok(some));
            assert_eq!(db.write(&format!("update T set {column} = $1"), &[Value::None]), Ok(Written::Done));
            assert_eq!(db.read(&format!("Option[{kind}]"), column, "1 = 1", &[]), Ok(Value::None));
            assert_eq!(db.write("delete from T", &[]), Ok(Written::Done));
        }
    }
}

#[test]
fn sqlite_keeps_each_kind_of_data() {
    let mut db = Reached::new(Link::Sqlite(sqlite::Sqlite::for_test("select 1").expect("a file")), "sqlite");
    let columns = "ms integer, born date, opens time, place text, raw blob, note text, id varbinary(16), stamp timestamp, made datetime";
    assert_eq!(db.write(&format!("create table T ({columns})"), &[]), Ok(Written::Done));
    there_and_back(&mut db);
    for (column, type_) in [
        ("ms", "bigint"),
        ("born", "date"),
        ("opens", "time"),
        ("raw", "bytea"),
        ("note", "text"),
        ("id", "bytea"),
        ("stamp", "timestamp"),
        ("made", "timestamp"),
    ] {
        assert_eq!(db.type_of(column), type_, "{column}");
    }
    // A column of the name of a time keeps milliseconds or a text, and each is read as what it is.
    let given = [Value::Time(AT), Value::text("2026-12-23T12:12:00+01:00"), day("2026-12-25")];
    assert_eq!(db.write("insert into T (stamp, made, note) values ($1, $2, $3)", &given), Ok(Written::Done));
    assert_eq!(db.read("Time", "stamp", "1 = 1", &[]), Ok(Value::Time(AT)));
    assert_eq!(db.read("Time", "made", "1 = 1", &[]), Ok(Value::Time(AT)));
    assert_eq!(db.read("Date", "note", "note > $1", &[day("2026-12-24")]), Ok(given[2].clone()));
    assert_eq!(db.read("Date", "note", "note > $1", &given[2..]), Err("no row".into()));
    let no_zone = "x is \"2026-12-23 11:12:00\", which is no instant with its zone, where Time is asked for";
    assert_eq!(db.read("Time", "datetime(stamp / 1000, 'unixepoch')", "1 = 1", &[]), Err(no_zone.into()));
    // A number a column named for a day would keep as a float is refused, as in any column of numbers.
    let wide = number("u64", "9223372036854775809");
    let refused = db.write("insert into T (born) values ($1)", &[wide]);
    assert!(matches!(&refused, Err(Fault { why, again: Again::Fails }) if why.contains("as a float")), "{refused:?}");
    // A text that is not UTF-8 is read as the bytes it is, and never as another text.
    let strange = db.link.read("select cast(x'63616666e9' as text) as x", &[], 1).expect("it reads");
    assert!(matches!(&strange[0][0].1, Cell::Bytes(held) if held == b"caff\xe9"), "{strange:?}");
}

#[test]
fn postgres_keeps_each_kind_of_data() {
    let Some(url) = std::env::var("SKELPY_TEST_POSTGRES").ok().filter(|url| !url.is_empty()) else { return };
    let mut db = Reached::new(Link::Postgres(postgres::Postgres::new(&url).expect("the address reads")), "postgres");
    let columns = "ms bigint, born date, opens time, place text, raw bytea, at timestamptz, took interval, note jsonb";
    assert_eq!(db.write(&format!("create table T ({columns})"), &[]), Ok(Written::Done));
    there_and_back(&mut db);
    // The forms a mistake of `check --db` says to write, there and back.
    let given = [Value::Time(AT + 7), Value::Duration(-90_061_001), day("0001-01-01")];
    let insert =
        "insert into T (at, took, born) values (to_timestamp($1 / 1000.0), make_interval(secs => $2 / 1000.0), $3)";
    assert_eq!(db.write(insert, &given), Ok(Written::Done));
    assert_eq!(db.read("Time", "at", "at > cast($1 as date)", &[day("2026-12-23")]), Ok(given[0].clone()));
    assert_eq!(db.read("Date", "cast(at as date)", "1 = 1", &[]), Ok(day("2026-12-23")));
    let took = "cast(extract(epoch from took) * 1000 as bigint)";
    assert_eq!(db.read("Duration", took, "1 = 1", &[]), Ok(given[1].clone()));
    assert_eq!(db.read("Date", "born", "1 = 1", &[]), Ok(given[2].clone()));
    assert_eq!(db.write("update T set at = '0044-03-15 12:00:00+00 BC', note = '{\"a\": 1}'", &[]), Ok(Written::Done));
    assert_eq!(db.read("Time", "at", "1 = 1", &[]), Ok(Value::Time(-63_517_780_800_000)));
    for (kind, column, said) in [
        ("Bytes", "note", "a JSON value"),
        ("Duration", "took", "a string"),
        ("Bytes", "cast('a' as text)", "a string"),
    ] {
        assert_eq!(db.read(kind, column, "1 = 1", &[]), Err(format!("x is {said}, where {kind} is asked for")));
    }
    for strange in ["infinity", "-infinity", "0044-03-15 BC", "10000-01-01"] {
        assert_eq!(db.write(&format!("update T set born = '{strange}'"), &[]), Ok(Written::Done));
        for (kind, asked) in [("Date", "Date"), ("Option[Date]", "Date"), ("Time", "Time")] {
            let wrong =
                format!("x is the day {strange}, which is no day of the years 1 to 9999, where {asked} is asked for");
            assert_eq!(db.read(kind, "born", "1 = 1", &[]), Err(wrong));
        }
    }
    let there = "cast(timestamptz '2026-12-23 12:00+00' at time zone 'Asia/Kolkata' as time)";
    assert_eq!(db.read("TimeOfDay", there, "1 = 1", &[]), Ok(clock("17:30")));
    let past = "x is the time 24:00:00, which is no time of day, where TimeOfDay is asked for";
    assert_eq!(db.read("TimeOfDay", "time '24:00'", "1 = 1", &[]), Err(past.into()));
    let bare = "x is the time 2026-12-23 11:12:00, which has no zone and is no instant, where Time is asked for";
    assert_eq!(db.read("Time", "timestamp '2026-12-23 11:12:00'", "1 = 1", &[]), Err(bare.into()));
    let endless = "x is the time infinity, which is no instant, where Time is asked for";
    assert_eq!(db.read("Time", "cast('infinity' as timestamptz)", "1 = 1", &[]), Err(endless.into()));
    for (column, type_) in [
        ("ms", "bigint"),
        ("born", "date"),
        ("opens", "time without time zone"),
        ("raw", "bytea"),
        ("at", "timestamp with time zone"),
        ("took", "interval"),
    ] {
        assert_eq!(db.type_of(column), type_, "{column}");
    }
    assert_eq!(db.write("drop table T", &[]), Ok(Written::Done));
    // Bytes come in hex whatever the server is set to.
    let form = db.link.read("select current_setting('bytea_output') as x", &[], 1).expect("it reads");
    assert!(matches!(&form[0][0].1, Cell::Text(form) if form == "hex"), "{form:?}");
}

#[test]
fn mysql_keeps_each_kind_of_data() {
    let Some(url) = std::env::var("SKELPY_TEST_MYSQL").ok().filter(|url| !url.is_empty()) else { return };
    let mut db = Reached::new(Link::Mysql(mysql::Mysql::new(&url).expect("the address reads")), "mysql");
    let columns = "ms bigint, born date, opens time(3), place varchar(40), raw varbinary(255), at timestamp(3) null, made datetime(3), took time(6), note varchar(20) collate utf8mb4_bin, held blob, flags bit(9), y year";
    assert_eq!(db.write(&format!("create table T ({columns})"), &[]), Ok(Written::Done));
    there_and_back(&mut db);
    let given = [Value::Time(AT + 7), day("2026-12-25"), bytes(&[7; 300])];
    let insert =
        "insert into T (at, note, held, took, y) values (from_unixtime($1 / 1000), $2, $3, '-101:02:03.004567', 2026)";
    assert_eq!(db.write(insert, &given), Ok(Written::Done));
    assert_eq!(db.read("Time", "at", "at > $1", &[day("2026-12-23")]), Ok(given[0].clone()));
    assert_eq!(db.read("Date", "cast(at as date)", "1 = 1", &[]), Ok(day("2026-12-23")));
    // A day in a column of texts is its text.
    assert_eq!(db.read("Bytes", "cast(note as binary)", "note = $1", &given[1..2]), Ok(bytes(b"2026-12-25")));
    assert_eq!(db.read("Bytes", "held", "held = $1", &given[2..]), Ok(given[2].clone()));
    let took = "timestampdiff(microsecond, time '00:00', took) div 1000";
    assert_eq!(db.read("Duration", took, "1 = 1", &[]), Ok(Value::Duration(-363_723_004)));
    // A TIME of MySQL is a length of time too, and one of those is no time of day.
    let long = "x is the time -101:02:03.004567, which is no time of day, where TimeOfDay is asked for";
    assert_eq!(db.read("TimeOfDay", "took", "1 = 1", &[]), Err(long.into()));
    assert_eq!(db.read("TimeOfDay", "cast('00:00:00' as time)", "1 = 1", &[]), Ok(clock("00:00")));
    assert_eq!(
        db.read("Bytes", "cast('09:30:00' as time)", "1 = 1", &[]),
        Err("x is a time of day, where Bytes is asked for".into())
    );
    assert_eq!(db.read("Int", "y", "1 = 1", &[]), Ok(Value::Int(2026)));
    // Days and times MySQL keeps when it is not strict, and the calendar does not have.
    for strange in ["0000-00-00", "2026-00-00", "2026-02-00", "0000-01-01"] {
        assert_eq!(db.write("set sql_mode = ''", &[]), Ok(Written::Done));
        let sql = format!("update T set born = '{strange}', made = '{strange} 10:00:00'");
        assert_eq!(db.write(&sql, &[]), Ok(Written::Done));
        let wrong = format!("x is the day {strange}, which is no day of the years 1 to 9999, where Date is asked for");
        assert_eq!(db.read("Date", "born", "1 = 1", &[]), Err(wrong.clone()));
        assert_eq!(db.read("Option[Date]", "born", "1 = 1", &[]), Err(wrong));
        let wrong =
            format!("x is the time {strange} 10:00:00, which has no zone and is no instant, where Time is asked for");
        assert_eq!(db.read("Time", "made", "1 = 1", &[]), Err(wrong));
    }
    // MySQL sends none of the parts of a time that is all zeros, which is not the start of 1970.
    assert_eq!(db.write("update T set at = '0000-00-00 00:00:00'", &[]), Ok(Written::Done));
    let zero = "x is the time 0000-00-00 00:00:00, which is no instant, where Time is asked for";
    assert_eq!(db.read("Time", "at", "1 = 1", &[]), Err(zero.into()));
    for (column, type_) in [
        ("ms", "bigint"),
        ("born", "date"),
        ("raw", "bytea"),
        ("held", "bytea"),
        // A text compared by its bytes is a text.
        ("note", "text"),
        ("at", "timestamp with time zone"),
        ("made", "timestamp without time zone"),
        ("opens", "time"),
        ("took", "time"),
        ("flags", "bit"),
        ("y", "smallint"),
        (took, "bigint"),
    ] {
        assert_eq!(db.type_of(column), type_, "{column}");
    }
    assert_eq!(db.write("drop table T", &[]), Ok(Written::Done));
}

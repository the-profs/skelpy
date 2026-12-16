//! The client of MySQL against a real one, when `SKELPY_TEST_MYSQL` names one, as CI starts one: rows of every column
//! kind as the program reads them, a write once by its key with its conflict, and what the server says of a statement
//! it refuses.

use skelpy_core::value::Value;
use skelpy_core::value::json::Json;
use skelpy_runtime::outside::Written;
use skelpy_runtime::outside::mysql::Mysql;
use skelpy_runtime::outside::rows::Cell;

#[test]
fn rows_of_every_kind_come_back_and_a_write_runs_once_by_its_key() {
    let Some(url) = std::env::var("SKELPY_TEST_MYSQL").ok().filter(|url| !url.is_empty()) else { return };
    let suffix = std::process::id();
    let mut db = Mysql::new(&url).expect("the address reads");
    let create = format!(
        "create table items_{suffix} (id binary(16) primary key, name varchar(10) not null, price_cents bigint not null, small int, fresh boolean, added timestamp(3), note text, worth decimal(10, 2), size enum('Small', 'Large'))"
    );
    assert_eq!(db.exec(&create, &[], &format!("rust-{suffix}-table"), "h"), Ok(Written::Done));
    let insert = format!(
        "insert into items_{suffix} values ($1, $2, $3, $4, $5, '2026-12-06 11:00:00.250', null, 12.5, 'Large')"
    );
    let id = Value::Id([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    let args = [id.clone(), Value::text("tea"), Value::Int(i64::MAX), Value::Int(7), Value::Bool(true)];
    assert_eq!(db.exec(&insert, &args, &format!("rust-{suffix}-tea"), "a"), Ok(Written::Done));
    // The same key again is done, and not run again; with other values it is a conflict.
    assert_eq!(db.exec(&insert, &args, &format!("rust-{suffix}-tea"), "a"), Ok(Written::Done));
    assert_eq!(db.exec(&insert, &args, &format!("rust-{suffix}-tea"), "b"), Ok(Written::Conflict));
    let rows = db.read(&format!("select * from items_{suffix} where id = $1"), &[id], 1000).expect("it reads");
    assert_eq!(rows.len(), 1);
    let cell = |name: &str| rows[0].iter().find(|(held, _)| held == name).map(|(_, cell)| format!("{cell:?}"));
    assert_eq!(cell("id"), Some(format!("{:?}", Cell::Bytes(vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]))));
    assert_eq!(cell("name"), Some(format!("{:?}", Cell::Text("tea".into()))));
    assert_eq!(cell("price_cents"), Some(format!("{:?}", Cell::Integer(i64::MAX))));
    assert_eq!(cell("small"), Some(format!("{:?}", Cell::Number(Json::Int(7)))));
    assert_eq!(cell("fresh"), Some(format!("{:?}", Cell::Number(Json::Int(1)))));
    assert_eq!(cell("added"), Some(format!("{:?}", Cell::Time(1_796_554_800_250))));
    assert_eq!(cell("note"), Some(format!("{:?}", Cell::Null)));
    assert_eq!(cell("worth"), Some(format!("{:?}", Cell::Text("12.50".into()))));
    assert_eq!(cell("size"), Some(format!("{:?}", Cell::Text("Large".into()))));
    // A name too long for its column is refused by the database, for good, and leaves no key.
    let long =
        [Value::Id([2; 16]), Value::text("a name far too long"), Value::Int(1), Value::Int(1), Value::Bool(false)];
    let refused = db.exec(&insert, &long, &format!("rust-{suffix}-long"), "c");
    assert!(matches!(&refused, Err((message, false)) if message.ends_with("(1406)")), "{refused:?}");
    assert_eq!(db.exec(&insert, &long, &format!("rust-{suffix}-long"), "c").map_err(|(_, retry)| retry), Err(false));
    // More rows than a query gives: one more than the limit comes back, so the query is known to give too many.
    let more = db.read(
        "with recursive n (i) as (select 1 union all select i + 1 from n where i < 999) select a.i from n as a cross join n as b",
        &[],
        1000,
    );
    assert_eq!(more.map(|rows| rows.len()), Ok(1001));
    let check = db.describe(&format!("select id, nope from items_{suffix}"), false);
    assert!(matches!(&check, Err(message) if message.starts_with("Unknown column 'nope'")), "{check:?}");
    assert_eq!(
        db.exec(&format!("drop table items_{suffix}"), &[], &format!("rust-{suffix}-drop"), "h"),
        Ok(Written::Done)
    );
}

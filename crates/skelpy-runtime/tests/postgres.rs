//! The client of PostgreSQL against a real one, when `SKELPY_TEST_POSTGRES` names one, as CI starts one beside the
//! Linux tests: rows of every column kind as the program reads them, a write once by its key with its conflict, and
//! what the server says of a statement it refuses.

use skelpy_core::value::Value;
use skelpy_core::value::json::Json;
use skelpy_runtime::outside::Written;
use skelpy_runtime::outside::postgres::{Failure, Postgres};
use skelpy_runtime::outside::rows::Cell;

fn url() -> Option<String> {
    std::env::var("SKELPY_TEST_POSTGRES").ok().filter(|url| !url.is_empty())
}

#[test]
fn rows_of_every_kind_come_back_and_a_write_runs_once_by_its_key() {
    let Some(url) = url() else { return };
    let schema = format!("skelpy_rust_{}", std::process::id());
    let mut db = Postgres::new(&url).expect("the address reads");
    let create = format!(
        "create table {schema}.items (id uuid primary key, name text not null, price_cents bigint not null, small int, ok boolean, added timestamptz, note text, worth numeric, raw bytea)"
    );
    for (key, sql) in [("schema", format!("create schema {schema}")), ("table", create)] {
        assert_eq!(db.exec(&sql, &[], &format!("{schema}-{key}"), "h"), Ok(Written::Done));
    }
    let insert = format!(
        "insert into {schema}.items values ($1, $2, $3, $4, $5, '2026-12-06T11:00:00Z', null, 12.5, '\\x0102')"
    );
    let id = Value::Id([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    let args = [id.clone(), Value::text("tea"), Value::Int(i64::MAX), Value::Int(7), Value::Bool(true)];
    assert_eq!(db.exec(&insert, &args, &format!("{schema}-tea"), "a"), Ok(Written::Done));
    // The same key again is done, and not run again; with other values it is a conflict.
    assert_eq!(db.exec(&insert, &args, &format!("{schema}-tea"), "a"), Ok(Written::Done));
    assert_eq!(db.exec(&insert, &args, &format!("{schema}-tea"), "b"), Ok(Written::Conflict));
    let rows = db.read(&format!("select * from {schema}.items where id = $1"), &[id], 1000).expect("it reads");
    assert_eq!(rows.len(), 1);
    let cell = |name: &str| rows[0].iter().find(|(held, _)| held == name).map(|(_, cell)| format!("{cell:?}"));
    assert_eq!(cell("name"), Some(format!("{:?}", Cell::Text("tea".into()))));
    assert_eq!(cell("price_cents"), Some(format!("{:?}", Cell::Integer(i64::MAX))));
    assert_eq!(cell("small"), Some(format!("{:?}", Cell::Number(Json::Int(7)))));
    assert_eq!(cell("ok"), Some(format!("{:?}", Cell::Bool(true))));
    assert_eq!(cell("added"), Some(format!("{:?}", Cell::Time(1_796_554_800_000))));
    assert_eq!(cell("note"), Some(format!("{:?}", Cell::Null)));
    assert_eq!(cell("worth"), Some(format!("{:?}", Cell::Text("12.5".into()))));
    assert_eq!(cell("raw"), Some(format!("{:?}", Cell::Bytes(vec![1, 2]))));
    assert_eq!(cell("id"), Some(format!("{:?}", Cell::Text("00000000-0000-0000-0000-000000000001".into()))));
    // A statement the server refuses says why, with its SQLSTATE, and is not tried again; the one that reads refuses a
    // write.
    let refused = db.exec(&insert, &args, &format!("{schema}-again"), "c");
    assert_eq!(
        refused,
        Err(("duplicate key value violates unique constraint \"items_pkey\" (23505)".to_string(), false))
    );
    let wrote = db.read(
        &format!("insert into {schema}.items (id, name, price_cents) values (gen_random_uuid(), 'x', 1) returning id"),
        &[],
        10,
    );
    assert!(matches!(wrote, Err(Failure::Server { .. })), "{wrote:?}");
    let more = db.read("select n from generate_series(1, 1001) as n", &[], 1000).expect("it reads");
    assert_eq!(more.len(), 1001);
    assert_eq!(
        db.exec(&format!("drop schema {schema} cascade"), &[], &format!("{schema}-drop"), "h"),
        Ok(Written::Done)
    );
}

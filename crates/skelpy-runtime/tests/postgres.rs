//! The client of PostgreSQL against a real one, when `SKELPY_TEST_POSTGRES` names one, as CI starts one beside the
//! Linux tests: rows of every column kind as the program reads them, a write once by its key with its conflict, and
//! what the server says of a statement it refuses; and, when `SKELPY_TEST_TLS` names the folder of the certificates
//! `conformance/databases/certs.sh` wrote and the server holds, each mode of TLS.

#[path = "common/numbers.rs"]
mod numbers;

use numbers::{number, number_read};
use skelpy_core::value::Value;
use skelpy_core::value::json::Json;
use skelpy_runtime::outside::postgres::{Failure, Postgres};
use skelpy_runtime::outside::rows::Cell;
use skelpy_runtime::outside::{Again, Fault, Written};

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
    assert_eq!(refused, Err(Fault::for_good("duplicate key value violates unique constraint \"items_pkey\" (23505)")));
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

// Servers that write to a database for the first time at once each find the table of the keys is not there, and make it:
// each write is done, and none is given up for the race. They write as a person whose tables are in a schema of its own.
#[test]
fn servers_that_first_write_at_once_all_write() {
    let Some(url) = url() else { return };
    let (_, place) = url.split_once('@').expect("an address with its person");
    let mut db = Postgres::new(&url).expect("the address reads");
    let mut run = |sql: &str, key: &str| {
        let key = format!("{key}-{}", std::process::id());
        assert_eq!(db.exec(sql, &[], &key, "h"), Ok(Written::Done), "{sql}");
    };
    for round in 0..5 {
        let own = format!("skelpy_race_{}_{round}", std::process::id());
        run(&format!("create role {own} login password 'race'"), &format!("role-{round}"));
        run(&format!("create schema {own} authorization {own}"), &format!("place-{round}"));
        run(&format!("alter role {own} set search_path = {own}"), &format!("path-{round}"));
        let (address, start) = (format!("postgres://{own}:race@{place}"), std::sync::Barrier::new(6));
        std::thread::scope(|scope| {
            for server in 0..6 {
                let (address, start) = (&address, &start);
                scope.spawn(move || {
                    let mut db = Postgres::new(address).expect("the address reads");
                    start.wait();
                    let written = db.exec("select 1", &[], &format!("first-{server}"), "h");
                    assert_eq!(written, Ok(Written::Done), "server {server} of round {round}");
                });
            }
        });
        run(&format!("drop schema {own} cascade"), &format!("gone-{round}"));
        run(&format!("drop role {own}"), &format!("left-{round}"));
    }
}

#[test]
fn a_number_of_each_kind_is_kept_by_the_column_it_is_written_to() {
    let Some(url) = url() else { return };
    let schema = format!("skelpy_numbers_{}", std::process::id());
    let mut db = Postgres::new(&url).expect("the address reads");
    let columns = "id int primary key, worth numeric, price numeric(10, 2), level double precision, near real, big bigint, wide numeric(39, 0)";
    for (key, sql) in [
        ("schema", format!("create schema {schema}")),
        ("table", format!("create table {schema}.t ({columns})")),
        (
            "strange",
            format!(
                "insert into {schema}.t (id, worth, level, near) values (2, 'NaN', 'NaN', 'Infinity'), (3, 1e-40, '-0', '-Infinity')"
            ),
        ),
    ] {
        assert_eq!(db.exec(&sql, &[], &format!("{schema}-{key}"), "h"), Ok(Written::Done));
    }
    // What a row holds of a column, read as a kind.
    let read = |db: &mut Postgres, kind: &str, column: &str, condition: &str, values: &[Value]| {
        let sql = format!("select {column} as n from {schema}.t where {condition}");
        number_read(kind, &db.read(&sql, values, 10).expect("it reads"))
    };
    let insert = format!("insert into {schema}.t values (1, $1, $2, $3, $4, $5, $6)");
    let given = [
        number("Decimal", "0.12345678901234567890123456789012345678"),
        number("Decimal", "12.50"),
        number("Float", "0.30000000000000004"),
        number("Float", "0.1"),
        number("u64", "9223372036854775807"),
        number("u128", "340282366920938463463374607431768211455"),
    ];
    assert_eq!(db.exec(&insert, &given, &format!("{schema}-row"), "h"), Ok(Written::Done));
    for (at, (kind, column)) in [
        ("Decimal", "worth"),
        ("Decimal", "price"),
        ("Float", "level"),
        ("Float", "near"),
        ("u64", "big"),
        ("u128", "wide"),
    ]
    .into_iter()
    .enumerate()
    {
        // A real is the 32 bits nearest to what it was given, as the database itself widens it.
        let want = if column == "near" { number("Float", "0.10000000149011612") } else { given[at].clone() };
        let condition = format!("{column} = $1 and id = 1");
        let found = read(&mut db, kind, column, &condition, std::slice::from_ref(&given[at]));
        assert_eq!(found, Ok(want), "{kind} of {column}, found by its value");
    }
    // The zeros a numeric of two places writes are no part of the number, and a whole one is whole.
    assert_eq!(read(&mut db, "Decimal", "sum(price)", "id = 1", &[]), Ok(number("Decimal", "12.5")));
    assert_eq!(read(&mut db, "u8", "price * 2", "id = 1", &[]), Ok(number("u8", "25")));
    assert_eq!(read(&mut db, "Decimal", "big", "id = 1", &[]), Ok(number("Decimal", "9223372036854775807")));
    assert_eq!(read(&mut db, "Option[Decimal]", "price", "id = 2", &[]), Ok(Value::None));
    for (kind, column, id, said) in [
        ("Decimal", "worth", 2, "\"NaN\""),
        ("Float", "level", 2, "NaN, which is no number"),
        ("Float", "near", 2, "Infinity, which is not finite"),
        ("Float", "near", 3, "-Infinity, which is not finite"),
        ("Decimal", "worth", 3, "the number 0.0000000000000000000000000000000000000001, which Decimal does not hold"),
        ("Float", "big", 1, "the number 9223372036854775807, which Float does not hold"),
        ("u8", "big", 1, "the number 9223372036854775807, which u8 does not hold"),
        ("u64", "wide", 1, "the number 340282366920938463463374607431768211455, which u64 does not hold"),
        ("Decimal", "level", 1, "the number 0.30000000000000004, a float, which is not exact"),
    ] {
        let found = read(&mut db, kind, column, &format!("id = {id}"), &[]);
        assert_eq!(found, Err(format!("n is {said}, where {kind} is asked for")), "{column} of {id}");
    }
    assert_eq!(read(&mut db, "Float", "level", "id = 3", &[]), Ok(number("Float", "0")), "there is one zero");
    // A number a bigint does not hold is refused by the database, for good.
    let past = db.exec(
        &format!("update {schema}.t set big = $1"),
        &[number("u64", "9223372036854775808")],
        &format!("{schema}-past"),
        "h",
    );
    assert!(matches!(&past, Err(Fault { why, again: Again::Fails }) if why.ends_with("(22003)")), "{past:?}");
    // Every digit of a float comes back, whatever the server is set to.
    let digits = db.read("select current_setting('extra_float_digits') as n", &[], 1).expect("it reads");
    assert_eq!(number_read("Int", &digits), Ok(Value::Int(3)));
    assert_eq!(
        db.exec(&format!("drop schema {schema} cascade"), &[], &format!("{schema}-drop"), "h"),
        Ok(Written::Done)
    );
}

// Whether the connection of an address is sealed, as the server says, or why it was not made.
fn sealed(url: &str) -> Result<bool, String> {
    let mut db = Postgres::new(url)?;
    let rows = db
        .read("select ssl from pg_stat_ssl where pid = pg_backend_pid()", &[], 1)
        .map_err(|failure| failure.message().to_string())?;
    Ok(matches!(rows.first().and_then(|row| row.first()), Some((_, Cell::Bool(true)))))
}

#[test]
fn each_mode_of_tls_seals_the_connection_and_holds_the_server_to_what_it_asks() {
    let (Some(url), Some(certs)) = (url(), std::env::var("SKELPY_TEST_TLS").ok().filter(|dir| !dir.is_empty())) else {
        return;
    };
    let with = |options: &str| format!("{url}{}{options}", if url.contains('?') { "&" } else { "?" });
    let ca = format!("{certs}/ca.pem");
    let other = format!("{certs}/other.pem");
    assert_eq!(sealed(&url), Ok(false), "in clear by default");
    assert_eq!(sealed(&with("sslmode=disable")), Ok(false));
    assert_eq!(sealed(&with("sslmode=prefer")), Ok(true));
    assert_eq!(sealed(&with("sslmode=allow")), Ok(true));
    assert_eq!(sealed(&with("sslmode=require")), Ok(true));
    assert_eq!(sealed(&with("ssl-mode=REQUIRED")), Ok(true), "MySQL's names are read too");
    // The authority of the tests is not the system's.
    assert_eq!(sealed(&with("sslmode=verify-full")), Err("unable to verify the first certificate".into()));
    // The certificate is for db.skelpy.test, and not for 127.0.0.1: `verify-ca` holds the server to the authority only.
    let named = with(&format!("sslmode=verify-full&sslrootcert={ca}"));
    assert_eq!(sealed(&named.replace("@127.0.0.1:", "@db.skelpy.test:")), Ok(true));
    assert_eq!(sealed(&named), Err("Hostname/IP does not match certificate's altnames".into()));
    assert_eq!(sealed(&with(&format!("sslmode=verify-ca&sslrootcert={ca}"))), Ok(true));
    assert_eq!(
        sealed(&with(&format!("sslmode=verify-ca&sslrootcert={other}"))),
        Err("unable to verify the first certificate".into())
    );
    // An authority named holds a connection that asks less to it, and to the name of the host.
    assert_eq!(
        sealed(&with(&format!("sslmode=require&sslrootcert={ca}"))),
        Err("Hostname/IP does not match certificate's altnames".into())
    );
    assert_eq!(
        sealed(&with(&format!("sslmode=require&sslrootcert={other}"))),
        Err("unable to verify the first certificate".into())
    );
    assert_eq!(
        Postgres::new(&with("sslmode=bogus")).err(),
        Some(
            "The argument 'sslmode' must be one of: disable, allow, prefer, require, verify-ca, verify-full. Received 'bogus'"
                .into()
        )
    );
}

// A server that restarted, or let an idle connection go, closed what was open to it: the first read and the first write
// on each failed with "terminating connection due to administrator command", a call for each connection there was.
#[test]
fn a_read_and_a_write_on_a_connection_the_server_closed_are_done_on_a_new_one() {
    let Some(url) = url() else { return };
    let schema = format!("skelpy_idle_{}", std::process::id());
    let mut db = Postgres::new(&url).expect("the address reads");
    for (key, sql) in [
        ("schema", format!("create schema {schema}")),
        ("table", format!("create table {schema}.pids (pid int not null)")),
        ("pid", format!("insert into {schema}.pids values (pg_backend_pid())")),
    ] {
        assert_eq!(db.exec(&sql, &[], &format!("{schema}-{key}"), "h"), Ok(Written::Done));
    }
    let pids = |db: &mut Postgres| {
        db.read(&format!("select pid from {schema}.pids union all select pg_backend_pid()"), &[], 10).expect("it reads")
    };
    let before = pids(&mut db);
    let mut other = Postgres::new(&url).expect("the address reads");
    let end = format!(
        "select pg_terminate_backend(pid) from pg_stat_activity where pid::text in ({})",
        before
            .iter()
            .map(|row| match &row[0].1 {
                Cell::Number(Json::Int(pid)) | Cell::Integer(pid) => format!("'{pid}'"),
                other => panic!("a pid is a number: {other:?}"),
            })
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert_eq!(other.exec(&end, &[], &format!("{schema}-end"), "h"), Ok(Written::Done));
    std::thread::sleep(std::time::Duration::from_millis(200));
    let after = pids(&mut db);
    assert_ne!(format!("{:?}", before[1]), format!("{:?}", after[1]), "a new connection answered");
    let write = format!("insert into {schema}.pids values (0)");
    assert_eq!(db.exec(&write, &[], &format!("{schema}-zero"), "h"), Ok(Written::Done));
    assert_eq!(
        db.exec(&format!("drop schema {schema} cascade"), &[], &format!("{schema}-drop"), "h"),
        Ok(Written::Done)
    );
}

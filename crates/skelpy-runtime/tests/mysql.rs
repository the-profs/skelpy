//! The client of MySQL against a real one, when `SKELPY_TEST_MYSQL` names one, as CI starts one: rows of every column
//! kind as the program reads them, a write once by its key with its conflict, and what the server says of a statement
//! it refuses; and, when `SKELPY_TEST_TLS` names the folder of the certificates `conformance/databases/certs.sh` wrote
//! and the server holds, each mode of TLS, and who connects proved inside it.

#[path = "common/numbers.rs"]
mod numbers;

use numbers::{number, number_read};
use skelpy_core::value::Value;
use skelpy_core::value::json::Json;
use skelpy_runtime::outside::mysql::Mysql;
use skelpy_runtime::outside::rows::Cell;
use skelpy_runtime::outside::{Again, Fault, Written};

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
    assert!(matches!(&refused, Err(Fault { why, again: Again::Fails }) if why.ends_with("(1406)")), "{refused:?}");
    assert_eq!(
        db.exec(&insert, &long, &format!("rust-{suffix}-long"), "c").map_err(|fault| fault.again),
        Err(Again::Fails)
    );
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

#[test]
fn a_number_of_each_kind_is_kept_by_the_column_it_is_written_to() {
    let Some(url) = std::env::var("SKELPY_TEST_MYSQL").ok().filter(|url| !url.is_empty()) else { return };
    let table = format!("numbers_{}", std::process::id());
    let mut db = Mysql::new(&url).expect("the address reads");
    let create = format!(
        "create table {table} (id int primary key, worth decimal(65, 30), price decimal(10, 2), level double, near float, big bigint unsigned, wide decimal(39, 0), flags bigint unsigned)"
    );
    assert_eq!(db.exec(&create, &[], &format!("{table}-table"), "h"), Ok(Written::Done));
    // What a row holds of a column, read as a kind.
    let read = |db: &mut Mysql, kind: &str, column: &str, condition: &str, values: &[Value]| {
        let sql = format!("select {column} as n from {table} where {condition}");
        number_read(kind, &db.read(&sql, values, 10).expect("it reads"))
    };
    let given = [
        number("Decimal", "12345678.123456789012345678901234567891"),
        number("Decimal", "12.50"),
        number("Float", "0.30000000000000004"),
        number("Float", "0.1"),
        number("u64", "18446744073709551615"),
        number("u128", "340282366920938463463374607431768211455"),
        number("u64", "9223372036854775809"),
    ];
    let insert = format!("insert into {table} values (1, $1, $2, $3, $4, $5, $6, $7)");
    assert_eq!(db.exec(&insert, &given, &format!("{table}-row"), "h"), Ok(Written::Done));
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
        // A float is the 32 bits nearest to what it was given, and is found by the number they are.
        let want = if column == "near" { number("Float", "0.10000000149011612") } else { given[at].clone() };
        let condition = format!("{column} = $1");
        let found = read(&mut db, kind, column, &condition, std::slice::from_ref(&want));
        assert_eq!(found, Ok(want), "{kind} of {column}, found by its value");
    }
    // A Decimal is compared as one and not as a double, to which these two are the same.
    let near = [number("Decimal", "12345678.123456789012345678901234567892")];
    assert_eq!(read(&mut db, "Int", "count(*)", "worth = $1", &near), Ok(Value::Int(0)));
    assert_eq!(read(&mut db, "Int", "count(*)", "worth < $1", &near), Ok(Value::Int(1)));
    // A u64 past the sign is given as an integer, so its bits are its own.
    let mask = [number("u64", "9223372036854775808")];
    assert_eq!(read(&mut db, "u64", "flags & $1", "id = 1", &mask), Ok(mask[0].clone()));
    assert_eq!(read(&mut db, "Decimal", "sum(price)", "id = 1", &[]), Ok(number("Decimal", "12.5")));
    assert_eq!(read(&mut db, "u8", "price * 2", "id = 1", &[]), Ok(number("u8", "25")));
    assert_eq!(read(&mut db, "Decimal", "big", "id = 1", &[]), Ok(number("Decimal", "18446744073709551615")));
    for (kind, column, said) in [
        ("Float", "big", "the number 18446744073709551615, which Float does not hold"),
        ("u8", "big", "the number 18446744073709551615, which u8 does not hold"),
        ("Int", "big", "outside 64 bits"),
        ("Decimal", "level", "the number 0.30000000000000004, a float, which is not exact"),
    ] {
        let found = read(&mut db, kind, column, "id = 1", &[]);
        assert_eq!(found, Err(format!("n is {said}, where {kind} is asked for")), "{column}");
    }
    // A value that may be missing goes as NULL and as its number through one statement.
    for (at, value) in [Value::None, Value::Some(given[1].clone().into()), Value::None].into_iter().enumerate() {
        let sql = format!("update {table} set price = $1");
        assert_eq!(db.exec(&sql, std::slice::from_ref(&value), &format!("{table}-price-{at}"), "h"), Ok(Written::Done));
        assert_eq!(read(&mut db, "Option[Decimal]", "price", "id = 1", &[]), Ok(value));
    }
    let past = [number("u128", "18446744073709551616")];
    let refused = db.exec(&format!("update {table} set big = $1"), &past, &format!("{table}-past"), "h");
    assert!(matches!(&refused, Err(Fault { why, again: Again::Fails }) if why.ends_with("(1264)")), "{refused:?}");
    assert_eq!(db.exec(&format!("drop table {table}"), &[], &format!("{table}-drop"), "h"), Ok(Written::Done));
}

// Whether the connection of an address is sealed, as the server says, or why it was not made.
fn sealed(url: &str) -> Result<bool, String> {
    let mut db = Mysql::new(url)?;
    let rows = db
        .read(
            "select variable_value as v from performance_schema.session_status where variable_name = 'Ssl_cipher'",
            &[],
            1,
        )
        .map_err(|failure| failure.message().to_string())?;
    Ok(matches!(rows.first().and_then(|row| row.first()), Some((_, Cell::Text(cipher))) if !cipher.is_empty()))
}

#[test]
fn each_mode_of_tls_seals_the_connection_and_holds_the_server_to_what_it_asks() {
    let Some(url) = std::env::var("SKELPY_TEST_MYSQL").ok().filter(|url| !url.is_empty()) else { return };
    let Some(certs) = std::env::var("SKELPY_TEST_TLS").ok().filter(|dir| !dir.is_empty()) else { return };
    let with = |options: &str| format!("{url}{}{options}", if url.contains('?') { "&" } else { "?" });
    let ca = format!("{certs}/ca.pem");
    assert_eq!(sealed(&url), Ok(false), "in clear by default");
    assert_eq!(sealed(&with("sslmode=prefer")), Ok(true));
    assert_eq!(sealed(&with("ssl-mode=REQUIRED")), Ok(true));
    // With the hashes the server keeps of passwords cleared, the password is proved whole, inside TLS.
    let mut admin = Mysql::new(&url).expect("the address reads");
    assert!(admin.exec("flush privileges", &[], &format!("rust-{}-flush", std::process::id()), "h").is_ok());
    assert_eq!(sealed(&with("sslmode=require")), Ok(true));
    // The server sends the authority of its certificate with it, which signed itself and is not the system's.
    assert_eq!(sealed(&with("sslmode=verify-full")), Err("self signed certificate in certificate chain".into()));
    let named = with(&format!("sslmode=verify-full&sslrootcert={ca}"));
    assert_eq!(sealed(&named.replace("@127.0.0.1:", "@db.skelpy.test:")), Ok(true));
    assert_eq!(sealed(&named), Err("Hostname/IP does not match certificate's altnames".into()));
    assert_eq!(sealed(&with(&format!("sslmode=verify-ca&sslrootcert={ca}"))), Ok(true));
}

// A server that restarted, or let an idle connection go, closed what was open to it: the first read and the first write
// after are done on a new one, the write once.
#[test]
fn a_read_and_a_write_on_a_connection_the_server_closed_are_done_on_a_new_one() {
    let Some(url) = std::env::var("SKELPY_TEST_MYSQL").ok().filter(|url| !url.is_empty()) else { return };
    let table = format!("idle_{}", std::process::id());
    let mut db = Mysql::new(&url).expect("the address reads");
    for (key, sql) in [
        ("table", format!("create table {table} (id bigint not null)")),
        ("writer", format!("insert into {table} select connection_id()")),
    ] {
        assert_eq!(db.exec(&sql, &[], &format!("{table}-{key}"), "h"), Ok(Written::Done));
    }
    // The connection that writes, and the one that reads.
    let ids = |db: &mut Mysql| -> Vec<i64> {
        let rows = db.read(&format!("select id from {table} union all select connection_id()"), &[], 10);
        let id = |cell: &Cell| match cell {
            Cell::Integer(id) | Cell::Number(Json::Int(id)) => *id,
            // One of a union with an unsigned column comes as a decimal.
            Cell::Text(id) => id.parse().expect("an id"),
            other => panic!("an id is a number: {other:?}"),
        };
        rows.expect("it reads").iter().map(|row| id(&row[0].1)).collect()
    };
    let before = ids(&mut db);
    let mut other = Mysql::new(&url).expect("the address reads");
    for id in &before {
        // The server kills each at once, and says nothing of it to who holds the connection.
        assert_eq!(other.exec(&format!("kill {id}"), &[], &format!("{table}-kill-{id}"), "h"), Ok(Written::Done));
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    let after = ids(&mut db);
    assert_ne!(before[1], after[1], "a new connection answered");
    let write = format!("insert into {table} values (0)");
    assert_eq!(db.exec(&write, &[], &format!("{table}-zero"), "h"), Ok(Written::Done));
    assert_eq!(ids(&mut db).iter().filter(|id| **id == 0).count(), 1);
    assert_eq!(db.exec(&format!("drop table {table}"), &[], &format!("{table}-drop"), "h"), Ok(Written::Done));
}

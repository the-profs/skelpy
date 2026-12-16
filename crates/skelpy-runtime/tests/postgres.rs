//! The client of PostgreSQL against a real one, when `SKELPY_TEST_POSTGRES` names one, as CI starts one beside the
//! Linux tests: rows of every column kind as the program reads them, a write once by its key with its conflict, and
//! what the server says of a statement it refuses; and, when `SKELPY_TEST_TLS` names the folder of the certificates
//! `conformance/databases/certs.sh` wrote and the server holds, each mode of TLS.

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

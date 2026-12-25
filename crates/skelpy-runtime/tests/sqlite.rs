//! A file of SQLite reached by a world, as the first build's tests of it held it (`test/databases.test.ts`): a read
//! answered inside the call and read as its record, a handle that reads and cannot write, a write once by its key that
//! a world started again without its memory does not do twice, a refused one that goes to `else`, a file another
//! writer holds tried again, and one that is not there failing the read; and by a server, whose own thread it never
//! holds for more than a moment.

#[path = "common/numbers.rs"]
mod numbers;

use numbers::{number, number_read};
use skelpy_core::check::program::Program;
use skelpy_core::value::{Currency, Value};
use skelpy_runtime::outside::sqlite::Sqlite;
use skelpy_runtime::outside::{Again, Fault, Written};
use skelpy_runtime::world::{Ids, Outcome, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SOURCE: &str = r#"enum Size { Small, Large }
record Item {
  id: Id
  name: Text
  price: Money[eur]
  size: Size
  fresh: Bool
  note: Option[Text]
}
secret shop = sqlite("shop.db")
shared done = 0
shared refused = 0
effect all(shop: secret) -> List[Item] {
  allow anyone
  shop.query[Item]("select id, name, price_cents as price, size, fresh, note from items order by name")
}
effect one_of(shop: secret, id: Id) -> Option[Item] {
  allow anyone
  shop.one[Item]("select id, name, price_cents as price, size, fresh, note from items where id = $1", id)
}
effect add(shop: secret, name: Text, cents: Money[eur]) {
  allow anyone
  let id = Id.new()
  after 0.ms shop.exec("insert into items (id, name, price_cents, size, fresh) values ($1, $2, $3, 'Small', 1)", id, name, cents) key id then added(id) else lost(id)
}
effect again(shop: secret, n: Int) {
  allow anyone
  after 0.ms shop.exec("insert into counts (n) values ($1)", n) key n then added_n(n) else lost_n(n)
}
effect added(id: Id) {
  allow caller == clock
  done <- done + 1
}
effect lost(id: Id) {
  allow caller == clock
  refused <- refused + 1
}
effect added_n(n: Int) {
  allow caller == clock
  done <- done + 1
}
effect lost_n(n: Int) {
  allow caller == clock
  refused <- refused + 1
}
record Total {
  n: Int
}
effect heavy(shop: secret) -> Int {
  allow anyone
  if shop.one[Total]("with recursive r(x) as (select 1 union all select x + 1 from r where x < 100000000000) select count(*) as n from r") is some(t) {
    t.n
  } else {
    0
  }
}
effect how_many(shop: secret) -> Int {
  allow anyone
  if shop.one[Total]("select count(*) as n from counts") is some(t) {
    t.n
  } else {
    0
  }
}
"#;

fn program() -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(SOURCE);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

// A folder of its own with the shop's file, two items in it, and a world that reads it.
fn setup(name: &str) -> (PathBuf, World) {
    let dir = std::env::temp_dir().join(format!("skelpy-sqlite-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("shop.db")).unwrap();
    db.execute_batch(
        "create table items (id blob primary key, name text not null unique, price_cents integer not null, size text not null, fresh integer not null, note text);
         create table counts (n integer primary key);
         insert into items values (x'00000000000000000000000000000001', 'tea', 250, 'Small', 1, null), (x'00000000000000000000000000000002', 'coffee', 300, 'Large', 0, 'hot');",
    )
    .unwrap();
    (dir.clone(), world_in(&dir))
}

fn world_in(dir: &Path) -> World {
    let mut world = World::new(program(), Ids::Seeded(1));
    world.logs.echo = false;
    world.outside.data_dir = dir.to_path_buf();
    world
}

fn count(dir: &Path, table: &str) -> i64 {
    let db = rusqlite::Connection::open(dir.join("shop.db")).unwrap();
    db.query_row(&format!("select count(*) from {table}"), [], |row| row.get(0)).unwrap()
}

fn euros(cents: i64) -> Value {
    Value::Money { amount: cents, currency: Currency::of("EUR").unwrap() }
}

#[test]
fn a_read_answers_inside_the_call_and_its_rows_are_read_as_the_record() {
    let (dir, mut world) = setup("read");
    world.session("anna", None);
    let Outcome::Done(Value::List(rows)) = world.call("all", "anna", Vec::new(), None) else { panic!("it reads") };
    let shown: Vec<String> = rows.iter().map(Value::show).collect();
    assert!(shown[0].contains("coffee") && shown[0].contains("false"), "{shown:?}");
    assert!(shown[1].contains("true"), "{shown:?}");
    // An Id is given as its 16 bytes, as the table keeps it.
    let one = world.call("one_of", "anna", vec![Value::Id([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])], None);
    assert!(matches!(&one, Outcome::Done(found) if found.show().contains("tea")), "{one:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_read_cannot_write() {
    let (dir, _) = setup("readonly");
    let mut db = Sqlite::new(&dir.join("shop.db"));
    assert!(db.read("delete from items returning id", &[], 10).is_err());
    assert_eq!(count(&dir, "items"), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_write_runs_once_by_its_key_and_a_refused_one_goes_to_else() {
    let (dir, mut world) = setup("write");
    assert!(matches!(world.call("add", "anna", vec![Value::text("cocoa"), euros(400)], None), Outcome::Done(_)));
    assert_eq!(world.read("done"), Some(&Value::Int(1)));
    // A name that is there already breaks the table's unique: the database refuses it, for good.
    assert!(matches!(world.call("add", "anna", vec![Value::text("tea"), euros(1)], None), Outcome::Done(_)));
    assert_eq!(world.read("refused"), Some(&Value::Int(1)));
    assert!(world.logs.lines.join("\n").contains("SQLITE_CONSTRAINT_UNIQUE"), "{:?}", world.logs.lines);
    // Another world, as a server that started again without its memory, sends the same write: it is known by its key.
    world.call("again", "anna", vec![Value::Int(7)], None);
    let mut other = world_in(&dir);
    other.call("again", "anna", vec![Value::Int(7)], None);
    assert_eq!(other.read("done"), Some(&Value::Int(1)));
    assert_eq!(count(&dir, "counts"), 1);
    assert_eq!(count(&dir, "items"), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_held_by_another_writer_is_tried_again_and_a_missing_one_fails_the_read() {
    let (dir, mut world) = setup("busy");
    let holder = rusqlite::Connection::open(dir.join("shop.db")).unwrap();
    holder.execute_batch("pragma busy_timeout = 0; begin immediate;").unwrap();
    world.call("again", "anna", vec![Value::Int(1)], None);
    assert_eq!(world.read("done"), Some(&Value::Int(0)));
    assert!(world.logs.lines.join("\n").contains("SQLITE_BUSY"), "{:?}", world.logs.lines);
    holder.execute_batch("commit").unwrap();
    drop(holder);
    world.advance(5_000).unwrap();
    assert_eq!(world.read("done"), Some(&Value::Int(1)));
    let mut lost = world_in(&dir.join("nowhere"));
    assert_eq!(lost.call("all", "anna", Vec::new(), None), Outcome::Failed("unavailable".into()));
    assert!(lost.logs.lines.join("\n").contains("shop:"), "{:?}", lost.logs.lines);
    let _ = std::fs::remove_dir_all(dir);
}

// A database of one table and nothing in it.
fn table(columns: &str) -> Sqlite {
    Sqlite::for_test(&format!("create table t ({columns})")).expect("a database")
}

#[test]
fn a_number_written_is_read_back_the_same_from_the_column_that_keeps_its_kind() {
    for (column, kind, numbers) in [
        (
            "n text",
            "Decimal",
            ["12.5", "0.12345678901234567890123456789012345678", "-99999999999999999999999999999999999999"],
        ),
        ("n text", "u64", ["5", "9223372036854775809", "18446744073709551615"]),
        ("n text", "u128", ["0", "18446744073709551616", "340282366920938463463374607431768211455"]),
        ("n text", "i128", ["-1", "-9223372036854775809", "-170141183460469231731687303715884105728"]),
        // A column of no type keeps what it is given.
        ("n", "u64", ["5", "9223372036854775809", "18446744073709551615"]),
        ("n", "Decimal", ["5", "12.5", "0.12345678901234567890123456789012345678"]),
        ("n integer", "u64", ["5", "9007199254740993", "9223372036854775807"]),
        ("n integer", "i8", ["-128", "0", "127"]),
        ("n real", "Float", ["0.1", "0.30000000000000004", "1.7976931348623157e308"]),
        // A NUMERIC column keeps what an integer or the digits a double always keeps hold.
        ("n numeric", "Decimal", ["12.5", "9223372036854775807", "-0.123456789012345"]),
    ] {
        let mut db = table(column);
        for (at, digits) in numbers.iter().enumerate() {
            let given = number(kind, digits);
            let done = db.exec("insert into t values ($1)", std::slice::from_ref(&given), &format!("k{at}"), "h");
            assert_eq!(done, Ok(Written::Done), "{digits} of {kind} into {column}");
            let read = number_read(
                kind,
                &db.read("select n from t where n = $1", std::slice::from_ref(&given), 10).expect("it reads"),
            );
            assert_eq!(read, Ok(given), "{digits} of {kind} from {column}");
        }
    }
}

#[test]
fn fifteen_digits_are_kept_by_a_column_of_numbers_wherever_their_point_is() {
    let mut db = table("n numeric");
    let mut held = Vec::new();
    for digits in ["123456789012345", "999999999999999", "100000000000001", "7", "3"] {
        for places in 1..=30 {
            let digits = format!("{digits:0>width$}", width = places + 1);
            let (whole, part) = digits.split_at(digits.len() - places);
            held.push(number("Decimal", &format!("{whole}.{part}")));
        }
    }
    for (at, given) in held.into_iter().enumerate() {
        let done = db.exec("insert into t values ($1)", std::slice::from_ref(&given), &format!("k{at}"), "h");
        assert_eq!(done, Ok(Written::Done), "{}", given.show());
        let rows = db.read("select n from t order by rowid desc limit 1", &[], 10).expect("it reads");
        assert_eq!(number_read("Decimal", &rows), Ok(given));
    }
}

#[test]
fn a_write_that_would_keep_a_number_as_a_float_is_refused_and_leaves_nothing() {
    let wide = number("u64", "9223372036854775809");
    let long = number("Decimal", "12345678901234567890.123");
    let refused = |column: &str, digits: &str| {
        let why = format!("{column} of t would keep {digits} as a float, which changes it; keep it in a text column");
        Err(Fault::for_good(format!("{why} (SQLITE_CONSTRAINT_TRIGGER)")))
    };
    for column in ["n integer", "n numeric", "n decimal(10, 2)", "n bigint unsigned"] {
        let mut db = table(&format!("id integer primary key, {column}, \"it's \"\"q\"\"\" integer"));
        for (at, sql) in [
            "insert into t (n) values ($1)",
            "insert or ignore into t (n) values ($1)",
            "replace into t (id, n) values (1, $1)",
        ]
        .iter()
        .enumerate()
        {
            for (value, digits) in [(&wide, "9223372036854775809"), (&long, "12345678901234567890.123")] {
                let some = Value::Some(value.clone().into());
                assert_eq!(db.exec(sql, &[some], &format!("k{at}"), "h"), refused("n", digits), "{sql} into {column}");
            }
        }
        // The key went with the write that was refused, so the same key is free, and no trigger is left behind.
        assert_eq!(db.exec("insert into t (id, n) values (1, $1)", &[Value::Int(1)], "k0", "h"), Ok(Written::Done));
        assert_eq!(
            db.exec("update t set n = $1", std::slice::from_ref(&wide), "u", "h"),
            refused("n", "9223372036854775809")
        );
        let quoted = db.exec("update t set \"it's \"\"q\"\"\" = $1", std::slice::from_ref(&wide), "q", "h");
        assert_eq!(quoted, refused("it's \"q\"", "9223372036854775809"));
        assert_eq!(number_read("u64", &db.read("select n from t", &[], 10).expect("it reads")), Ok(number("u64", "1")));
    }
    // A trigger of the database that copies the number into a column of numbers is held to it too.
    let mut db = Sqlite::for_test(
        "create table t (n text); create table copies (n integer);
         create trigger copy after insert on t begin insert into copies values (new.n); end;",
    )
    .expect("a database");
    let copied = db.exec("insert into t values ($1)", std::slice::from_ref(&wide), "k", "h");
    assert!(
        matches!(&copied, Err(Fault { why, again: Again::Fails }) if why.starts_with("n of copies would keep")),
        "{copied:?}"
    );
    assert_eq!(db.read("select n from t", &[], 10).map(|rows| rows.len()), Ok(0));
    // A column of floats is one that rounds, as a double of any database, and a text beside it keeps the number.
    let mut db = table("n text, near real");
    let both = [wide.clone(), number("Float", "9223372036854775808")];
    assert_eq!(db.exec("insert into t values ($1, $2)", &both, "k", "h"), Ok(Written::Done));
    assert_eq!(number_read("u64", &db.read("select n from t", &[], 10).expect("it reads")), Ok(wide));
}

#[test]
fn a_float_another_program_wrote_is_not_read_as_the_number_it_was() {
    let mut db = Sqlite::for_test(
        "create table t (n integer, r real);
         insert into t values ('9223372036854775809', 9e999), (null, null);",
    )
    .expect("a database");
    let read = |db: &mut Sqlite, kind: &str, column: &str| {
        let sql = format!("select {column} as n from t where n is not null");
        number_read(kind, &db.read(&sql, &[], 10).expect("it reads"))
    };
    for kind in ["u64", "Decimal", "Int"] {
        let wrong =
            format!("n is the number 9223372036854776000, a float, which is not exact, where {kind} is asked for");
        assert_eq!(read(&mut db, kind, "n"), Err(wrong));
    }
    assert_eq!(read(&mut db, "Float", "r"), Err("n is Infinity, which is not finite, where Float is asked for".into()));
    let nulls = number_read("Option[Decimal]", &db.read("select n from t where n is null", &[], 10).expect("it reads"));
    assert_eq!(nulls, Ok(Value::None));
}

#[test]
fn a_server_holds_at_most_a_pool_of_connections_to_a_database_and_waits_for_one_to_be_free() {
    use skelpy_runtime::outside::{POOL, Pools};
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("skelpy-pool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let secret = skelpy_core::syntax::ast::Secret {
        name: "shop".into(),
        env: "SHOP".into(),
        source: skelpy_core::syntax::ast::Source::Sqlite,
        file: Some("shop.db".into()),
        address: None,
        model: None,
        keeps_nothing: false,
        forget_path: None,
        waits: None,
        once_by: None,
        was: None,
    };
    let pools = Arc::new(Pools::default());
    let taken: Vec<_> = (0..POOL).map(|_| pools.take(&secret, "shop.db", &dir).expect("a connection")).collect();
    // One more waits for a connection to be free.
    let (sent, got) = std::sync::mpsc::channel();
    let waiting = {
        let (pools, secret, dir) = (pools.clone(), secret.clone(), dir.clone());
        std::thread::spawn(move || {
            let link = pools.take(&secret, "shop.db", &dir).expect("a connection");
            sent.send(()).expect("told");
            pools.give("shop", link, true);
        })
    };
    assert!(got.recv_timeout(std::time::Duration::from_millis(200)).is_err(), "it waits while all are taken");
    let mut links = taken.into_iter();
    pools.give("shop", links.next().expect("a connection"), true);
    assert!(got.recv_timeout(std::time::Duration::from_secs(5)).is_ok(), "and takes the one given back");
    waiting.join().expect("it ends");
    // One that failed is closed, and the next is made anew, so as many are open as before.
    pools.give("shop", links.next().expect("a connection"), false);
    let again = pools.take(&secret, "shop.db", &dir).expect("a connection");
    pools.give("shop", again, true);
    for link in links {
        pools.give("shop", link, true);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// A world as a server runs one: what is asked of other systems is given to be done off its thread.
fn served(name: &str) -> (PathBuf, World) {
    let (dir, mut world) = setup(name);
    world.ask_off_world();
    (dir, world)
}

// A window's call: what it came to, given back what it held.
fn window_call(world: &mut World, effect: &str, args: Vec<Value>, id: &str) -> Outcome {
    let (outcome, kept) = world.window_call(effect, "anna", args, Some(id));
    world.unlock(kept);
    outcome
}

// What a server does with what is asked, one thing after another, until nothing is.
fn perform_all(world: &mut World) -> usize {
    let mut done = 0;
    loop {
        let asks = world.take_asks();
        if asks.is_empty() {
            return done;
        }
        for (ticket, ask) in asks {
            world.answered(ticket, ask.perform());
            done += 1;
        }
    }
}

#[test]
fn a_server_reads_and_writes_a_file_at_once_when_it_takes_a_moment() {
    let (dir, mut world) = served("at-once");
    for n in 0..20 {
        assert!(window_call(&mut world, "again", vec![Value::Int(n)], &format!("w{n}")).ok());
    }
    // Of a disk that is quick, every write is done and recorded with its call; of one that is slow, some go off it.
    perform_all(&mut world);
    assert_eq!(world.read("done"), Some(&Value::Int(20)));
    assert_eq!(window_call(&mut world, "how_many", Vec::new(), "r1"), Outcome::Done(Value::Int(20)));
    assert!(world.take_asks().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

// Every call of a server waited while another program held the file, 5 s for each write.
#[test]
fn a_file_another_program_holds_holds_no_call_of_a_server_and_its_writes_keep_their_order() {
    let (dir, mut world) = served("held");
    let holder = rusqlite::Connection::open(dir.join("shop.db")).unwrap();
    holder.execute_batch("pragma busy_timeout = 0; begin immediate;").unwrap();
    let began = std::time::Instant::now();
    for n in [3, 1, 2] {
        assert!(window_call(&mut world, "again", vec![Value::Int(n)], &format!("w{n}")).ok());
    }
    // A read made after the three were answered reads what they wrote, so it waits for them, and holds no one.
    assert_eq!(window_call(&mut world, "how_many", Vec::new(), "r1"), Outcome::Waiting);
    assert!(began.elapsed() < std::time::Duration::from_secs(1), "{:?}", began.elapsed());
    // One write at a time is off the world, the first.
    let mut asks = world.take_asks();
    assert_eq!(asks.len(), 1);
    let releasing = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        holder.execute_batch("commit").unwrap();
    });
    let (ticket, ask) = asks.pop().expect("the first write");
    world.answered(ticket, ask.perform());
    releasing.join().expect("it ends");
    perform_all(&mut world);
    assert_eq!(world.read("done"), Some(&Value::Int(3)));
    let woken = world.take_woken();
    assert_eq!(woken.iter().map(|one| one.outcome.clone()).collect::<Vec<_>>(), [Outcome::Done(Value::Int(3))]);
    let db = rusqlite::Connection::open(dir.join("shop.db")).unwrap();
    let mut keys = db.prepare("select key from skelpy_done order by rowid").unwrap();
    let keys: Vec<String> = keys.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(keys, ["shop.exec|i:3", "shop.exec|i:1", "shop.exec|i:2"], "written in the order they were sent");
    let _ = std::fs::remove_dir_all(dir);
}

// A query that ran without end held the server for good.
#[test]
fn a_query_that_takes_long_goes_off_the_world_and_is_stopped_after_its_time() {
    let (dir, mut world) = served("heavy");
    let began = std::time::Instant::now();
    assert_eq!(window_call(&mut world, "heavy", Vec::new(), "h1"), Outcome::Waiting);
    assert!(began.elapsed() < std::time::Duration::from_secs(1), "{:?}", began.elapsed());
    assert_eq!(perform_all(&mut world), 1);
    let took = began.elapsed().as_secs();
    assert!((4..10).contains(&took), "{took} s");
    let woken = world.take_woken();
    assert_eq!(
        woken.iter().map(|one| one.outcome.clone()).collect::<Vec<_>>(),
        [Outcome::Failed("unavailable".into())]
    );
    assert!(world.logs.lines.join("\n").contains("ran for more than 5 s"), "{:?}", world.logs.lines);
    let _ = std::fs::remove_dir_all(dir);
}

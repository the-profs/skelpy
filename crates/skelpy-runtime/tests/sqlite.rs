//! A file of SQLite reached by a world, as the first build's tests of it held it (`test/databases.test.ts`): a read
//! answered inside the call and read as its record, a handle that reads and cannot write, a write once by its key that
//! a world started again without its memory does not do twice, a refused one that goes to `else`, a file another
//! writer holds tried again, and one that is not there failing the read.

use skelpy_core::check::program::Program;
use skelpy_core::value::{Currency, Value};
use skelpy_runtime::outside::sqlite::Sqlite;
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

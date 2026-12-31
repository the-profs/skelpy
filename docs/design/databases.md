# Design: connecting to a database

Status: built in part, released in 0.4.0: reads and writes of PostgreSQL, MySQL, and SQLite, and `skelpy check --db` (see [Databases](../reference.md#databases) in the reference). MongoDB is to come.

## The problem

Many applications start next to a database that already exists: customers in PostgreSQL, a catalog in MySQL, documents in MongoDB. Today `secret db = connect("memory://shop")` is the only connection, a stand-in for tests that keeps its rows in memory, and any other address does not compile. A language that cannot read and write those databases is a toy for that work.

The database is not the log (see [storage](storage.md)). It is another system, and the program talks to it as it talks to a payment provider: what it reads may change behind it, and what it writes happens outside the transaction of an effect.

## Declaring a connection

```sky
secret shop = postgres(env("SHOP_DATABASE_URL"))
secret legacy = mysql(env("LEGACY_URL"))
secret disk = sqlite("data/catalog.db")
secret docs = mongodb(env("MONGO_URL"), "catalog")
secret test_db = memory()
```

A connection is a secret: its address and password come from the environment, it is never sent to a window or written to the log, and only an effect that names it as a `secret` parameter uses it. A test gives a connection a database of its own, `database shop "create table ..."`, so tests need no server.

## Reading

```sky
record Product {
  id: Int
  name: Text
  price: Money[eur]
}

effect show_product(shop: secret, id: Int) -> Option[Product] {
  allow anyone
  shop.one[Product]("select id, name, price_cents as price from products where id = $1", id)
}

effect search(shop: secret, words: Text) -> List[Product] {
  allow anyone
  shop.query[Product]("select id, name, price_cents as price from products where name ilike $1 limit 50", "%{words}%")
}
```

- The SQL is a text literal, without holes. Values go in only as `$1`, `$2`. A command cannot be built from values, so there is no SQL injection. (This is the rule today.)
- `query[Kind]` gives `List[Kind]`, `one[Kind]` an `Option[Kind]`. Every row is checked against the record, column by column, as the server checks the arguments of a call: a `NULL` in a field that is not an `Option`, a number the kind of its field does not hold, or a missing column is a failure of the call, never a wrong value in the program. `Money` reads an integer number of cents, so no float enters (rule 15).
- A read has a limit: a query without `limit` reads at most 1000 rows and fails above it, so a screen cannot pull a whole table by mistake.
- An effect that queries waits on the outside, and may write shared state after. The wait comes before its transaction: every query comes before the first write, and a query after a write does not compile. What it read is kept in the event of the call. Another effect does not call it, a gate does not, and neither does an `else` or the `then` of a write, which follow what was done at once; what `after` and `every` run waits, and runs again later when the database did not answer ([outside](outside.md)).
- `skelpy check --db` asks the database to prepare each statement and compares its columns and values with the program, so a wrong column is found before the program runs. The address comes from the environment, as the server's does, and is never written on the command line, where a shell's history and `ps` would show the password.

### The kinds of data

The [kinds of data](data.md) are read from the columns that keep them, and a value is given as the same:

| Kind | PostgreSQL | MySQL | SQLite | Given as |
| --- | --- | --- | --- | --- |
| `Time` | `timestamptz`, or a `bigint` of milliseconds | `TIMESTAMP`, or a `BIGINT` of milliseconds | milliseconds, or its text with its zone | its milliseconds |
| `Duration` | a whole number of milliseconds | the same | the same | its milliseconds |
| `Date` | `date` | `DATE` | its text, `2026-12-25` | a day, and to SQLite its text |
| `TimeOfDay` | `time` | `TIME` | its text, `09:30` | a time, and to SQLite its text |
| `Zone` | its name, in a `text` | its name, in a `VARCHAR` | its name, a text | its name |
| `Bytes` | `bytea` | a `BLOB`, a `BINARY`, or a `VARBINARY` | a `BLOB` | its bytes |

- **A day or a time that is none is refused, and said as the database writes it.** PostgreSQL keeps `infinity` and days before the year 1 or after 9999, and MySQL, when it is not strict, `0000-00-00` and `2026-02-00`: none is a `Date`, and none is read as another day, or as one that is missing by an `Option`, which only a `NULL` is. So is the `24:00` that a `time` of PostgreSQL holds, and a `TIME` of MySQL past the day's end or below zero, which is a length of time and no hour of a day.
- **A `Time` is its milliseconds in a statement**, so one that compares it with a `timestamptz` writes `to_timestamp($1 / 1000.0)`, and with a `TIMESTAMP` of MySQL `from_unixtime($1 / 1000)`. A text that says no zone is of no instant, and is refused.
- **An `interval` and a `TIME` are not read as a `Duration`**: the month of an `interval` has no length, and the fractions of either are finer than a millisecond. The statement says the milliseconds it takes, `cast(extract(epoch from took) * 1000 as bigint)`, and gives them, `make_interval(secs => $1 / 1000.0)`; `skelpy check --db` says the form for each database.
- **A tuple, a map, a set, and a `Zoned` are no column and no value of a statement**, which the compiler says.
- **The stand-in keeps a value as a database does**: a `Time` and a `Duration` are their milliseconds in it, so a number finds them and they are read back as either, as in a file of SQLite.

## Writing

A write to the database must not happen twice and must not happen for an effect that did not commit. So it is a message, as a crossing is:

```sky
effect place(shop: secret, order: Id, total: Money[eur]) {
  allow anyone
  orders[order] <- Order { id: order, total: total, synced: false }
  after 0.ms shop.exec("insert into orders (id, total_cents) values ($1, $2)", order, total) key order then synced(order) else sync_failed(order)
}
```

- The `exec` is sent after the event is on disk, from the outbox, as a crossing is. It is retried after a failure of the network, with a growing wait.
- It runs once. The key goes into a table `skelpy_done (key, hash)` in the same database transaction as the statement: a key already there is not run again, and the same key with other arguments fails and runs `else`, as a crossing does. So the write is exactly once in the database, even though delivery is at least once.
- `then` and `else` are effects that the program names with their values, so the program records the outcome in its state. What the statement returned is not given to them (see the limits).
- MongoDB has no SQL. Its reads and writes are `docs.find[Product]("products", { name: words })` and `docs.insert("orders", { ... }) key order`, with the same rules: values only as values, rows checked against a record, writes once by key in a `skelpy_done` collection.

## Personal data

A value read from a database is personal only if the record that reads it says so. `forget` clears the log and the state, not the database. So a `personal` value is not written to a database: the compiler refuses it, and a program writes the person's `Id` and keeps what is personal in its own state, where `forget` reaches it. A program whose database must hold a person's data, and delete it on `forget`, needs a way to say so; that is an open question, below.

## How reads were built

A query that waits is not a promise inside the language: an effect is evaluated as it always is, and when it asks for rows that are not there yet, the call stops and is run again from its start once they are, with every row it has read so far. An effect that queries writes shared state only after its last query, so a run that stops has changed nothing, and running it again changes nothing but what it reads; it holds no row while it waits, reads the state as it is when it is run again, and commits once. The rows it read are kept for the call, so each query goes to the database once, and in the event of a call that writes, so a replay never asks. Queries that do not read each other's rows go to the database at once, each on a connection of its own, as [asks that go together](outside.md#asks-that-go-together) do. A call that does not query costs nothing more. The first build's `bench/query.ts` measured it, and `query` of the bench of the world measures it on the Rust build: the runtime's part of a call that waits for one row is about 0.1 ms, beside 0.07 ms for a call that commits a write, and a call that reads one row of a local PostgreSQL about 0.4 ms, 500 of them at once 50 ms. The bench fails when the runtime's part is more than six times a call that writes.

## How writes were built

The statement goes in the event as a message of the outbox, as a crossing does: `after` with the connection, the statement, the values, the key, `then` and `else`. The hash that goes with the key is of the statement and the values together, so the same key for another statement is another intention. Nothing else of crossings changed: the outbox, its order within an intention, the backoff, and the checkpoint carry a write as they carry a message.

What was decided, and why:

- **`then` is optional, `else` is not.** Without `then`, an event of the clock marks the message done, so a restart does not send it again. Without `else` a refused write would have nowhere to go.
- **Which errors are tried again.** The class of the SQLSTATE says it: 08 (connection), 40 (a race or a deadlock), 53 (resources), 57 (the server stopping, or a statement stopped for its time), 58 (the system), and 25006 (a replica that reads only). Every other error of the server is the statement's own and goes to `else`; an error that is not of the server, a connection that closed or never opened, is tried again. A connection that closed after the database committed is the case the key is for: the write is sent again, and the key answers that it was done.
- **A `then` that refuses.** The write is in the database and cannot be taken back by the language, so the message is done, and the server log says so. The program's `else` is for a write that did not happen.
- **How many at once.** A database takes so many writes at once, 8 for PostgreSQL, the size of the pool that writes. Without a bound, 500 writes queued at once waited for a connection longer than its 5 s and failed. The others wait in the outbox, and are not looked at until there is room, so each pass over the outbox is one walk and not one for each waiting write.
- **The key's table.** `skelpy_done (key text primary key, hash text, done_at timestamptz)` is made by the first write with `create table if not exists`. A database where the program may not create it is given it by its owner. The keys stay: a write sent after a long time is still known. A program that wants them gone deletes old rows itself, as it would any table.

Measured by the first build's `bench/query.ts`, and by `query` of `cargo bench -p skelpy-runtime --bench world` since. The runtime's part of a call that sends a write and of the `then` that records it is about 0.07 ms, beside 0.05 ms for a call that commits. Against a local PostgreSQL, 500 writes, each in its own transaction with its key, are sent and recorded in about 0.5 s; the driver alone does one in 0.14 ms with 8 at once, and the rest is the round trips of the transaction and the commit of each. The outbox was a cost found by measuring: finding the head of each intention walked the outbox once for each message, so 2000 queued writes took 28 s to drain. The heads are now found in one walk for each round of a pass, and the writes that wait for room are not looked at: 2000 take 1.5 s.

## How the check was built

`PREPARE` analyzes a statement without running it, in PostgreSQL as in MySQL, and `pg_prepared_statements` says the type the database chose for each value. The columns of a query are read by running it inside `select * from (...) limit 0` with each value NULL: it reads no row, and the answer names each column, its type, and the table and column it comes from, whose `not null` is read from `pg_attribute`. All of it happens in a transaction of the pool that reads only, so a write that is checked is never run. The comparison itself, `problemsOf`, is a function of the program and of what the database said, and is tested without a database.

## How SQLite was built

SQLite answers at once, most often (below), `bun:sqlite` in the first build as the engine compiled into the Rust build does, so the driver gives its rows and its answer to a write without a promise: the call runs through, and a write is recorded by its `then` in the same turn. A read of a file on the same machine is a few microseconds, which is less than a turn of the event loop, so there was no reason to wait for it. The rule that an effect queries before it writes is kept for SQLite all the same, so a program's effects mean the same thing against either database, and a program can move from one to the other without a change of shape.

SQLite has fewer kinds than the language. A `Bool` is 0 or 1, which the driver says, and the row check takes it for SQLite only; a `Time` is milliseconds; an `Id` is 16 bytes or the text of a uuid; a `Date` is its text, in the order of the days, whatever type its column says. The name of a type says little in SQLite: `DATE` and `TIMESTAMP` are columns of numbers to it, which keep a text as it is given, so `skelpy check --db` reads the name as what its owner meant, and leaves what each row holds to the row check. A text SQLite holds that is not UTF-8 is bytes, and never another text. Its error codes say which errors pass: `SQLITE_BUSY`, `LOCKED`, `IOERR`, `FULL`, `CANTOPEN`, `READONLY`, and `PROTOCOL` are tried again, and any other is the statement's own. The table of keys is made by the first write that gets the file, and not before: a first write that found the file busy left no handle that believed it was made, which a test caught.

Measured by the first build's `bench/query.ts` on a file in WAL mode: a call that reads one row costs about 0.02 ms in all, less than the runtime's part of a call that waits for PostgreSQL; a write with its key, and the `then` that records it, about 0.33 ms, most of it SQLite's commit on disk, which the file's owner sets.

A statement that is two was found while testing SQLite: `bun:sqlite` prepares the first statement of a text and leaves the rest unread, so a write of `insert ...; delete ...` would have run its insert only, without a word. PostgreSQL refuses such a text. The compiler now refuses a `;` that is not inside quotes and not at the end, for every database.

A server no longer runs every statement of SQLite on its own thread. A file another program held blocked every call for the 5 s a write waits for it, and again at each write; a query that ran long blocked them for as long as it ran, with no end to it. Handing each statement to another thread would cost the quick ones, which are nearly all, a wait and a second run of their call. So a statement is run in the call first, waiting for no other writer and stopped after 2 ms by SQLite's progress handler, with nothing of it done; only then is it run again off the thread, from a pool as PostgreSQL's, where it may wait 5 s for the file and run for 5 s. A write's sync to a slow disk cannot be stopped, so a write that took more than 3 ms sends the ones after it off the thread until one is quick again. What was promised holds: one write of a file is off the thread at a time and the next waits for it, so the file sees them in the order they were sent; and a read made meanwhile waits for the writes sent before it, so a window that was answered reads what it wrote.

The writes that the calls of a server's turn send to one file are one transaction, found by [the comparison](../compare.md) of step E4, where `projects/courses` tells a registry of SQLite each student it admits. Each write was a transaction of its own and waited for the disk alone, on the thread the calls run on: sixteen admissions in a turn were sixteen waits. A round of delivery now goes through its messages first, and the writes it found for a file are then made together, each under a savepoint of its own, so one that the file refuses is undone alone and says so, and all in one commit, with one wait. A write is taken into the transaction only while the 2 ms a statement may hold the thread have not passed since it began, and at most 32 of a round; the others are made as before, each by its own message. Nothing is recorded of a write before the commit that holds it, each is still done once by its key, and the file sees them in the order they were sent. Whether the next write is made in the turn or off the thread is decided by what one write alone would have taken, the transaction and its wait for the disk without the other writes, so a transaction that is long because it holds many does not send the next write off the thread.

## How MySQL was built

What Bun's client says of MySQL was read first, from a MySQL 8.4 in CI: a number comes as a `bigint` when asked, a `BOOLEAN` as 0 or 1, a `binary(16)` as bytes, a `DECIMAL` as text, and each column of an answer, even an empty one, has its type and its flags, whose first bit is `NOT NULL`. An error of the server has its number and its SQLSTATE. So the driver is the PostgreSQL one with three differences. A statement is written once, with `$1`, and given to MySQL with `?` and its values in the order it uses them, `$1` twice being given twice; a `$` inside quotes is left alone. A read is kept from writing by its form, not by its session: MySQL refuses a statement that writes inside `select * from (...)`, and `MAX_EXECUTION_TIME` stops it, with no state left on the connection. And the key goes in with `on duplicate key update`, which says by the rows it touched whether the key was there, where `insert ignore` would also have turned a key too long for its column into a warning and cut it.

An `Id` was the one finding of the first run in CI: it was given as the text of a uuid, and a `binary(16)` column, which is how MySQL keeps a uuid, did not match it. It is given as 16 bytes to MySQL and to SQLite, and as a `uuid` to PostgreSQL.

A day and a time come in MySQL's binary form as their parts, those at the end that are zero left out, so `0000-00-00` comes as no part at all; the client once read that as the start of 1970, and now says what it is. Whether a column holds bytes is its character set, 63: the flag that calls a column binary is on a text too, when its collation compares bytes.

## How it is built

1. A driver interface: open a pool, prepare, run a read with parameters, run a write in a transaction with its key, describe a query's columns, close. `memory()` is the first implementation, the one of today, extended to the same interface.
2. PostgreSQL, through Bun's built-in `Bun.SQL` in the first build, and through a client of its own in the Rust build (`crates/skelpy-runtime/src/outside/`), so the binary still needs nothing installed. Tests run against a real PostgreSQL in CI (a service container) and locally when one is there.
3. The language: `postgres(...)`, `query[Kind]`, `one[Kind]`, `exec` as a message, the row check, the limit, `skelpy check --db`.
4. MySQL and SQLite, through the same `Bun.SQL` and `bun:sqlite` in the first build, and in the Rust build through a client of its own for MySQL and SQLite compiled into the binary.
5. MongoDB: a decision is open, below.

## MongoDB: the decision that is open

MongoDB has no SQL, and no protocol the runtime speaks. There are three ways, and the choice is the owner's, since the first would be the runtime's first dependency.

1. **The official driver, `mongodb`, bundled into the binary.** `skelpy build` compiles the runtime into one file, so a user still installs nothing; the repository gains a dependency of the runtime, its lockfile, and its updates. It speaks every topology (a replica set, its elections, `mongodb+srv`), every way to sign in, and TLS, and is what MongoDB tests. Its size in the binary is to be measured; it is a few megabytes of JavaScript.
2. **A client of our own**, of the wire protocol: BSON, `OP_MSG`, SCRAM to sign in, TLS, a pool, and the discovery of a replica set. Each is written down, and the first two are small; discovery and failover are where clients spend years. A mistake there loses writes or reads from a node that is behind.
3. **No MongoDB in the language**, and a program reaches it through a gate: its own small service that speaks HTTP. This keeps the runtime as it is and puts the work on each program.

Proposed: the first, with the dependency pinned and its size measured before it lands, since a driver that is wrong about a replica set is a database that loses data, and that is the one thing a language for this work must not do. The syntax stays as it is written above: `docs.find[Product]("products", { name: words })` reads documents checked against a record, and `after 0.ms docs.insert("orders", { ... }) key order then ... else ...` writes once by key, with the key in a `skelpy_done` collection in the same transaction, which MongoDB has on a replica set.

## Open questions

- How a program writes a person's data to a database it owns and deletes it when the person is forgotten. Proposed: an effect that runs on `forget` with the person's `Id`, whose writes are messages like any other, so the delete is done once; and only then may a `personal` value be written.
- Whether a read may happen inside a transaction when the database is the same machine and fast. Proposed: no. A read that waits holds no lock, and the rule stays one rule.
- How a schema change in the database is noticed. Proposed: `skelpy check --db` in CI, and the row check at run time.

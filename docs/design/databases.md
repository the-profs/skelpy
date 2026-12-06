# Design: connecting to a database

Status: reads from PostgreSQL are built (see Databases in the reference). Writes as messages, `skelpy check --db`, and the other databases are to come.

## The problem

Many applications start next to a database that already exists: customers in PostgreSQL, a catalog in MySQL, documents in MongoDB. Today `secret db = connect("memory://shop")` is the only connection, a stand-in for tests that keeps its rows in memory, and any other address does not compile. A language that cannot read and write those databases is a toy for that work.

The database is not the log (see [storage](storage.md)). It is another system, and the program talks to it as it talks to a payment provider: what it reads may change behind it, and what it writes happens outside the transaction of an effect.

## Declaring a connection

```sky
secret shop = postgres(env("SHOP_DATABASE_URL"))
secret legacy = mysql(env("LEGACY_URL"))
secret local = sqlite("data/catalog.db")
secret docs = mongodb(env("MONGO_URL"), "catalog")
secret test_db = memory()
```

A connection is a secret: its address and password come from the environment, it is never sent to a window or written to the log, and only an effect that names it as a `secret` parameter uses it. A program's tests swap a connection for `memory()` with `with shop = memory()` in the test, so tests need no server.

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
- `query[Kind]` gives `List[Kind]`, `one[Kind]` an `Option[Kind]`. Every row is checked against the record, column by column, as the server checks the arguments of a call: a `NULL` in a field that is not an `Option`, a number too large for an `Int`, or a missing column is a failure of the call, never a wrong value in the program. `Money` reads an integer number of cents, so no float enters (rule 15).
- A read has a limit: a query without `limit` reads at most 1000 rows and fails above it, so a screen cannot pull a whole table by mistake.
- An effect that queries waits on the outside. It does not write shared state (the rule today: an effect is a transaction or a wait, never both). What it read reaches the state through an effect it calls with `after`, which is a transaction.
- `skelpy check --db shop=postgres://...` asks the database to prepare each query and compares its columns with the record, so a wrong column is found before the program runs.

## Writing

A write to the database must not happen twice and must not happen for an effect that did not commit. So it is a message, as a crossing is:

```sky
effect place(order: Id, total: Money[eur]) {
  allow anyone
  orders[order] <- Order { id: order, total: total, synced: false }
  after 0.ms shop.exec("insert into orders (id, total_cents) values ($1, $2)", order, total) key order else sync_failed(order)
}
```

- The `exec` is sent after the event is on disk, from the outbox, as a crossing is. It is retried after a failure of the network, with a growing wait.
- It runs once. The key goes into a table `skelpy_done (key, hash)` in the same database transaction as the statement: a key already there is not run again, and the same key with other arguments fails and runs `else`, as a crossing does. So the write is exactly once in the database, even though delivery is at least once.
- `then` and `else` are effects that take what the statement returned, so the program records the outcome in its state.
- MongoDB has no SQL. Its reads and writes are `docs.find[Product]("products", { name: words })` and `docs.insert("orders", { ... }) key order`, with the same rules: values only as values, rows checked against a record, writes once by key in a `skelpy_done` collection.

## Personal data

A value read from a database is personal only if the record that reads it says so. `forget` clears the log and the state, not the database: the program decides what a forget does there, with an effect on `forget` that sends the deletes as messages. The reference will say this plainly, since it is the program's duty and not the language's.

## How reads were built

A query that waits is not a promise inside the language: an effect is evaluated as it always is, and when it asks for rows that are not there yet, the call stops and is run again from its start once they are, with every row it has read so far. An effect that queries writes no shared state, so running it again changes nothing but what it reads; the rows it read are kept for the call, so each query goes to the database once. A call that does not query costs nothing more. `bench/query.ts` measures it: the runtime's part of a call that waits for one row is about 0.1 ms, beside 0.07 ms for a call that commits a write, and a call that reads one row of a local PostgreSQL about 0.4 ms, 500 of them at once 50 ms. The bench fails when the runtime's part is more than six times a call that writes.

## How it is built

1. A driver interface: open a pool, prepare, run a read with parameters, run a write in a transaction with its key, describe a query's columns, close. `memory()` is the first implementation, the one of today, extended to the same interface.
2. PostgreSQL, through Bun's built-in `Bun.SQL`, so the binary still needs nothing installed. Tests run against a real PostgreSQL in CI (a service container) and locally when one is there.
3. The language: `postgres(...)`, `query[Kind]`, `one[Kind]`, `exec` as a message, the row check, the limit, `skelpy check --db`.
4. MySQL and SQLite, through the same `Bun.SQL` and `bun:sqlite`.
5. MongoDB, through its official driver, which would be the first dependency of the runtime. That decision is made when we get there.

## Open questions

- Whether a read may happen inside a transaction when the database is the same machine and fast. Proposed: no. A read that waits holds no lock, and the rule stays one rule.
- How a schema change in the database is noticed. Proposed: `skelpy check --db` in CI, and the row check at run time.

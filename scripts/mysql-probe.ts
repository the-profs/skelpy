// What Bun's client says of MySQL: column metadata, errors, transactions. Run once in CI to build the driver.
const url = process.env.SKELPY_TEST_MYSQL!;
const sql = new Bun.SQL(url);
const show = (label: string, value: unknown) => console.log(label, JSON.stringify(value, (_k, v) => (typeof v === "bigint" ? `${v}n` : v)));
await sql.unsafe("drop table if exists probe");
await sql.unsafe("create table probe (id bigint primary key, name varchar(50) not null, price decimal(10,2), ok boolean not null, at datetime(3), u binary(16), m enum('Happy','Sad'))");
await sql.unsafe("insert into probe values (1, 'a', 1.50, true, '2026-12-06 10:00:00.000', unhex('00000000000000000000000000000001'), 'Happy')");
const rows: any = await sql.unsafe("select * from (select id, name, price, ok, at, u, m from probe where id = ?) as s limit 2", [1]);
show("rows", rows);
show("keys", Object.keys(rows));
show("columns", rows.columns);
show("statement", rows.statement);
const empty: any = await sql.unsafe("select * from (select id, name from probe where id = ?) as s limit 0", [null]);
show("empty columns", empty.columns);
try { await sql.unsafe("insert into probe (id, name, ok) values (1, 'b', true)"); } catch (e: any) { show("dup", { name: e.name, code: e.code, errno: e.errno, sqlState: e.sqlState, keys: Object.keys(e), message: e.message }); }
try { await sql.unsafe("select nope from probe"); } catch (e: any) { show("nocol", { code: e.code, errno: e.errno, sqlState: e.sqlState, message: e.message }); }
try { await sql.unsafe("select * from (insert into probe values (2)) as s"); } catch (e: any) { show("write in subquery", { code: e.code, errno: e.errno, message: e.message }); }
try { await sql.unsafe("prepare skelpy_check from 'select nope from probe'"); } catch (e: any) { show("prepare bad", { code: e.code, errno: e.errno, message: e.message }); }
try { await sql.unsafe("prepare skelpy_check from 'select id from probe where id = ?'"); show("prepare ok", true); await sql.unsafe("deallocate prepare skelpy_check"); } catch (e: any) { show("prepare err", { code: e.code, errno: e.errno, message: e.message }); }
const r = await sql.begin(async (tx: any) => { const a: any = await tx.unsafe("insert ignore into probe (id, name, ok) values (?, ?, ?)", [1, "x", true]); return { affected: a.affectedRows, count: a.count, keys: Object.keys(a) }; });
show("insert ignore", r);
const timed: any = await sql.unsafe("select /*+ MAX_EXECUTION_TIME(1000) */ * from (select id from probe) as s limit 5");
show("hint", timed.length);
try { await sql.unsafe("select /*+ MAX_EXECUTION_TIME(100) */ sleep(2) as z"); show("sleep", "no error"); } catch (e: any) { show("timeout", { code: e.code, errno: e.errno, message: e.message }); }
const bad = new Bun.SQL(url.replace(/:\d+\//, ":3999/"), { connectionTimeout: 2 } as never);
try { await bad.unsafe("select 1"); } catch (e: any) { show("conn", { name: e.name, code: e.code, errno: e.errno, message: e.message }); }
await sql.unsafe("drop table probe");
await sql.close();

// A PostgreSQL database, through Bun's own client, so the binary needs nothing installed. Reads and writes go through
// two pools. Every session of the pool that reads is read-only, so a query that writes is refused by the database
// itself. The pool that writes is opened by the first write and runs each one in a transaction with its key. In both,
// a statement that runs longer than its time is stopped by the database.
import { DONE_TABLE, paramCell, WriteError, type Driver, type Row, type Written } from "./driver.ts";
import type { Value } from "../value/value.ts";

export type PostgresOptions = { max?: number; writers?: number; statementMs?: number; connectMs?: number };

// The errors of the server after which the same write may succeed: the connection (08), a transaction that lost a
// race or a deadlock (40), resources (53), the server stopping or a statement stopped for its time (57), the system
// (58), and a server that reads only, as a replica is until it is promoted (25006).
const RETRY = /^(08|40|53|57|58)|^25006$/;

export function postgresDriver(url: string, options: PostgresOptions = {}): Driver {
  const open = (readOnly: boolean, max: number) =>
    new Bun.SQL({
      url,
      // An Int is 64 bits, so a bigint column comes back whole and not as a text or a float.
      bigint: true,
      max,
      connectionTimeout: Math.ceil((options.connectMs ?? 5000) / 1000),
      connection: {
        ...(readOnly ? { default_transaction_read_only: "on" } : {}),
        statement_timeout: String(options.statementMs ?? 5000),
        application_name: "skelpy",
      },
    });
  const reader = open(true, options.max ?? 10);
  let writer: ReturnType<typeof open> | null = null;
  let table: Promise<void> | null = null;

  const failure = (err: unknown): WriteError => {
    const error = err as { code?: string; errno?: string; message?: string };
    const message = error?.message ?? String(err);
    // A server error has its SQLSTATE; anything else is the connection, which may come back.
    if (error?.code !== "ERR_POSTGRES_SERVER_ERROR") return new WriteError(message, true);
    return new WriteError(`${message} (${error.errno})`, RETRY.test(error.errno ?? ""));
  };

  return {
    writers: options.writers ?? 8,
    async read(text: string, params: Value[], limit: number): Promise<Row[]> {
      // One more row than the limit is asked for, so a query that would give more is known and refused.
      const rows = (await reader.unsafe(`select * from (${text}) as skelpy_rows limit ${limit + 1}`, params.map(paramCell) as never[])) as Row[];
      return Array.from(rows, (row) => ({ ...row }));
    },
    async exec(text: string, params: Value[], key: string, hash: string): Promise<Written> {
      try {
        writer ??= open(false, options.writers ?? 8);
        const sql = writer;
        const made = (table ??= sql
          .unsafe(`create table if not exists ${DONE_TABLE} (key text primary key, hash text not null, done_at timestamptz not null default now())`)
          .then(() => undefined));
        // A table that could not be made is tried again by the next write.
        await made.catch((err: unknown) => {
          table = null;
          throw err;
        });
        return (await sql.begin(async (tx: typeof sql) => {
          // The key goes in with the statement. One that is there already was done, by this server before it
          // stopped or by another: the statement is not run again.
          const fresh = await tx.unsafe(`insert into ${DONE_TABLE} (key, hash) values ($1, $2) on conflict (key) do nothing returning key`, [key, hash]);
          if (fresh.length === 0) {
            const [row] = (await tx.unsafe(`select hash from ${DONE_TABLE} where key = $1`, [key])) as { hash: string }[];
            return row?.hash === hash ? "done" : "conflict";
          }
          await tx.unsafe(text.trim().replace(/;\s*$/, ""), params.map(paramCell) as never[]);
          return "done";
        })) as Written;
      } catch (err) {
        throw err instanceof WriteError ? err : failure(err);
      }
    },
    async close() {
      await Promise.all([reader.close(), writer?.close()]);
    },
  };
}

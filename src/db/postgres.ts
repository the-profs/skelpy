// A PostgreSQL database, through Bun's own client, so the binary needs nothing installed. The connections of this
// pool read only: every session is read-only, so a query that writes is refused by the database itself, and a
// statement that runs longer than its time is stopped there too.
import { paramCell, type Driver, type Row } from "./driver.ts";
import type { Value } from "../value/value.ts";

export type PostgresOptions = { max?: number; statementMs?: number; connectMs?: number };

export function postgresDriver(url: string, options: PostgresOptions = {}): Driver {
  const sql = new Bun.SQL({
    url,
    // An Int is 64 bits, so a bigint column comes back whole and not as a text or a float.
    bigint: true,
    max: options.max ?? 10,
    connectionTimeout: Math.ceil((options.connectMs ?? 5000) / 1000),
    connection: {
      default_transaction_read_only: "on",
      statement_timeout: String(options.statementMs ?? 5000),
      application_name: "skelpy",
    },
  });
  return {
    async read(text: string, params: Value[], limit: number): Promise<Row[]> {
      // One more row than the limit is asked for, so a query that would give more is known and refused.
      const rows = (await sql.unsafe(`select * from (${text}) as skelpy_rows limit ${limit + 1}`, params.map(paramCell) as never[])) as Row[];
      return Array.from(rows, (row) => ({ ...row }));
    },
    async close() {
      await sql.close();
    },
  };
}

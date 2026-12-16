// A MySQL database, through Bun's own client, as PostgreSQL is. MySQL marks a value with `?` and not `$1`, so a
// statement is written as for PostgreSQL and turned into MySQL's form here, its values in the order they are used.
// A read runs inside `select * from (...)`, where MySQL takes no statement that writes, and with a time after which
// MySQL stops it. A write runs in a transaction with its key.
import { DONE_TABLE, paramCell, WriteError, type Driver, type Row, type Written } from "./driver.ts";
import type { Column, Description } from "./check.ts";
import type { Value } from "../value/value.ts";

export type MysqlOptions = { max?: number; writers?: number; statementMs?: number; connectMs?: number };

// A statement with `$1`, `$2`, as the language writes it, in MySQL's form: each `$n` outside quotes becomes `?`, and
// `order` says which value goes at each `?`. A `$n` used twice is given twice.
export function mysqlForm(sql: string): { text: string; order: number[] } {
  let text = "";
  const order: number[] = [];
  let quote = "";
  for (let i = 0; i < sql.length; i++) {
    const c = sql[i]!;
    if (quote) {
      text += c;
      if (c === "\\" && i + 1 < sql.length) text += sql[++i]!;
      else if (c === quote) quote = "";
      continue;
    }
    if (c === "'" || c === '"' || c === "`") {
      quote = c;
      text += c;
      continue;
    }
    const number = c === "$" ? /^\d+/.exec(sql.slice(i + 1)) : null;
    if (number) {
      order.push(Number(number[0]) - 1);
      text += "?";
      i += number[0].length;
      continue;
    }
    text += c;
  }
  return { text, order };
}

// The errors of the server after which the same write may succeed: a lock waited for too long (1205), a deadlock
// (1213), too many connections (1040), a server that is read-only for now (1290, 1836), one that is stopping (1053),
// and a statement stopped (1317). An error that is not of the server is the connection's.
const RETRY = new Set([1205, 1213, 1040, 1290, 1836, 1053, 1317]);

// The kinds of MySQL's columns, said with the names `skelpy check --db` knows, from the type and the flags MySQL
// sends with each column.
function kindOf(column: { type: number; flags: number; length: number }): string {
  const binary = (column.flags & 128) !== 0;
  switch (column.type) {
    case 1:
      return column.length === 1 ? "boolean" : "smallint";
    case 2:
      return "smallint";
    case 3:
    case 9:
      return "integer";
    case 8:
      return "bigint";
    case 0:
    case 246:
      return "numeric";
    case 4:
    case 5:
      return "double precision";
    case 7:
      return "timestamp with time zone";
    case 12:
      return "timestamp without time zone";
    case 10:
      return "date";
    case 245:
      return "json";
    case 15:
    case 252:
    case 253:
    case 254:
      return binary ? "bytea" : "text";
    default:
      return "";
  }
}

// The address without `sslrootcert`, and the authority it names given as Bun takes it: Bun reads it from the address
// of PostgreSQL, and not from one of MySQL, where it would be no authority at all. Given so, it holds a mode below
// `verify-ca` to `verify-full`, as the address of PostgreSQL does.
function withAuthority(url: string): { url: string; tls?: { ca: ReturnType<typeof Bun.file> } } {
  const parsed = new URL(url);
  const roots = parsed.searchParams.get("sslrootcert");
  if (!roots) return { url };
  parsed.searchParams.delete("sslrootcert");
  return { url: parsed.href, tls: { ca: Bun.file(roots) } };
}

export function mysqlDriver(url: string, options: MysqlOptions = {}): Driver {
  const statementMs = options.statementMs ?? 5000;
  const address = withAuthority(url);
  const open = (max: number) =>
    new Bun.SQL({
      ...address,
      // An Int is 64 bits, so a bigint column comes back whole and not as a float.
      bigint: true,
      max,
      connectionTimeout: Math.ceil((options.connectMs ?? 5000) / 1000),
    } as never) as InstanceType<typeof Bun.SQL>;
  const reader = open(options.max ?? 10);
  let writer: ReturnType<typeof open> | null = null;
  let table: Promise<void> | null = null;
  const values = (order: number[], params: Value[]) => order.map((n) => paramCell(params[n] ?? { t: "none" }, true));

  const failure = (err: unknown): WriteError => {
    const error = err as { code?: string; errno?: number; message?: string };
    const message = error?.message ?? String(err);
    if (error?.code !== "ERR_MYSQL_SERVER_ERROR" && error?.code !== "ERR_MYSQL_SYNTAX_ERROR") return new WriteError(message, true);
    return new WriteError(`${message} (${error.errno})`, RETRY.has(error.errno ?? 0));
  };

  return {
    writers: options.writers ?? 8,
    // A BOOLEAN of MySQL is a TINYINT, 0 or 1, and an Id is kept as binary(16).
    cells: { boolFromInt: true, idAsBytes: true },
    async read(sql: string, params: Value[], limit: number): Promise<Row[]> {
      const { text, order } = mysqlForm(sql.trim().replace(/;\s*$/, ""));
      const rows = (await reader.unsafe(`select /*+ MAX_EXECUTION_TIME(${statementMs}) */ * from (${text}) as skelpy_rows limit ${limit + 1}`, values(order, params) as never[])) as Row[];
      return Array.from(rows, (row) => ({ ...row }));
    },
    async exec(sql: string, params: Value[], key: string, hash: string): Promise<Written> {
      try {
        writer ??= open(options.writers ?? 8);
        const db = writer;
        const made = (table ??= db
          .unsafe(`create table if not exists ${DONE_TABLE} (\`key\` varchar(760) primary key, hash char(64) not null, done_at datetime(3) not null)`)
          .then(() => undefined));
        await made.catch((err: unknown) => {
          table = null;
          throw err;
        });
        const { text, order } = mysqlForm(sql.trim().replace(/;\s*$/, ""));
        return (await db.begin(async (tx: typeof db) => {
          // A key that is there already changes nothing, and says so: no row is affected. Any other mistake, a key
          // too long for its column, is an error, and not a warning that would cut it.
          const fresh = (await tx.unsafe(`insert into ${DONE_TABLE} (\`key\`, hash, done_at) values (?, ?, now(3)) on duplicate key update \`key\` = \`key\``, [key, hash])) as unknown as { affectedRows?: number };
          if (!fresh.affectedRows) {
            const [row] = (await tx.unsafe(`select hash from ${DONE_TABLE} where \`key\` = ?`, [key])) as { hash: string }[];
            return row?.hash === hash ? "done" : "conflict";
          }
          await tx.unsafe(text, values(order, params) as never[]);
          return "done";
        })) as Written;
      } catch (err) {
        throw err instanceof WriteError ? err : failure(err);
      }
    },
    async describe(sql: string, write: boolean): Promise<Description> {
      const { text, order } = mysqlForm(sql.trim().replace(/;\s*$/, ""));
      return (await reader.begin(async (tx: typeof reader) => {
        // PREPARE analyzes the statement without running it. It is given through a variable, so it is not quoted.
        await tx.unsafe("set @skelpy_check = ?", [text]);
        await tx.unsafe("prepare skelpy_check from @skelpy_check");
        await tx.unsafe("deallocate prepare skelpy_check");
        const params = Array.from({ length: Math.max(0, ...order.map((n) => n + 1)) }, () => "");
        if (write) return { params, columns: [], boolFromInt: true, dialect: "mysql" };
        const result = (await tx.unsafe(`select * from (${text}) as skelpy_rows limit 0`, order.map(() => null) as never[])) as unknown as { columns?: { name: string; type: number; flags: number; length: number }[] };
        const columns = (result.columns ?? []).map((column): Column => ({ name: column.name, type: kindOf(column), nullable: (column.flags & 1) === 0 }));
        return { params, columns, boolFromInt: true, dialect: "mysql" };
      })) as Description;
    },
    async close() {
      await Promise.all([reader.close(), writer?.close()]);
    },
  };
}

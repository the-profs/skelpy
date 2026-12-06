// A database of SQLite, a file on this machine, through Bun's own `bun:sqlite`, so the binary needs nothing installed.
// It answers at once: a read runs inside the call, as a read of the memory stand-in does, and a write is answered
// when it is sent. The file is opened twice. The handle that reads is read-only, so a query that writes is refused by
// SQLite itself; the handle that writes runs each write in a transaction with its key.
import { Database, type Statement as Prepared } from "bun:sqlite";
import { mkdtempSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { DONE_TABLE, paramCell, WriteError, type Driver, type Row, type Written } from "./driver.ts";
import type { Column, Description } from "./check.ts";
import type { Value } from "../value/value.ts";

// The errors after which the same write may succeed: another writer holds the file, the disk failed or is full, the
// file could not be opened, or it is read-only for now. Any other error is the statement's own.
const RETRY = /^SQLITE_(BUSY|LOCKED|IOERR|FULL|CANTOPEN|READONLY|PROTOCOL)/;

// The kinds of SQLite, said with the names `skelpy check --db` knows. A column declared with no type, or computed,
// has none, and is left to the row check.
function kindOf(declared: string | null): string {
  const type = (declared ?? "").toUpperCase();
  if (!type) return "";
  if (type.includes("INT")) return "bigint";
  if (type.includes("BOOL")) return "boolean";
  if (type.includes("UUID")) return "uuid";
  if (type.includes("CHAR") || type.includes("CLOB") || type.includes("TEXT")) return "text";
  if (type.includes("BLOB")) return "bytea";
  if (type.includes("REAL") || type.includes("FLOA") || type.includes("DOUB")) return "double precision";
  return "numeric";
}

export function sqliteDriver(path: string, options: { busyMs?: number } = {}): Driver {
  let reader: Database | null = null;
  let writer: Database | null = null;
  let tableMade = false;
  const statements = new Map<string, Prepared>();
  const writes = new Map<string, Prepared>();
  const open = (readonly: boolean) => {
    // A file that is not there is not made: a program connects to a database that is, and its tables are its owner's.
    const db = new Database(path, readonly ? { readonly: true, safeIntegers: true } : { readwrite: true, create: false, safeIntegers: true });
    db.run(`pragma busy_timeout = ${options.busyMs ?? 5000}`);
    return db;
  };
  const prepared = (db: Database, text: string): Prepared => {
    let found = statements.get(text);
    if (!found) {
      found = db.prepare(text);
      statements.set(text, found);
    }
    return found;
  };
  const failure = (err: unknown): WriteError => {
    const error = err as { code?: string; message?: string };
    return new WriteError(`${error?.message ?? String(err)}${error?.code ? ` (${error.code})` : ""}`, RETRY.test(error?.code ?? ""));
  };
  return {
    // A Bool of SQLite is a whole number, 0 or 1.
    cells: { boolFromInt: true, idAsBytes: true },
    read(text: string, params: Value[], limit: number): Row[] {
      reader ??= open(true);
      const statement = prepared(reader, `select * from (${text.trim().replace(/;\s*$/, "")}) limit ${limit + 1}`);
      return statement.all(...(params.map((param) => paramCell(param, true)) as never[])) as Row[];
    },
    exec(text: string, params: Value[], key: string, hash: string): Written {
      try {
        writer ??= open(false);
        const db = writer;
        // The table of keys is made by the first write that gets the file; one that found it busy leaves it to the next.
        if (!tableMade) {
          db.run(`create table if not exists ${DONE_TABLE} (key text primary key, hash text not null, done_at integer not null)`);
          tableMade = true;
        }
        const ready = (sql: string): Prepared => {
          let found = writes.get(sql);
          if (!found) {
            found = db.prepare(sql);
            writes.set(sql, found);
          }
          return found;
        };
        const insert = ready(`insert into ${DONE_TABLE} (key, hash, done_at) values (?1, ?2, ?3) on conflict (key) do nothing`);
        const known = ready(`select hash from ${DONE_TABLE} where key = ?1`);
        const statement = ready(text.trim().replace(/;\s*$/, ""));
        // `immediate` takes the lock of the file when it begins, so two writers never both find a key missing.
        return db
          .transaction((): Written => {
            if (insert.run(key, hash, BigInt(Date.now())).changes === 0) {
              const row = known.get(key) as { hash: string } | null;
              return row?.hash === hash ? "done" : "conflict";
            }
            statement.run(...(params.map((param) => paramCell(param, true)) as never[]));
            return "done";
          })
          .immediate();
      } catch (err) {
        throw failure(err);
      }
    },
    async describe(text: string, write: boolean): Promise<Description> {
      reader ??= open(true);
      // Preparing a statement analyzes it and runs nothing. A query is prepared as it is read, inside its limit.
      const plain = text.trim().replace(/;\s*$/, "");
      const statement = reader.prepare(write ? plain : `select * from (${plain}) limit 1`);
      const declared = (statement as unknown as { declaredTypes?: (string | null)[] }).declaredTypes ?? [];
      const columns: Column[] = write ? [] : statement.columnNames.map((name, i) => ({ name, type: kindOf(declared[i] ?? null), nullable: null }));
      const params = Array.from({ length: statement.paramsCount }, () => "");
      statement.finalize();
      return { params, columns, boolFromInt: true };
    },
    close() {
      for (const statement of [...statements.values(), ...writes.values()]) statement.finalize();
      statements.clear();
      writes.clear();
      reader?.close();
      writer?.close();
      reader = writer = null;
      tableMade = false;
    },
  };
}

// A database of SQLite for one test: a file of its own in a new folder, made by the statements the test gives, and
// removed when the test ends. It is a file and not one in memory, since the driver opens it twice.
export function testDatabase(sql: string): { driver: Driver; remove: () => void } {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-test-db-"));
  const path = join(dir, "test.db");
  try {
    const made = new Database(path, { create: true });
    try {
      made.exec(sql);
    } finally {
      made.close();
    }
  } catch (err) {
    rmSync(dir, { recursive: true, force: true });
    throw err;
  }
  const driver = sqliteDriver(path);
  return {
    driver,
    remove: () => {
      void driver.close?.();
      rmSync(dir, { recursive: true, force: true });
    },
  };
}

// The key of each person, and what the log keeps of a person's values on disk: each `personal` value sealed with its
// subject's key (docs/design-limits.md, rule 14). The keys are kept apart from the log, in `<log>.keys`, which a copy
// of the log does not take, so `forget`, which deletes a key, makes every copy and backup of that person's values
// unreadable at once. A key also seals a person's values in the hash of a crossing's arguments.
import { Database } from "bun:sqlite";
import { createCipheriv, createDecipheriv, createHash, randomBytes } from "crypto";
import { chmodSync, existsSync } from "fs";
import { decode, encode } from "../value/codec.ts";
import { idKey, mapChanged, type Value } from "../value/value.ts";

export type KeyStore = {
  // The key of a person, by the hex of their id, or undefined when they have none or were forgotten.
  get(subject: string): string | undefined;
  // The key of a person, made and kept. A store on disk writes the keys it made at the next `sync`, which the log
  // calls before it makes a commit durable, so a commit that needs a key is never on disk without it.
  make(subject: string): string;
  sync(): void;
  // A key brought from a log written before the keys were kept apart, kept unless the person has one.
  adopt(subject: string, key: string): void;
  // A forget of these people is about to be written as the event `seq`: said on disk first, so that a crash between
  // the log and the keys leaves the keys of a forget that is in the log to be deleted when the log is opened.
  plan(subjects: string[], seq: bigint): void;
  // The keys of people who were forgotten, deleted, on disk before it returns: each person's key and each key of
  // theirs for a day, `<subject>@<end of day>`, which seals a value the program keeps until then.
  drop(subjects: string[]): void;
  // The keys for days that have ended by `now`, deleted, on disk before it returns: every value sealed with one is
  // cleared at once, in the log and in every copy of it. The keys it deleted are returned.
  expire(now: bigint): string[];
  // A forget that was not written: its people keep their keys.
  cancel(subjects: string[]): void;
  // The forgets said and not yet done, each with the event it was to be.
  planned(): { subject: string; seq: bigint }[];
  // The key of a person as AES-256 takes it, worked out once and forgotten with the key; made when `make` says so.
  sealing(subject: string, make: boolean): Buffer | undefined;
  close(): void;
};

// The keys as AES-256 takes them, by person, kept while the store keeps the key: a key dropped is dropped here too, so
// nothing in the process can open a forgotten person's values afterwards.
function sealings(keys: () => KeyStore) {
  const derived = new Map<string, Buffer>();
  return {
    sealing(subject: string, make: boolean): Buffer | undefined {
      const known = derived.get(subject);
      if (known) return known;
      const store = keys();
      const key = make ? store.make(subject) : store.get(subject);
      if (!key) return undefined;
      const sealing = createHash("sha256").update("skelpy personal value\0").update(Buffer.from(key, "hex")).digest();
      derived.set(subject, sealing);
      return sealing;
    },
    forget(subjects: string[]) {
      for (const subject of subjects) derived.delete(subject);
    },
  };
}

// The key a value is sealed with: its person's, or, for a value the program keeps for a time, its person's key for
// the day it is cleared after.
export function keyOf(subject: string, until: bigint | undefined): string {
  return until === undefined ? subject : `${subject}@${until}`;
}

// The keys a forget of these people deletes: each one's key and each key of theirs for a day.
function withDays(subjects: string[], held: Iterable<string>): string[] {
  const people = new Set(subjects);
  return [...subjects, ...[...held].filter((key) => key.includes("@") && people.has(key.slice(0, key.indexOf("@"))))];
}

// The keys for days that have ended by `now`.
function ended(held: Iterable<string>, now: bigint): string[] {
  return [...held].filter((key) => key.includes("@") && BigInt(key.slice(key.indexOf("@") + 1)) <= now);
}

// The keys of a world that keeps no log: they live as long as it does. Each is random, or, for a world that is to
// be the same on every machine, as one made from a seed, the SHA-256 of its name and the person's.
export function memoryKeys(origin?: string): KeyStore {
  const keys = new Map<string, string>();
  const plans = new Map<string, bigint>();
  const derived = sealings(() => store);
  const store: KeyStore = {
    get: (subject) => keys.get(subject),
    make(subject) {
      const known = keys.get(subject);
      if (known) return known;
      const key = origin === undefined ? randomBytes(32).toString("hex") : createHash("sha256").update(`${origin}:${subject}`).digest("hex");
      keys.set(subject, key);
      return key;
    },
    adopt(subject, key) {
      if (!keys.has(subject)) keys.set(subject, key);
    },
    sync() {},
    plan(subjects, seq) {
      for (const subject of subjects) plans.set(subject, seq);
    },
    drop(subjects) {
      const gone = withDays(subjects, keys.keys());
      for (const subject of gone) {
        keys.delete(subject);
        plans.delete(subject);
      }
      derived.forget(gone);
    },
    expire(now) {
      const gone = ended(keys.keys(), now);
      for (const key of gone) keys.delete(key);
      derived.forget(gone);
      return gone;
    },
    cancel(subjects) {
      for (const subject of subjects) plans.delete(subject);
    },
    planned: () => [...plans].map(([subject, seq]) => ({ subject, seq })),
    sealing: derived.sealing,
    close() {},
  };
  return store;
}

// The keys of a log, in a SQLite file beside it. A deleted key is overwritten where it was (`secure_delete`), and the
// file keeps no journal of it once the delete has committed, so nothing on the disk holds the key afterwards.
export function fileKeys(path: string): KeyStore {
  const created = !existsSync(path);
  const db = new Database(path, { create: true });
  if (created && process.platform !== "win32") chmodSync(path, 0o600);
  db.run("PRAGMA journal_mode = DELETE");
  db.run("PRAGMA synchronous = FULL");
  db.run("PRAGMA secure_delete = ON");
  db.run("CREATE TABLE IF NOT EXISTS keys (subject TEXT PRIMARY KEY, key TEXT NOT NULL)");
  db.run("CREATE TABLE IF NOT EXISTS forgets (subject TEXT PRIMARY KEY, seq INTEGER NOT NULL)");
  const cache = new Map<string, string>();
  for (const row of db.query("SELECT subject, key FROM keys").all() as { subject: string; key: string }[]) cache.set(row.subject, row.key);
  const insert = db.prepare("INSERT OR IGNORE INTO keys (subject, key) VALUES (?, ?)");
  const remove = db.prepare("DELETE FROM keys WHERE subject = ?");
  const plan = db.prepare("INSERT OR REPLACE INTO forgets (subject, seq) VALUES (?, ?)");
  const unplan = db.prepare("DELETE FROM forgets WHERE subject = ?");
  // The keys made since the last sync, written together in one transaction, as the commits of a turn are.
  let fresh: [string, string][] = [];
  const sync = () => {
    if (!fresh.length) return;
    const writing = fresh;
    fresh = [];
    db.transaction(() => {
      for (const [subject, key] of writing) insert.run(subject, key);
    })();
  };
  const keep = (subject: string, key: string) => {
    cache.set(subject, key);
    fresh.push([subject, key]);
  };
  const derived = sealings(() => store);
  const store: KeyStore = {
    get: (subject) => cache.get(subject),
    make(subject) {
      const known = cache.get(subject);
      if (known) return known;
      const key = randomBytes(32).toString("hex");
      keep(subject, key);
      return key;
    },
    adopt(subject, key) {
      if (!cache.has(subject)) keep(subject, key);
    },
    sync,
    plan(subjects, seq) {
      sync();
      db.transaction(() => {
        for (const subject of subjects) plan.run(subject, seq);
      })();
    },
    drop(subjects) {
      const gone = withDays(subjects, cache.keys());
      db.transaction(() => {
        for (const subject of gone) {
          remove.run(subject);
          unplan.run(subject);
        }
      })();
      for (const subject of gone) cache.delete(subject);
      derived.forget(gone);
    },
    expire(now) {
      // A key made and not yet on disk is written first, so it is not written again after it is deleted.
      sync();
      const gone = ended(cache.keys(), now);
      if (!gone.length) return gone;
      db.transaction(() => {
        for (const key of gone) remove.run(key);
      })();
      for (const key of gone) cache.delete(key);
      derived.forget(gone);
      return gone;
    },
    cancel(subjects) {
      db.transaction(() => {
        for (const subject of subjects) unplan.run(subject);
      })();
    },
    planned: () => (db.query("SELECT subject, seq FROM forgets").all() as { subject: string; seq: number }[]).map((row) => ({ subject: row.subject, seq: BigInt(row.seq) })),
    sealing: derived.sealing,
    close() {
      sync();
      for (const statement of [insert, remove, plan, unplan]) statement.finalize();
      db.close();
    },
  };
  return store;
}

// A value as the log keeps it on disk: each `personal` value in it sealed with its subject's key, which is made if the
// person has none yet. The subject stays readable, since `forget` finds a person's values by it.
export function lockPersonal(value: Value, keys: KeyStore): Value {
  if (value.t === "personal") {
    const subject = value.subject.t === "id" ? idKey(value.subject) : null;
    if (subject === null) return value;
    const key = keyOf(subject, value.until);
    const iv = randomBytes(12);
    const cipher = createCipheriv("aes-256-gcm", keys.sealing(key, true)!, iv);
    cipher.setAAD(Buffer.from(key));
    const sealed = Buffer.concat([cipher.update(encode(value.v)), cipher.final()]);
    return { t: "locked", subject: value.subject, box: new Uint8Array(Buffer.concat([iv, cipher.getAuthTag(), sealed])), ...(value.until !== undefined ? { until: value.until } : {}) };
  }
  return mapChanged(value, (child) => lockPersonal(child, keys));
}

// A value as the log read it from disk, each sealed value opened with its subject's key; one whose key was deleted is
// forgotten.
export function unlockPersonal(value: Value, keys: KeyStore): Value {
  if (value.t === "locked") {
    const subject = value.subject.t === "id" ? keyOf(idKey(value.subject), value.until) : null;
    // The key of a person as AES-256 takes it is not the one that seals their values in a hash.
    const key = subject === null ? undefined : keys.sealing(subject, false);
    if (!key || value.box.length < 28) return { t: "forgotten" };
    try {
      const box = Buffer.from(value.box);
      const decipher = createDecipheriv("aes-256-gcm", key, box.subarray(0, 12));
      decipher.setAAD(Buffer.from(subject!));
      decipher.setAuthTag(box.subarray(12, 28));
      const opened = Buffer.concat([decipher.update(box.subarray(28)), decipher.final()]);
      return { t: "personal", subject: value.subject, v: decode(new Uint8Array(opened)), ...(value.until !== undefined ? { until: value.until } : {}) };
    } catch {
      // A box that does not open with the key it names was not written by this log.
      throw new Error("a person's value in the log does not open with their key");
    }
  }
  return mapChanged(value, (child) => unlockPersonal(child, keys));
}

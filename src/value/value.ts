export type Value =
  | { t: "int"; n: bigint }
  | { t: "text"; s: string }
  | { t: "bool"; v: boolean }
  | { t: "money"; cents: bigint; cur: string }
  | { t: "id"; b: Uint8Array }
  | { t: "list"; xs: Value[] }
  | { t: "rec"; f: [string, Value][]; type?: string; ver?: number }
  | { t: "none" }
  | { t: "some"; v: Value }
  // `until`, of a field the program keeps for a time: the end of the day after which it is cleared, in ms.
  // `readers` are the people besides the subject a view shows it to, by a relation of its row, which a window is
  // not sent (value/personal.ts `forViewer`).
  | { t: "personal"; subject: Value; v: Value; until?: bigint; readers?: Value[] }
  | { t: "forgotten" }
  // Someone else's `personal` value, as a window that is not theirs receives it. Only the surface makes it.
  | { t: "sealed" }
  // A `personal` value as the log keeps it on disk: sealed with its subject's key, which `forget` deletes. Only the
  // journal makes it, as it writes a frame, and opens it again as it reads one (log/keys.ts).
  | { t: "locked"; subject: Value; box: Uint8Array; until?: bigint }
  | { t: "tag"; name: string };

export const NONE: Value = { t: "none" };

// The items of a value that is a list, and none of anything else.
export function listOf(value: Value | undefined): Value[] {
  return value?.t === "list" ? value.xs : [];
}

// An `Int` and the cents of a `Money` are signed 64-bit. A result outside is refused where it is made, so the
// value in memory, the one in the log, and the one a window decodes are always the same number.
export const INT_MIN = -(1n << 63n);
export const INT_MAX = (1n << 63n) - 1n;

export function fitsInt(n: bigint): boolean {
  return n >= INT_MIN && n <= INT_MAX;
}

export function vint(n: bigint | number): Value {
  return { t: "int", n: typeof n === "bigint" ? n : BigInt(n) };
}

export function vtext(s: string): Value {
  return { t: "text", s };
}

export function vbool(v: boolean): Value {
  return { t: "bool", v };
}

// A new identity: 128 bits from the system's source of randomness, so one cannot be guessed from another. The log
// keeps each one where it is written, so reading the log gives the same identities back.
export function randomId(): Value {
  const b = new Uint8Array(16);
  crypto.getRandomValues(b);
  return { t: "id", b };
}

// The identities of a seed, the same on every machine: the n-th identity a world hands out is a mix of the seed and
// n, so a world read back from a log goes on with the same ones as the world that wrote it. For a simulation, whose
// seed replays its steps, and for tests that compare two worlds.
export function seededIds(seed: number): (n: number) => Value {
  return (n) => {
    let state = (Math.imul(seed ^ 0x9e3779b9, 2654435761) ^ Math.imul(n + 1, 0x85ebca6b)) >>> 0 || 1;
    const b = new Uint8Array(16);
    const view = new DataView(b.buffer);
    for (let i = 0; i < 4; i++) {
      state ^= state << 13;
      state >>>= 0;
      state ^= state >>> 17;
      state ^= state << 5;
      state >>>= 0;
      view.setUint32(i * 4, state);
    }
    return { t: "id", b };
  };
}

// An identity as a person reads it: eight characters of its last forty bits, in the letters that are not mistaken
// for others (Crockford's base 32, without I, L, O, and U), in two groups. It is to read, and does not name a row:
// two identities may share it.
const SHORT = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
export function shortId(id: Value): string {
  if (id.t !== "id") throw new Error("short is asked of an Id");
  let bits = 0n;
  for (const byte of id.b.slice(11)) bits = (bits << 8n) | BigInt(byte);
  let out = "";
  for (let i = 7; i >= 0; i--) out += SHORT[Number((bits >> BigInt(i * 5)) & 31n)];
  return `${out.slice(0, 4)}-${out.slice(4)}`;
}

export function vid(n: number): Value {
  const b = new Uint8Array(16);
  const view = new DataView(b.buffer);
  view.setUint32(12, n, true);
  return { t: "id", b };
}

export type Rec = Value & { t: "rec" };

export function rec(fields: Record<string, Value>): Rec {
  const f = Object.entries(fields).sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
  return { t: "rec", f };
}

// A field of a record, or nothing: of a value that is not a record, or of no value, so fields can be read in a chain.
export function field(v: Value | undefined, name: string): Value | undefined {
  if (v?.t !== "rec") return undefined;
  return v.f.find((p) => p[0] === name)?.[1];
}

export function setField(v: Value, name: string, next: Value): Value {
  if (v.t !== "rec") return rec({ [name]: next });
  const map = new Map(v.f);
  map.set(name, next);
  return rec(Object.fromEntries(map));
}

export function equal(a: Value, b: Value): boolean {
  if (a.t !== b.t) return false;
  switch (a.t) {
    case "int":
      return b.t === "int" && a.n === b.n;
    case "text":
      return b.t === "text" && a.s === b.s;
    case "bool":
      return b.t === "bool" && a.v === b.v;
    case "money":
      return b.t === "money" && a.cents === b.cents && a.cur === b.cur;
    case "id":
      return b.t === "id" && bytesEqual(a.b, b.b);
    case "none":
      return true;
    case "some":
      return b.t === "some" && equal(a.v, b.v);
    case "personal":
      return b.t === "personal" && equal(a.subject, b.subject) && equal(a.v, b.v) && a.until === b.until;
    case "locked":
      return b.t === "locked" && equal(a.subject, b.subject) && bytesEqual(a.box, b.box) && a.until === b.until;
    case "forgotten":
    case "sealed":
      return b.t === a.t;
    case "tag":
      return b.t === "tag" && a.name === b.name;
    case "list":
      return b.t === "list" && a.xs.length === b.xs.length && a.xs.every((x, i) => equal(x, b.xs[i]!));
    case "rec":
      return (
        b.t === "rec" &&
        a.type === b.type &&
        a.ver === b.ver &&
        a.f.length === b.f.length &&
        a.f.every((p, i) => p[0] === b.f[i]![0] && equal(p[1], b.f[i]![1]))
      );
  }
}

export function bytesEqual(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

const HEX = Array.from({ length: 256 }, (_, n) => n.toString(16).padStart(2, "0"));
const idKeys = new WeakMap<Uint8Array, string>();

// Bytes as hex digits, two for each byte.
export function hexOf(bytes: Uint8Array): string {
  let out = "";
  for (let i = 0; i < bytes.length; i++) out += HEX[bytes[i]!];
  return out;
}

// An Id as its 32 hex digits: the key it is kept under, and how `skelpy call` and a screen's address write it.
export function idKey(v: Value): string {
  if (v.t !== "id") return show(v);
  let key = idKeys.get(v.b);
  if (key === undefined) {
    key = hexOf(v.b);
    idKeys.set(v.b, key);
  }
  return key;
}

// The Id that 32 hex digits write, or null for a text that is not them.
export function idOfHex(text: string): Value | null {
  if (!/^[0-9a-f]{32}$/i.test(text)) return null;
  const b = new Uint8Array(16);
  for (let k = 0; k < 16; k++) b[k] = Number.parseInt(text.slice(k * 2, k * 2 + 2), 16);
  return { t: "id", b };
}

export function show(v: Value): string {
  switch (v.t) {
    case "int":
      return v.n.toString();
    case "text":
      return v.s;
    case "bool":
      return v.v ? "true" : "false";
    case "money": {
      const sign = v.cents < 0n ? "-" : "";
      const abs = v.cents < 0n ? -v.cents : v.cents;
      const whole = abs / 100n;
      const frac = (abs % 100n).toString().padStart(2, "0");
      return `${sign}${v.cur} ${whole}.${frac}`;
    }
    case "id":
      return idKey(v);
    case "none":
      return "none";
    case "some":
      return `some(${show(v.v)})`;
    case "personal":
      return show(v.v);
    case "forgotten":
      return "forgotten";
    case "sealed":
    case "locked":
      return "";
    case "tag":
      // A tag of a module, `orders.Paid`, is shown as its own name.
      return v.name.slice(v.name.lastIndexOf(".") + 1);
    case "list":
      return `[${v.xs.map(show).join(", ")}]`;
    case "rec":
      return `{ ${v.f.map(([k, val]) => `${k}: ${show(val)}`).join(", ")} }`;
  }
}

export function reveal(v: Value): Value;
export function reveal(v: Value | undefined): Value | undefined;
export function reveal(v: Value | undefined): Value | undefined {
  if (v?.t === "personal") return v.v;
  return v;
}

/** A value can hold another value in a list, a record, `some`, or `personal`. */
export function mapContainers(value: Value, fn: (child: Value) => Value): Value | undefined {
  if (value.t === "list") return { t: "list", xs: value.xs.map(fn) };
  if (value.t === "some") return { t: "some", v: fn(value.v) };
  if (value.t === "personal") return { ...value, v: fn(value.v) };
  if (value.t === "rec") return { ...value, f: value.f.map(([key, child]) => [key, fn(child)]) };
  return undefined;
}

// As `mapContainers`, in one walk that copies only what changed: a container none of whose items `fn` changed is the
// same object, and a value that is not a container is itself.
export function mapChanged(value: Value, fn: (child: Value) => Value): Value {
  if (value.t === "list") {
    let xs: Value[] | null = null;
    value.xs.forEach((child, i) => {
      const next = fn(child);
      if (next !== child) (xs ??= value.xs.slice())[i] = next;
    });
    return xs ? { t: "list", xs } : value;
  }
  if (value.t === "rec") {
    let f: [string, Value][] | null = null;
    value.f.forEach(([key, child], i) => {
      const next = fn(child);
      if (next !== child) (f ??= value.f.slice())[i] = [key, next];
    });
    return f ? { ...value, f } : value;
  }
  if (value.t === "some" || value.t === "personal") {
    const next = fn(value.v);
    return next === value.v ? value : { ...value, v: next };
  }
  return value;
}

// Whether the value, or a value it holds in a list, a record, `some`, or `personal`, is one of which `test` holds:
// the containers `mapContainers` knows, read without making anything.
export function anyValue(value: Value, test: (value: Value) => boolean): boolean {
  if (test(value)) return true;
  if (value.t === "list") return value.xs.some((child) => anyValue(child, test));
  if (value.t === "some" || value.t === "personal") return anyValue(value.v, test);
  if (value.t === "rec") return value.f.some(([, child]) => anyValue(child, test));
  return false;
}

export function hasField(value: Value, name: string): boolean {
  return anyValue(value, (item) => item.t === "rec" && item.f.some(([key]) => key === name));
}

export function isTruthy(v: Value): boolean {
  if (v.t === "bool") return v.v;
  if (v.t === "none" || v.t === "forgotten") return false;
  return true;
}

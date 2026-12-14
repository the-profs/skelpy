import { mentionsField } from "../check/walk.ts";
import type { SExpr, SType } from "../syntax/expr.ts";
import { fingerprint, rowAt, rowsWith } from "../value/rows.ts";
import { equal, field, fitsInt, idOfHex, isTruthy, rec, reveal, shortId, show, vint, vbool, vtext, NONE, type Value } from "../value/value.ts";

export type Env = Map<string, Value>;

export type FoldStat = { collection: string; rows: number; personal: boolean };

export type EvalHooks = {
  idNew?: () => Value;
  versions?: Map<string, number>;
  recordVersion?: (name: string) => number;
  personal?: (field: SExpr & { k: "field" }) => boolean;
  onFold?: (stat: FoldStat) => void;
  onRead?: (name: string) => void;
  declassify?: (expr: SExpr, value: Value) => Value;
  onAggregate?: (expr: SExpr, rows: Value[], each: Value[]) => void;
  pending?: (name: string) => boolean;
  offline?: () => boolean;
  forgotten?: (id: Value) => boolean;
  textMax?: number;
  // `kind` is the record a query's rows are read as, and `one` says it gives one row or none.
  query?: (recv: Value, sql: string, params: Value[], read?: { kind: string; one: boolean }) => Value;
  verify?: (recv: Value, text: string) => boolean;
  // A call to a model or a service: `helper.ask(prompt)`, `crm.get(path)`, `crm.post(path, value)`.
  outside?: (recv: Value, method: string, args: Value[], kind?: SType) => Value;
  pure?: (name: string, args: Value[], env: Env) => Value | undefined;
  isMessage?: (name: string) => boolean;
  message?: (name: string, args: Value[], env: Env) => Value;
};

export type PureRef = { params: string[]; body: SExpr };

export function evalExpr(e: SExpr, env: Env, hooks?: EvalHooks): Value {
  switch (e.k) {
    case "int":
      return vint(e.n);
    case "text":
      if (new TextEncoder().encode(e.s).length > (hooks?.textMax ?? 4096)) throw new Error("text is over the byte ceiling");
      return vtext(e.s);
    case "interp": {
      let out = "";
      for (const part of e.parts) out += part.k === "lit" ? part.s : show(evalExpr(part.e, env, hooks));
      if (new TextEncoder().encode(out).length > (hooks?.textMax ?? 4096)) throw new Error("text is over the byte ceiling");
      return vtext(out);
    }
    case "pending":
      return vbool(hooks?.pending?.(e.name) ?? false);
    // The window keeps why its last call of an effect was refused, under this name; none when it was not.
    case "refusal":
      return env.get(`refusal:${e.name}`) ?? NONE;
    // The window is given the texts of its language under `t:` and the files and the key: each a list of its parts,
    // a text or the place of an argument.
    case "offline":
      return vbool(hooks?.offline?.() ?? false);
    case "phrase": {
      const parts = env.get(`t:${e.set}:${e.key}`);
      let out = "";
      if (parts?.t === "list") for (const part of parts.xs) out += part.t === "int" ? show(evalExpr(e.args[Number(part.n)] ?? { k: "text", s: "", span: e.span }, env, hooks)) : part.t === "text" ? part.s : "";
      return vtext(out);
    }
    case "forgotten":
      return vbool(hooks?.forgotten?.(evalExpr(e.subject, env, hooks)) ?? false);
    case "related":
      return vbool(related(e, env, hooks));
    case "bool":
      return vbool(e.v);
    case "money":
      return { t: "money", cents: e.cents, cur: e.cur };
    case "name": {
      hooks?.onRead?.(e.n);
      // Inside an organisation, anyone is anyone who belongs to it, so a guest's call or window reads it false.
      if (e.n === "anyone") return env.get("anyone") ?? vbool(true);
      const v = env.get(e.n);
      if (v) return v;
      // A tag is a name in capitals, `Paid`, or a module's, `orders.Paid`.
      if (/(^|\.)[A-Z][A-Za-z0-9_]*$/.test(e.n)) return { t: "tag", name: e.n };
      throw new Error(`unknown name ${e.n}`);
    }
    case "none":
      return NONE;
    case "some":
      return { t: "some", v: evalExpr(e.value, env, hooks) };
    case "is": {
      const subject = evalExpr(e.a, env, hooks);
      // What reaches only another window is sealed here, and is nothing.
      if (e.pattern.k === "none") return vbool(subject.t === "none" || subject.t === "sealed");
      if (e.pattern.k === "some") return vbool(subject.t === "some");
      return vbool(subject.t === "tag" && subject.name === e.pattern.name);
    }
    case "if": {
      const cond = evalBound(e.cond, env, hooks);
      if (!isTruthy(cond.value)) return evalExpr(e.else, env, hooks);
      return evalExpr(e.then, cond.binds.length ? new Map([...env, ...cond.binds]) : env, hooks);
    }
    case "declassify":
      if (!hooks?.declassify) throw new Error("declassify is only available inside an effect");
      return hooks.declassify(e.expr, evalExpr(e.expr, env, hooks));
    case "fold": {
      const list = evalExpr(e.list, env, hooks);
      if (list.t !== "list") throw new Error("fold expects a list");
      let acc = evalExpr(e.init, env, hooks);
      const personal = mentionsField(e.body, hooks?.personal ?? (() => false));
      let rows = 0;
      for (const item of list.xs) {
        const scope = new Map(env);
        scope.set(e.acc, acc);
        scope.set(e.item, item);
        if (personal && contributes(e.body, scope, hooks, hooks?.personal ?? (() => false))) rows++;
        acc = evalExpr(e.body, scope, hooks);
      }
      hooks?.onFold?.({ collection: e.list.k === "name" ? e.list.n : "", rows, personal });
      return acc;
    }
    case "map": {
      const list = evalExpr(e.list, env, hooks);
      if (list.t !== "list") throw new Error("map expects a list");
      const rows: Value[] = [];
      const xs: Value[] = [];
      for (const item of list.xs) {
        const scope = new Map(env);
        scope.set(e.item, item);
        if (e.where && !isTruthy(evalExpr(e.where, scope, hooks))) continue;
        rows.push(item);
        xs.push(evalExpr(e.body, scope, hooks));
      }
      if (!e.agg) return { t: "list", xs };
      if (e.agg === "first" || e.agg === "last") return chosen(rows, xs, e.agg, e.by);
      hooks?.onAggregate?.(e, rows, xs);
      if (e.agg === "count") return vint(BigInt(xs.filter(isTruthy).length));
      if (e.agg === "mean") return mean(xs);
      return xs.reduce((sum, value) => bin("+", sum, value), e.init ? evalExpr(e.init, env, hooks) : vint(0));
    }
    case "unop": {
      const a = evalExpr(e.a, env, hooks);
      if (e.op === "not") return vbool(!isTruthy(a));
      if (a.t === "money") return { t: "money", cents: checked(-a.cents, "-"), cur: a.cur };
      if (a.t !== "int") throw new Error("neg expects int");
      return vint(checked(-a.n, "-"));
    }
    case "binop":
      if (e.op === "and") return evalBound(e, env, hooks).value;
      // `or` stops at the first side that holds, so the other side is not read.
      if (e.op === "or") return vbool(isTruthy(evalExpr(e.a, env, hooks)) || isTruthy(evalExpr(e.b, env, hooks)));
      return bin(e.op, evalExpr(e.a, env, hooks), evalExpr(e.b, env, hooks));
    case "field": {
      let a = evalExpr(e.a, env, hooks);
      if (a.t === "some") a = a.v;
      if (a.t === "none") return NONE;
      const f = reveal(field(a, e.name));
      if (!f) throw new Error(`missing field ${e.name}`);
      // A forgotten value is read as the empty value of its kind, which the checker wrote: it no longer counts.
      if (f.t === "forgotten" && e.blank) return evalExpr(e.blank, env, hooks);
      return f;
    }
    case "index": {
      const a = evalExpr(e.a, env, hooks);
      const i = evalExpr(e.i, env, hooks);
      return indexValue(a, i);
    }
    case "list":
      return { t: "list", xs: e.xs.map((x) => evalExpr(x, env, hooks)) };
    case "currency": {
      const amount = evalExpr(e.a, env, hooks);
      if (amount.t !== "int") throw new Error("money suffix expects an int");
      return { t: "money", cents: amount.n, cur: e.cur };
    }
    case "record": {
      const fields: Record<string, Value> = {};
      for (const field of e.fields) fields[field.name] = evalExpr(field.value, env, hooks);
      const ver = hooks?.recordVersion?.(e.name) ?? hooks?.versions?.get(e.name) ?? 1;
      return { ...rec(fields), type: e.name, ver };
    }
    case "call":
      if (hooks?.isMessage?.(e.name)) {
        const args = e.args.map((arg) => evalExpr(arg, env, hooks));
        return hooks.message?.(e.name, args, env) ?? NONE;
      }
      if ((e.name === "min" || e.name === "max") && e.args.length === 2) {
        const a = reveal(evalExpr(e.args[0]!, env, hooks));
        const b = reveal(evalExpr(e.args[1]!, env, hooks));
        const less = order(a, b) <= 0;
        return e.name === "min" ? (less ? a : b) : less ? b : a;
      }
      if (e.name === "append" && e.args.length === 2) {
        const list = evalExpr(e.args[0]!, env, hooks);
        if (list.t !== "list") throw new Error("append expects a list");
        return { t: "list", xs: [...list.xs, evalExpr(e.args[1]!, env, hooks)] };
      }
      if (hooks?.pure) {
        const args = e.args.map((arg) => evalExpr(arg, env, hooks));
        const value = hooks.pure(e.name, args, env);
        if (value !== undefined) return value;
      }
      throw new Error(`${e.name} is not a value expression`);
    case "preview": {
      const args = e.args.map((arg) => evalExpr(arg, env, hooks));
      const value = hooks?.pure?.(e.name, args, env);
      if (value === undefined) throw new Error(`unknown pure ${e.name}`);
      return value;
    }
    case "method":
      if (e.name === "query" || (e.name === "one" && e.kind)) {
        const sql = e.args[0];
        if (!sql || sql.k !== "text") throw new Error("a query is a literal and its parameters stay separate");
        const recv = evalExpr(e.recv, env, hooks);
        const params = e.args.slice(1).map((arg) => evalExpr(arg, env, hooks));
        if (!hooks?.query) throw new Error("query is only available on the server");
        return hooks.query(recv, sql.s, params, e.kind ? { kind: e.kind.name, one: e.name === "one" } : undefined);
      }
      if ((e.name === "ask" || e.name === "get" || e.name === "post") && e.recv.k === "name") {
        const recv = evalExpr(e.recv, env, hooks);
        if (recv.t === "tag" && recv.name.startsWith("secret:")) {
          if (!hooks?.outside) throw new Error(`${e.name} is only available on the server`);
          return hooks.outside(recv, e.name, e.args.map((arg) => evalExpr(arg, env, hooks)), e.kind);
        }
      }
      if (e.name === "verify" && e.args.length === 1) {
        const recv = evalExpr(e.recv, env, hooks);
        const text = evalExpr(e.args[0]!, env, hooks);
        if (text.t !== "text") throw new Error("verify takes a Text");
        if (!hooks?.verify) throw new Error("verify is only available on the server");
        return vbool(hooks.verify(recv, text.s));
      }
      if (e.recv.k === "name" && e.recv.n === "Id" && e.name === "new" && e.args.length === 0) {
        if (!hooks?.idNew) throw new Error("Id.new is only available inside an effect");
        return hooks.idNew();
      }
      if (e.recv.k === "name" && e.recv.n === "Id" && e.name === "parse" && e.args.length === 1) {
        const text = reveal(evalExpr(e.args[0]!, env, hooks));
        if (text.t !== "text") throw new Error("Id.parse takes a Text");
        const id = idOfHex(text.s.trim().toLowerCase());
        return id ? { t: "some", v: id } : NONE;
      }
      if (e.recv.k === "name" && e.recv.n === "Int" && !env.has("Int") && e.name === "parse" && e.args.length === 1) {
        const text = reveal(evalExpr(e.args[0]!, env, hooks));
        if (text.t !== "text") throw new Error("Int.parse takes a Text");
        return parseInt64(text.s);
      }
      if (e.name === "short" && e.args.length === 0) {
        const recv = evalExpr(e.recv, env, hooks);
        return vtext(shortId(recv));
      }
      if (LIBRARY_NAMES.has(e.name)) {
        const recv = reveal(evalExpr(e.recv, env, hooks));
        const args = e.args.map((arg) => reveal(evalExpr(arg, env, hooks)));
        const done = library(recv, e.name, args);
        if (done !== undefined) return done;
      }
      if (e.name === "contains" && e.args.length === 1) {
        const recv = evalExpr(e.recv, env, hooks);
        const arg = evalExpr(e.args[0]!, env, hooks);
        if (recv.t !== "text" || arg.t !== "text") throw new Error("contains expects text");
        return vbool(recv.s.includes(arg.s));
      }
      if (e.name === "of" && e.args.length === 1) {
        const recv = evalExpr(e.recv, env, hooks);
        const arg = evalExpr(e.args[0]!, env, hooks);
        const names = field(recv, "names");
        const want = arg.t === "text" ? arg.s : "";
        if (names?.t === "list") return vint(names.xs.filter((item) => item.t === "text" && item.s === want).length);
      }
      throw new Error(`${e.name} is not a value expression`);
    default:
      throw new Error("bad expr");
  }
}

// A condition and the names it binds. `row is some(found)` binds `found` to what `row` holds, and the
// names are there for the rest of an `and` and for the block that the condition guards, so
// `orders[id] is some(held) and held.owner == caller` reads `held` only when there is a row. The right
// side of an `and` is not read when the left side does not hold.
// Whether a row of the relation ties the person to the row: the rows of the relation are found by the row's Id, from
// an index of the field that names it, so the test reads the rows of that one row.
function related(e: SExpr & { k: "related" }, env: Env, hooks?: EvalHooks): boolean {
  if (!e.rows || !e.by) throw new Error(`relation ${e.relation} is not settled`);
  const rows = evalExpr(e.rows, env, hooks);
  const who = reveal(evalExpr(e.who, env, hooks));
  const given = reveal(evalExpr(e.row, env, hooks));
  const row = given?.t === "rec" ? reveal(field(given, "id")) : given;
  if (rows.t !== "list" || !who || !row) return false;
  const print = fingerprint(row);
  const found = print === null ? rows.xs : rowsWith(rows.xs, e.by, print);
  return found.some((tie) => {
    const by = reveal(field(tie, e.by!));
    const person = reveal(field(tie, "person"));
    if (!by || !person || !equal(by, row) || !equal(person, who)) return false;
    if (!e.roles) return true;
    const role = reveal(field(tie, "role"));
    return role?.t === "tag" && e.roles.includes(role.name);
  });
}

export function evalBound(e: SExpr, env: Env, hooks?: EvalHooks): { value: Value; binds: [string, Value][] } {
  if (e.k === "is" && e.pattern.k === "some" && e.pattern.name) {
    const subject = evalExpr(e.a, env, hooks);
    return { value: vbool(subject.t === "some"), binds: subject.t === "some" ? [[e.pattern.name, subject.v]] : [] };
  }
  if (e.k === "binop" && e.op === "and") {
    const left = evalBound(e.a, env, hooks);
    if (!isTruthy(left.value)) return { value: vbool(false), binds: [] };
    const right = evalBound(e.b, left.binds.length ? new Map([...env, ...left.binds]) : env, hooks);
    return { value: vbool(isTruthy(right.value)), binds: isTruthy(right.value) ? [...left.binds, ...right.binds] : [] };
  }
  return { value: evalExpr(e, env, hooks), binds: [] };
}

export function interpolate(parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }>, env: Env, pures: Map<string, PureRef>): string {
  let out = "";
  for (const p of parts) {
    if (p.k === "lit") out += p.s;
    else out += show(evalHole(p.e, env, pures));
  }
  return out;
}

// What only the window knows, a call on its way, the caller forgotten, the server lost, which a screen reads anywhere.
export type WindowHooks = Pick<EvalHooks, "pending" | "forgotten" | "offline">;

function holeHooks(pures: Map<string, PureRef>, window: WindowHooks = {}): EvalHooks {
  const hooks: EvalHooks = {
    ...window,
    pure: (name, args, scope) => {
      const pure = pures.get(name);
      if (!pure) return undefined;
      const next = new Map(scope);
      pure.params.forEach((param, index) => next.set(param, args[index] ?? NONE));
      return evalExpr(pure.body, next, hooks);
    },
  };
  return hooks;
}

export function evalHole(e: SExpr, env: Env, pures: Map<string, PureRef>, window?: WindowHooks): Value {
  return evalExpr(e, env, holeHooks(pures, window));
}

// The condition of an `if` in a screen, and the names it binds for what the branch shows, as in an effect:
// `rows[id] is some(row) and row.n > 3` binds `row`.
export function evalHoleBound(e: SExpr, env: Env, pures: Map<string, PureRef>, window?: WindowHooks): { value: Value; binds: [string, Value][] } {
  return evalBound(e, env, holeHooks(pures, window));
}

function contributes(expr: SExpr, env: Env, hooks: EvalHooks | undefined, personal: (field: SExpr & { k: "field" }) => boolean): boolean {
  if (expr.k === "if") {
    if (mentionsField(expr.cond, personal)) return true;
    const branch = isTruthy(evalExpr(expr.cond, env, hooks)) ? expr.then : expr.else;
    return contributes(branch, env, hooks, personal);
  }
  return mentionsField(expr, personal);
}

function indexValue(a: Value, i: Value): Value {
  if (a.t !== "list") return NONE;
  if (i.t === "int") {
    const item = a.xs[Number(i.n)];
    return item ? { t: "some", v: item } : NONE;
  }
  const at = rowAt(a.xs, i);
  return at >= 0 ? { t: "some", v: a.xs[at]! } : NONE;
}

// A result that a 64-bit integer cannot hold ends the effect with nothing written, and the server log says why.
function checked(n: bigint, op: string): bigint {
  if (!fitsInt(n)) throw new Error(`${op} gives a number outside 64 bits`);
  return n;
}

function compareOp(op: string, a: bigint, b: bigint): boolean | null {
  if (op === "<") return a < b;
  if (op === ">") return a > b;
  if (op === "<=") return a <= b;
  if (op === ">=") return a >= b;
  return null;
}

function bin(op: string, a: Value, b: Value): Value {
  if (op === "==" || op === "!=") {
    if (a.t === "none" || a.t === "some" || b.t === "none" || b.t === "some") throw new Error("cannot compare an Option: a row that may be missing is tested with `is some` or `is none`, or named with `is some(found)`");
    if ((a.t === "tag") !== (b.t === "tag")) throw new Error("cannot compare a tag with another type");
    const same = equal(a, b);
    return vbool(op === "==" ? same : !same);
  }
  if (op === "and") return vbool(isTruthy(a) && isTruthy(b));
  if (op === "or") return vbool(isTruthy(a) || isTruthy(b));
  if (a.t === "int" && b.t === "int") {
    if (op === "+") return vint(checked(a.n + b.n, op));
    if (op === "-") return vint(checked(a.n - b.n, op));
    if (op === "*") return vint(checked(a.n * b.n, op));
    if (op === "/") {
      if (b.n === 0n) throw new Error("division by zero");
      return vint(checked(a.n / b.n, op));
    }
    if (op === "%") {
      if (b.n === 0n) throw new Error("division by zero");
      return vint(a.n % b.n);
    }
    const order = compareOp(op, a.n, b.n);
    if (order !== null) return vbool(order);
  }
  if (a.t === "money" && b.t === "money" && a.cur === b.cur) {
    const order = compareOp(op, a.cents, b.cents);
    if (order !== null) return vbool(order);
  }
  if (a.t === "money" && b.t === "money" && a.cur === b.cur) {
    if (op === "+") return { t: "money", cents: checked(a.cents + b.cents, op), cur: a.cur };
    if (op === "-") return { t: "money", cents: checked(a.cents - b.cents, op), cur: a.cur };
  }
  if (a.t === "money" && b.t === "int" && op === "*") return { t: "money", cents: checked(a.cents * b.n, op), cur: a.cur };
  if ((a.t === "money" || b.t === "money") && (op === "/" || op === "%")) throw new Error("money cannot be divided");
  if (a.t === "text" && b.t === "text" && op === "+") return vtext(a.s + b.s);
  if (a.t === "list" && b.t === "list" && op === "+") return { t: "list", xs: [...a.xs, ...b.xs] };
  throw new Error(`cannot ${op} ${a.t} and ${b.t}`);
}

// ---- the library (roadmap 3.2): what each kind can be asked, and nothing else; the type checker holds the list.

const LIBRARY_NAMES = new Set(["length", "trim", "lower", "upper", "starts_with", "ends_with", "first", "last", "percent", "split"]);

// How two values of one kind are ordered: numbers, amounts of one currency, times, and texts by their characters.
function order(a: Value, b: Value): number {
  if (a.t === "int" && b.t === "int") return a.n < b.n ? -1 : a.n > b.n ? 1 : 0;
  if (a.t === "money" && b.t === "money" && a.cur === b.cur) return a.cents < b.cents ? -1 : a.cents > b.cents ? 1 : 0;
  if (a.t === "text" && b.t === "text") return a.s < b.s ? -1 : a.s > b.s ? 1 : 0;
  throw new Error(`cannot order ${a.t} and ${b.t}`);
}

// The row of `first` or `last`: of the rows whose body holds, the one with the smallest field `by` (or the largest),
// the earliest of those that tie (or the latest); without `by`, the first or the last in order.
// The mean of Ints or of amounts of one currency, to the nearest unit, a half up; none of no values.
function mean(xs: Value[]): Value {
  if (xs.length === 0) return NONE;
  const n = BigInt(xs.length);
  const units = (value: Value): bigint => {
    if (value.t === "int") return value.n;
    if (value.t === "money") return value.cents;
    throw new Error("mean expects Int or Money");
  };
  let total = 0n;
  for (const value of xs) total += units(value);
  // floor((2 total + n) / 2n), with a floor that goes down for a negative total too.
  const top = 2n * total + n;
  const bottom = 2n * n;
  const quotient = top / bottom - (top % bottom < 0n ? 1n : 0n);
  const first = xs[0]!;
  const value: Value = first.t === "money" ? { t: "money", cents: quotient, cur: first.cur } : vint(quotient);
  return { t: "some", v: value };
}

function chosen(rows: Value[], held: Value[], agg: "first" | "last", by: string | undefined): Value {
  let best: Value | undefined;
  let bestKey: Value | undefined;
  rows.forEach((row, i) => {
    if (!isTruthy(held[i]!)) return;
    if (!by) {
      if (agg === "last" || best === undefined) best = row;
      return;
    }
    const key = reveal(field(reveal(row), by) ?? NONE);
    if (best === undefined || (agg === "first" ? order(key, bestKey!) < 0 : order(key, bestKey!) >= 0)) {
      best = row;
      bestKey = key;
    }
  });
  return best === undefined ? NONE : { t: "some", v: best };
}

// The number a text writes: digits, with a minus before them, and nothing else; none for anything else, and for a
// number beyond the 64 bits an Int holds.
function parseInt64(text: string): Value {
  if (!/^-?\d{1,19}$/.test(text)) return NONE;
  const n = BigInt(text);
  return fitsInt(n) ? { t: "some", v: vint(n) } : NONE;
}

// A whole number divided, rounded as it says.
function divide(n: bigint, d: bigint, rounding: string): bigint {
  const q = n / d;
  const r = n % d;
  if (r === 0n) return q;
  const away = (n < 0n) !== (d < 0n) ? q - 1n : q + 1n;
  if (rounding === "down") return q;
  if (rounding === "up") return away;
  const twice = (r < 0n ? -r : r) * 2n;
  const half = d < 0n ? -d : d;
  if (twice < half) return q;
  if (twice > half) return away;
  if (rounding === "half_up") return away;
  return q % 2n === 0n ? q : away;
}

function library(recv: Value, name: string, args: Value[]): Value | undefined {
  if (recv.t === "text") {
    if (name === "length") return vint([...recv.s].length);
    if (name === "trim") return vtext(recv.s.trim());
    if (name === "lower") return vtext(recv.s.toLowerCase());
    if (name === "upper") return vtext(recv.s.toUpperCase());
    if (name === "starts_with" && args[0]?.t === "text") return vbool(recv.s.startsWith(args[0].s));
    if (name === "ends_with" && args[0]?.t === "text") return vbool(recv.s.endsWith(args[0].s));
  }
  if (recv.t === "list") {
    if (name === "length") return vint(recv.xs.length);
    if (name === "first") return recv.xs.length ? { t: "some", v: recv.xs[0]! } : NONE;
    if (name === "last") return recv.xs.length ? { t: "some", v: recv.xs[recv.xs.length - 1]! } : NONE;
  }
  if (recv.t === "money") {
    if (name === "percent" && args[0]?.t === "int" && args[1]?.t === "text") {
      return { t: "money", cents: checked(divide(recv.cents * args[0].n, 100n, args[1].s), "percent"), cur: recv.cur };
    }
    if (name === "split" && args[0]?.t === "int") {
      // The parts sum back to the amount: each is the amount divided, toward zero, and the smallest units left are
      // given one each to the first parts.
      const n = args[0].n;
      if (n < 1n) throw new Error("an amount is split into one part or more");
      if (n > 10_000n) throw new Error("an amount is split into at most 10000 parts");
      const base = recv.cents / n;
      let left = recv.cents - base * n;
      const step = left < 0n ? -1n : 1n;
      const parts: Value[] = [];
      for (let i = 0n; i < n; i++) {
        const extra = left === 0n ? 0n : step;
        left -= extra;
        parts.push({ t: "money", cents: base + extra, cur: recv.cur });
      }
      return { t: "list", xs: parts };
    }
  }
  return undefined;
}

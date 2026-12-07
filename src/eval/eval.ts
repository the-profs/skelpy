import { mentionsField } from "../check/walk.ts";
import type { SExpr } from "../syntax/expr.ts";
import { rowAt } from "../value/rows.ts";
import { equal, field, fitsInt, isTruthy, rec, reveal, shortId, show, vint, vbool, vtext, NONE, type Value } from "../value/value.ts";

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
  forgotten?: (id: Value) => boolean;
  textMax?: number;
  // `kind` is the record a query's rows are read as, and `one` says it gives one row or none.
  query?: (recv: Value, sql: string, params: Value[], read?: { kind: string; one: boolean }) => Value;
  verify?: (recv: Value, text: string) => boolean;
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
    case "forgotten":
      return vbool(hooks?.forgotten?.(evalExpr(e.subject, env, hooks)) ?? false);
    case "bool":
      return vbool(e.v);
    case "money":
      return { t: "money", cents: e.cents, cur: e.cur };
    case "name": {
      hooks?.onRead?.(e.n);
      if (e.n === "anyone") return vbool(true);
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
      if (e.pattern.k === "none") return vbool(subject.t === "none");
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
      const xs: Value[] = [];
      for (const item of list.xs) {
        const scope = new Map(env);
        scope.set(e.item, item);
        xs.push(evalExpr(e.body, scope, hooks));
      }
      if (!e.agg) return { t: "list", xs };
      hooks?.onAggregate?.(e, list.xs, xs);
      if (e.agg === "count") return vint(BigInt(xs.filter(isTruthy).length));
      return xs.reduce((sum, value) => bin("+", sum, value), e.init ? evalExpr(e.init, env, hooks) : vint(0));
    }
    case "unop": {
      const a = evalExpr(e.a, env, hooks);
      if (e.op === "not") return vbool(!isTruthy(a));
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
      if (e.name === "short" && e.args.length === 0) {
        const recv = evalExpr(e.recv, env, hooks);
        return vtext(shortId(recv));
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

function holeHooks(pures: Map<string, PureRef>): EvalHooks {
  const hooks: EvalHooks = {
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

export function evalHole(e: SExpr, env: Env, pures: Map<string, PureRef>): Value {
  return evalExpr(e, env, holeHooks(pures));
}

// The condition of an `if` in a screen, and the names it binds for what the branch shows, as in an effect:
// `rows[id] is some(row) and row.n > 3` binds `row`.
export function evalHoleBound(e: SExpr, env: Env, pures: Map<string, PureRef>): { value: Value; binds: [string, Value][] } {
  return evalBound(e, env, holeHooks(pures));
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
  throw new Error(`cannot ${op} ${a.t} and ${b.t}`);
}

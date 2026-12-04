import { mentionsField } from "./check/walk.ts";
import type { SExpr } from "./syntax/expr.ts";
import { equal, field, isTruthy, rec, reveal, show, vint, vbool, vtext, NONE, type Value } from "./value/value.ts";

export type Env = Map<string, Value>;

export type FoldStat = { collection: string; rows: number; personal: boolean };

export type EvalHooks = {
  idNew?: () => Value;
  versions?: Map<string, number>;
  recordVersion?: (name: string) => number;
  personal?: (name: string) => boolean;
  onFold?: (stat: FoldStat) => void;
  onRead?: (name: string) => void;
  declassify?: (expr: SExpr, value: Value) => Value;
  pending?: (name: string) => boolean;
  forgotten?: (id: Value) => boolean;
  textMax?: number;
  query?: (recv: Value, sql: string, params: Value[]) => Value;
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
      if (/^[A-Z]/.test(e.n)) return { t: "tag", name: e.n };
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
    case "if":
      return isTruthy(evalExpr(e.cond, env, hooks)) ? evalExpr(e.then, env, hooks) : evalExpr(e.else, env, hooks);
    case "declassify":
      if (!hooks?.declassify) throw new Error("declassify is only available inside an effect");
      return hooks.declassify(e.expr, evalExpr(e.expr, env, hooks));
    case "fold": {
      const list = evalExpr(e.list, env, hooks);
      if (list.t !== "list") throw new Error("fold expects a list");
      let acc = evalExpr(e.init, env, hooks);
      const personal = mentionsPersonal(e.body, hooks?.personal ?? (() => false));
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
      return { t: "list", xs };
    }
    case "unop": {
      const a = evalExpr(e.a, env, hooks);
      if (e.op === "not") return vbool(!isTruthy(a));
      if (a.t !== "int") throw new Error("neg expects int");
      return vint(-a.n);
    }
    case "binop":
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
      if (e.name === "query") {
        const sql = e.args[0];
        if (!sql || sql.k !== "text") throw new Error("a query is a literal and its parameters stay separate");
        const recv = evalExpr(e.recv, env, hooks);
        const params = e.args.slice(1).map((arg) => evalExpr(arg, env, hooks));
        if (!hooks?.query) throw new Error("query is only available on the server");
        return hooks.query(recv, sql.s, params);
      }
      if (e.recv.k === "name" && e.recv.n === "Id" && e.name === "new" && e.args.length === 0) {
        if (!hooks?.idNew) throw new Error("Id.new is only available inside an effect");
        return hooks.idNew();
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

export function interpolate(parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }>, env: Env, pures: Map<string, PureRef>): string {
  let out = "";
  for (const p of parts) {
    if (p.k === "lit") out += p.s;
    else out += show(evalHole(p.e, env, pures));
  }
  return out;
}

export function evalHole(e: SExpr, env: Env, pures: Map<string, PureRef>): Value {
  const hooks: EvalHooks = {
    pure: (name, args, scope) => {
      const pure = pures.get(name);
      if (!pure) return undefined;
      const next = new Map(scope);
      pure.params.forEach((param, index) => next.set(param, args[index] ?? NONE));
      return evalExpr(pure.body, next, hooks);
    },
  };
  return evalExpr(e, env, hooks);
}

function contributes(expr: SExpr, env: Env, hooks: EvalHooks | undefined, personal: (name: string) => boolean): boolean {
  if (expr.k === "if") {
    if (mentionsPersonal(expr.cond, personal)) return true;
    const branch = isTruthy(evalExpr(expr.cond, env, hooks)) ? expr.then : expr.else;
    return contributes(branch, env, hooks, personal);
  }
  return mentionsPersonal(expr, personal);
}

function mentionsPersonal(expr: SExpr, personal: (name: string) => boolean): boolean {
  return mentionsField(expr, personal);
}

function indexValue(a: Value, i: Value): Value {
  if (a.t !== "list") return NONE;
  if (i.t === "int") {
    const item = a.xs[Number(i.n)];
    return item ? { t: "some", v: item } : NONE;
  }
  for (const item of a.xs) {
    if (equal(item, i)) return { t: "some", v: item };
    const id = field(item, "id");
    if (id && equal(id, i)) return { t: "some", v: item };
  }
  return NONE;
}

function bin(op: string, a: Value, b: Value): Value {
  if (op === "==" || op === "!=") {
    if (a.t === "none" || a.t === "some" || b.t === "none" || b.t === "some") throw new Error("cannot compare Option");
    if ((a.t === "tag") !== (b.t === "tag")) throw new Error("cannot compare a tag with another type");
    const same = equal(a, b);
    return vbool(op === "==" ? same : !same);
  }
  if (op === "and") return vbool(isTruthy(a) && isTruthy(b));
  if (op === "or") return vbool(isTruthy(a) || isTruthy(b));
  if (a.t === "int" && b.t === "int") {
    if (op === "+") return vint(a.n + b.n);
    if (op === "-") return vint(a.n - b.n);
    if (op === "*") return vint(a.n * b.n);
    if (op === "/") return vint(a.n / b.n);
    if (op === "<") return vbool(a.n < b.n);
    if (op === ">") return vbool(a.n > b.n);
  }
  if (a.t === "money" && b.t === "money" && a.cur === b.cur) {
    if (op === "+") return { t: "money", cents: a.cents + b.cents, cur: a.cur };
    if (op === "-") return { t: "money", cents: a.cents - b.cents, cur: a.cur };
  }
  if (a.t === "money" && b.t === "int" && op === "*") return { t: "money", cents: a.cents * b.n, cur: a.cur };
  if ((a.t === "money" || b.t === "money") && op === "/") throw new Error("money cannot be divided");
  if (a.t === "text" && b.t === "text" && op === "+") return vtext(a.s + b.s);
  throw new Error(`cannot ${op} ${a.t} and ${b.t}`);
}

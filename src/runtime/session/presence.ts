import type { SExpr } from "../../syntax/expr.ts";
import { evalExpr, type Env } from "../../eval/eval.ts";
import type { Item } from "../../syntax/parser.ts";
import type { Ui } from "../../syntax/ui.ts";
import { isTruthy, NONE, rec, vint, type Value } from "../../value/value.ts";

export type SessionState = {
  id: Value;
  locals: Map<string, Value>;
  presence: Map<string, Value>;
  cursor: bigint;
  screen: string;
  args: Value[];
  stack: { screen: string; args: Value[] }[];
  scroll: Map<string, number>;
  mode: "connected" | "late" | "suspended" | "caught_up";
};

export type ScreenItem = Item & { k: "screen" };

export function layerLocal(ui: Ui[]): string | null {
  const walk = (nodes: Ui[], flag: string | null): string | null => {
    for (const node of nodes) {
      if (node.k === "if") {
        const next = node.cond.k === "name" ? node.cond.n : flag;
        const then = walk(node.then, next);
        if (then) return then;
        const other = walk(node.else, flag);
        if (other) return other;
        continue;
      }
      if (node.k === "layer") return flag;
      if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell") {
        const found = walk(node.children, flag);
        if (found) return found;
      }
    }
    return null;
  };
  return walk(ui, null);
}

export function openSession(
  sessions: Map<string, SessionState>,
  present: Set<string>,
  name: string,
  id: Value | undefined,
  home: ScreenItem,
  base: Env,
  alloc: () => Value,
): Value {
  let state = sessions.get(name);
  if (!state) {
    const locals = new Map<string, Value>();
    const presence = new Map<string, Value>();
    for (const local of home.locals) {
      if (local.k === "local") locals.set(local.name, evalExpr(local.expr, base));
    }
    for (const p of home.presence) {
      if (p.k === "presence") presence.set(p.name, evalExpr(p.expr, base));
    }
    state = {
      id: id ?? alloc(),
      locals,
      presence,
      cursor: 0n,
      screen: home.name,
      args: [],
      stack: [],
      scroll: new Map(),
      mode: "connected",
    };
    sessions.set(name, state);
  } else if (id) state.id = id;
  if (state.mode !== "suspended") present.add(name);
  return state.id;
}

export function resetSurface(state: SessionState, screen: ScreenItem, base: Env) {
  state.locals.clear();
  state.presence.clear();
  for (const local of screen.locals) {
    if (local.k === "local") state.locals.set(local.name, evalExpr(local.expr, base));
  }
  for (const item of screen.presence) {
    if (item.k === "presence") state.presence.set(item.name, evalExpr(item.expr, base));
  }
}

export function presenceList(
  sessions: Map<string, SessionState>,
  present: Set<string>,
  session: string,
  screen: ScreenItem,
  allowed: (session: string, screen: ScreenItem, args: Value[]) => boolean,
): Value {
  const fields: Record<string, Value> = { count: vint(present.size) };
  const viewer = sessions.get(session);
  const viewerAllowed = !viewer || allowed(session, screen, viewer.args);
  for (const item of screen.presence) {
    if (item.k !== "presence") continue;
    const xs: Value[] = [];
    if (viewerAllowed) {
      for (const [other, state] of sessions) {
        if (other === session || !present.has(other) || state.screen !== screen.name) continue;
        if (!allowed(other, screen, state.args)) continue;
        const value = state.presence.get(item.name);
        if (value) xs.push(value);
      }
    }
    fields[item.name] = { t: "list", xs };
  }
  return rec(fields);
}

export function shownPresence(
  sessions: Map<string, SessionState>,
  present: Set<string>,
  session: string,
  screen: ScreenItem,
  name: string,
  own: Value | undefined,
  fallback: Value,
  allowed: (session: string, screen: ScreenItem, args: Value[]) => boolean,
): Value {
  const mine = own ?? fallback;
  const viewer = sessions.get(session);
  if (viewer && !allowed(session, screen, viewer.args)) return mine;
  const others = [...sessions.entries()].filter(([other, state]) => {
    if (other === session || !present.has(other) || state.screen !== screen.name) return false;
    return allowed(other, screen, state.args);
  });
  if (mine.t !== "bool") return mine;
  const on = mine.v || others.some(([, state]) => {
    const value = state.presence.get(name);
    return value?.t === "bool" && value.v;
  });
  return { t: "bool", v: on };
}

export function screenAllowed(
  sessions: Map<string, SessionState>,
  session: string,
  screen: ScreenItem,
  args: Value[],
  base: Env,
  bind: (env: Env) => void,
  evalAt: (expr: SExpr, env: Env) => Value,
): boolean {
  if (!screen.allow) return true;
  const env = new Map(base);
  const state = sessions.get(session);
  env.set("caller", state?.id ?? NONE);
  bind(env);
  screen.params.forEach((param, index) => env.set(param.name, args[index] ?? NONE));
  return isTruthy(evalAt(screen.allow, env));
}

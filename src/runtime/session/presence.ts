import type { SExpr } from "../../syntax/expr.ts";
import { evalExpr, type Env } from "../../eval/eval.ts";
import type { Item } from "../../syntax/parser.ts";
import type { Ui } from "../../syntax/ui.ts";
import { innerUis } from "../../check/walk.ts";
import { equal, isTruthy, NONE, rec, vint, type Value } from "../../value/value.ts";

export type SessionState = {
  id: Value;
  locals: Map<string, Value>;
  presence: Map<string, Value>;
  cursor: bigint;
  screen: string;
  args: Value[];
  // The organisation the window works in, on a screen of one, in a program with a tenant.
  tenant?: Value;
  stack: { screen: string; args: Value[]; tenant?: Value }[];
  scroll: Map<string, number>;
  mode: "connected" | "late" | "suspended" | "caught_up";
  // The languages the window's browser prefers, and the languages of the texts it was last sent, one for each file
  // of texts, joined (runtime/session/texts.ts).
  languages?: string[];
  said?: string;
  // A window of another node of a cluster, which that node said is here, for presence alone.
  remote?: string;
};

export type ScreenItem = Item & { k: "screen" };

// The window opened last on this node, which a test's line without `as` is: a window of another node is not one.
export function lastWindow(sessions: Map<string, SessionState>): string | undefined {
  let last: string | undefined;
  for (const [name, state] of sessions) if (!state.remote) last = name;
  return last;
}

// The local whose `if` shows a dialog of the screen, which `back` sets to false before it goes back.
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
      // A dialog shown by a local is closed by `back`, which sets that local to false.
      if (node.k === "el" && node.tag === "dialog") return flag;
      for (const inner of innerUis(node)) {
        const found = walk(inner, flag);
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
  window = true,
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
  // Only a window is present: the clock, the operator, a gate, and a call another node sent are callers, not windows.
  if (window && state.mode !== "suspended") present.add(name);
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

// Where a window is: its screen and the arguments it was opened with, so `screen Chat(room: Id)` in one room is
// not with the windows in another. A presence marked `across` is shared on the whole screen, whatever its arguments.
function samePlace(state: SessionState, screen: ScreenItem, args: Value[], across: boolean): boolean {
  if (state.screen !== screen.name) return false;
  if (across) return true;
  return state.args.length === args.length && state.args.every((value, i) => equal(value, args[i]!));
}

// The other windows that a window sees in a presence: awake, at its place, and allowed on the screen they are on.
function othersHere(
  sessions: Map<string, SessionState>,
  present: Set<string>,
  session: string,
  screen: ScreenItem,
  across: boolean,
  allowed: (session: string, screen: ScreenItem, args: Value[]) => boolean,
): SessionState[] {
  const args = sessions.get(session)?.args ?? [];
  const out: SessionState[] = [];
  for (const [other, state] of sessions) {
    if (other === session || !present.has(other) || !samePlace(state, screen, args, across)) continue;
    if (allowed(other, screen, state.args)) out.push(state);
  }
  return out;
}

export function presenceList(
  sessions: Map<string, SessionState>,
  present: Set<string>,
  session: string,
  screen: ScreenItem,
  allowed: (session: string, screen: ScreenItem, args: Value[]) => boolean,
): Value {
  const viewer = sessions.get(session);
  const viewerAllowed = !viewer || allowed(session, screen, viewer.args);
  const self = present.has(session) ? 1 : 0;
  // `presence.count` is the windows at this place, this one with them.
  const count = viewerAllowed ? self + othersHere(sessions, present, session, screen, false, allowed).length : self;
  const fields: Record<string, Value> = { count: vint(count) };
  for (const item of screen.presence) {
    if (item.k !== "presence") continue;
    const xs: Value[] = [];
    if (viewerAllowed) {
      for (const state of othersHere(sessions, present, session, screen, !!item.across, allowed)) {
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
  item: { name: string; across?: boolean },
  own: Value | undefined,
  fallback: Value,
  allowed: (session: string, screen: ScreenItem, args: Value[]) => boolean,
): Value {
  const mine = own ?? fallback;
  const viewer = sessions.get(session);
  if (viewer && !allowed(session, screen, viewer.args)) return mine;
  if (mine.t !== "bool") return mine;
  const on = mine.v || othersHere(sessions, present, session, screen, !!item.across, allowed).some((state) => {
    const value = state.presence.get(item.name);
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

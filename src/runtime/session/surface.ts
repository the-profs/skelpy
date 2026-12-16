import { pathAt } from "./address.ts";
import { reachablePures } from "../../check/effect/effects.ts";
import type { Program } from "../../check/program.ts";
import { encode } from "../../value/codec.ts";
import { evalExpr, type Env } from "../../eval/eval.ts";
import { exprValue, uiValue } from "../../wire/wire.ts";
import { rec, vint, vtext, NONE, type Value } from "../../value/value.ts";
import { forViewer, holdsPersonal } from "../../value/personal.ts";
import { cachedTotal, cachedWindow, flowChanged, flowNames, flowPatch, rowCondition, rowFields, screenCalls, totalsOf, type FlowCache } from "./flow.ts";
import { freeNames } from "../../check/walk.ts";
import { readsGuests } from "../../check/relation.ts";
import type { Item } from "../../syntax/parser.ts";
import { cachedEnvelope, cachedShell, scrollKey, type PatchCache } from "./patch.ts";
import { presenceList, shownPresence, type ScreenItem, type SessionState } from "./presence.ts";
import { languagesOf, saidOf, textsValue } from "./texts.ts";

export type SurfaceHost = {
  readonly prog: Program;
  readonly seq: bigint;
  // Changes when a window's view of the state may: a commit, or, on a node of a cluster, a copy of another node.
  readonly viewSeq: bigint;
  readonly screen: string;
  readonly screenArgs: Value[];
  readonly slow: boolean;
  readonly flowCap: number;
  lastPatchBytes: number;
  lastChanged: Record<string, Value>;
  lastFields: string[];
  lastFlows: string[];
  lastEffect: string;
  readonly causes: boolean;
  readonly audits: boolean;
  readonly lastCause: { caller: Value | null; before: Record<string, Value> };
  callerName(caller: Value, session: string): string;
  readonly sessions: Map<string, SessionState>;
  readonly present: Set<string>;
  readonly flow: FlowCache;
  readonly patches: PatchCache;
  session(name: string): Value;
  visibleShared(): Env;
  hasPresence(session: string, name: string): boolean;
  screenFor(session: string): ScreenItem;
  screenAllowed(session: string, screen: ScreenItem, args: Value[]): boolean;
  // Whether the window is a guest's, in an organisation its person is not a member of.
  guest(session: string): boolean;
  // The collections of an organisation as a window in it reads them: its rows alone.
  scopeTo(env: Env, tenant: Value | null, names: Iterable<string>): void;
  callerForgotten(session: string): boolean;
  openEffects(session: string): string[];
  patchesSince(seq: bigint): Record<string, Value> | null;
};

export function projectSnapshot(host: SurfaceHost, session: string, full = true): Value {
  host.session(session);
  const screen = host.screenFor(session);
  const state = host.sessions.get(session)!;
  // A window whose language changed is sent its texts, which no other window shares.
  const chosen = languagesOf(host.prog, state);
  const speaking = host.prog.texts.size > 0 && (full || saidOf(chosen) !== state.said);
  // A guest's window is sent less than the members', so it never takes their patch.
  if (!full && !speaking && host.flow.on && !(host.prog.tenant && host.guest(session)) && canSharePatch(host, screen)) {
    const shared = sharedPatch(host, session, screen, state);
    if (shared) {
      state.cursor = host.seq;
      return patchEnvelope(host, session, screen, state, shared.changed);
    }
  }
  const env = visibleEnv(host, session, screen, full || patchNeedsPresence(host, screen));
  applyFlows(host, env, screen, session);
  const shell = patchShell(host);
  const body: Record<string, Value> = {
    k: vtext(full ? "snap" : "patch"),
    screen: vtext(screen.name),
    seq: shell.seq,
    bytes: shell.bytes,
    slow: shell.slow,
    mode: vtext(state.mode),
    fields: shell.fields,
    flows: shell.flows,
    effects: shell.effects,
    scrolls: rec(Object.fromEntries([...state.scroll].map(([name, at]) => [name, vint(BigInt(at))]))),
    open: openList(host, session),
    forgotten: { t: "bool", v: host.callerForgotten(session) },
  };
  if (speaking) {
    body.texts = textsValue(host.prog, chosen);
    state.said = saidOf(chosen);
  }
  if (full) {
    // Under `skelpy dev` the window checks its page and says what fails.
    if (host.audits) body.audit = { t: "bool", v: true };
    // Where the window is, for the browser to show and keep in its history.
    body.path = vtext(pathAt(host.prog, screen.name, state.args, state.tenant));
    body.env = rec(Object.fromEntries([...env].flatMap(([key, value]) => {
      const shown = shownValue(host.prog, screen, key, value, state.id);
      return shown ? [[key, shown]] : [];
    })));
    body.ui = uiValue(screen.ui);
    body.pures = purePayload(host, screen);
    for (const flow of host.prog.flows.values()) {
      if (env.has(flow.name)) host.flow.seen.set(`${session}\0${flow.name}`, env.get(flow.name)!);
    }
  } else {
    body.changed = rec(clientChanges(host, session, env));
    const by = causedBy(host, session);
    if (by) body.cause = causeOf(host, session, screen, by, body.changed);
  }
  state.cursor = host.seq;
  return rec(body);
}

export function screenDocument(host: SurfaceHost, name: string): Value {
  const screen = host.prog.screens.get(name);
  if (!screen) return rec({ k: vtext("screen"), screen: vtext(name) });
  return rec({
    k: vtext("screen"),
    screen: vtext(name),
    ui: uiValue(screen.ui),
    pures: purePayload(host, screen),
  });
}

export function reconnectView(host: SurfaceHost, session: string, cursor: bigint): Value {
  host.session(session);
  const changed = cursor <= 0n || cursor > host.seq ? null : host.patchesSince(cursor);
  // A window from before what the log holds in memory, as before the checkpoint a server opened from, is sent its
  // screen whole: what changed since it is not all there.
  if (!changed) return projectSnapshot(host, session, true);
  host.lastChanged = changed;
  host.lastPatchBytes = encode(rec(changed)).length;
  return projectSnapshot(host, session, false);
}

// What a window changed of its own, a value it keeps or where it scrolled: its flows and totals worked out again,
// whole, for its next patch alone. They are the window's, and never what changed for the others, which is the
// program's state (`lastChanged`).
export function publishSession(host: SurfaceHost, session: string, own: Record<string, Value> = {}) {
  const screen = host.screenFor(session);
  const env = visibleEnv(host, session, screen);
  applyFlows(host, env, screen, session);
  const changed = Object.assign((host.patches.extra[session] ??= {}), own);
  for (const flow of host.prog.flows.values()) {
    if (env.has(flow.name)) changed[flow.name] = wholeWindow(host, session, flow.name, env.get(flow.name)!);
  }
  for (const total of totalsOf(host.prog, screen)) changed[total.name] = env.get(total.name)!;
  noteSession(host, session, "", changed);
}

// A flow sent whole, which the window takes in place of what it holds; the next patch is a change from it.
function wholeWindow(host: SurfaceHost, session: string, name: string, value: Value): Value {
  host.flow.seen.set(`${session}\0${name}`, value);
  return value;
}

export function noteSession(host: SurfaceHost, session: string, effect: string, changes: Record<string, Value> = host.lastChanged) {
  const fields = Object.keys(changes).filter((name) => !host.prog.flows.has(name) && !collectionName(host.prog, name));
  const flows = Object.keys(changes).filter((name) => host.prog.flows.has(name));
  for (const flow of host.prog.flows.values()) {
    if (flowChanged(host.prog, flow, changes) && !flows.includes(flow.name)) flows.push(flow.name);
  }
  host.lastFields = fields;
  host.lastFlows = flows;
  host.lastEffect = effect;
  void session;
}

function canSharePatch(host: SurfaceHost, screen: ScreenItem): boolean {
  if (Object.keys(host.patches.extra).length > 0) return false;
  if (patchNeedsPresence(host, screen)) return false;
  const calls = screenCalls(host.flow, screen);
  const sameForAll = (flow: Item & { k: "flow" }) => flow.params.length === 0 && flowNames(host.prog, host.flow, flow).every((name) => name !== "caller" && !!rowFields(host.prog, flow)?.has(name));
  for (const flow of host.prog.flows.values()) {
    if (!calls.has(flow.name) || !flowChanged(host.prog, flow, host.lastChanged)) continue;
    if (!sameForAll(flow)) return false;
  }
  // A total is the same for every window when its rows are, and it reads nothing of the window.
  for (const total of totalsOf(host.prog, screen)) {
    const flow = host.prog.flows.get(total.flow)!;
    if (!flowChanged(host.prog, flow, host.lastChanged)) continue;
    if (!sameForAll(flow) || freeNames(total.expr).some((name) => name !== flow.name)) return false;
  }
  return true;
}

function sharedPatch(
  host: SurfaceHost,
  session: string,
  screen: ScreenItem,
  state: { scroll: Map<string, number> },
): { changed: Value; windows: [string, Value][] } | null {
  const key = `${screen.name}\0${scrollKey(state.scroll)}`;
  const hit = host.patches.shared.get(key);
  // A patch that holds a person's value is what one window receives, so it is built for each window.
  if (hit?.personal) return null;
  if (hit) {
    for (const [name, value] of hit.windows) host.flow.seen.set(`${session}\0${name}`, value);
    return hit;
  }
  const env = visibleEnv(host, session, screen, false);
  applyFlows(host, env, screen, session);
  const changed = rec(clientChanges(host, session, env));
  const windows: [string, Value][] = [];
  for (const flow of host.prog.flows.values()) {
    const value = env.get(flow.name);
    if (value) windows.push([flow.name, value]);
  }
  const built = { changed, windows, personal: holdsPersonal(changed) || windows.some(([, value]) => holdsPersonal(value)) };
  host.patches.shared.set(key, built);
  return built;
}

function openList(host: SurfaceHost, session: string): Value {
  return { t: "list", xs: host.openEffects(session).map((name) => vtext(name)) };
}

function patchEnvelope(
  host: SurfaceHost,
  session: string,
  screen: ScreenItem,
  state: { mode: string; scroll: Map<string, number> },
  changed: Value,
): Value {
  const by = causedBy(host, session);
  const key = `${screen.name}\0${state.mode}\0${scrollKey(state.scroll)}\0${host.openEffects(session).join(",")}\0${host.callerForgotten(session) ? 1 : 0}\0${by}`;
  if (host.flow.on) {
    const hit = host.patches.envelopes.get(key);
    if (hit) return hit;
  }
  const shell = patchShell(host);
  const body: Record<string, Value> = {
    k: vtext("patch"),
    screen: vtext(screen.name),
    seq: shell.seq,
    bytes: shell.bytes,
    slow: shell.slow,
    mode: vtext(state.mode),
    fields: shell.fields,
    flows: shell.flows,
    effects: shell.effects,
    scrolls: rec(Object.fromEntries([...state.scroll].map(([name, at]) => [name, vint(BigInt(at))]))),
    open: openList(host, session),
    forgotten: { t: "bool", v: host.callerForgotten(session) },
    changed,
    ...(by ? { cause: causeOf(host, session, screen, by, changed) } : {}),
  };
  return cachedEnvelope(host.patches, host.flow.on, key, body);
}

// Why a patch changed what it changed, under `skelpy dev`: the effect, who called it, and each value of the server the
// window receives from what it was to what it is, each as the window may see it. A flow is said by the shell.
// Who called the effect a patch comes from, as this window is told it, or nothing when no cause is said.
function causedBy(host: SurfaceHost, session: string): string {
  return host.causes && host.lastEffect && host.lastCause.caller ? host.callerName(host.lastCause.caller, session) : "";
}

function causeOf(host: SurfaceHost, session: string, screen: ScreenItem, by: string, changed: Value): Value {
  const viewer = host.sessions.get(session)?.id;
  const changes: Value[] = [];
  for (const [name, before] of Object.entries(host.lastCause.before)) {
    const after = changed.t === "rec" ? changed.f.find(([key]) => key === name)?.[1] : undefined;
    const was = after ? shownValue(host.prog, screen, name, before, viewer) : null;
    if (after && was) changes.push(rec({ name: vtext(name), before: was, after }));
  }
  return rec({ effect: vtext(host.lastEffect), by: vtext(by), changes: { t: "list", xs: changes } });
}

function patchShell(host: SurfaceHost) {
  return cachedShell(
    host.patches,
    host.flow.on,
    host.viewSeq,
    host.seq,
    host.lastFields,
    host.lastFlows,
    host.lastEffect,
    host.slow,
    host.lastPatchBytes,
  );
}

function patchNeedsPresence(host: SurfaceHost, screen: ScreenItem): boolean {
  const presence = new Set(screen.presence.flatMap((item) => (item.k === "presence" ? [item.name] : [])));
  for (const name of Object.keys(host.lastChanged)) {
    if (name === "presence" || presence.has(name)) return true;
  }
  const calls = screenCalls(host.flow, screen);
  for (const flow of host.prog.flows.values()) {
    if (!calls.has(flow.name) || !flowChanged(host.prog, flow, host.lastChanged)) continue;
    for (const name of flowNames(host.prog, host.flow, flow)) if (presence.has(name)) return true;
  }
  return false;
}

function visibleEnv(host: SurfaceHost, session: string, screen: ScreenItem, withPresence = true): Env {
  const env = host.visibleShared();
  const state = host.sessions.get(session);
  if (state) {
    for (const [k, v] of state.locals) env.set(k, v);
    for (const [k, v] of state.presence) env.set(k, v);
    // Bound after what the window keeps, so a window name never covers it.
    env.set("caller", state.id);
  }
  // The window's organisation, which its flows read the rows of: none on a screen outside any.
  if (host.prog.tenant) env.set("tenant", state?.tenant ?? NONE);
  host.scopeTo(env, state?.tenant ?? null, conditionReads(host.prog, screen));
  // Inside an organisation, anyone is anyone who belongs to it: a guest's window reads it false.
  if (host.prog.tenant && host.guest(session)) env.set("anyone", { t: "bool", v: false });
  for (const local of screen.locals) {
    if (local.k === "local" && !env.has(local.name)) env.set(local.name, evalExpr(local.expr, env));
  }
  for (const p of screen.presence) {
    if (p.k !== "presence") continue;
    const own = state?.presence.get(p.name);
    if (!withPresence) {
      if (!env.has(p.name)) env.set(p.name, own ?? evalExpr(p.expr, env));
      continue;
    }
    const fallback = evalExpr(p.expr, env);
    env.set(p.name, shownPresence(host.sessions, host.present, session, screen, p, own, fallback, (who, item, args) => host.screenAllowed(who, item, args)));
  }
  const args = state?.args ?? host.screenArgs;
  screen.params.forEach((param, index) => {
    if (!env.has(param.name)) env.set(param.name, args[index] ?? NONE);
  });
  if (withPresence) {
    env.set("presence", presenceList(host.sessions, host.present, session, screen, (name, item, args) => host.screenAllowed(name, item, args)));
  }
  return env;
}

function clientChanges(host: SurfaceHost, session: string, env: Env): Record<string, Value> {
  const own = host.patches.extra[session] ?? {};
  const changed: Record<string, Value> = { ...own };
  delete host.patches.extra[session];
  const screen = host.screenFor(session);
  for (const [name, value] of Object.entries(host.lastChanged)) {
    // What changed for every window is the program's state, and presence, which each window works out as its own. A
    // value a window keeps, and a flow, are its own, and never taken from what another window changed.
    if (name !== "presence" && !host.prog.shared.has(name) && !host.hasPresence(session, name)) continue;
    const next = name === "presence" && env.has("presence")
      ? env.get("presence")!
      : host.hasPresence(session, name) && env.has(name)
        ? env.get(name)!
        : value;
    const shown = shownValue(host.prog, screen, name, next, host.sessions.get(session)?.id);
    if (shown) changed[name] = shown;
  }
  for (const flow of host.prog.flows.values()) {
    if (flowChanged(host.prog, flow, host.lastChanged) && env.has(flow.name)) {
      // A flow the window is sent whole already is sent whole again, as it is now.
      changed[flow.name] = flow.name in own ? wholeWindow(host, session, flow.name, env.get(flow.name)!) : flowPatch(host.flow, session, flow.name, env.get(flow.name)!);
    }
  }
  for (const total of totalsOf(host.prog, screen)) {
    const flow = host.prog.flows.get(total.flow)!;
    if (flowChanged(host.prog, flow, host.lastChanged) || freeNames(total.expr).some((name) => host.lastChanged[name] !== undefined)) changed[total.name] = env.get(total.name)!;
  }
  return changed;
}

// The shared names the conditions of a screen's flows read, a view's allow, a flow's where, or a relation, and the
// rows of a relation a view shows a field to, which a window in an organisation reads of its organisation alone.
const readsOfConditions = new WeakMap<object, Set<string>>();

function conditionReads(prog: Program, screen: ScreenItem): Set<string> {
  let found = readsOfConditions.get(screen);
  if (!found) {
    found = new Set();
    const reads = prog.reads.get(screen.name);
    for (const flow of prog.flows.values()) {
      if (!reads?.has(flow.name)) continue;
      for (const condition of [rowCondition(prog, flow), rowCondition(prog, flow, true)]) {
        if (condition) for (const name of freeNames(condition)) if (prog.shared.has(name)) found.add(name);
      }
      // And the rows of a relation its view shows a field to, which say who receives it.
      for (const owned of prog.views.get(flow.view)?.owned ?? []) {
        const relation = owned.relation ? prog.relations.get(owned.relation) : undefined;
        if (relation) found.add(relation.collection);
      }
    }
    readsOfConditions.set(screen, found);
  }
  return found;
}

function applyFlows(host: SurfaceHost, env: Env, screen: ScreenItem, session: string) {
  const calls = screenCalls(host.flow, screen);
  const reads = host.prog.reads.get(screen.name);
  // A guest's window is sent the rows of a view whose allow reads a relation across organisations, and of every
  // other flow none, and a total of none.
  const guest = host.prog.tenant && host.guest(session);
  const shut = (flow: Item & { k: "flow" }) => guest && !readsGuests(host.prog, host.prog.views.get(flow.view)?.allow);
  for (const flow of host.prog.flows.values()) {
    const args = calls.get(flow.name);
    if (!reads?.has(flow.name)) continue;
    if (flow.params.length > 0 && !args) continue;
    if (shut(flow)) {
      env.set(flow.name, { t: "list", xs: [] });
      continue;
    }
    const scope = new Map(env);
    flow.params.forEach((param, i) => {
      const arg = args?.[i];
      if (arg) scope.set(param.name, evalExpr(arg, env));
    });
    const window = cachedWindow(host.prog, host.flow, host.viewSeq, flow, scope, host.sessions.get(session)?.scroll.get(flow.name) ?? null, host.flowCap);
    env.set(flow.name, forViewer(window, host.sessions.get(session)?.id));
  }
  for (const total of totalsOf(host.prog, screen)) env.set(total.name, cachedTotal(host.prog, host.flow, host.viewSeq, total, env, shut(host.prog.flows.get(total.flow)!)));
}

function purePayload(host: SurfaceHost, screen: ScreenItem): Value {
  const names = new Set(reachablePures(host.prog, screen));
  return {
    t: "list",
    xs: [...host.prog.pures.values()]
      .filter((pure) => names.has(pure.name))
      .map((pure) =>
        rec({
          name: vtext(pure.name),
          params: { t: "list", xs: pure.params.map((param) => vtext(param.name)) },
          body: exprValue(pure.body),
        }),
      ),
  };
}

function collectionName(prog: Program, name: string): boolean {
  return prog.shared.get(name)?.init.k === "list";
}

// What a window receives of one name. What the window keeps and the names the screen binds go as they are.
// Of the server's state, a flow or a shared name goes only when the screen reads it, a collection never goes
// (its flows do), and of a shared record only the fields the screen reads.
// Wherever it is, a person's value reaches only that person's window, and anyone else's receives it sealed.
function shownValue(prog: Program, screen: ScreenItem, name: string, value: Value, viewer: Value | undefined): Value | null {
  const isFlow = prog.flows.has(name);
  if (!prog.shared.has(name) && !isFlow) return forViewer(value, viewer);
  if (collectionName(prog, name)) return null;
  const reads = prog.reads.get(screen.name);
  if (!reads?.has(name)) return null;
  const fields = reads.get(name);
  if (!fields || value.t !== "rec") return forViewer(value, viewer);
  return forViewer({ ...value, f: value.f.filter(([key]) => fields.has(key)) }, viewer);
}

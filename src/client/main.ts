import { decode, encode } from "../codec.ts";
import { applyDelta, isDelta } from "../delta.ts";
import { evalHole, valueToExpr, type Env, type PureRef } from "../eval.ts";
import type { SExpr } from "../expr.ts";
import { FRAME_MS, pointerGestures } from "../gestures.ts";
import { equal, field, isTruthy, show, vint, vtext, type Value } from "../value.ts";

const app = document.querySelector("#app")!;
const note = document.querySelector("#note")!;

let env: Env = new Map();
let pures = new Map<string, PureRef>();
let ui: Value[] = [];
let seq = 0n;
let hasView = false;
let slowMode = false;
let frameWarn = false;
let status = "";
let queued = false;
let structural = true;
const dirty = new Set<string>();
const bound = new Map<string, Set<HTMLElement>>();
const bindOf = new WeakMap<HTMLElement, string[]>();
let ws: WebSocket;
const cursorKey = "skelpy.seq";
const inflight = new Set<string>();
const specOf = new WeakMap<HTMLElement, Value>();
const captured = new WeakMap<HTMLElement, { name: string; value: Value }>();
let rowBinding: { name: string; value: Value } | null = null;
const cost = { bytes: 0n, fields: "", flows: "", effects: "" };
type Pending = { id: string; name: string; args: Value; field: string; gen: bigint };
const pending: Pending[] = [];
let openEffects = new Set<string>();
let callerForgotten = false;

connect();
document.addEventListener("visibilitychange", () => {
  if (ws.readyState !== WebSocket.OPEN) return;
  if (document.hidden) sendRaw(rec({ k: vtext("suspend") }));
  else sendRaw(rec({ k: vtext("resume"), seq: vint(seq) }));
});
window.addEventListener("resize", () => {
  structural = true;
  schedulePaint();
});

function connect() {
  ws = new WebSocket(`ws://${location.host}/live`);
  ws.binaryType = "arraybuffer";
  ws.onopen = () => {
    sendRaw(rec({ k: vtext("hello"), seq: vint(seq), base: { t: "bool", v: hasView } }));
    for (const call of pending) dispatch(call);
  };
  ws.onmessage = (ev) => onMessage(decode(new Uint8Array(ev.data as ArrayBuffer)));
  ws.onclose = () => setTimeout(connect, slowMode ? 600 : 200);
}

function onMessage(msg: Value) {
  const kind = textField(msg, "k");
  if (kind === "snap" || kind === "patch") {
    const next = field(msg, "seq");
    if (next?.t === "int") {
      seq = next.n;
      localStorage.setItem(cursorKey, String(seq));
    }
    const slow = field(msg, "slow");
    slowMode = slow?.t === "bool" && slow.v;
    rememberCost(msg);
    if (kind === "snap") {
      env = envFrom(field(msg, "env"));
      ui = field(msg, "ui")?.t === "list" ? field(msg, "ui")!.xs : [];
      pures = puresFrom(field(msg, "pures"));
      hasView = true;
      structural = true;
    } else {
      const changed = field(msg, "changed");
      if (changed?.t === "rec") for (const [key, val] of changed.f) {
        put(key, val);
        dirty.add(key);
      }
    }
    readOpen(msg);
    readForgotten(msg);
    const scrolls = field(msg, "scrolls");
    if (scrolls?.t === "rec") {
      for (const [name, value] of scrolls.f) {
        if (value.t !== "int") continue;
        windowSlot(name).offset = Number(value.n);
      }
    }
    schedulePaint();
  }
  if (kind === "tell") {
    const op = textField(msg, "op");
    const arg = textField(msg, "arg");
    if (op === "focus") {
      const el = document.querySelector(`[data-name="${arg}"]`);
      if (el instanceof HTMLElement) el.focus();
    }
    if (op === "scroll") {
      const el = document.querySelector(".scroll");
      if (el instanceof HTMLElement) el.scrollTop = arg === "bottom" ? el.scrollHeight : 0;
    }
    if (op === "download") {
      const link = document.createElement("a");
      link.download = arg || "download";
      link.href = URL.createObjectURL(new Blob([arg]));
      link.click();
    }
  }
  if (kind === "ok" || kind === "fail") {
    const id = textField(msg, "id");
    const index = pending.findIndex((item) => item.id === id);
    if (index >= 0) pending.splice(index, 1);
    else if (!id) pending.splice(0);
    status = kind === "fail" ? textField(msg, "failure") : "";
    for (const name of inflight) dirty.add(`pending:${name}`);
    inflight.clear();
    schedulePaint();
  }
}

function readForgotten(msg: Value) {
  const flag = field(msg, "forgotten");
  if (flag?.t === "bool") callerForgotten = flag.v;
}

function readOpen(msg: Value) {
  const open = field(msg, "open");
  if (open?.t !== "list") return;
  const next = new Set<string>();
  for (const item of open.xs) if (item.t === "text") next.add(item.s);
  for (const name of openEffects) if (!next.has(name)) dirty.add(`pending:${name}`);
  for (const name of next) if (!openEffects.has(name)) dirty.add(`pending:${name}`);
  openEffects = next;
}

function put(key: string, value: Value) {
  env.set(key, isDelta(value) ? applyDelta(env.get(key), value) : value);
}

function schedulePaint() {
  if (queued) return;
  queued = true;
  const run = () => {
    queued = false;
    const started = performance.now();
    if (structural) {
      clearBindings();
      place(app, ui, false, true);
      structural = false;
      dirty.clear();
    } else paintTouched([...dirty]);
    dirty.clear();
    if (performance.now() - started > FRAME_MS) frameWarn = true;
    showNote();
  };
  if (slowMode) setTimeout(run, 250);
  else requestAnimationFrame(run);
}

function paintTouched(keys: string[]) {
  const seen = new Set<HTMLElement>();
  for (const key of keys) {
    for (const el of bound.get(key) ?? []) {
      if (seen.has(el) || !el.isConnected) continue;
      seen.add(el);
      const node = specOf.get(el);
      if (node) fill(el, node, el.dataset.table === "1", false);
    }
  }
}

function clearBindings() {
  bound.clear();
}

function showNote() {
  note.textContent = [
    status,
    `patch ${cost.bytes} B`,
    cost.fields ? `fields ${cost.fields}` : "",
    cost.flows ? `flows ${cost.flows}` : "",
    cost.effects ? `effects ${cost.effects}` : "",
    frameWarn ? "frame" : "",
    slowMode ? "slow" : "",
  ]
    .filter(Boolean)
    .join(" · ");
}

function rememberCost(msg: Value) {
  const bytes = field(msg, "bytes");
  cost.bytes = bytes?.t === "int" ? bytes.n : 0n;
  cost.fields = names(field(msg, "fields"));
  cost.flows = names(field(msg, "flows"));
  cost.effects = names(field(msg, "effects"));
}

function bindEl(el: HTMLElement, names: string[]) {
  unbind(el);
  if (!names.length) return;
  bindOf.set(el, names);
  for (const name of names) {
    const set = bound.get(name) ?? new Set<HTMLElement>();
    set.add(el);
    bound.set(name, set);
  }
}

function unbind(el: HTMLElement) {
  const names = bindOf.get(el);
  if (!names) return;
  for (const name of names) bound.get(name)?.delete(el);
  bindOf.delete(el);
}

function depsOf(node: Value): string[] {
  const kind = textField(node, "k");
  const found: string[] = [];
  if (kind === "text") {
    const parts = field(node, "parts");
    if (parts?.t === "list") for (const part of parts.xs) exprNames(field(part, "e"), found);
  }
  if (kind === "input") found.push(textField(node, "name"));
  if (kind === "if") exprNames(field(node, "cond"), found);
  if (kind === "for") {
    const source = field(node, "source");
    if (source && source.t !== "none") exprNames(source, found);
    else found.push(textField(node, "flow"));
  }
  return [...new Set(found.filter(Boolean))];
}

function sexprNames(expr: SExpr, found: string[]) {
  if (expr.k === "name") found.push(expr.n);
  if (expr.k === "unop") sexprNames(expr.a, found);
  if (expr.k === "binop" || expr.k === "call" || expr.k === "preview") {
    if (expr.k === "binop") {
      sexprNames(expr.a, found);
      sexprNames(expr.b, found);
    } else {
      const pure = pures.get(expr.name);
      if (pure) namesOutside(pure, found);
      for (const arg of expr.args) sexprNames(arg, found);
    }
  }
  if (expr.k === "field" || expr.k === "currency") sexprNames(expr.a, found);
  if (expr.k === "if") {
    sexprNames(expr.cond, found);
    sexprNames(expr.then, found);
    sexprNames(expr.else, found);
  }
}

function exprNames(value: Value | undefined, found: string[]) {
  if (!value || value.t !== "rec") return;
  const kind = textField(value, "k");
  if (kind === "name") found.push(textField(value, "n"));
  if (kind === "pending") found.push(`pending:${textField(value, "name")}`);
  if (kind === "preview") {
    const pure = pures.get(textField(value, "name"));
    if (pure) namesOutside(pure, found);
  }
  for (const [, child] of value.f) {
    if (child.t === "rec") exprNames(child, found);
    if (child.t === "list") for (const item of child.xs) exprNames(item, found);
  }
}

function names(value: Value | undefined): string {
  if (value?.t !== "list") return "";
  return value.xs.flatMap((item) => (item.t === "text" && item.s ? [item.s] : [])).join(", ");
}

function place(parent: ParentNode & { children: HTMLCollection }, nodes: Value[], inTable: boolean, capture: boolean) {
  const stale = new Map<string, HTMLElement>();
  for (const child of [...parent.children]) {
    if (child instanceof HTMLElement && child.dataset.slot) stale.set(child.dataset.slot, child);
  }
  const ordered: HTMLElement[] = [];
  nodes.forEach((node, index) => {
    const slot = slotFor(node, index);
    const kind = textField(node, "k");
    let el = stale.get(slot);
    if (!el || el.dataset.kind !== kind) el = create(node, inTable, capture);
    else fill(el, node, inTable, capture);
    el.dataset.slot = slot;
    el.dataset.kind = kind;
    el.dataset.table = inTable ? "1" : "0";
    stale.delete(slot);
    ordered.push(el);
  });
  for (const el of stale.values()) {
    unbind(el);
    el.remove();
  }
  const host = parent as HTMLElement;
  ordered.forEach((el, index) => {
    if (host.children[index] !== el) host.insertBefore(el, host.children[index] ?? null);
  });
  if (host.id === "app") paintPage(nodes);
}

function slotFor(node: Value, index: number): string {
  const kind = textField(node, "k");
  if (kind === "input" || kind === "for") return `${kind}:${textField(node, kind === "input" ? "name" : "flow")}`;
  if (kind === "button") return `button:${textField(node, "label")}:${index}`;
  return `${kind}:${index}`;
}

function create(node: Value, inTable: boolean, capture: boolean): HTMLElement {
  const kind = textField(node, "k");
  const el = document.createElement(elementKind(kind, inTable));
  if (kind === "input") bindInput(el as HTMLInputElement);
  if (kind === "button") bindPress(el, node);
  if (kind === "scroll") bindDrag(el, node);
  fill(el, node, inTable, capture);
  return el;
}

function elementKind(kind: string, inTable: boolean): string {
  if (kind === "table") return "table";
  if (kind === "row" && inTable) return "tr";
  if (kind === "cell") return inTable ? "td" : "div";
  if (kind === "for" && inTable) return "tbody";
  if (kind === "button") return "button";
  if (kind === "input") return "input";
  if (kind === "text") return "p";
  return "div";
}

function fill(el: HTMLElement, node: Value, inTable: boolean, capture: boolean) {
  specOf.set(el, node);
  bindEl(el, depsOf(node));
  paintLook(el, node);
  const kind = textField(node, "k");
  if (kind === "column" || kind === "row") {
    el.className = kind;
    const gap = num(field(node, "gap"));
    if (gap > 0) el.style.setProperty("--gap", `${gap}px`);
    else el.style.removeProperty("--gap");
    const children = field(node, "children");
    place(el, children?.t === "list" ? children.xs : [], false, capture);
    return;
  }
  if (kind === "scroll" || kind === "layer" || kind === "cell") {
    el.className = kind === "scroll" ? "scroll" : kind === "layer" ? "layer" : "";
    if (kind === "layer") {
      el.tabIndex = -1;
      el.setAttribute("role", "dialog");
    }
    const children = field(node, "children");
    place(el, children?.t === "list" ? children.xs : [], kind === "cell" ? false : inTable, capture);
    if (kind === "layer" && !el.dataset.focused) {
      el.dataset.focused = "1";
      el.focus();
    }
    return;
  }
  if (kind === "table") {
    const children = field(node, "children");
    place(el, children?.t === "list" ? children.xs : [], true, capture);
    return;
  }
  if (kind === "text") {
    const next = textOf(node);
    if (el.textContent !== next) el.textContent = next;
    return;
  }
  if (kind === "button") {
    el.textContent = textField(node, "label");
    if (rowBinding) captured.set(el, rowBinding);
    else captured.delete(el);
    return;
  }
  if (kind === "if") {
    place(el, branch(node), false, capture);
    return;
  }
  if (kind === "for") fillFor(el, node, inTable);
  if (kind === "input") fillInput(el as HTMLInputElement, node);
}

const painted = new WeakMap<HTMLElement, Value>();

function fillFor(el: HTMLElement, node: Value, inTable: boolean) {
  const source = field(node, "source");
  const listed = source && source.t !== "none" ? evalHole(valueToExpr(source), env, pures) : undefined;
  const flow = listed ?? env.get(textField(node, "flow"));
  const item = textField(node, "item");
  const children = field(node, "children");
  const groups: { key: string; nodes: Value[] }[] = [];
  if (flow?.t === "list" && children?.t === "list") {
    flow.xs.forEach((row, index) => {
      env.set(item, row);
      const keyExpr = field(node, "key");
      const key = keyExpr && keyExpr.t !== "none" ? show(evalEncoded(keyExpr)) : String(index);
      groups.push({ key, nodes: children.xs });
      env.delete(item);
    });
  }
  const stale = new Map<string, HTMLElement>();
  for (const child of [...el.children]) if (child instanceof HTMLElement) stale.set(child.dataset.key ?? "", child);
  for (const group of groups) {
    let row = stale.get(group.key);
    if (!row) {
      row = document.createElement(inTable ? "tr" : "div");
      row.dataset.key = group.key;
    }
    stale.delete(group.key);
    const rowValue = valueOfKey(flow, group.key) ?? { t: "none" };
    const previous = painted.get(row);
    if (previous && equal(previous, rowValue)) {
      el.append(row);
      continue;
    }
    env.set(item, rowValue);
    rowBinding = { name: item, value: rowValue };
    const inner = inTable ? cellsOf(group.nodes) : group.nodes;
    place(row, inner, inTable, false);
    painted.set(row, rowValue);
    rowBinding = null;
    env.delete(item);
    el.append(row);
  }
  for (const row of stale.values()) row.remove();
}

function cellsOf(nodes: Value[]): Value[] {
  if (nodes.length === 1 && textField(nodes[0], "k") === "row") {
    const children = field(nodes[0], "children");
    return children?.t === "list" ? children.xs : [];
  }
  return nodes;
}

function valueOfKey(flow: Value | undefined, key: string): Value | undefined {
  if (flow?.t !== "list") return undefined;
  return flow.xs.find((row, index) => show(field(row, "id") ?? { t: "text", s: String(index) }) === key || String(index) === key);
}

function branch(node: Value): Value[] {
  const cond = valueToExpr(field(node, "cond") ?? { t: "none" });
  const binding = cond.k === "is" && cond.pattern.k === "some" ? cond.pattern.name : "";
  const previous = binding ? env.get(binding) : undefined;
  const had = binding ? env.has(binding) : false;
  const matched = binding
    ? matchSome(cond.k === "is" ? cond.a : cond, binding)
      : cond.k === "pending"
      ? inflight.has(cond.name) || openEffects.has(cond.name)
      : cond.k === "forgotten"
        ? cond.subject.k === "name" && cond.subject.n === "caller" && callerForgotten
      : isTruthy(evalHole(cond, env, pures));
  const chosen = matched ? field(node, "then") : field(node, "else");
  const nodes = chosen?.t === "list" ? chosen.xs : [];
  if (binding) {
    if (had && previous) env.set(binding, previous);
    else env.delete(binding);
  }
  return nodes;
}

function fillInput(el: HTMLInputElement, node: Value) {
  const name = textField(node, "name");
  el.dataset.name = name;
  if (document.activeElement !== el) el.value = show(env.get(name) ?? { t: "text", s: "" });
  const hint = el.parentElement?.querySelector(`[data-hint="${name}"]`);
  const text = textField(node, "hint");
  if (hint && text) hint.textContent = passes(node) ? "" : text;
}

function bindInput(el: HTMLInputElement) {
  let timer = 0;
  let gen = 0n;
  let valid = true;
  const hint = document.createElement("p");
  hint.className = "hint";
  el.insertAdjacentElement("afterend", hint);
  el.addEventListener("input", () => {
    const node = specOf.get(el);
    if (!node) return;
    const name = textField(node, "name");
    hint.dataset.hint = name;
    gen += 1n;
    const value = { t: "text" as const, s: el.value };
    env.set(name, value);
    const ok = passes(node);
    if (!ok) {
      window.clearTimeout(timer);
      hint.textContent = textField(node, "hint");
      if (valid) sendCall(field(node, "else"), name, gen);
      valid = false;
      paintNow(name);
      return;
    }
    valid = true;
    hint.textContent = "";
    const live = num(field(node, "live"));
    window.clearTimeout(timer);
    const publish = () => {
      sendRaw(rec({ k: vtext("assign"), name: vtext(name), value, gen: vint(gen) }));
      sendCall(field(node, "call"), name, gen);
    };
    if (live > 0) timer = window.setTimeout(publish, live);
    else publish();
    paintNow(name);
  });
}

function paintLook(el: HTMLElement, node: Value) {
  for (const name of ["--ink", "--paper", "--pad", "--radius", "--size", "--cap", "--grow", "--line"]) el.style.removeProperty(name);
  const look = field(node, "look");
  const named = look && look.t === "rec" ? textField(look, "face") : "";
  if (named) el.dataset.face = named;
  else delete el.dataset.face;
  if (!look || look.t !== "rec") return;
  const ink = hexColor(look, "ink");
  const paper = hexColor(look, "paper");
  if (ink) el.style.setProperty("--ink", ink);
  if (paper) {
    el.style.setProperty("--paper", paper);
    el.style.setProperty("--line", "0");
  }
  const pad = measure(look, "pad", 64);
  const radius = measure(look, "radius", 999);
  const size = measure(look, "size", 96);
  const cap = measure(look, "cap", 960);
  const grow = measure(look, "grow", 8);
  if (pad !== undefined) el.style.setProperty("--pad", `${pad}px`);
  if (radius !== undefined) el.style.setProperty("--radius", `${radius}px`);
  if (size !== undefined) el.style.setProperty("--size", `${size}px`);
  if (cap !== undefined) el.style.setProperty("--cap", `${cap}px`);
  if (grow !== undefined) el.style.setProperty("--grow", String(grow));
}

function paintPage(nodes: Value[]) {
  const look = nodes[0] ? field(nodes[0], "look") : undefined;
  const face = look?.t === "rec" ? look : undefined;
  const paper = face ? hexColor(face, "paper") : "";
  const ink = face ? hexColor(face, "ink") : "";
  if (paper) document.body.style.setProperty("--paper", paper);
  else document.body.style.removeProperty("--paper");
  if (ink) document.body.style.setProperty("--ink", ink);
  else document.body.style.removeProperty("--ink");
}

function hexColor(look: Value, name: string): string {
  const value = field(look, name);
  return value?.t === "text" && /^#[0-9A-Fa-f]{6}$/.test(value.s) ? value.s : "";
}

function measure(look: Value, name: string, cap: number): number | undefined {
  const value = field(look, name);
  if (value?.t !== "int") return undefined;
  const n = Number(value.n);
  if (!Number.isFinite(n) || n < 0 || n > cap) return undefined;
  return n;
}

function namesOutside(pure: PureRef, found: string[]) {
  const inner: string[] = [];
  sexprNames(pure.body, inner);
  for (const name of inner) if (!pure.params.includes(name)) found.push(name);
}

function passes(node: Value): boolean {
  const name = textField(node, "check");
  if (!name) return true;
  const pure = pures.get(name);
  if (!pure) return true;
  return isTruthy(evalHole(pure.body, env, pures));
}

function bindPress(el: HTMLElement, node: Value) {
  const fire = () => sendAction(field(specOf.get(el) ?? node, "action"), el);
  el.addEventListener(pointerGestures.press, fire);
  el.addEventListener("keydown", (ev) => {
    if (ev instanceof KeyboardEvent && ev.key === "Enter") fire();
  });
}

function bindDrag(el: HTMLElement, node: Value) {
  const flow = flowName(node);
  let dragging = false;
  let y = 0;
  let pending = 0;
  const step = (dy: number) => {
    if (!flow || dy === 0) return;
    const row = el.querySelector("tr, [data-key]");
    const height = row instanceof HTMLElement && row.offsetHeight > 0 ? row.offsetHeight : 48;
    pending += dy;
    const rows = Math.trunc(pending / height);
    if (rows === 0) return;
    pending -= rows * height;
    moveWindow(flow, windowSlot(flow).offset + rows);
  };
  el.addEventListener("wheel", (ev) => {
    if (!flow || !(ev instanceof WheelEvent)) return;
    ev.preventDefault();
    step(ev.deltaY);
  }, { passive: false });
  el.addEventListener(pointerGestures.press, (ev) => {
    if (!(ev instanceof PointerEvent)) return;
    dragging = true;
    y = ev.clientY;
    pending = 0;
    el.setPointerCapture(ev.pointerId);
  });
  el.addEventListener(pointerGestures.drag, (ev) => {
    if (!dragging || !(ev instanceof PointerEvent)) return;
    step(y - ev.clientY);
    y = ev.clientY;
  });
  const stop = () => {
    dragging = false;
  };
  el.addEventListener("pointerup", stop);
  el.addEventListener("pointercancel", stop);
}

const flowWindows = new Map<string, { offset: number }>();

function windowSlot(flow: string): { offset: number } {
  let slot = flowWindows.get(flow);
  if (!slot) {
    slot = { offset: 0 };
    flowWindows.set(flow, slot);
  }
  return slot;
}

function moveWindow(flow: string, next: number) {
  const slot = windowSlot(flow);
  const offset = Math.max(0, next);
  if (offset === slot.offset) return;
  slot.offset = offset;
  sendRaw(rec({ k: vtext("scroll"), flow: vtext(flow), offset: vint(BigInt(offset)) }));
}

function flowName(node: Value): string {
  if (textField(node, "k") === "for") return textField(node, "flow");
  const children = field(node, "children");
  if (children?.t !== "list") return "";
  for (const child of children.xs) {
    const found = flowName(child);
    if (found) return found;
  }
  return "";
}

function paintNow(name?: string) {
  const started = performance.now();
  if (name && bound.has(name)) paintTouched([name]);
  else {
    structural = true;
    clearBindings();
    place(app, ui, false, true);
    structural = false;
  }
  if (performance.now() - started > FRAME_MS) frameWarn = true;
  showNote();
}

function textOf(node: Value): string {
  const parts = field(node, "parts");
  if (parts?.t !== "list") return "";
  let out = "";
  for (const part of parts.xs) {
    if (textField(part, "k") === "lit") out += textField(part, "s");
    else out += show(evalEncoded(field(part, "e")));
  }
  return out;
}

function matchSome(subject: SExpr, name: string): boolean {
  const value = evalHole(subject, env, pures);
  if (value.t !== "some") return false;
  env.set(name, value.v);
  return true;
}

function evalEncoded(v: Value | undefined): Value {
  if (!v) return { t: "text", s: "" };
  return evalHole(valueToExpr(v), env, pures);
}

function sendAction(action: Value | undefined, el?: HTMLElement) {
  if (!action) return;
  const kind = textField(action, "k");
  if (kind === "back") {
    sendRaw(rec({ k: vtext("back") }));
    return;
  }
  if (kind === "go") {
    sendRaw(rec({ k: vtext("go"), name: vtext(textField(action, "name")), args: evalArgs(action, el) }));
    return;
  }
  if (kind === "call") sendCall(action, "", 0n, el);
  if (kind === "assign") {
    const name = textField(action, "name");
    const value = evalAt(field(action, "expr"), el);
    env.set(name, value);
    sendRaw(rec({ k: vtext("assign"), name: vtext(name), value }));
    paintNow(name);
  }
}

function sendCall(action: Value | undefined, fieldName: string, gen: bigint, el?: HTMLElement) {
  if (!action || textField(action, "k") !== "call") return;
  const name = textField(action, "name");
  if (!name) return;
  if (fieldName) {
    const older = pending.findIndex((item) => item.field === fieldName);
    if (older >= 0) pending.splice(older, 1);
  }
  const item: Pending = { id: crypto.randomUUID(), name, args: evalArgs(action, el), field: fieldName, gen };
  pending.push(item);
  inflight.add(name);
  dirty.add(`pending:${name}`);
  dispatch(item);
  schedulePaint();
}

function dispatch(item: Pending) {
  sendRaw(rec({
    k: vtext("call"),
    id: vtext(item.id),
    name: vtext(item.name),
    args: item.args,
    field: vtext(item.field),
    gen: vint(item.gen),
  }));
}

function evalArgs(action: Value, el?: HTMLElement): Value {
  const args = field(action, "args");
  if (args?.t !== "list") return { t: "list", xs: [] };
  return { t: "list", xs: args.xs.map((item) => evalAt(item, el)) };
}

function evalAt(v: Value | undefined, el?: HTMLElement): Value {
  const binding = el ? captured.get(el) : undefined;
  if (!binding) return evalEncoded(v);
  const previous = env.get(binding.name);
  const had = env.has(binding.name);
  env.set(binding.name, binding.value);
  try {
    return evalEncoded(v);
  } finally {
    if (had && previous) env.set(binding.name, previous);
    else env.delete(binding.name);
  }
}

function sendRaw(value: Value) {
  if (ws.readyState === WebSocket.OPEN) ws.send(encode(value));
}

function envFrom(v: Value | undefined): Env {
  const next: Env = new Map();
  if (v?.t === "rec") for (const [k, val] of v.f) next.set(k, val);
  return next;
}

function puresFrom(v: Value | undefined): Map<string, PureRef> {
  const map = new Map<string, PureRef>();
  if (v?.t !== "list") return map;
  for (const item of v.xs) {
    const name = textField(item, "name");
    const body = field(item, "body");
    const params = field(item, "params");
    if (name && body) {
      map.set(name, {
        params: params?.t === "list" ? params.xs.flatMap((param) => (param.t === "text" ? [param.s] : [])) : [],
        body: valueToExpr(body),
      });
    }
  }
  return map;
}

function textField(v: Value | undefined, name: string): string {
  const found = v ? field(v, name) : undefined;
  return found?.t === "text" ? found.s : "";
}

function num(v: Value | undefined): number {
  return v?.t === "int" ? Number(v.n) : 0;
}

function rec(fields: Record<string, Value>): Value {
  return { t: "rec", f: Object.entries(fields).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)) };
}

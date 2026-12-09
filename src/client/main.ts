import { evalHole, evalHoleBound, type Env, type PureRef, type WindowHooks } from "../eval/eval.ts";
import type { SExpr } from "../syntax/expr.ts";
import { walkExpr } from "../check/walk.ts";
import { FRAME_MS, pointerGestures } from "./gestures.ts";
import { equal, field, isTruthy, NONE, rec, show, vint, vtext, type Value } from "../value/value.ts";
import { valueToExpr } from "../wire/wire.ts";
import { num, textField } from "./fields.ts";
import { attachSocket, type Pending } from "./socket.ts";
import { drawView, isView, type Binding, type ViewHost } from "./view.ts";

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
const inflight = new Set<string>();
const specOf = new WeakMap<HTMLElement, Value>();
// The names a node is inside: the item of each `for`, and what each `if ... is some(name)` found. A button keeps
// the ones it was made inside, so its arguments read them when it is pressed.
const captured = new WeakMap<HTMLElement, Binding[]>();
const bindings: Binding[] = [];

// Runs `paint` with a name bound, as the children of a `for` row or of an `if` that found a row see it.
function within<T>(binding: Binding, paint: () => T): T {
  const previous = env.get(binding.name);
  const had = env.has(binding.name);
  env.set(binding.name, binding.value);
  bindings.push(binding);
  try {
    return paint();
  } finally {
    bindings.pop();
    if (had && previous) env.set(binding.name, previous);
    else env.delete(binding.name);
  }
}
const cost = { bytes: 0n, fields: "", flows: "", effects: "" };
const pending: Pending[] = [];
let openEffects = new Set<string>();
let callerForgotten = false;
let offline = false;
let sender = (_value: Value) => {};

attachSocket({
  page: () => ({
    seq,
    slowMode,
    hasView,
    structural,
    status,
    callerForgotten,
    offline,
    env,
    ui,
    pures,
    openEffects,
    pending,
    inflight,
    dirty,
  }),
  set(next) {
    if (next.seq !== undefined) seq = next.seq;
    if (next.slowMode !== undefined) slowMode = next.slowMode;
    if (next.hasView !== undefined) hasView = next.hasView;
    if (next.structural !== undefined) structural = next.structural;
    if (next.status !== undefined) status = next.status;
    if (next.callerForgotten !== undefined) callerForgotten = next.callerForgotten;
    if (next.offline !== undefined) offline = next.offline;
    if (next.env) env = next.env;
    if (next.ui) ui = next.ui;
    if (next.pures) pures = next.pures;
    if (next.openEffects) openEffects = next.openEffects;
  },
  windowSlot,
  schedulePaint,
  dispatch,
  rememberCost,
  useSend(send) {
    sender = send;
  },
});
window.addEventListener("resize", () => {
  structural = true;
  schedulePaint();
});

function schedulePaint() {
  if (queued) return;
  queued = true;
  const run = () => {
    queued = false;
    const started = performance.now();
    // A view is drawn whole each time, changing only what differs on the page.
    if (markView()) {
      drawView(app as HTMLElement, ui, viewHost);
      structural = false;
    } else if (structural) {
      bound.clear();
      place(app, ui, false, true);
      structural = false;
      dirty.clear();
    } else paintTouched([...dirty]);
    dirty.clear();
    closeLayers();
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


// Whether the screen is a view's, said on the page too: the page's own look is then the program's, and the note of
// what each patch cost shows only under --slow.
function markView(): boolean {
  const view = isView(ui);
  document.body.classList.toggle("view", view);
  document.body.classList.toggle("slow", slowMode);
  return view;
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

// The names an expression of a pure reads, and those of the pures it calls, so the window paints again what
// shows it when one of them changes.
function sexprNames(expr: SExpr, found: string[]) {
  walkExpr(expr, (e) => {
    if (e.k === "name") found.push(e.n);
    if (e.k === "call" || e.k === "preview") {
      const pure = pures.get(e.name);
      if (pure) namesOutside(pure, found);
    }
  });
}

function exprNames(value: Value | undefined, found: string[]) {
  if (!value || value.t !== "rec") return;
  const kind = textField(value, "k");
  if (kind === "name") found.push(textField(value, "n"));
  if (kind === "pending") found.push(`pending:${textField(value, "name")}`);
  if (kind === "refusal") found.push(`refusal:${textField(value, "name")}`);
  // A pure the window runs, called or previewed, shows what it reads.
  if (kind === "preview" || kind === "call") {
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
  // What a view drew there before is not this screen's.
  if (host.id === "app") for (const child of [...host.childNodes]) if (!(child instanceof HTMLElement && child.dataset.slot)) child.remove();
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
  if (kind === "input") bindInput(el);
  if (kind === "button") bindPress(el, node);
  if (kind === "scroll") bindDrag(el, flowName(node));
  fill(el, node, inTable, capture);
  return el;
}

function elementKind(kind: string, inTable: boolean): string {
  if (kind === "table") return "table";
  if (kind === "row" && inTable) return "tr";
  if (kind === "cell") return inTable ? "td" : "div";
  if (kind === "for" && inTable) return "tbody";
  if (kind === "button") return "button";
  if (kind === "input") return "div";
  if (kind === "text") return "p";
  return "div";
}

function fill(el: HTMLElement, node: Value, inTable: boolean, capture: boolean) {
  specOf.set(el, node);
  bindEl(el, depsOf(node));
  const kind = textField(node, "k");
  // An input is a field: its label, the input itself, and the hint under it. The look is the input's.
  paintLook(kind === "input" ? inputOf(el) : el, node);
  if (kind === "form") {
    el.className = "form column";
    el.setAttribute("role", "form");
    const children = field(node, "children");
    place(el, children?.t === "list" ? children.xs : [], false, capture);
    return;
  }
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
      el.setAttribute("aria-modal", "true");
    }
    const children = field(node, "children");
    place(el, children?.t === "list" ? children.xs : [], kind === "cell" ? false : inTable, capture);
    if (kind === "layer" && !el.dataset.focused) {
      el.dataset.focused = "1";
      openLayer(el);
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
    const next = field(node, "parts")?.t === "list" ? textOf(node) : textField(node, "label");
    if (el.textContent !== next) el.textContent = next;
    if (bindings.length) captured.set(el, [...bindings]);
    else captured.delete(el);
    return;
  }
  if (kind === "if") {
    const chosen = branch(node);
    const paint = (i: number): void => (i === chosen.bindings.length ? place(el, chosen.nodes, false, capture) : within(chosen.bindings[i]!, () => paint(i + 1)));
    paint(0);
    return;
  }
  if (kind === "for") fillFor(el, node, inTable);
  if (kind === "input") fillInput(el, node);
}

// What each row was drawn from: its value and the nodes of the screen that drew it. A row of another screen that
// walks the same flow has the same key and value, and is drawn again with this screen's nodes.
const painted = new WeakMap<HTMLElement, { value: Value; nodes: Value[] }>();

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
    if (previous && previous.nodes === group.nodes && equal(previous.value, rowValue)) {
      el.append(row);
      continue;
    }
    const inner = inTable ? cellsOf(group.nodes) : group.nodes;
    within({ name: item, value: rowValue }, () => place(row, inner, inTable, false));
    painted.set(row, { value: rowValue, nodes: group.nodes });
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

// The branch of an `if` to show, and what `is some(name)` found, which its children see by that name.
function branch(node: Value): { then: boolean; nodes: Value[]; bindings: Binding[] } {
  const cond = valueToExpr(field(node, "cond") ?? { t: "none" });
  let bindings: Binding[] = [];
  let matched: boolean;
  // `forgotten caller` is answered by the server's flag, whether or not the window was sent who its caller is.
  if (cond.k === "forgotten" && cond.subject.k === "name" && cond.subject.n === "caller") matched = callerForgotten;
  else {
    const held = evalHoleBound(cond, env, pures, windowHooks);
    matched = isTruthy(held.value);
    bindings = held.binds.map(([name, value]) => ({ name, value }));
  }
  const chosen = matched ? field(node, "then") : field(node, "else");
  return { then: matched, nodes: chosen?.t === "list" ? chosen.xs : [], bindings: matched ? bindings : [] };
}

let fields = 0;

function inputOf(el: HTMLElement): HTMLInputElement {
  return el.querySelector("input")!;
}

// A field is what an `input` draws: the label that names it, the input, and under it the hint that says
// why what is typed is refused. The label is tied to the input, so a screen reader reads it as the name.
function buildField(el: HTMLElement) {
  fields += 1;
  const label = document.createElement("label");
  label.className = "label";
  label.hidden = true;
  const input = document.createElement("input");
  input.id = label.htmlFor = `field-${fields}`;
  const hint = document.createElement("p");
  hint.className = "hint";
  hint.hidden = true;
  hint.id = `hint-${fields}`;
  el.className = "field";
  el.append(label, input, hint);
}

function showHint(el: HTMLElement, text: string) {
  const hint = el.querySelector<HTMLElement>(".hint")!;
  const input = inputOf(el);
  hint.textContent = text;
  hint.hidden = text === "";
  if (text) {
    input.setAttribute("aria-invalid", "true");
    input.setAttribute("aria-describedby", hint.id);
  } else {
    input.removeAttribute("aria-invalid");
    input.removeAttribute("aria-describedby");
  }
}

function fillInput(el: HTMLElement, node: Value) {
  const input = inputOf(el);
  const name = textField(node, "name");
  input.dataset.name = name;
  input.placeholder = textField(node, "placeholder");
  const label = el.querySelector<HTMLLabelElement>(".label")!;
  const named = textField(node, "label");
  label.textContent = named;
  label.hidden = named === "";
  // What a person is typing is theirs, and so is a number they have not finished: neither is painted over.
  if (document.activeElement !== input && el.dataset.invalid !== "1") input.value = show(env.get(name) ?? { t: "text", s: "" });
  // What is shown is what the value in hand says, so a window that opens on a refused value shows why.
  if (el.dataset.invalid === "1") showHint(el, textField(node, "hint") || "a whole number");
  else showHint(el, input.value !== "" && !passes(node) ? textField(node, "hint") : "");
}

function bindInput(el: HTMLElement) {
  buildField(el);
  const input = inputOf(el);
  let timer = 0;
  let gen = 0n;
  let valid = true;
  input.addEventListener("input", () => {
    const node = specOf.get(el);
    if (!node) return;
    const name = textField(node, "name");
    gen += 1n;
    // `input qty: Int` holds a whole number: what is typed is read on the device, and a text that is not one is
    // said under the input and not sent. The server reads the argument again.
    const typed = readTyped(node, input.value);
    if (typed === null) {
      el.dataset.invalid = "1";
      showHint(el, input.value === "" ? "" : textField(node, "hint") || "a whole number");
      paintNow(name);
      return;
    }
    delete el.dataset.invalid;
    const value = typed;
    env.set(name, value);
    const ok = passes(node);
    if (!ok) {
      window.clearTimeout(timer);
      showHint(el, textField(node, "hint"));
      if (valid) sendCall(field(node, "else"), name, gen);
      valid = false;
      paintNow(name);
      return;
    }
    valid = true;
    showHint(el, "");
    const live = num(field(node, "live"));
    window.clearTimeout(timer);
    // What is typed is the window's own. It reaches the effect when the person sends it, with Enter, once; an
    // input that says `live` sends it as it is typed, after that pause.
    const keep = () => sender(rec({ k: vtext("assign"), name: vtext(name), value, gen: vint(gen) }));
    if (live > 0) {
      timer = window.setTimeout(() => {
        keep();
        sendCall(field(node, "call"), name, gen);
      }, live);
    } else keep();
    paintNow(name);
  });
  input.addEventListener("keydown", (ev) => {
    const node = specOf.get(el);
    if (!node || (ev as KeyboardEvent).key !== "Enter" || num(field(node, "live")) > 0) return;
    // In a form, Enter presses the form's first button that calls, as a person expects of a form.
    const form = formOf(el);
    if (form && field(node, "call")?.t !== "rec") {
      const press = [...form.querySelectorAll<HTMLElement>("button")].find((button) => textField(field(specOf.get(button), "action"), "k") === "call");
      if (press) {
        ev.preventDefault();
        submitForm(form, press);
      }
      return;
    }
    if (!field(node, "call") || !passes(node)) return;
    ev.preventDefault();
    const name = textField(node, "name");
    gen += 1n;
    const sent = gen;
    sendCall(field(node, "call"), name, gen, undefined, () => {
      // A newer gesture keeps what was typed after this one.
      if (gen !== sent) return;
      input.value = "";
      env.set(name, { t: "text", s: "" });
      sender(rec({ k: vtext("assign"), name: vtext(name), value: { t: "text", s: "" }, gen: vint(gen) }));
      paintNow(name);
    });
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
  // A pure that takes a parameter is asked about what has been typed.
  const typed = env.get(textField(node, "name")) ?? { t: "text" as const, s: "" };
  const scope = new Map(env);
  if (pure.params[0]) scope.set(pure.params[0], typed);
  return isTruthy(evalHole(pure.body, scope, pures));
}

function bindPress(el: HTMLElement, node: Value) {
  const fire = () => {
    const action = field(specOf.get(el) ?? node, "action");
    const form = formOf(el);
    if (form && textField(action, "k") === "call") submitForm(form, el);
    else sendAction(action, el);
  };
  el.addEventListener(pointerGestures.press, fire);
  el.addEventListener("keydown", (ev) => {
    if (ev instanceof KeyboardEvent && ev.key === "Enter") fire();
  });
}

// A layer is a dialog: what is behind it is inert, so Tab stays inside it, Escape goes back, and when it closes
// the focus returns to what was focused when it opened. Layers open and close only by painting, so the paint that
// removes one is the one that gives the focus back.
const layers: { el: HTMLElement; opener: Element | null; inert: HTMLElement[] }[] = [];

function openLayer(el: HTMLElement) {
  // Taken before what is behind goes inert, which takes the focus away from it.
  const opener = document.activeElement;
  const inert: HTMLElement[] = [];
  for (let node: HTMLElement | null = el; node && node !== document.body; node = node.parentElement) {
    for (const sibling of node.parentElement?.children ?? []) {
      if (sibling !== node && sibling instanceof HTMLElement && !sibling.inert) {
        sibling.inert = true;
        inert.push(sibling);
      }
    }
  }
  layers.push({ el, opener, inert });
  el.addEventListener("keydown", (ev) => {
    if (!(ev instanceof KeyboardEvent)) return;
    if (ev.key === "Escape") {
      ev.preventDefault();
      sender(rec({ k: vtext("back") }));
      return;
    }
    // Tab past the last control comes back to the first, and Shift+Tab before the first goes to the last.
    if (ev.key !== "Tab") return;
    const controls = [...el.querySelectorAll<HTMLElement>("button, input, [tabindex]")].filter((item) => item.tabIndex >= 0 && !item.inert);
    if (controls.length === 0) {
      ev.preventDefault();
      return;
    }
    const first = controls[0]!;
    const last = controls.at(-1)!;
    const here = document.activeElement;
    if (ev.shiftKey && (here === first || here === el)) {
      ev.preventDefault();
      last.focus();
    } else if (!ev.shiftKey && here === last) {
      ev.preventDefault();
      first.focus();
    }
  });
  el.focus();
}

function closeLayers() {
  while (layers.length && !layers.at(-1)!.el.isConnected) {
    const closed = layers.pop()!;
    for (const node of closed.inert) node.inert = false;
    if (closed.opener instanceof HTMLElement && closed.opener.isConnected) closed.opener.focus();
  }
}

// A windowed list moves by the wheel, by dragging, and by the keyboard, all through `moveWindow`: it is focusable,
// and the arrows move a row, Page Up and Page Down a window, Home to the first row and End to the last.
// The rows a window of a flow shows: those of a screen of nodes, or the elements a view draws in it, through an
// element that is only its children's, as one with `display: contents` is.
function rowsOf(el: HTMLElement): Element[] {
  const marked = el.querySelectorAll("tr, [data-key]");
  if (marked.length) return [...marked];
  const out: Element[] = [];
  const walk = (parent: Element) => {
    for (const child of parent.children) {
      if (getComputedStyle(child).display === "contents") walk(child);
      else out.push(child);
    }
  };
  walk(el);
  return out;
}

function bindDrag(el: HTMLElement, flow: string) {
  if (flow) {
    el.tabIndex = 0;
    el.setAttribute("role", "region");
    el.setAttribute("aria-label", `${flow}, use the arrow keys to move through the rows`);
  }
  el.addEventListener("keydown", (ev) => {
    if (!flow || !(ev instanceof KeyboardEvent) || ev.target !== el) return;
    const page = Math.max(1, rowsOf(el).length - 1);
    const at = windowSlot(flow).offset;
    const to: Record<string, number> = { ArrowDown: at + 1, ArrowUp: at - 1, PageDown: at + page, PageUp: at - page, Home: 0, End: Number.MAX_SAFE_INTEGER };
    if (!(ev.key in to)) return;
    ev.preventDefault();
    // The server keeps the window inside the rows and says where it is, so End lands on the last window.
    moveWindow(flow, to[ev.key]!);
  });
  let dragging = false;
  let y = 0;
  let pending = 0;
  const step = (dy: number) => {
    if (!flow || dy === 0) return;
    const row = rowsOf(el)[0];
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
  sender(rec({ k: vtext("scroll"), flow: vtext(flow), offset: vint(BigInt(offset)) }));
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
  if (markView()) drawView(app as HTMLElement, ui, viewHost);
  else if (name && bound.has(name)) paintTouched([name]);
  else {
    structural = true;
    bound.clear();
    place(app, ui, false, true);
    structural = false;
  }
  closeLayers();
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


function evalEncoded(v: Value | undefined): Value {
  if (!v) return { t: "text", s: "" };
  return evalHole(valueToExpr(v), env, pures, windowHooks);
}

// What only the window knows, read by any expression of a screen: a call of an effect on its way, the caller
// forgotten, and the server lost.
const windowHooks: WindowHooks = {
  pending: (name) => inflight.has(name) || openEffects.has(name),
  forgotten: (id) => callerForgotten && equal(id, env.get("caller") ?? NONE),
  offline: () => offline,
};

function sendAction(action: Value | undefined, el?: HTMLElement, onOk?: () => void, onDone?: () => void) {
  if (!action) return;
  const kind = textField(action, "k");
  if (kind === "back") {
    sender(rec({ k: vtext("back") }));
    return;
  }
  if (kind === "go") {
    sender(rec({ k: vtext("go"), name: vtext(textField(action, "name")), args: evalArgs(action, el) }));
    return;
  }
  if (kind === "call") sendCall(action, "", 0n, el, onOk, onDone);
  if (kind === "assign") {
    const name = textField(action, "name");
    const value = evalAt(field(action, "expr"), el);
    env.set(name, value);
    sender(rec({ k: vtext("assign"), name: vtext(name), value }));
    paintNow(name);
  }
}

// What a view asks of the window: its names, its actions, and the nodes of the old kinds it holds.
const viewHost: ViewHost = {
  value: (expr) => evalEncoded(expr),
  lookup: (name) => env.get(name),
  within,
  branch,
  capture(el) {
    if (bindings.length) captured.set(el, [...bindings]);
    else captured.delete(el);
  },
  captured: (el) => captured.get(el) ?? [],
  act: (action, el, onOk, onDone) => sendAction(action, el, onOk, onDone),
  valueAt: (expr, el) => evalAt(expr, el),
  setLocal(name, value) {
    env.set(name, value);
    sender(rec({ k: vtext("assign"), name: vtext(name), value }));
    // What is typed is shown at once, as the key is pressed.
    paintNow(name);
  },
  old(node, there) {
    const kind = textField(node, "k");
    if (there && there.dataset.kind === kind) {
      fill(there, node, false, true);
      return there;
    }
    const el = create(node, false, true);
    el.dataset.kind = kind;
    return el;
  },
  scroll: (el, flow) => bindDrag(el, flow),
  repaint: () => schedulePaint(),
};

// ---- forms

// The forms with a call on its way: a form sends once a gesture, and a second press while the first is out is not one.
const formsOut = new WeakSet<HTMLElement>();

function formOf(el: HTMLElement): HTMLElement | null {
  return el.parentElement?.closest<HTMLElement>("[data-kind=form]") ?? null;
}

// What an input holds: its text, or for `input n: Int` the whole number it writes, or null when it writes none.
function readTyped(node: Value, text: string): Value | null {
  if (textField(node, "kind") !== "Int") return { t: "text", s: text };
  if (!/^-?\d{1,18}$/.test(text.trim())) return null;
  return vint(BigInt(text.trim()));
}

function submitForm(form: HTMLElement, button: HTMLElement) {
  if (formsOut.has(form)) return;
  // An input that does not hold what it says is said, and nothing is sent.
  const wrong = [...form.querySelectorAll<HTMLElement>("[data-kind=input]")].find((input) => input.dataset.invalid === "1" || (textField(specOf.get(input), "kind") === "Int" && inputOf(input).value.trim() === ""));
  if (wrong) {
    showHint(wrong, textField(specOf.get(wrong), "hint") || "a whole number");
    inputOf(wrong).focus();
    return;
  }
  const action = field(specOf.get(button), "action");
  formsOut.add(form);
  sendCall(action, "", 0n, button, () => {
    // Committed: each input goes back to what its local starts with.
    const resets = field(specOf.get(form), "resets");
    for (const reset of resets?.t === "list" ? resets.xs : []) {
      const name = textField(reset, "name");
      const value = evalEncoded(field(reset, "init"));
      env.set(name, value);
      sender(rec({ k: vtext("assign"), name: vtext(name), value }));
      for (const input of form.querySelectorAll<HTMLInputElement>("input")) {
        if (input.dataset.name === name) input.value = value.t === "text" ? value.s : show(value);
      }
      paintNow(name);
    }
  }, () => formsOut.delete(form));
}

function sendCall(action: Value | undefined, fieldName: string, gen: bigint, el?: HTMLElement, onOk?: () => void, onDone?: () => void) {
  if (!action || textField(action, "k") !== "call") return;
  const name = textField(action, "name");
  if (!name) return;
  // A new call of the effect clears why the last one was refused.
  env.set(`refusal:${name}`, NONE);
  dirty.add(`refusal:${name}`);
  if (fieldName) {
    const older = pending.findIndex((item) => item.field === fieldName);
    if (older >= 0) pending.splice(older, 1);
  }
  const item: Pending = { id: crypto.randomUUID(), name, args: evalArgs(action, el), field: fieldName, gen, ...(onOk ? { onOk } : {}), ...(onDone ? { onDone } : {}) };
  pending.push(item);
  inflight.add(name);
  dirty.add(`pending:${name}`);
  dispatch(item);
  schedulePaint();
}

function dispatch(item: Pending) {
  sender(rec({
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
  const kept = (el ? captured.get(el) : undefined) ?? [];
  const run = (i: number): Value => (i === kept.length ? evalEncoded(v) : within(kept[i]!, () => run(i + 1)));
  return run(0);
}


// The window: it keeps what the server sent of the screen, draws the screen's view (client/view.ts), sends what the
// person does, and keeps the window of each flow as it is moved. A value is evaluated here as the compiler evaluates
// it, with the names the server sent and what only the window knows.
import { contrastProblems, focusProblem, rememberUnfocused } from "./access.ts";
import { evalHole, evalHoleBound, type Env, type PureRef, type WindowHooks } from "../eval/eval.ts";
import { FRAME_MS, pointerGestures } from "./gestures.ts";
import { equal, field, isTruthy, listOf, NONE, rec, show, vint, vtext, type Value } from "../value/value.ts";
import { valueToExpr } from "../wire/wire.ts";
import { textField } from "./fields.ts";
import { attachSocket, type Pending } from "./socket.ts";
import { drawView, type Binding, type ViewHost } from "./view.ts";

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
// The names an element was drawn inside, the rows of its `for` and what its `if` found, and its own values, kept for
// the ones it was made inside, so its actions read them when it is acted on.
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

const cost = { bytes: 0n, fields: "", flows: "", effects: "", cause: "" };
const pending: Pending[] = [];
// The values the window set and the server has not answered yet, for each name, oldest first.
const unanswered = new Map<string, Value[]>();
// The last value the window set of each name at the place it is.
const kept = new Map<string, Value>();
let openEffects = new Set<string>();
let callerForgotten = false;
let offline = false;
let arrived = false;
let audits = false;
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
    unanswered,
    kept,
    dirty,
    arrived,
    audits,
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
    if (next.arrived !== undefined) arrived = next.arrived;
    if (next.audits !== undefined) audits = next.audits;
  },
  windowSlot,
  schedulePaint,
  dispatch,
  rememberCost,
  useSend(send) {
    sender = send;
  },
});

// The screen drawn again, at the next frame, or after a pause under --slow.
function schedulePaint() {
  if (queued) return;
  queued = true;
  const run = () => {
    queued = false;
    paintNow();
  };
  if (slowMode) setTimeout(run, 250);
  else requestAnimationFrame(run);
}

// The screen drawn now: the view whole, changing only what differs on the page. An element the paint takes away may
// say something as it goes, as an input that loses the focus says what it holds, and what it says is drawn after this
// paint, never inside it.
let painting = false;
function paintNow() {
  if (painting) return schedulePaint();
  painting = true;
  try {
    drawNow();
  } finally {
    painting = false;
  }
}

function drawNow() {
  const started = performance.now();
  document.body.classList.toggle("slow", slowMode);
  drawView(app as HTMLElement, ui, viewHost);
  if (arrived) {
    arrived = false;
    focusArrival(app as HTMLElement);
  }
  if (audits) scheduleAudit();
  structural = false;
  dirty.clear();
  if (performance.now() - started > FRAME_MS) frameWarn = true;
  showNote();
}

// Under `skelpy dev`, the page is checked once it has been still for a moment, and what fails is said to the server,
// which writes it in its log once, and in the console. A focus the keyboard gives is checked as it comes.
let auditTimer: ReturnType<typeof setTimeout> | undefined;
const said = new Set<string>();
function scheduleAudit() {
  clearTimeout(auditTimer);
  auditTimer = setTimeout(() => {
    const root = app as HTMLElement;
    rememberUnfocused(root);
    report(contrastProblems(root));
  }, 400);
}
function report(lines: string[]) {
  const fresh = lines.filter((line) => !said.has(line));
  if (!fresh.length) return;
  for (const line of fresh) {
    said.add(line);
    console.warn(`skelpy, access: ${line}`);
  }
  sender(rec({ k: vtext("audit"), lines: { t: "list", xs: fresh.map(vtext) } }));
}
document.addEventListener("focusin", (event) => {
  if (!audits || !(event.target instanceof Element)) return;
  const target = event.target;
  requestAnimationFrame(() => {
    const problem = document.activeElement === target ? focusProblem(target, app as HTMLElement) : null;
    if (problem) report([problem]);
  });
});

// A window that came to another place puts the focus at its start, as a page that loads does, so a screen reader
// says where it is and Tab goes on from there: on its first heading, or on the screen. A dialog that opened with it
// keeps the focus it took.
function focusArrival(root: HTMLElement) {
  if (document.activeElement?.closest("dialog[open]")) return;
  const at = root.querySelector<HTMLElement>("h1") ?? root.querySelector<HTMLElement>("h2, main") ?? root;
  if (!at.matches("a[href], button, input, select, textarea, [tabindex]")) at.setAttribute("tabindex", "-1");
  at.focus({ preventScroll: true });
  window.scrollTo(0, 0);
}

// The note under the page says what each patch cost, which the page shows under --slow.
function showNote() {
  note.textContent = [
    status,
    `patch ${cost.bytes} B`,
    cost.fields ? `fields ${cost.fields}` : "",
    cost.flows ? `flows ${cost.flows}` : "",
    cost.cause || (cost.effects ? `effects ${cost.effects}` : ""),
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
  cost.cause = causeText(field(msg, "cause"));
  // Under `skelpy dev` a patch says why it came, which the console keeps, one line each.
  if (cost.cause) console.info(`skelpy: ${cost.cause}`);
}

// `buy, called by another person: stock 6 -> 5; flows mine`.
function causeText(cause: Value | undefined): string {
  if (cause?.t !== "rec") return "";
  const text = (value: Value | undefined) => (value?.t === "text" ? value.s : "");
  const changes = listOf(field(cause, "changes")).map((change) => `${text(field(change, "name"))} ${show(field(change, "before") ?? NONE)} -> ${show(field(change, "after") ?? NONE)}`);
  return `${text(field(cause, "effect"))}, called by ${text(field(cause, "by"))}${changes.length ? `: ${changes.join(", ")}` : ""}${cost.flows ? `; flows ${cost.flows}` : ""}`;
}

function names(value: Value | undefined): string {
  if (value?.t !== "list") return "";
  return value.xs.flatMap((item) => (item.t === "text" && item.s ? [item.s] : [])).join(", ");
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

// A window of a flow moves by the wheel, by dragging, and by the keyboard, all through `moveWindow`: it is focusable,
// and the arrows move a row, Page Up and Page Down a window, Home to the first row and End to the last. Its rows are
// the elements a view draws in it, through an element that is only its children's, as one with `display: contents`.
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

function evalEncoded(v: Value | undefined): Value {
  if (!v) return { t: "text", s: "" };
  return evalHole(valueToExpr(v), env, pures, windowHooks);
}

// What only the window knows, read by any expression of a screen: a call of an effect on its way, the caller
// forgotten, and the server lost.
const windowHooks: WindowHooks = {
  pending: (name) => pending.some((item) => item.name === name) || openEffects.has(name),
  forgotten: (id) => callerForgotten && equal(id, env.get("caller") ?? NONE),
  offline: () => offline,
};

// The calls of inputs as they are typed, counted: of two calls of one input, the later has the greater number.
let typed = 0n;

function sendAction(action: Value | undefined, el?: HTMLElement, onOk?: () => void, onDone?: () => void, live?: string) {
  if (!action) return;
  const kind = textField(action, "k");
  if (kind === "back") {
    sender(rec({ k: vtext("back") }));
    return;
  }
  if (kind === "go") {
    const place = field(action, "in");
    sender(rec({ k: vtext("go"), name: vtext(textField(action, "name")), args: evalArgs(action, el), ...(place ? { in: evalAt(place, el) } : {}) }));
    return;
  }
  if (kind === "call") sendCall(action, live ?? "", live ? ++typed : 0n, el, onOk, onDone);
  if (kind === "assign") assign(textField(action, "name"), evalAt(field(action, "expr"), el));
}

// A value the window sets is shown at once, and is the window's until the server answers it: what the server says
// of the value before then is older, and is not taken (client/socket.ts).
function assign(name: string, value: Value) {
  env.set(name, value);
  const sent = unanswered.get(name) ?? [];
  sent.push(value);
  unanswered.set(name, sent);
  kept.set(name, value);
  sender(rec({ k: vtext("assign"), name: vtext(name), value }));
  paintNow();
}

// What a view asks of the window: its names, and its actions.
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
  act: (action, el, onOk, onDone, live) => sendAction(action, el, onOk, onDone, live),
  actWith(action, el, bound) {
    const kept = captured.get(el);
    captured.set(el, [...(kept ?? []), ...bound]);
    try {
      sendAction(action, el);
    } finally {
      if (kept) captured.set(el, kept);
      else captured.delete(el);
    }
  },
  valueAt: (expr, el) => evalAt(expr, el),
  // What is typed is shown at once, as the key is pressed.
  setLocal: (name, value) => assign(name, value),
  scroll: (el, flow) => bindDrag(el, flow),
  repaint: () => schedulePaint(),
};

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

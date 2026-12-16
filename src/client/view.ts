// How a window draws a view (docs/design/views.md): the elements of its template, as they are written, with no
// element of Skelpy's own around them, so a stylesheet styles what the author wrote. Each paint walks the tree and
// changes only what differs from the page: an attribute, a text, an element that came or went. An element is the
// same element from one paint to the next when it stands at the same place of the tree, in the same row of a `for`
// by the row's key, so what a person is typing in it and the focus stay. A hole is put in as text, never as markup.
import { field, isTruthy, show, type Value } from "../value/value.ts";
import { num, textField } from "./fields.ts";
import { makeFrame, propJson, updateFrame } from "./widget.ts";

// A name the nodes inside see: a row of a `for`, what `is some(name)` found, or an own value, with the key of the
// instance it belongs to.
export type Binding = { name: string; value: Value; own?: string };

export type ViewHost = {
  // An expression of the wire, in the window's names and the bindings of where it is drawn.
  value(expr: Value | undefined): Value;
  // A name of the window, a local, a flow, or a binding, as it is now.
  lookup(name: string): Value | undefined;
  within<T>(binding: Binding, paint: () => T): T;
  // The branch an `if` shows, and what its condition found.
  branch(node: Value): { then: boolean; nodes: Value[]; bindings: Binding[] };
  // The bindings an element was drawn inside, kept for its actions.
  capture(el: HTMLElement): void;
  captured(el: HTMLElement): Binding[];
  // An action, as a button does it: `onOk` runs when a call commits, and `onDone` when it is answered. A call of an
  // input as it is typed names the input, `live`, so a newer one of the same input overtakes it.
  act(action: Value | undefined, el: HTMLElement, onOk?: () => void, onDone?: () => void, live?: string): void;
  // An action of a widget's event, with the names its values are bound to besides the element's own.
  actWith(action: Value | undefined, el: HTMLElement, bound: Binding[]): void;
  // An expression evaluated as an action reads it, with the bindings the element was drawn inside.
  valueAt(expr: Value | undefined, el: HTMLElement): Value;
  // A local of the window set, as an input sets it: the server is told.
  setLocal(name: string, value: Value): void;
  // An element that is the window of a flow.
  scroll(el: HTMLElement, flow: string): void;
  repaint(): void;
};

// The attributes whose value is an address. One whose scheme is not of the web, mailto, or none is not set: a
// value from the data is never code.
const ADDRESSES = new Set(["href", "xlink:href", "src", "action", "formaction", "poster", "cite", "srcset"]);
const SVG = "http://www.w3.org/2000/svg";
const SAFE = /^(https?|mailto):/i;
const SCHEME = /^\s*[A-Za-z][A-Za-z0-9+.-]*:/;

// For each element, the nodes it holds by their key; for each, the spec it was drawn from, and the attributes set.
const held = new WeakMap<Node, Map<string, Node>>();
const specOf = new WeakMap<HTMLElement, Value>();
// Each input whose `@input` was made, by a name of its own, for its calls as it is typed.
const typedInto = new WeakMap<HTMLElement, string>();
let inputs = 0;
const attrsOf = new WeakMap<HTMLElement, Set<string>>();
// The own values of the instances on the page, by the place of each, and those this paint drew. A place is the element
// an instance is drawn in, by a number of its own, and its key there: a key alone is the same in every row of a `for`.
const owns = new Map<string, Value>();
const places = new WeakMap<Node, number>();
let placed = 0;
const drawn = new Set<string>();
// A form whose call is on its way: a second gesture while it is out is not one.
const formsOut = new WeakSet<HTMLElement>();
// A `<dialog>` is shown as a dialog of the page when it comes, with what is behind it out of reach, and gives the
// focus back to what had it when it goes. `opened` are those drawn this paint, and `openers` what had the focus.
const opened: HTMLDialogElement[] = [];
const openers = new WeakMap<Element, Element | null>();

let host: ViewHost;

export function drawView(root: HTMLElement, nodes: Value[], with_: ViewHost) {
  host = with_;
  drawn.clear();
  place(root, nodes);
  for (const dialog of opened.splice(0)) {
    if (!dialog.isConnected || dialog.open) continue;
    openers.set(dialog, document.activeElement);
    dialog.showModal();
  }
  // An instance not drawn is gone: when it appears again, its own values start again.
  for (const key of [...owns.keys()]) if (!drawn.has(key)) owns.delete(key);
}

// The children of `parent`, made to be the nodes of `nodes`, in order.
function place(parent: HTMLElement, nodes: Value[]) {
  const before = held.get(parent) ?? new Map<string, Node>();
  const now = new Map<string, Node>();
  const order: Node[] = [];
  // The elements inside an `<svg>` are of SVG, but inside its `<foreignObject>`.
  const svg = parent.namespaceURI === SVG && parent.localName !== "foreignObject";
  let scope = places.get(parent);
  if (scope === undefined) places.set(parent, (scope = ++placed));
  gather(nodes, `${scope}:`, before, now, order, svg);
  held.set(parent, now);
  const wanted = new Set(order);
  for (const child of [...parent.childNodes]) {
    if (wanted.has(child)) continue;
    const dialogs = child instanceof Element ? [...(child.localName === "dialog" ? [child] : []), ...child.querySelectorAll("dialog")] : [];
    child.remove();
    for (const dialog of dialogs) {
      const opener = openers.get(dialog);
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    }
  }
  // An element moved among the others loses the focus in a browser; what had it, as an input of a row a sort moved
  // while it is typed into, has it again, where the text was selected.
  const focused = document.activeElement;
  const range = focused instanceof HTMLInputElement || focused instanceof HTMLTextAreaElement ? selectionOf(focused) : null;
  order.forEach((node, index) => {
    if (parent.childNodes[index] !== node) parent.insertBefore(node, parent.childNodes[index] ?? null);
  });
  if (focused instanceof HTMLElement && focused !== document.activeElement && focused.isConnected && parent.contains(focused)) {
    focused.focus({ preventScroll: true });
    if (range) (focused as HTMLInputElement).setSelectionRange(range[0], range[1], range[2]);
  }
}

// Where the text of an input is selected, for one whose kind has a selection.
function selectionOf(el: HTMLInputElement | HTMLTextAreaElement): [number, number, "forward" | "backward" | "none"] | null {
  try {
    return el.selectionStart === null || el.selectionEnd === null ? null : [el.selectionStart, el.selectionEnd, el.selectionDirection ?? "none"];
  } catch {
    return null;
  }
}

// The DOM nodes `nodes` draw under one parent: an `if`, a `for`, and an instance draw their nodes in its place.
function gather(nodes: Value[], prefix: string, before: Map<string, Node>, now: Map<string, Node>, order: Node[], svg: boolean) {
  nodes.forEach((node, index) => {
    const kind = textField(node, "k");
    const key = `${prefix}/${index}`;
    if (kind === "el") {
      const at = `${key}<${textField(node, "tag")}`;
      const there = before.get(at);
      const el = there instanceof Element ? (there as HTMLElement) : make(node, svg);
      fill(el, node);
      now.set(at, el);
      order.push(el);
    } else if (kind === "text") {
      const at = `${key}#`;
      const there = before.get(at);
      const text = there instanceof Text ? there : document.createTextNode("");
      const next = textOf(node);
      if (text.data !== next) text.data = next;
      now.set(at, text);
      order.push(text);
    } else if (kind === "if") {
      const chosen = host.branch(node);
      nest(chosen.bindings, () => gather(chosen.nodes, `${key}?${chosen.then ? "t" : "e"}`, before, now, order, svg));
    } else if (kind === "for") {
      rows(node, key, before, now, order, svg);
    } else if (kind === "given") {
      instance(node, key, before, now, order, svg);
    } else if (kind === "widget") {
      // A widget runs in a frame of its own, found again by its place, with the props this paint gives it.
      const at = `${key}<widget`;
      const there = before.get(at);
      const frame = there instanceof HTMLIFrameElement ? there : makeFrame();
      fill(frame, node);
      const props = Object.fromEntries(listOf(node, "props").map((prop) => [textField(prop, "name"), propJson(host.value(field(prop, "expr")))]));
      updateFrame(frame, node, props, { act: (action, el, bound) => host.actWith(action, el, bound) });
      now.set(at, frame);
      order.push(frame);
    }
  });
}

function nest(bindings: Binding[], paint: () => void, i = 0): void {
  if (i === bindings.length) paint();
  else host.within(bindings[i]!, () => nest(bindings, paint, i + 1));
}

// One copy of the children for each row, found again by its key.
function rows(node: Value, key: string, before: Map<string, Node>, now: Map<string, Node>, order: Node[], svg: boolean) {
  const source = field(node, "source");
  const list = source && source.t !== "none" ? host.value(source) : host.lookup(textField(node, "flow"));
  if (list?.t !== "list") return;
  const item = textField(node, "item");
  const keyExpr = field(node, "key");
  const children = listOf(node, "children");
  const used = new Set<string>();
  list.xs.forEach((row, index) => {
    host.within({ name: item, value: row }, () => {
      let rowKey = keyExpr && keyExpr.t !== "none" ? show(host.value(keyExpr)) : String(index);
      // Two rows of one key are two rows.
      while (used.has(rowKey)) rowKey += "'";
      used.add(rowKey);
      gather(children, `${key}@${rowKey}`, before, now, order, svg);
    });
  });
}

// A component's instance, or a screen, with own values: each is found by the place of the instance, and starts at
// its value the first time the instance is drawn.
function instance(node: Value, key: string, before: Map<string, Node>, now: Map<string, Node>, order: Node[], svg: boolean) {
  const bind = (i: number): void => {
    const list = listOf(node, "owns");
    if (i === list.length) {
      gather(listOf(node, "children"), `${key}$`, before, now, order, svg);
      return;
    }
    const own = list[i]!;
    const name = textField(own, "name");
    const at = `${key}$${name}`;
    drawn.add(at);
    if (!owns.has(at)) owns.set(at, host.value(field(own, "init")));
    host.within({ name, value: owns.get(at)!, own: at }, () => bind(i + 1));
  };
  bind(0);
}

function make(node: Value, svg: boolean): HTMLElement {
  const tag = textField(node, "tag");
  const el = (svg || tag === "svg" ? document.createElementNS(SVG, tag) : document.createElement(tag)) as HTMLElement;
  el.addEventListener("click", (ev) => fire(el, "click", ev));
  el.addEventListener("change", (ev) => {
    readModel(el);
    fire(el, "change", ev);
  });
  el.addEventListener("submit", (ev) => {
    // A view's form is sent by its actions, and never by the browser to an address.
    ev.preventDefault();
    fire(el, "submit", ev);
  });
  el.addEventListener("keydown", (ev) => {
    if (ev instanceof KeyboardEvent && ev.key === "Enter") fire(el, "enter", ev);
  });
  let timer = 0;
  el.addEventListener("input", (ev) => {
    if (!readModel(el)) return;
    const live = num(field(specOf.get(el), "live"));
    window.clearTimeout(timer);
    if (live > 0) timer = window.setTimeout(() => fire(el, "input", ev), live);
    else fire(el, "input", ev);
  });
  // Escape asks a dialog to close: its `@cancel` says what that does, and the template whether it goes.
  el.addEventListener("cancel", (ev) => {
    ev.preventDefault();
    fire(el, "cancel", ev);
  });
  if (el instanceof HTMLDialogElement) {
    opened.push(el);
    // Tab past its last control comes back to its first, and Shift+Tab before its first goes to its last, in every
    // browser: one lets the focus leave a modal dialog for its own bar.
    el.addEventListener("keydown", (ev) => {
      if (!(ev instanceof KeyboardEvent) || ev.key !== "Tab") return;
      const controls = [...el.querySelectorAll<HTMLElement>("a[href], button, input, select, textarea, [tabindex]")].filter((one) => one.tabIndex >= 0 && !one.hasAttribute("disabled"));
      if (controls.length === 0) {
        ev.preventDefault();
        return;
      }
      const here = document.activeElement;
      if (ev.shiftKey && (here === controls[0] || here === el)) {
        ev.preventDefault();
        controls.at(-1)!.focus();
      } else if (!ev.shiftKey && here === controls.at(-1)) {
        ev.preventDefault();
        controls[0]!.focus();
      }
    });
  }
  const flow = textField(node, "scroll");
  if (flow) host.scroll(el, flow);
  return el;
}

function fill(el: HTMLElement, node: Value) {
  specOf.set(el, node);
  host.capture(el);
  const set = new Set<string>();
  for (const attr of listOf(node, "attrs")) {
    const name = textField(attr, "name");
    const value = attrValue(name, attr);
    if (value === null) continue;
    set.add(name);
    if (el.getAttribute(name) !== value) el.setAttribute(name, value);
  }
  for (const name of attrsOf.get(el) ?? []) if (!set.has(name)) el.removeAttribute(name);
  attrsOf.set(el, set);
  const model = field(node, "model");
  if (model?.t === "rec" && document.activeElement !== el && !el.dataset.invalid) {
    const value = host.lookup(textField(model, "name"));
    const text = value ? shown(value) : "";
    const input = el as HTMLInputElement;
    if (input.value !== text) input.value = text;
  }
  place(el, listOf(node, "children"));
}

// What an attribute holds now, or null when it is not set: a `Bool` sets it or takes it away, `none` takes it
// away, and an address that is not of the web is not set.
function attrValue(name: string, attr: Value): string | null {
  const parts = listOf(attr, "parts");
  const bound = field(attr, "bound");
  let text: string;
  if (bound?.t === "bool" && bound.v && parts.length === 1 && textField(parts[0], "k") === "expr") {
    const value = host.value(field(parts[0]!, "e"));
    // An attribute of ARIA says `true` or `false`; any other is there or not.
    if (value.t === "bool" && name.startsWith("aria-")) return String(value.v);
    if (value.t === "bool") return value.v ? "" : null;
    if (value.t === "none") return null;
    text = value.t === "some" ? shown(value.v) : shown(value);
  } else text = parts.map((part) => (textField(part, "k") === "lit" ? textField(part, "s") : shown(host.value(field(part, "e"))))).join("");
  if (ADDRESSES.has(name.toLowerCase()) && SCHEME.test(text) && !SAFE.test(text.trim())) return null;
  return text;
}

function shown(value: Value): string {
  if (value.t === "text") return value.s;
  if (value.t === "none") return "";
  if (value.t === "some") return shown(value.v);
  return show(value);
}

function textOf(node: Value): string {
  return listOf(node, "parts").map((part) => (textField(part, "k") === "lit" ? textField(part, "s") : shown(host.value(field(part, "e"))))).join("");
}

// What an input bound by `s-model` holds, kept as its local or own value: false when it is not a value of its kind,
// which the input says, and nothing is kept.
function readModel(el: HTMLElement): boolean {
  const model = field(specOf.get(el), "model");
  if (model?.t !== "rec") return true;
  const name = textField(model, "name");
  const typed = (el as HTMLInputElement).value;
  let value: Value;
  if (textField(model, "kind") === "Int") {
    if (!/^-?\d{1,18}$/.test(typed.trim())) {
      el.dataset.invalid = "1";
      el.setAttribute("aria-invalid", "true");
      return false;
    }
    value = { t: "int", n: BigInt(typed.trim()) };
  } else value = { t: "text", s: typed };
  delete el.dataset.invalid;
  el.removeAttribute("aria-invalid");
  keep(el, name, value);
  return true;
}

// A value set by the window: an own value stays on the device, and a local is told to the server.
function keep(el: HTMLElement, name: string, value: Value) {
  const own = ownOf(el, name);
  if (own) {
    owns.set(own, value);
    // What the element's actions read of it is the value now, before the page is painted again.
    for (const binding of host.captured(el)) if (binding.own === own) binding.value = value;
    host.repaint();
  } else host.setLocal(name, value);
}

function ownOf(el: HTMLElement, name: string): string | undefined {
  return [...host.captured(el)].reverse().find((binding) => binding.name === name)?.own;
}

// What an element does on an event it says, with the bindings it was drawn inside.
function fire(el: HTMLElement, event: string, ev: Event) {
  const spec = specOf.get(el);
  const on = listOf(spec, "on").find((item) => textField(item, "event") === event);
  if (!on) return;
  if (event === "enter" || event === "click") ev.preventDefault();
  // An event with `when` does nothing while its condition does not hold.
  const when = field(on, "when");
  if (when && !isTruthy(host.valueAt(when, el))) return;
  const action = field(on, "action");
  if (textField(action, "k") === "assign") {
    const name = textField(action, "name");
    const own = ownOf(el, name);
    if (own) {
      owns.set(own, host.valueAt(field(action, "expr"), el));
      host.repaint();
      return;
    }
  }
  // A call made inside an element with `s-form` clears its inputs when it commits, and is made once at a time.
  const form = formOf(el);
  if (form && textField(action, "k") === "call") {
    if (formsOut.has(form)) return;
    // An input of the form that does not hold its kind stops the call, and has the focus, so it is seen.
    const wrong = form.querySelector<HTMLElement>("[data-invalid]");
    if (wrong) {
      wrong.focus();
      return;
    }
    formsOut.add(form);
    host.act(
      action,
      el,
      () => {
        for (const reset of listOf(specOf.get(form), "resets")) {
          // An own value is the instance's of the input that binds it.
          const name = textField(reset, "name");
          const input = [...form.querySelectorAll<HTMLElement>("input, textarea, select")].find((one) => textField(field(specOf.get(one), "model"), "name") === name) ?? form;
          const init = host.valueAt(field(reset, "init"), input);
          keep(input, name, init);
          // The input is emptied even while it has the focus, which a paint leaves alone.
          if (input instanceof HTMLInputElement || input instanceof HTMLTextAreaElement || input instanceof HTMLSelectElement) input.value = shown(init);
        }
      },
      () => formsOut.delete(form),
    );
    return;
  }
  if (event !== "input") return host.act(action, el);
  let live = typedInto.get(el);
  if (!live) typedInto.set(el, (live = `input-${++inputs}`));
  host.act(action, el, undefined, undefined, live);
}

function formOf(el: HTMLElement): HTMLElement | null {
  for (let at: HTMLElement | null = el; at; at = at.parentElement) {
    const form = field(specOf.get(at), "form");
    if (form?.t === "bool" && form.v) return at;
  }
  return null;
}

// The element of a view bound to a local, for `tell focus`, and the one that is the window of a flow, for
// `tell scroll`.
export function modelled(name: string): HTMLElement | undefined {
  return [...document.querySelectorAll<HTMLElement>("input, textarea, select")].find((el) => textField(field(specOf.get(el), "model"), "name") === name);
}

export function scrolled(): HTMLElement | undefined {
  return [...document.querySelectorAll<HTMLElement>("#app *")].find((el) => textField(specOf.get(el), "scroll") !== "");
}

function listOf(v: Value | undefined, name: string): Value[] {
  const found = v ? field(v, name) : undefined;
  return found?.t === "list" ? found.xs : [];
}

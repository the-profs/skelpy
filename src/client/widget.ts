// A widget on the page (roadmap 3.10): code that Skelpy does not write, a chart, a map, or an editor, run apart from
// the page. It runs in an `<iframe sandbox="allow-scripts">`, whose origin is no one's, so it reads nothing of the
// page, its cookies, or its storage, and under a policy of its own that lets it load nothing and reach no address, so
// it reaches no server either. It is given its props, as JSON, and answers only by the events its import declares,
// whose values are checked for their kind before the action of the event runs with them; the server checks the call
// that action makes, as it checks a click's.
import { jsonOf } from "../value/json.ts";
import { idOfHex, vbool, vint, vtext, type Value } from "../value/value.ts";
import { textField } from "./fields.ts";

// The file of each widget, fetched once from the page's own server.
const sources = new Map<string, Promise<string>>();
// Each frame on the page, with what it was last given and whether its widget is ready for it.
type Frame = { node: Value; ready: boolean; sent: string; props: Record<string, unknown> };
const frames = new Map<HTMLIFrameElement, Frame>();

// What the page does with an event a widget gave: the action, with the names its values are bound to.
export type WidgetHost = { act(action: Value | undefined, frame: HTMLIFrameElement, bound: { name: string; value: Value }[]): void };
let host: WidgetHost | null = null;

// The policy of the frame: nothing loads but the widget, which the frame holds, and nothing is reached.
const POLICY = "default-src 'none'; script-src 'unsafe-inline' data:; style-src 'unsafe-inline'; img-src data: blob:; font-src data:";

export function makeFrame(): HTMLIFrameElement {
  const frame = document.createElement("iframe");
  frame.setAttribute("sandbox", "allow-scripts");
  frame.setAttribute("referrerpolicy", "no-referrer");
  frame.style.border = "0";
  frame.style.width = "100%";
  return frame;
}

// The frame as this paint draws it: its widget loaded the first time, and its props sent when they changed.
export function updateFrame(frame: HTMLIFrameElement, node: Value, props: Record<string, unknown>, with_: WidgetHost) {
  host = with_;
  let state = frames.get(frame);
  if (!state) {
    state = { node, ready: false, sent: "", props };
    frames.set(frame, state);
    const address = textField(node, "address");
    let source = sources.get(address);
    if (!source) {
      source = fetch(address, { credentials: "omit" }).then((res) => (res.ok ? res.text() : Promise.reject(new Error(`${address} answered ${res.status}`))));
      sources.set(address, source);
    }
    void source.then((text) => {
      frame.srcdoc = page(text);
    }, (err: unknown) => console.error(`skelpy: the widget ${textField(node, "name")} did not load: ${err instanceof Error ? err.message : String(err)}`));
  }
  state.node = node;
  state.props = props;
  send(frame, state);
}

function send(frame: HTMLIFrameElement, state: Frame) {
  const text = JSON.stringify(state.props);
  if (!state.ready || text === state.sent) return;
  state.sent = text;
  frame.contentWindow?.postMessage({ skelpy: "props", props: state.props }, "*");
}

// A value as a widget is given it: a person's own value as it is, and another's, which the window holds sealed, as
// null.
export function propJson(value: Value): unknown {
  return jsonOf(value, (personal) => (personal.t === "personal" ? propJson(personal.v) : null));
}

// What runs in the frame: the widget, from a URL that holds it, called once with where it draws, its props, and how it
// gives an event, and its `update` with each new props; and the height of what it drew, for the frame.
function page(source: string): string {
  const url = `data:text/javascript;charset=utf-8,${encodeURIComponent(source)}`;
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${POLICY}"><style>html,body{margin:0}</style></head><body><div id="root"></div><script type="module">
const root = document.getElementById("root");
const emit = (event, ...args) => parent.postMessage({ skelpy: "event", event: String(event), args }, "*");
let widget = null;
let made = null;
let waiting = null;
const give = (props) => {
  if (!made) made = widget(root, props, emit) || {};
  else if (typeof made.update === "function") made.update(props);
};
addEventListener("message", (e) => {
  if (e.source !== parent || !e.data || e.data.skelpy !== "props") return;
  if (widget) give(e.data.props);
  else waiting = e.data.props;
});
widget = (await import(${JSON.stringify(url)})).default;
if (waiting) give(waiting);
new ResizeObserver(() => parent.postMessage({ skelpy: "height", height: Math.ceil(document.documentElement.scrollHeight) }, "*")).observe(document.body);
parent.postMessage({ skelpy: "ready" }, "*");
</script></body></html>`;
}

// What a frame says: that its widget is ready, how high it drew, or an event. Only a frame of the page is listened to.
addEventListener("message", (event) => {
  for (const [frame, state] of frames) {
    if (!frame.isConnected) {
      frames.delete(frame);
      continue;
    }
    if (event.source !== frame.contentWindow) continue;
    const said = event.data as { skelpy?: unknown; height?: unknown; event?: unknown; args?: unknown } | null;
    if (said?.skelpy === "ready") {
      state.ready = true;
      state.sent = "";
      send(frame, state);
    } else if (said?.skelpy === "height" && typeof said.height === "number" && said.height >= 0) {
      frame.style.height = `${Math.min(Math.ceil(said.height), 10_000)}px`;
    } else if (said?.skelpy === "event" && typeof said.event === "string" && Array.isArray(said.args)) {
      given(frame, state, said.event, said.args);
    }
    return;
  }
});

// An event a widget gave: one its import declares, with a value of each kind its parameters say, or nothing is done.
function given(frame: HTMLIFrameElement, state: Frame, name: string, args: unknown[]) {
  const on = (state.node.t === "rec" ? listOf(state.node, "on") : []).find((item) => textField(item, "event") === name);
  const widget = textField(state.node, "name");
  if (!on) {
    console.warn(`skelpy: the widget ${widget} gave ${name}, which is not one of its events`);
    return;
  }
  const params = listOf(on, "params");
  if (args.length !== params.length) {
    console.warn(`skelpy: the widget ${widget} gave ${name} ${args.length} values, and it takes ${params.length}`);
    return;
  }
  const bound: { name: string; value: Value }[] = [];
  for (const [i, param] of params.entries()) {
    const value = valueOf(textField(param, "kind"), args[i]);
    if (!value) {
      console.warn(`skelpy: the widget ${widget} gave ${name} a ${textField(param, "name")} that is not ${textField(param, "kind")}`);
      return;
    }
    bound.push({ name: textField(param, "name"), value });
  }
  host?.act(fieldOf(on, "action"), frame, bound);
}

function valueOf(kind: string, raw: unknown): Value | null {
  if (kind === "Int") return typeof raw === "number" && Number.isSafeInteger(raw) ? vint(BigInt(raw)) : null;
  if (kind === "Text") return typeof raw === "string" && raw.length <= 4096 ? vtext(raw) : null;
  if (kind === "Bool") return typeof raw === "boolean" ? vbool(raw) : null;
  if (kind === "Id") return typeof raw === "string" && /^[0-9a-fA-F]{32}$/.test(raw) ? idOfHex(raw) : null;
  return null;
}

function listOf(value: Value, name: string): Value[] {
  const found = fieldOf(value, name);
  return found?.t === "list" ? found.xs : [];
}

function fieldOf(value: Value, name: string): Value | undefined {
  return value.t === "rec" ? value.f.find(([key]) => key === name)?.[1] : undefined;
}

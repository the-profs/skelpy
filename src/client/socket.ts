import { decode, encode } from "../value/codec.ts";
import { applyDelta, isDelta } from "../value/delta.ts";
import type { Env, PureRef } from "../eval/eval.ts";
import { field, rec, vint, vtext, listOf, type Value } from "../value/value.ts";
import { valueToExpr } from "../wire/wire.ts";
import { textField } from "./fields.ts";
import { ownNewer, reconnectDelay, socketUrl } from "./net.ts";
import { Address } from "./address.ts";
import { modelled, scrolled } from "./view.ts";

// `onOk` runs when the call commits: an input that sent it on Enter is cleared then.
export type Pending = { id: string; name: string; args: Value; field: string; gen: bigint; onOk?: () => void; onDone?: () => void };

export type Page = {
  seq: bigint;
  slowMode: boolean;
  hasView: boolean;
  structural: boolean;
  status: string;
  callerForgotten: boolean;
  offline: boolean;
  env: Env;
  ui: Value[];
  pures: Map<string, PureRef>;
  openEffects: Set<string>;
  pending: Pending[];
  // The values the window set and the server has not answered yet, for each name, oldest first.
  unanswered: Map<string, Value[]>;
  // The last value the window set of each name at the place it is, which it gives a server it connects to again.
  kept: Map<string, Value>;
  dirty: Set<string>;
  // The window came to another place, by `go`, `back`, a link, or the browser's history: the next paint puts the
  // focus at its start.
  arrived: boolean;
  // Under `skelpy dev`: the window checks its page and says what fails (client/access.ts).
  audits: boolean;
};

export type LiveHost = {
  page(): Page;
  set(next: Partial<Page>): void;
  windowSlot(name: string): { offset: number };
  schedulePaint(): void;
  dispatch(item: Pending): void;
  rememberCost(msg: Value): void;
  useSend(send: (value: Value) => void): void;
};

// What the window was drawn with, the version of its page and of the program's screens, as the server said; it says
// them when it connects again, so a server of another version sends it the new screen, or has it load the page again.
let drawn = "";
let pageVersion = "";
// Where a page loaded again by a new version keeps, for the new page, what the window had set.
const KEPT_KEY = "skelpy.kept";

export function attachSocket(host: LiveHost) {
  // A page loaded again by a new version starts with what the window had set before.
  for (const [name, value] of takeKept()) host.page().kept.set(name, value);
  let ws: WebSocket;
  const send = (value: Value) => {
    if (ws && ws.readyState === WebSocket.OPEN) ws.send(encode(value));
  };
  host.useSend(send);
  address = new Address(window);
  // The browser's back and forward ask the server for the screen they come to.
  window.addEventListener("popstate", (ev) => {
    const visit = address?.popped(ev.state);
    if (visit) send(rec({ k: vtext("visit"), path: vtext(visit.path), trail: texts(visit.trail), back: { t: "bool", v: visit.back } }));
  });

  // How many times in a row the server was not there, for the wait before the next try.
  let failures = 0;
  const connect = () => {
    ws = new WebSocket(socketUrl(location));
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
      failures = 0;
      host.set({ offline: false });
      const page = host.page();
      // What the window set on the socket that closed was taken or lost there; the snapshot says which.
      page.unanswered.clear();
      // The address too, so a reload, a link, or a server started again opens the screen the window is at.
      const at = address!.hello();
      // And the languages its browser prefers, for the texts of its views.
      // And what it set there, so a server it lost and found again holds what its inputs hold.
      send(rec({ k: vtext("hello"), seq: vint(page.seq), base: { t: "bool", v: page.hasView }, path: vtext(at.path), trail: texts(at.trail), languages: texts([...navigator.languages]), kept: rec(Object.fromEntries(page.kept)), drawn: vtext(drawn), page: vtext(pageVersion) }));
      for (const call of page.pending) host.dispatch(call);
    };
    ws.onmessage = (ev) => onMessage(host, decode(new Uint8Array(ev.data as ArrayBuffer)), send);
    ws.onclose = () => {
      // The window shows what it was last sent, and says so to a view that reads `offline`.
      if (!host.page().offline) {
        host.set({ offline: true });
        host.schedulePaint();
      }
      setTimeout(connect, reconnectDelay(failures++, host.page().slowMode));
    };
  };
  connect();
  document.addEventListener("visibilitychange", () => {
    if (!ws || ws.readyState !== WebSocket.OPEN) return;
    const page = host.page();
    if (document.hidden) send(rec({ k: vtext("suspend") }));
    else send(rec({ k: vtext("resume"), seq: vint(page.seq) }));
  });
}

// The screen the window draws, as the last snapshot said. The server is the truth about which screen a window is
// on: a patch for another one, as after the server restarted, asks for a snapshot of that one.
let shownScreen = "";
let shownPath = "";
let address: Address | undefined;

// What the window had set, kept in the browser's session for the page that loads next; a browser that keeps nothing
// loses it, and the page starts as a new one does.
function keepForReload(kept: Map<string, Value>) {
  try {
    const bytes = encode(rec(Object.fromEntries(kept)));
    let text = "";
    for (const byte of bytes) text += String.fromCharCode(byte);
    sessionStorage.setItem(KEPT_KEY, btoa(text));
  } catch {
    // Nothing is kept.
  }
}

function takeKept(): [string, Value][] {
  try {
    const held = sessionStorage.getItem(KEPT_KEY);
    sessionStorage.removeItem(KEPT_KEY);
    if (!held) return [];
    const value = decode(Uint8Array.from(atob(held), (c) => c.charCodeAt(0)));
    return value.t === "rec" ? value.f : [];
  } catch {
    return [];
  }
}

function texts(items: string[]): Value {
  return { t: "list", xs: items.map(vtext) };
}

function onMessage(host: LiveHost, msg: Value, send: (value: Value) => void) {
  const kind = textField(msg, "k");
  const page = host.page();
  if (kind === "reload") {
    keepForReload(page.kept);
    location.reload();
    return;
  }
  if (kind === "snap") {
    if (textField(msg, "drawn")) drawn = textField(msg, "drawn");
    if (textField(msg, "page")) pageVersion = textField(msg, "page");
    const screen = textField(msg, "screen");
    const path = textField(msg, "path");
    // The first screen is where the page loaded, and the browser puts the focus there itself.
    if (shownPath && (path || screen) !== shownPath) {
      host.set({ arrived: true });
      // At another place the window's values start again.
      page.kept.clear();
    }
    shownScreen = screen;
    shownPath = path || screen;
    if (path) address?.arrived(path, textField(msg, "nav"));
  }
  if (kind === "patch" && shownScreen && textField(msg, "screen") && textField(msg, "screen") !== shownScreen) {
    shownScreen = "";
    send(rec({ k: vtext("hello"), seq: vint(0), base: { t: "bool", v: false }, languages: texts([...navigator.languages]) }));
    return;
  }
  if (kind === "snap" || kind === "patch") {
    const next = field(msg, "seq");
    if (next?.t === "int") host.set({ seq: next.n });
    const slow = field(msg, "slow");
    host.set({ slowMode: slow?.t === "bool" && slow.v });
    host.rememberCost(msg);
    if (kind === "snap") {
      if (field(msg, "audit")?.t === "bool") host.set({ audits: true });
      // A snapshot is the window's values whole, as at a new place, where it set nothing yet.
      host.page().unanswered.clear();
      host.set({
        env: envFrom(field(msg, "env")),
        ui: listOf(field(msg, "ui")),
        pures: puresFrom(field(msg, "pures")),
        hasView: true,
        structural: true,
      });
    } else {
      const changed = field(msg, "changed");
      if (changed?.t === "rec") for (const [key, val] of changed.f) {
        if (ownNewer(host.page().unanswered, key, val)) continue;
        put(host.page().env, key, val);
        host.page().dirty.add(key);
      }
    }
    // The texts of the window's language, sent when it opens and when its language changes.
    const said = field(msg, "texts");
    if (said?.t === "rec") for (const [key, val] of said.f) {
      put(host.page().env, key, val);
      host.page().dirty.add(key);
    }
    readOpen(host, msg);
    readForgotten(host, msg);
    const scrolls = field(msg, "scrolls");
    if (scrolls?.t === "rec") {
      for (const [name, value] of scrolls.f) {
        if (value.t !== "int") continue;
        host.windowSlot(name).offset = Number(value.n);
      }
    }
    host.schedulePaint();
  }
  if (kind === "tell") {
    const op = textField(msg, "op");
    const arg = textField(msg, "arg");
    if (op === "focus") {
      // Looked up by comparing, so a name with a quote in it is a name and not a selector. The program said where the
      // focus goes, so a place the window came to does not move it.
      host.set({ arrived: false });
      const el = modelled(arg);
      el?.focus();
    }
    if (op === "scroll") {
      const el = scrolled();
      if (el instanceof HTMLElement) el.scrollTop = arg === "bottom" ? el.scrollHeight : 0;
    }
    if (op === "download") {
      // The name is `arg` and the text of the file is the one argument.
      const args = field(msg, "args");
      const body = args?.t === "list" && args.xs[0]?.t === "text" ? args.xs[0].s : "";
      const link = document.createElement("a");
      const url = URL.createObjectURL(new Blob([body], { type: "text/plain;charset=utf-8" }));
      link.download = arg || "download";
      link.href = url;
      document.body.append(link);
      link.click();
      link.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    }
  }
  if (kind === "ok" || kind === "fail") {
    const id = textField(msg, "id");
    const index = page.pending.findIndex((item) => item.id === id);
    if (index >= 0) {
      const [done] = page.pending.splice(index, 1);
      if (kind === "ok") done?.onOk?.();
      done?.onDone?.();
      // Why it was refused is kept for the window, under the effect's name, for `refusal name` to show.
      if (done) {
        page.env.set(`refusal:${done.name}`, kind === "fail" ? { t: "some", v: { t: "text", s: textField(msg, "failure") } } : { t: "none" });
        page.dirty.add(`refusal:${done.name}`);
        // `pending` of the effect holds while another call of it is still on its way.
        page.dirty.add(`pending:${done.name}`);
      }
    }
    else if (!id) for (const done of page.pending.splice(0)) page.dirty.add(`pending:${done.name}`);
    host.set({ status: kind === "fail" ? textField(msg, "failure") : "" });
    host.schedulePaint();
  }
}

function readForgotten(host: LiveHost, msg: Value) {
  const flag = field(msg, "forgotten");
  if (flag?.t === "bool") host.set({ callerForgotten: flag.v });
}

function readOpen(host: LiveHost, msg: Value) {
  const open = field(msg, "open");
  if (open?.t !== "list") return;
  const page = host.page();
  const next = new Set<string>();
  for (const item of open.xs) if (item.t === "text") next.add(item.s);
  for (const name of page.openEffects) if (!next.has(name)) page.dirty.add(`pending:${name}`);
  for (const name of next) if (!page.openEffects.has(name)) page.dirty.add(`pending:${name}`);
  host.set({ openEffects: next });
}

function put(env: Env, key: string, value: Value) {
  env.set(key, isDelta(value) ? applyDelta(env.get(key), value) : value);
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

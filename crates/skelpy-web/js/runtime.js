// The page's part of a window (docs/design/foundation.md, step B9): what a module of WebAssembly cannot do itself. The
// window, `skelpy_web.wasm`, holds what the server sent, evaluates the screen's expressions, and draws its view as a
// list of operations; this file applies them to the page, keeps the socket and the address, gives the window what a
// person does, runs each widget in its frame, and checks the page under `skelpy dev`. It is served as it is written.
"use strict";
(async () => {
  // The module, at an address with the hash of its bytes, which the server puts here.
  const MODULE = "__SKELPY_MODULE__";
  const LIVE = "/live";
  const TRAIL_MAX = 64;
  const FRAME_MS = 16;
  const KEPT_KEY = "skelpy.kept";
  const SVG = "http://www.w3.org/2000/svg";

  const loading = fetch(MODULE);
  // The time zones, which the page says when the window of its program reads one.
  const zones = document.currentScript?.dataset.zones;
  const zoning = zones ? fetch(zones).then((res) => res.arrayBuffer()) : undefined;
  // The socket opens while the module compiles: what it says before the window is there waits for it.
  const socketAddress = () => `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}${LIVE}`;
  const first = new WebSocket(socketAddress());
  first.binaryType = "arraybuffer";
  const early = [];
  first.onopen = () => early.push({ open: true });
  first.onmessage = (ev) => early.push({ data: ev.data });
  first.onclose = () => early.push({ close: true });
  const app = document.querySelector("#app");
  const note = document.querySelector("#skelpy-note");
  const says = document.querySelector("#skelpy-says");
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();

  // The module, compiled as its bytes arrive where the browser can.
  let instance;
  try {
    instance = (await WebAssembly.instantiateStreaming(loading, {})).instance;
  } catch {
    instance = (await WebAssembly.instantiate(await (await fetch(MODULE)).arrayBuffer(), {})).instance;
  }
  const w = instance.exports;

  // What is given to the window: texts, each its length and its UTF-8, lists of texts, each how many and then each,
  // and bytes, each their length and them, written where the window made room.
  function give(...items) {
    const parts = [];
    let size = 0;
    const int = (n) => {
      const four = new Uint8Array(4);
      new DataView(four.buffer).setUint32(0, n, true);
      parts.push(four);
      size += 4;
    };
    const bytes = (b) => {
      int(b.length);
      parts.push(b);
      size += b.length;
    };
    for (const item of items) {
      if (typeof item === "string") bytes(encoder.encode(item));
      else if (item instanceof Uint8Array) bytes(item);
      else {
        int(item.length);
        for (const one of item) bytes(encoder.encode(one));
      }
    }
    const at = w.input(size);
    const memory = new Uint8Array(w.memory.buffer, at, size);
    let offset = 0;
    for (const part of parts) {
      memory.set(part, offset);
      offset += part.length;
    }
    return size;
  }

  // Raw bytes given whole, as a message of the server.
  function giveRaw(bytes) {
    const at = w.input(bytes.length);
    new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
    return bytes.length;
  }

  // A call of the window, then what it asks of the page, done. A gesture that comes while the page is being changed,
  // as an input that loses the focus as it is taken away, is given to the window once the change is done.
  let applying = false;
  const later = [];
  function call(act) {
    if (applying) {
      later.push(act);
      return 0;
    }
    const result = act();
    apply();
    return result;
  }

  // Each node of the page by the number the window gave it; `0` is `#app`.
  const nodes = new Map([[0, app]]);
  const ids = new WeakMap([[app, 0]]);
  const live = new WeakMap();
  // The titles the view draws, of which the page takes the first: the page's own is the program's name. The page is
  // named again after a paint that may have changed its name: `naming` is the element it is named by, and `renamed`
  // whether that element, or what it says, may be another.
  const titles = new Set();
  const named = document.title;
  let naming = null;
  let renamed = true;
  // The dialogs a paint put in the page, to be shown once it is done; and of those shown, what had the focus before
  // each, which has it again when the dialog goes.
  const opened = [];
  const openers = new Map();
  let painted = null;

  function apply() {
    applying = true;
    try {
      for (;;) {
        const len = w.flush();
        if (len === 0) break;
        const at = w.output();
        run(new Uint8Array(w.memory.buffer, at, len).slice());
      }
    } finally {
      applying = false;
    }
    while (later.length) call(later.shift());
  }

  function run(ops) {
    const view = new DataView(ops.buffer);
    let at = 0;
    const byte = () => ops[at++];
    const int = () => {
      const n = view.getUint32(at, true);
      at += 4;
      return n;
    };
    const raw = () => {
      const len = int();
      at += len;
      return ops.subarray(at - len, at);
    };
    const text = () => decoder.decode(raw());
    while (at < ops.length) {
      switch (byte()) {
        case 1: {
          const id = int();
          const svg = byte() === 1;
          const el = make(text(), svg);
          nodes.set(id, el);
          ids.set(el, id);
          break;
        }
        case 2: {
          const id = int();
          nodes.set(id, document.createTextNode(""));
          break;
        }
        case 3: {
          const node = nodes.get(int());
          node.data = text();
          if (naming?.contains(node)) renamed = true;
          break;
        }
        case 4: {
          const el = nodes.get(int());
          const name = text();
          setAttribute(el, name, text());
          break;
        }
        case 5: {
          const el = nodes.get(int());
          setAttribute(el, text(), null);
          break;
        }
        case 6: {
          const parent = nodes.get(int());
          const count = int();
          const order = [];
          for (let i = 0; i < count; i++) order.push(nodes.get(int()));
          place(parent, order);
          break;
        }
        case 7: {
          const el = nodes.get(int());
          show(el, text());
          break;
        }
        case 8: {
          const id = int();
          if (nodes.get(id) === naming) renamed = true;
          nodes.delete(id);
          break;
        }
        case 9: {
          const el = nodes.get(int());
          const flow = text();
          if (!flows.has(el)) scrolling(el, flow.split(/[@=]/)[0]);
          flows.set(el, flow);
          break;
        }
        case 10: {
          const id = int();
          const name = text();
          const address = text();
          const frame = makeFrame(id, name, address);
          nodes.set(id, frame);
          ids.set(frame, id);
          break;
        }
        case 11: {
          const frame = nodes.get(int());
          const state = frames.get(frame);
          state.props = text();
          sendProps(frame, state);
          break;
        }
        case 12:
          dialog(nodes.get(int()));
          break;
        case 13: {
          const bytes = raw();
          if (socket?.readyState === WebSocket.OPEN) socket.send(bytes);
          break;
        }
        case 14:
          schedulePaint();
          break;
        case 15: {
          const slow = byte() === 1;
          const arrived = byte() === 1;
          const audits = byte() === 1;
          painted = { slow, arrived, audits, note: text() };
          break;
        }
        case 16: {
          const el = nodes.get(int());
          const said = text();
          if (said) el.setAttribute("aria-invalid", "true");
          else el.removeAttribute("aria-invalid");
          // The browser shows it at the input, as of any other it does not take, unless the page describes the input itself.
          el.setCustomValidity(el.hasAttribute("aria-describedby") ? "" : said);
          break;
        }
        case 17:
          nodes.get(int())?.focus();
          break;
        case 18: {
          const el = nodes.get(int());
          if (el?.validationMessage) el.reportValidity();
          else el?.focus();
          break;
        }
        case 19: {
          const el = nodes.get(int());
          el.scrollTop = byte() === 1 ? el.scrollHeight : 0;
          break;
        }
        case 20:
          download(text(), text());
          break;
        case 21:
          keepForReload(raw());
          location.reload();
          break;
        case 22:
          address.arrived(text(), text());
          break;
        case 23: {
          const level = text();
          console[level](text());
          break;
        }
        case 24:
          hearSoon();
          break;
        case 25: {
          const el = nodes.get(int());
          live.set(el, int());
          break;
        }
        case 26:
          connected();
          break;
        case 27:
          mistake(text());
          break;
        case 28:
          document.documentElement.lang = text();
          break;
        case 29:
          say(text());
          break;
        default:
          throw new Error("skelpy: an operation of the window the page does not know");
      }
    }
  }

  // The children of an element made to be `order`: what it held besides goes. The children that stay at its start
  // and at its end are passed over, and when those between are all new, the ones they take the place of go and they
  // are put there: a child put in, taken away, or put in place of another costs that child, and not the children
  // there are. What the window says itself, `says`, is no child of the view, and stays where it is.
  function place(parent, order) {
    if (naming?.contains(parent)) renamed = true;
    const count = order.length;
    let at = 0;
    let child = parent.firstChild;
    while (at < count && child === order[at]) {
      child = child.nextSibling;
      at++;
    }
    // The last of the children passed over, the first of those that stay at the end, and the last of those between.
    const stop = child ? child.previousSibling : parent.lastChild;
    let end = count;
    let tail = null;
    let last = parent.lastChild;
    if (last === says && last !== stop) {
      tail = last;
      last = last.previousSibling;
    }
    while (end > at && last !== stop && last === order[end - 1]) {
      tail = last;
      last = last.previousSibling;
      end--;
    }
    for (let i = at; i < end; i++) {
      const from = order[i].parentNode;
      if (from === parent) return rearrange(parent, order);
      if (from) renamed = true;
    }
    while (last !== stop) {
      const gone = last;
      last = last.previousSibling;
      if (gone !== says) drop(gone);
    }
    for (let i = at; i < end; i++) parent.insertBefore(order[i], tail);
  }

  // A child taken away: a dialog that goes with it gives the focus back to what had it.
  function drop(child) {
    child.remove();
    if (openers.size === 0) return;
    for (const [one, opener] of openers) {
      if (one.isConnected) continue;
      openers.delete(one);
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    }
  }

  // The children of an element made to be `order` when some of them move among the others.
  function rearrange(parent, order) {
    renamed = true;
    const wanted = new Set(order);
    for (const child of [...parent.childNodes]) if (!wanted.has(child) && child !== says) drop(child);
    // An element moved among the others loses the focus in a browser; what had it, as an input of a row a sort moved
    // while it is typed into, has it again, where the text was selected.
    const focused = document.activeElement;
    const range = focused instanceof HTMLInputElement || focused instanceof HTMLTextAreaElement ? selectionOf(focused) : null;
    arrange(parent, order);
    if (focused instanceof HTMLElement && focused !== document.activeElement && focused.isConnected && parent.contains(focused)) {
      focused.focus({ preventScroll: true });
      if (range) focused.setSelectionRange(range[0], range[1], range[2]);
    }
  }

  // The children put in order, moving the fewest: those outside a longest run of children that kept their order. An
  // element put in the page again starts again, as the frame of a widget does, which loads its page anew.
  function arrange(parent, order) {
    const now = parent.childNodes;
    let start = 0;
    while (start < order.length && now[start] === order[start]) start++;
    if (start === order.length) return;
    const places = new Map();
    now.forEach((node, at) => places.set(node, at));
    const stay = longestRun(order.slice(start).map((node) => places.get(node) ?? -1));
    let next = null;
    for (let at = order.length - 1; at >= start; at--) {
      const node = order[at];
      if (!stay.has(at - start)) {
        // A browser that moves an element without taking it away keeps what it holds.
        if (parent.moveBefore && parent.isConnected && node.isConnected) parent.moveBefore(node, next);
        else parent.insertBefore(node, next);
      }
      next = node;
    }
  }

  // Of places, each -1 for a node that is not in the page yet, those of a longest run that grows.
  function longestRun(places) {
    // Of a run of each length, where the one that ends lowest ends; and before each place, the one before it in its run.
    const ends = [];
    const before = [];
    places.forEach((place, at) => {
      if (place < 0) return;
      let [low, high] = [0, ends.length];
      while (low < high) {
        const middle = (low + high) >> 1;
        if (places[ends[middle]] < place) low = middle + 1;
        else high = middle;
      }
      before[at] = ends[low - 1];
      ends[low] = at;
    });
    const run = new Set();
    for (let at = ends.at(-1); at !== undefined; at = before[at]) run.add(at);
    return run;
  }

  function selectionOf(el) {
    try {
      return el.selectionStart === null || el.selectionEnd === null ? null : [el.selectionStart, el.selectionEnd, el.selectionDirection ?? "none"];
    } catch {
      return null;
    }
  }

  // The controls a person changed. What a person does to a control is a property of it, which its attribute only
  // starts: from then on the property is set with the attribute, and the control goes on showing what the template says.
  const touched = new WeakSet();

  // An attribute as the template sets it, or taken away.
  function setAttribute(el, name, value) {
    if (value === null) el.removeAttribute(name);
    else if (el.getAttribute(name) !== value) el.setAttribute(name, value);
    if (el instanceof HTMLOptionElement) {
      if (name === "selected" && touched.has(el.closest("select"))) el.selected = value !== null;
      return;
    }
    // A radio is unticked as another of its group is ticked, and is told nothing.
    if (!touched.has(el) && el.type !== "radio") return;
    if (name === "checked") el.checked = value !== null;
    else if (name === "value" && !["checkbox", "radio", "file"].includes(el.type)) el.value = value ?? "";
  }

  // What a control bound to a value shows: a checkbox is ticked by `true`, a radio by the value it stands for.
  function show(el, text) {
    if (el.type === "checkbox" && el instanceof HTMLInputElement) el.checked = text === "true";
    else if (el.type === "radio" && el instanceof HTMLInputElement) el.checked = el.value === text;
    else if (el.value !== text) el.value = text;
  }

  // What the window does on an event of an element: whether the page does nothing more of its own.
  function fire(el, event) {
    const id = ids.get(el);
    if (id === undefined) return false;
    return call(() => w.fire(id, give(event))) === 1;
  }

  // What a control a person changed holds, given to the window, which keeps it when `s-model` binds the control.
  function changed(el) {
    touched.add(el);
    const id = ids.get(el);
    if (id === undefined) return;
    // A checkbox holds whether it is ticked, and an element that holds no text, as a list item, nothing.
    const held = el.type === "checkbox" ? String(el.checked) : typeof el.value === "string" ? el.value : "";
    call(() => w.model(id, give(held)));
  }

  function make(tag, svg) {
    const el = svg ? document.createElementNS(SVG, tag) : document.createElement(tag);
    if (el instanceof HTMLTitleElement) titles.add(el);
    if (tag === "h1" || tag === "title") renamed = true;
    return el;
  }

  // The events of the page, each given to the elements it passes through, from the one it is on up to the screen: they
  // are listened to once for the whole page, so an element costs none.
  const through = (ev) => {
    const path = ev.composedPath();
    return path.slice(0, path.indexOf(app)).filter((one) => one instanceof Element);
  };
  // What is typed or chosen in a control that does not hold a value of its kind is heard by the control alone.
  const heard = (ev) => (ev.target.dataset?.invalid ? [ev.target] : through(ev));
  const act = (ev, event, path = through(ev)) => {
    let handled = false;
    for (const el of path) handled = fire(el, event) || handled;
    if (handled) ev.preventDefault();
  };
  app.addEventListener("click", (ev) => {
    // A link opened in another tab, or saved, is the browser's to follow, and this window stays where it is.
    if ((ev.ctrlKey || ev.metaKey || ev.shiftKey || ev.altKey) && ev.target.closest("a[href]")) return;
    act(ev, "click");
  });
  app.addEventListener("change", (ev) => {
    changed(ev.target);
    for (const el of heard(ev)) fire(el, "change");
  });
  // A form a person resets: the browser puts each control back to what its attributes say, which is nothing for one
  // bound to a value, so once that is done the window puts the form back to what it starts with and says what each
  // control holds.
  app.addEventListener("reset", (ev) => {
    setTimeout(() => ev.defaultPrevented || fire(ev.target, "reset"));
  });
  app.addEventListener("submit", (ev) => {
    // A view's form is sent by its actions, and never by the browser to an address.
    ev.preventDefault();
    act(ev, "submit");
  });
  app.addEventListener("keydown", (ev) => {
    // The Enter that ends the composing of a word, as of Japanese, chooses it and sends nothing; Safari says it by the
    // code of the key alone.
    if (ev.key === "Enter" && !ev.isComposing && ev.keyCode !== 229) act(ev, "enter", heard(ev));
  });
  const timers = new WeakMap();
  app.addEventListener("input", (ev) => {
    changed(ev.target);
    for (const el of heard(ev)) {
      const pause = live.get(el) ?? 0;
      clearTimeout(timers.get(el));
      if (pause > 0) timers.set(el, setTimeout(() => fire(el, "input"), pause));
      else fire(el, "input");
    }
  });
  // Escape asks a dialog to close: its `@cancel` says what that does, and the template whether it goes. The event does
  // not go up the page, so it is heard on its way down.
  app.addEventListener("cancel", (ev) => {
    if (!(ev.target instanceof HTMLDialogElement)) return;
    ev.preventDefault();
    fire(ev.target, "cancel");
  }, true);

  // A `<dialog>` is shown as a dialog of the page once the paint has put it there, with what is behind it out of reach,
  // and gives the focus back to what had it when it goes. Tab past its last control comes back to its first, and
  // Shift+Tab before its first goes to its last, in every browser: one lets the focus leave a modal dialog for its bar.
  function dialog(el) {
    opened.push(el);
    el.addEventListener("keydown", (ev) => {
      if (ev.key !== "Tab") return;
      const controls = [...el.querySelectorAll("a[href], button, input, select, textarea, [tabindex]")].filter((one) => one.tabIndex >= 0 && !one.hasAttribute("disabled"));
      if (controls.length === 0) {
        ev.preventDefault();
        return;
      }
      const here = document.activeElement;
      if (ev.shiftKey && (here === controls[0] || here === el)) {
        ev.preventDefault();
        controls.at(-1).focus();
      } else if (!ev.shiftKey && here === controls.at(-1)) {
        ev.preventDefault();
        controls[0].focus();
      }
    });
  }

  // The screen drawn again, at the next frame, or after a pause under --slow.
  let queued = false;
  let slow = false;
  let landing = location.hash !== "";
  function schedulePaint() {
    if (queued) return;
    queued = true;
    const go = () => {
      queued = false;
      paint();
    };
    if (slow) setTimeout(go, 250);
    else requestAnimationFrame(go);
  }

  // The window says which answers it heard with the next thing it says, so the server lets go of those calls. When it
  // says nothing for a second, it is asked to say so by itself: one small message after the last of a burst of calls.
  let hearing = 0;
  function hearSoon() {
    hearing ||= setTimeout(() => {
      hearing = 0;
      call(() => w.heard());
    }, 1000);
  }

  // The window says what it shows beside what it draws, a slow link, the note of one, and that it looks at its page,
  // when that is no more what it said last, and that it came to another place at the paint that draws the place.
  function paint() {
    if (applying) return schedulePaint();
    const started = performance.now();
    painted = null;
    call(() => w.paint());
    if (performance.now() - started > FRAME_MS) call(() => w.late());
    if (painted) {
      if (slow !== painted.slow) document.body.classList.toggle("slow", painted.slow);
      slow = painted.slow;
      audits = painted.audits;
      note.textContent = painted.note;
    }
    while (opened.length) {
      const one = opened.shift();
      if (!one.isConnected || one.open) continue;
      openers.set(one, document.activeElement);
      one.showModal();
    }
    if (renamed) entitle();
    if (painted?.arrived) focusArrival();
    else if (landing && app.firstChild) {
      // The page opened on a part of itself, which was not there before the first paint.
      const part = location.hash.slice(1);
      let named = part;
      try {
        named = decodeURIComponent(part);
      } catch {
        // An address that does not decode names an element as it is written, or none.
      }
      (document.getElementById(part) ?? document.getElementById(named))?.scrollIntoView();
    }
    if (app.firstChild) landing = false;
    if (audits) scheduleAudit();
  }

  // Under `skelpy dev`, what is wrong with the program as it is written now, over the page of the program before, which
  // goes on running, until it is mended.
  let said;
  function mistake(text) {
    said?.remove();
    said = undefined;
    if (!text) return;
    said = document.createElement("pre");
    said.id = "skelpy-mistake";
    said.setAttribute("role", "alert");
    said.style.cssText = "position:fixed;inset:auto 0 0;z-index:2147483647;max-height:60vh;overflow:auto;margin:0;padding:1rem;background:#2b1111;color:#ffe9e4;font:13px/1.5 ui-monospace,monospace;white-space:pre-wrap";
    said.textContent = text;
    document.body.append(said);
  }

  // What the window says itself, over the page until the person does something else or presses it: in the dialog that is
  // open, when one is, since nothing outside it is read or pressed meanwhile.
  function say(text) {
    says.textContent = "";
    if (!text) return;
    ([...document.querySelectorAll("dialog:modal")].pop() ?? document.body).append(says);
    says.textContent = text;
  }
  says.addEventListener("click", () => say(""));

  // The page is named as its view says, by a `<title>`, or else by its first heading, so a tab, a bookmark, and a screen
  // reader tell a screen from another.
  function entitle() {
    renamed = false;
    for (const one of titles) if (!nodes.has(ids.get(one))) titles.delete(one);
    naming = [...titles].find((one) => one.isConnected) ?? app.querySelector("h1");
    const title = naming?.textContent.trim().replace(/\s+/g, " ") || named;
    if (document.title !== title) document.title = title;
  }

  // A window that came to another place puts the focus at its start, as a page that loads does, so a screen reader
  // says where it is and Tab goes on from there: on its first heading, or on the screen. A dialog that opened with it
  // keeps the focus it took.
  function focusArrival() {
    if (document.activeElement?.closest("dialog[open]")) return;
    const at = app.querySelector("h1") ?? app.querySelector("h2, main") ?? app;
    if (!at.matches("a[href], button, input, select, textarea, [tabindex]")) at.setAttribute("tabindex", "-1");
    at.focus({ preventScroll: true });
    window.scrollTo(0, 0);
  }

  // A file the program gives the person: the name, and the text of the file.
  function download(name, body) {
    const link = document.createElement("a");
    const url = URL.createObjectURL(new Blob([body], { type: "text/plain;charset=utf-8" }));
    link.download = name;
    link.href = url;
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  // A window of a flow moves by the wheel, by dragging, and by the keyboard: it is focusable, and the arrows move a row,
  // Page Up and Page Down a window, Home to the first row and End to the last. Its rows are the elements a view draws
  // in it, through an element that is only its children's, as one with `display: contents`.
  function rowsOf(el) {
    const marked = el.querySelectorAll("tr, [data-key]");
    if (marked.length) return [...marked];
    const out = [];
    const walk = (parent) => {
      for (const child of parent.children) {
        if (getComputedStyle(child).display === "contents") walk(child);
        else out.push(child);
      }
    };
    walk(el);
    return out;
  }

  function offsetOf(flow) {
    return w.offset(give(flow));
  }

  function moveWindow(flow, next) {
    call(() => w.move_window(give(flow), next));
  }

  // The flow each such element is the window of.
  const flows = new WeakMap();
  // How far a pointer goes before it drags the rows, and is not a press or a tap.
  const DRAG = 5;
  // What a pointer works for itself, which a drag does not begin on.
  const CONTROLS = "a[href], button, input, select, textarea, label, summary, iframe, [contenteditable]";

  function scrolling(el, name) {
    // What it says to the keyboard and to a screen reader, where the template says nothing of its own.
    const says = { tabindex: "0", role: "region", "aria-label": `${name}, use the arrow keys to move through the rows` };
    for (const [attr, value] of Object.entries(says)) if (!el.hasAttribute(attr)) el.setAttribute(attr, value);
    el.addEventListener("keydown", (ev) => {
      if (ev.target !== el) return;
      const flow = flows.get(el);
      const page = Math.max(1, rowsOf(el).length - 1);
      const at = offsetOf(flow);
      const to = { ArrowDown: at + 1, ArrowUp: at - 1, PageDown: at + page, PageUp: at - page, Home: 0, End: Number.MAX_SAFE_INTEGER };
      if (!(ev.key in to)) return;
      ev.preventDefault();
      // The server keeps the window inside the rows and says where it is, so End lands on the last window.
      moveWindow(flow, to[ev.key]);
    });
    // Whether the window is at the end the rows would move past: the page moves there, as it does past the end of any
    // list, and not the rows.
    const ended = (dy) => (dy < 0 ? offsetOf(flows.get(el)) <= 0 : w.ended(give(flows.get(el))) === 1);
    let pending = 0;
    const step = (dy) => {
      const row = rowsOf(el)[0];
      const height = row instanceof HTMLElement && row.offsetHeight > 0 ? row.offsetHeight : 48;
      pending += dy;
      const rows = Math.trunc(pending / height);
      if (rows === 0) return;
      pending -= rows * height;
      moveWindow(flows.get(el), offsetOf(flows.get(el)) + rows);
    };
    el.addEventListener("wheel", (ev) => {
      // A pinch, which a browser says as a wheel with Control, is the page's, and so is a wheel to the side.
      if (ev.ctrlKey || ev.deltaY === 0) return;
      if (ended(ev.deltaY)) {
        pending = 0;
        return;
      }
      ev.preventDefault();
      step(ev.deltaY * (ev.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 : ev.deltaMode === WheelEvent.DOM_DELTA_PAGE ? el.clientHeight : 1));
    }, { passive: false });
    // A drag begins once the pointer went a few pixels, and never on a control: a press there is the control's.
    let from = null;
    let dragging = false;
    el.addEventListener("pointerdown", (ev) => {
      from = ev.button === 0 && !ev.target.closest(CONTROLS) ? ev.clientY : null;
      dragging = false;
      pending = 0;
    });
    el.addEventListener("pointermove", (ev) => {
      if (from === null || (!dragging && Math.abs(ev.clientY - from) < DRAG)) return;
      if (!dragging) {
        dragging = true;
        el.setPointerCapture(ev.pointerId);
      }
      step(from - ev.clientY);
      from = ev.clientY;
    });
    // A finger moves the rows, and the page once they are at their end.
    el.addEventListener("touchmove", (ev) => {
      if (from !== null && ev.cancelable && ev.touches.length === 1 && !ended(from - ev.touches[0].clientY)) ev.preventDefault();
    }, { passive: false });
    const stop = () => {
      from = null;
      dragging = false;
    };
    el.addEventListener("pointerup", stop);
    el.addEventListener("pointercancel", stop);
  }

  // A widget (roadmap 3.10): code that Skelpy does not write, run in an `<iframe sandbox="allow-scripts">`, whose origin
  // is no one's, under a policy that lets it load nothing and reach no address. It is given its props, as JSON, and
  // answers only by the events its import declares, whose values the window checks for their kind before the action
  // of the event runs with them.
  const POLICY = "default-src 'none'; script-src 'unsafe-inline' data:; style-src 'unsafe-inline'; img-src data: blob:; font-src data:";
  const sources = new Map();
  const frames = new Map();

  function makeFrame(id, name, address) {
    const frame = document.createElement("iframe");
    frame.setAttribute("sandbox", "allow-scripts");
    frame.setAttribute("referrerpolicy", "no-referrer");
    frame.style.border = "0";
    frame.style.width = "100%";
    frames.set(frame, { ready: false, sent: "", props: "{}" });
    let source = sources.get(address);
    if (!source) {
      source = fetch(address, { credentials: "omit" }).then((res) => (res.ok ? res.text() : Promise.reject(new Error(`${address} answered ${res.status}`))));
      sources.set(address, source);
    }
    source.then((text) => {
      frame.srcdoc = framePage(text);
    }, (err) => console.error(`skelpy: the widget ${name} did not load: ${err instanceof Error ? err.message : String(err)}`));
    return frame;
  }

  function sendProps(frame, state) {
    if (!state.ready || state.props === state.sent) return;
    state.sent = state.props;
    frame.contentWindow?.postMessage({ skelpy: "props", props: JSON.parse(state.props) }, "*");
  }

  function framePage(source) {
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
      if (!frame.isConnected && !nodes.has(ids.get(frame))) {
        frames.delete(frame);
        continue;
      }
      if (event.source !== frame.contentWindow) continue;
      const said = event.data;
      if (said?.skelpy === "ready") {
        state.ready = true;
        state.sent = "";
        sendProps(frame, state);
      } else if (said?.skelpy === "height" && typeof said.height === "number" && said.height >= 0) {
        frame.style.height = `${Math.min(Math.ceil(said.height), 10_000)}px`;
      } else if (said?.skelpy === "event" && typeof said.event === "string" && Array.isArray(said.args)) {
        const id = ids.get(frame);
        let args;
        try {
          args = JSON.stringify(said.args);
        } catch {
          return;
        }
        call(() => w.widget_event(id, give(said.event, args)));
      }
      return;
    }
  });

  // The window's address and the browser's history. The server says where the window is, with the address of its
  // screen, and how it got there; the browser keeps each address with the ones before it, so a reload or a link opens
  // the same screen, and the browser's back and forward ask the server for the screen they come to. `back` in a screen
  // goes back in the browser's history as well, so the two never part.
  const address = (() => {
    // What the browser keeps with an address: how many places are before it, their addresses, and how many times since
    // the window came there a link to a part of the page, `#x`, was followed, which is the same place.
    const kept = (state) => {
      const entry = state?.skelpy;
      if (entry && Number.isInteger(entry.depth) && Array.isArray(entry.trail) && entry.trail.every((item) => typeof item === "string")) return { inside: 0, ...entry };
      return null;
    };
    // Backs the window made itself, after the server took it back: their moves of the browser are not visits.
    let ownBacks = 0;
    let shown = location.pathname;
    // Where the browser is, so a move through the history is known as back or not, and as another place or not.
    let at = kept(history.state) ?? { depth: 0, trail: [], inside: 0 };
    const write = (how, path, next) => {
      // The address keeps what follows it, as `?` and `#`, only while it is the same screen's.
      const url = path === location.pathname ? `${path}${location.search}${location.hash}` : path;
      at = next;
      const state = { ...(typeof history.state === "object" ? history.state : {}), skelpy: next };
      if (how === "push") history.pushState(state, "", url);
      else history.replaceState(state, "", url);
    };
    const push = (path) => write("push", path, { depth: at.depth + 1, trail: [...at.trail, location.pathname].slice(-TRAIL_MAX), inside: 0 });
    // A page opened fresh has nothing kept with its address yet.
    write("replace", shown, at);
    return {
      hello: () => ({ path: location.pathname, trail: at.trail }),
      arrived(path, how) {
        shown = path;
        if (how === "push" && path !== location.pathname) push(path);
        else if (how === "back" && at.depth > 0) {
          ownBacks++;
          history.go(-(at.inside + 1));
        } else if (how === "back") write("replace", path, { depth: 0, trail: [], inside: at.inside });
        // The back the server refused: the address left is written again after the one the browser went to.
        else if (how === "restore") push(path);
        else if (path !== location.pathname) write("replace", path, at);
      },
      // A link to a part of the page was followed: the browser wrote its address after the one it was at.
      within() {
        if (!kept(history.state) && location.pathname === shown) write("replace", shown, { ...at, inside: at.inside + 1 });
      },
      popped(state) {
        const next = kept(state) ?? { depth: 0, trail: [], inside: 0 };
        const before = at;
        at = next;
        if (ownBacks > 0) {
          ownBacks--;
          // The server is where the window is; an address the browser kept otherwise is put right.
          if (location.pathname !== shown) write("replace", shown, next);
          return null;
        }
        // Between the parts of one page, nothing is asked: the browser moves to the part itself.
        if (next.depth === before.depth && location.pathname === shown) return null;
        return { path: location.pathname, trail: next.trail, back: next.depth < before.depth };
      },
    };
  })();

  // The browser's back and forward ask the server for the screen they come to.
  addEventListener("popstate", (ev) => {
    address.within();
    const visit = address.popped(history.state);
    if (visit) call(() => w.visit(give(visit.path, visit.trail), visit.back ? 1 : 0));
  });

  addEventListener("hashchange", () => address.within());

  // What the window had set, kept in the browser's session for the page that loads next; a browser that keeps nothing
  // loses it, and the page starts as a new one does.
  function keepForReload(bytes) {
    try {
      let text = "";
      for (const byte of bytes) text += String.fromCharCode(byte);
      sessionStorage.setItem(KEPT_KEY, btoa(text));
    } catch {
      // Nothing is kept.
    }
  }

  function takeKept() {
    try {
      const held = sessionStorage.getItem(KEPT_KEY);
      sessionStorage.removeItem(KEPT_KEY);
      return held ? Uint8Array.from(atob(held), (c) => c.charCodeAt(0)) : new Uint8Array();
    } catch {
      return new Uint8Array();
    }
  }

  // Under `skelpy dev`, what the window checks on its page that the compiler cannot (roadmap 4.6): that each text can
  // be read against what is behind it, by the contrast WCAG AA asks, 4.5 to 1, or 3 to 1 for large text; and that an
  // element that has the focus from the keyboard shows it. What is found names the element and where it is, and never
  // what the page shows, which may be a person's. It is said to the server once, which writes it in its log.
  let audits = false;
  let auditTimer;
  const reported = new Set();
  const unfocused = new WeakMap();
  const FOCUSABLE = "a[href], button, input, select, textarea, summary, [tabindex]";

  function scheduleAudit() {
    clearTimeout(auditTimer);
    auditTimer = setTimeout(() => {
      for (const el of app.querySelectorAll(FOCUSABLE)) if (el !== document.activeElement) unfocused.set(el, look(el));
      report(contrastProblems());
    }, 400);
  }

  function report(lines) {
    const fresh = lines.filter((line) => !reported.has(line));
    if (!fresh.length) return;
    for (const line of fresh) {
      reported.add(line);
      console.warn(`skelpy, access: ${line}`);
    }
    call(() => w.audit(give(fresh)));
  }

  document.addEventListener("focusin", (event) => {
    if (!audits || !(event.target instanceof Element)) return;
    const target = event.target;
    requestAnimationFrame(() => {
      const problem = document.activeElement === target ? focusProblem(target) : null;
      if (problem) report([problem]);
    });
  });

  function contrastProblems() {
    const found = new Map();
    const walker = document.createTreeWalker(app, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const el = node.parentElement;
      if (!el || found.has(el) || !node.textContent?.trim()) continue;
      if (!isShown(el) || el.closest(":disabled, [aria-disabled='true']")) continue;
      const style = getComputedStyle(el);
      const back = background(el);
      // A picture or a gradient behind the text: what is behind each letter is not known here.
      if (!back) continue;
      const color = parse(style.color);
      const front = over([color[0], color[1], color[2], color[3] * opacity(el)], back);
      const ratio = contrast(front, back);
      const size = Number.parseFloat(style.fontSize);
      const large = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700);
      const need = large ? 3 : 4.5;
      if (ratio + 1e-9 < need) found.set(el, `${describe(el)}: its text has a contrast of ${ratio.toFixed(2)} to 1 with what is behind it, and WCAG AA asks ${need} to 1${large ? " of a large text" : ""}`);
    }
    return [...found.values()];
  }

  function focusProblem(el) {
    if (!el.matches(FOCUSABLE) || !el.matches(":focus-visible") || el.getAttribute("tabindex") === "-1") return null;
    const before = unfocused.get(el);
    if (before === undefined || before !== look(el)) return null;
    return `${describe(el)}: it looks the same when the keyboard gives it the focus, so a person who uses the keyboard does not see where they are`;
  }

  // What a focus may change of how an element looks.
  function look(el) {
    const s = getComputedStyle(el);
    return [s.outlineStyle, s.outlineWidth, s.outlineColor, s.boxShadow, s.borderColor, s.backgroundColor, s.color, s.textDecorationLine].join("|");
  }

  function isShown(el) {
    if (!el.getClientRects().length) return false;
    const style = getComputedStyle(el);
    return style.visibility !== "hidden" && style.display !== "none";
  }

  function opacity(el) {
    let total = 1;
    for (let at = el; at; at = at.parentElement) total *= Number.parseFloat(getComputedStyle(at).opacity) || 0;
    return total;
  }

  // What is behind an element: its background and those of what holds it, put over each other down to the page, which
  // is white where nothing says otherwise. Null when a picture or a gradient is in the way.
  function background(el) {
    const layers = [];
    for (let at = el; at; at = at.parentElement) {
      const style = getComputedStyle(at);
      if (style.backgroundImage && style.backgroundImage !== "none") return null;
      const color = parse(style.backgroundColor);
      if (color[3] > 0) layers.push(color);
      if (color[3] >= 1) break;
    }
    let below = [255, 255, 255, 1];
    for (const layer of layers.reverse()) below = over(layer, below);
    return below;
  }

  // A color as the browser says it, its red, green, and blue from 0 to 255 and its alpha: one written in another space,
  // as `oklch(...)`, is painted on a pixel and read there, as the browser shows it.
  const colors = new Map();
  let pixel;
  function parse(css) {
    const m = /^rgba?\(\s*([\d.]+)[ ,]+([\d.]+)[ ,]+([\d.]+)(?:\s*[,/]\s*([\d.]+))?\s*\)$/.exec(css);
    if (m) return [Number(m[1]), Number(m[2]), Number(m[3]), m[4] === undefined ? 1 : Number(m[4])];
    let color = colors.get(css);
    if (!color) {
      pixel ??= new OffscreenCanvas(1, 1).getContext("2d", { willReadFrequently: true });
      pixel.clearRect(0, 0, 1, 1);
      pixel.fillStyle = css;
      pixel.fillRect(0, 0, 1, 1);
      const [r, g, b, alpha] = pixel.getImageData(0, 0, 1, 1).data;
      color = [r, g, b, alpha / 255];
      colors.set(css, color);
    }
    return color;
  }

  // A color over another, as the browser blends them.
  function over(top, below) {
    const a = top[3];
    return [top[0] * a + below[0] * (1 - a), top[1] * a + below[1] * (1 - a), top[2] * a + below[2] * (1 - a), 1];
  }

  // The contrast of two colors, as WCAG works it out from their relative luminance.
  function contrast(a, b) {
    const [l1, l2] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return (l1 + 0.05) / (l2 + 0.05);
  }

  function luminance([r, g, b]) {
    const channel = (c) => {
      const s = c / 255;
      return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    };
    return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
  }

  // An element as a person finds it in the view: its tag, its first class, and the tags that hold it inside the screen.
  function describe(el) {
    const name = (one) => `${one.tagName.toLowerCase()}${one.classList[0] ? `.${one.classList[0]}` : ""}`;
    const path = [];
    for (let at = el.parentElement; at && at !== app && path.length < 3; at = at.parentElement) path.unshift(name(at));
    return `<${name(el)}>${path.length ? ` in ${path.join(" > ")}` : ""}`;
  }

  // The window, with a seed of its own for the ids of its calls, and what a page loaded again kept for it.
  const seed = [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");
  if (zoning) w.zones(give(new Uint8Array(await zoning)));
  call(() => w.start(give(seed, takeKept())));
  call(() => w.visible(document.hidden ? 0 : 1));

  // The socket, opened again when it closes: the wait doubles with each failure, from 200 ms (600 ms on a slow link) up
  // to 5 s, and a random part is added so that windows that lost the server together do not come back together.
  let socket;
  let failures = 0;
  function connected() {
    failures = 0;
    const at = address.hello();
    call(() => w.opened(give(at.path, at.trail, [...navigator.languages])));
  }
  function received(data) {
    const bytes = new Uint8Array(data);
    call(() => w.receive(giveRaw(bytes)));
  }
  function disconnected() {
    call(() => w.closed());
    const base = slow ? 600 : 200;
    const wait = Math.min(base * 2 ** Math.min(failures++, 10), 5000);
    setTimeout(() => attach(new WebSocket(socketAddress())), Math.round(wait + Math.random() * base));
  }
  function attach(ws) {
    socket = ws;
    ws.binaryType = "arraybuffer";
    ws.onopen = connected;
    ws.onmessage = (ev) => received(ev.data);
    ws.onclose = disconnected;
  }
  attach(first);
  for (const came of early.splice(0)) {
    if (came.open) connected();
    else if (came.close) disconnected();
    else received(came.data);
  }
  // Said while the socket is closed too: the window says it when it connects again.
  document.addEventListener("visibilitychange", () => call(() => w.visible(document.hidden ? 0 : 1)));
})();

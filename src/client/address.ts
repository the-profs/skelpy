// The window's address and the browser's history. The server says where the window is, with the address of its
// screen, and how it got there; the browser keeps each address with the ones before it, so a reload or a link
// opens the same screen, and the browser's back and forward ask the server for the screen they come to, which it
// checks as it checks a link. `back` in a screen goes back in the browser's history as well, so the two never part.

import { TRAIL_MAX } from "../wire/wire.ts";

// What the browser keeps with each address: how many addresses of this program are before it, and which.
export type Entry = { depth: number; trail: string[] };

// What a window asks of the server when the browser moves: the address, the ones before it, and whether it was back.
export type Visit = { path: string; trail: string[]; back: boolean };

type Browser = {
  location: { pathname: string; search: string; hash: string };
  history: {
    state: unknown;
    pushState(state: unknown, unused: string, url: string): void;
    replaceState(state: unknown, unused: string, url: string): void;
    back(): void;
  };
};


function entryOf(state: unknown): Entry {
  const held = state as { skelpy?: Entry } | null;
  const entry = held?.skelpy;
  if (entry && Number.isInteger(entry.depth) && Array.isArray(entry.trail) && entry.trail.every((item) => typeof item === "string")) return entry;
  return { depth: 0, trail: [] };
}

export class Address {
  // Backs the window made itself, after the server took it back: their moves of the browser are not visits.
  private ownBacks = 0;
  private shown: string;
  // How many addresses are before the one the browser is at, so a move through the history is known as back or not.
  private at: number;

  constructor(private readonly browser: Browser) {
    this.shown = browser.location.pathname;
    this.at = this.entry().depth;
    // A page opened fresh has nothing kept with its address yet.
    this.write("replace", this.shown, this.entry());
  }

  private entry(): Entry {
    return entryOf(this.browser.history.state);
  }

  private write(how: "push" | "replace", path: string, entry: Entry) {
    // The address keeps what follows it, as `?` and `#`, only while it is the same screen's.
    const { location } = this.browser;
    const url = path === location.pathname ? `${path}${location.search}${location.hash}` : path;
    this.at = entry.depth;
    const state = { ...(typeof this.browser.history.state === "object" ? this.browser.history.state : {}), skelpy: entry };
    if (how === "push") this.browser.history.pushState(state, "", url);
    else this.browser.history.replaceState(state, "", url);
  }

  // What a window says when it opens: the address it is at, and those before it.
  hello(): { path: string; trail: string[] } {
    return { path: this.browser.location.pathname, trail: this.entry().trail };
  }

  // A snapshot from the server: the address of the window's screen, and how it moved.
  arrived(path: string, how: string) {
    const { location } = this.browser;
    const entry = this.entry();
    this.shown = path;
    if (how === "push" && path !== location.pathname) {
      this.write("push", path, { depth: entry.depth + 1, trail: [...entry.trail, location.pathname].slice(-TRAIL_MAX) });
      return;
    }
    if (how === "back") {
      if (entry.depth > 0) {
        this.ownBacks++;
        this.browser.history.back();
      } else this.write("replace", path, { depth: 0, trail: [] });
      return;
    }
    if (how === "restore") {
      // The back the server refused: the address left is written again after the one the browser went to.
      this.write("push", path, { depth: entry.depth + 1, trail: [...entry.trail, location.pathname].slice(-TRAIL_MAX) });
      return;
    }
    if (path !== location.pathname) this.write("replace", path, entry);
  }

  // The browser moved through its history: what to ask the server, or null for a move the window made itself.
  popped(state: unknown): Visit | null {
    const entry = entryOf(state);
    const back = entry.depth < this.at;
    this.at = entry.depth;
    if (this.ownBacks > 0) {
      this.ownBacks--;
      // The server is where the window is; an address the browser kept otherwise is put right.
      if (this.browser.location.pathname !== this.shown) this.write("replace", this.shown, entry);
      return null;
    }
    return { path: this.browser.location.pathname, trail: entry.trail, back };
  }
}

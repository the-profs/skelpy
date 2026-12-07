// The address of a screen (roadmap 3.5): the path the browser shows and keeps, read back with the program's types,
// opened by a reload or a link if the screen allows it, and the browser's back and forward kept with `back`.
import { describe, expect, test } from "bun:test";
import { Address } from "../src/client/address.ts";
import { CompileError, CompileErrors } from "../src/errors/errors.ts";
import { placeOfPath, screenPath } from "../src/runtime/session/address.ts";
import { mapTree, resolveProgram } from "../src/package/package.ts";
import { load, World } from "../src/runtime/world.ts";
import { serveProgram } from "../src/serve/http.ts";
import { decode, encode } from "../src/value/codec.ts";
import { field, rec, show, vint, vtext, type Value } from "../src/value/value.ts";

const source = `enum Size { Small Large }

screen Home {
  text "home"
}

screen Chat(room: Text) {
  text "{room}"
}

screen Detail(id: Id, n: Int, price: Money[eur], open: Bool, size: Size) {
  text "{n}"
}

screen Mine(id: Id) {
  allow id == caller
  text "mine"
}

screen Box {
  local open = false
  if open { layer { text "box" } }
  text "box"
}
`;

const program = (files: Record<string, string>) => resolveProgram(files["app.sky"]!, mapTree(new Map(Object.entries(files))), "app.sky");

const id = (n: number): Value => {
  const b = new Uint8Array(16);
  b[15] = n;
  b[0] = 0xab;
  return { t: "id", b };
};

const mistakes = (text: string): string[] => {
  try {
    load(text);
    return [];
  } catch (err) {
    if (!(err instanceof CompileError)) throw err;
    return (err instanceof CompileErrors ? err.all : [err]).map((item) => item.reason);
  }
};

describe("a screen's address", () => {
  const prog = load(source);
  const screen = (name: string) => prog.screens.get(name)!;

  test("is the screen's name and each argument, written by its kind, and reads back the same", () => {
    expect(screenPath(prog, screen("Home"), [])).toBe("/");
    expect(screenPath(prog, screen("Chat"), [vtext("a b/c?d#é")])).toBe("/Chat/a%20b%2Fc%3Fd%23%C3%A9");
    const args: Value[] = [id(7), vint(-3), { t: "money", cents: 1250n, cur: "EUR" }, { t: "bool", v: true }, { t: "tag", name: "Large" }];
    const path = screenPath(prog, screen("Detail"), args);
    expect(path).toBe(`/Detail/ab${"00".repeat(14)}07/-3/1250/true/Large`);
    const back = placeOfPath(prog, path)!;
    expect(back.screen.name).toBe("Detail");
    expect(back.args.map(show)).toEqual(args.map(show));
    expect(placeOfPath(prog, "/Chat/a%20b%2Fc%3Fd%23%C3%A9")!.args).toEqual([vtext("a b/c?d#é")]);
    expect(placeOfPath(prog, "/Chat/")!.args).toEqual([vtext("")]);
    expect(placeOfPath(prog, "/")!.screen.name).toBe("Home");
    expect(placeOfPath(prog, "/Home")!.screen.name).toBe("Home");
  });

  test("that is not one of the program, or whose arguments are not of their kinds, opens nothing", () => {
    const good = `/Detail/${"ab".repeat(16)}/1/2/true/Small`;
    expect(placeOfPath(prog, good)).not.toBeNull();
    // An Id reads as `skelpy call` reads it, in either case.
    expect(placeOfPath(prog, `/Detail/${"AB".repeat(16)}/1/2/true/Small`)!.args[0]).toEqual(placeOfPath(prog, good)!.args[0]!);
    for (const bad of [
      "/Nowhere",
      "/Chat",
      "/Chat/a/b",
      `/Detail/${"ab".repeat(15)}/1/2/true/Small`,
      `/Detail/${"ab".repeat(16)}/1.5/2/true/Small`,
      `/Detail/${"ab".repeat(16)}/9223372036854775808/2/true/Small`,
      `/Detail/${"ab".repeat(16)}/1/2/yes/Small`,
      `/Detail/${"ab".repeat(16)}/1/2/true/Medium`,
      "/Chat/%E0%A4%A",
      "Chat/x",
      `/Chat/${"x".repeat(3000)}`,
    ]) expect(placeOfPath(prog, bad)).toBeNull();
  });

  test("of a screen of a module has the module's path before it", () => {
    const prog = program({
      "app.sky": `import orders\n\nscreen Home {\n  button "open" -> go orders.Detail(3)\n}\n`,
      "orders.sky": `export screen Detail(n: Int) {\n  text "{n}"\n}\n`,
    });
    const detail = prog.screens.get("orders.Detail")!;
    expect(screenPath(prog, detail, [vint(3)])).toBe("/orders/Detail/3");
    expect(placeOfPath(prog, "/orders/Detail/3")!.screen.name).toBe("orders.Detail");
  });

  test("holds only what an address can, nothing that is a person's, and no path of the server", () => {
    expect(mistakes(`record R {\n  id: Id\n}\nscreen Page(r: R) { text "x" }\n`)).toEqual(["screen Page takes r: R, and a screen's address holds only an Id, an Int, a Text, a Bool, a Money, or a tag"]);
    expect(mistakes(`screen Page(xs: List[Int]) { text "x" }\n`)[0]).toContain("takes xs: List[Int], and");
    expect(mistakes(`screen Page(o: Option[Id]) { text "x" }\n`)[0]).toContain("takes o: Option[Id], and");
    expect(mistakes(`screen Page(who: Id, personal name of who: Text) { text "x" }\n`)).toEqual(["screen Page takes name as personal, and a screen's address is kept in the browser's history"]);
    const reserved = (() => {
      try {
        program({ "app.sky": `import account\n\nscreen Home {\n  button "me" -> go account.Me()\n}\n`, "account.sky": `export screen Me {\n  text "me"\n}\n` });
        return [];
      } catch (err) {
        return (err instanceof CompileErrors ? err.all : [err as CompileError]).map((item) => item.reason);
      }
    })();
    expect(reserved).toEqual(["the address of screen account.Me starts with /account, which is the server's own"]);
  });
});

describe("a window that opens an address", () => {
  test("opens the screen if it allows the caller, and stays where it is if not", () => {
    const world = new World(load(source));
    const anna = world.bind("A", "anna-token");
    expect(world.visit("A", `/Mine/${"00".repeat(16)}`, [])).toBe(false);
    expect(world.screenName("A")).toBe("Home");
    const mine = screenPath(world.prog, world.prog.screens.get("Mine")!, [anna]);
    expect(world.visit("A", mine, [])).toBe(true);
    expect(world.screenName("A")).toBe("Mine");
    expect(world.pathOf("A")).toBe(mine);
    expect(show(field(world.snapshot("A", true), "path")!)).toBe(mine);
    expect(world.visit("A", "/Nowhere", [])).toBe(false);
    expect(world.pathOf("A")).toBe(mine);
  });

  test("keeps the addresses before it, so back goes to them, checked again", () => {
    const world = new World(load(source));
    world.session("A");
    expect(world.visit("A", "/Chat/b", ["/", "/Chat/a", "/Nowhere"])).toBe(true);
    expect(world.back("A")).toBe(true);
    expect(world.pathOf("A")).toBe("/Chat/a");
    expect(world.back("A")).toBe(true);
    expect(world.pathOf("A")).toBe("/");
    expect(world.back("A")).toBe(false);
  });

  test("go to the same screen with other arguments is another place, which back comes back to", () => {
    const world = new World(load(source));
    world.session("A");
    expect(world.go("A", "Chat", [vtext("a")])).toBe(true);
    expect(world.go("A", "Chat", [vtext("b")])).toBe(true);
    expect(world.go("A", "Chat", [vtext("b")])).toBe(true);
    expect(world.back("A")).toBe(true);
    expect(world.pathOf("A")).toBe("/Chat/a");
  });

  test("by the browser's back closes a layer that is open first, and stays", () => {
    const world = new World(load(source));
    world.session("A");
    world.go("A", "Box", []);
    world.setLocal("A", "open", { t: "bool", v: true });
    expect(world.visit("A", "/", [], true)).toBe(false);
    expect(world.screenName("A")).toBe("Box");
    expect(world.sessions.get("A")!.locals.get("open")).toEqual({ t: "bool", v: false });
  });
});

// A browser's location and history, as a window's page has them.
function fakeBrowser(path: string) {
  const entries: { path: string; state: unknown }[] = [{ path, state: null }];
  let at = 0;
  const popped: (() => void)[] = [];
  const browser = {
    location: { pathname: path, search: "", hash: "" },
    history: {
      get state() {
        return entries[at]!.state;
      },
      pushState(state: unknown, _: string, url: string) {
        entries.splice(at + 1);
        entries.push({ path: url, state });
        at++;
        browser.location.pathname = url;
      },
      replaceState(state: unknown, _: string, url: string) {
        entries[at] = { path: url, state };
        browser.location.pathname = url;
      },
      back() {
        if (at === 0) return;
        at--;
        browser.location.pathname = entries[at]!.path;
        popped.push(() => {});
      },
    },
  };
  // The browser's own back and forward, as a person presses them.
  const go = (step: number) => {
    at += step;
    browser.location.pathname = entries[at]!.path;
    return entries[at]!.state;
  };
  return { browser, entries: () => entries.map((entry) => entry.path), at: () => at, go, popped };
}

describe("the browser's history", () => {
  test("a move to another screen is a new entry, and the browser's back asks the server for the one before", () => {
    const fake = fakeBrowser("/");
    const address = new Address(fake.browser);
    expect(address.hello()).toEqual({ path: "/", trail: [] });
    address.arrived("/", "replace");
    address.arrived("/Chat/a", "push");
    address.arrived("/Chat/b", "push");
    expect(fake.entries()).toEqual(["/", "/Chat/a", "/Chat/b"]);
    // A reload keeps the entries and what each holds.
    expect(new Address(fake.browser).hello()).toEqual({ path: "/Chat/b", trail: ["/", "/Chat/a"] });
    expect(address.popped(fake.go(-1))).toEqual({ path: "/Chat/a", trail: ["/"], back: true });
    expect(address.popped(fake.go(1))).toEqual({ path: "/Chat/b", trail: ["/", "/Chat/a"], back: false });
  });

  test("back in a screen goes back in the browser too, and that move is not asked of the server again", () => {
    const fake = fakeBrowser("/");
    const address = new Address(fake.browser);
    address.arrived("/Chat/a", "push");
    address.arrived("/", "back");
    expect(fake.at()).toBe(0);
    expect(address.popped(fake.browser.history.state)).toBeNull();
    // A window opened on a screen, with nothing before it, has its address written over.
    const alone = fakeBrowser("/Chat/a");
    const other = new Address(alone.browser);
    other.arrived("/", "back");
    expect(alone.entries()).toEqual(["/"]);
  });

  test("a back the server refused writes the address left again after the one the browser went to", () => {
    const fake = fakeBrowser("/");
    const address = new Address(fake.browser);
    address.arrived("/Mine/x", "push");
    expect(address.popped(fake.go(-1))).toEqual({ path: "/", trail: [], back: true });
    address.arrived("/Mine/x", "restore");
    expect(fake.entries()).toEqual(["/", "/Mine/x"]);
    expect(fake.at()).toBe(1);
    // A link to a screen the caller may not open is written over with where the window is.
    const link = fakeBrowser("/Mine/y");
    new Address(link.browser).arrived("/", "replace");
    expect(link.entries()).toEqual(["/"]);
  });
});

describe("a server", () => {
  test("opens the address a window says hello with, and answers a visit the screen refuses with restore", async () => {
    const server = serveProgram(source, { port: 0, hostname: "127.0.0.1" });
    const got: Value[] = [];
    try {
      const ws = await new Promise<WebSocket>((resolve) => {
        const socket = new WebSocket(`ws://127.0.0.1:${server.port}/live`, { headers: { origin: `http://127.0.0.1:${server.port}`, cookie: "skelpy=anna-token" } } as never);
        socket.binaryType = "arraybuffer";
        socket.onmessage = (ev) => got.push(decode(new Uint8Array(ev.data as ArrayBuffer)));
        socket.onopen = () => resolve(socket);
      });
      const next = async () => {
        for (let i = 0; i < 80 && !got.length; i++) await Bun.sleep(25);
        return got.shift()!;
      };
      const say = (fields: Record<string, Value>) => ws.send(encode(rec(fields)));
      const list = (items: string[]): Value => ({ t: "list", xs: items.map(vtext) });
      say({ k: vtext("hello"), seq: vint(0), base: { t: "bool", v: false }, path: vtext("/Chat/b"), trail: list(["/", "/Chat/a"]) });
      let snap = await next();
      expect([show(field(snap, "screen")!), show(field(snap, "path")!), show(field(snap, "nav")!)]).toEqual(["Chat", "/Chat/b", "replace"]);
      say({ k: vtext("back") });
      snap = await next();
      expect([show(field(snap, "path")!), show(field(snap, "nav")!)]).toEqual(["/Chat/a", "back"]);
      say({ k: vtext("go"), name: vtext("Chat"), args: list(["c"]) });
      snap = await next();
      expect([show(field(snap, "path")!), show(field(snap, "nav")!)]).toEqual(["/Chat/c", "push"]);
      say({ k: vtext("visit"), path: vtext(`/Mine/${"00".repeat(16)}`), trail: list(["/"]), back: { t: "bool", v: true } });
      snap = await next();
      expect([show(field(snap, "path")!), show(field(snap, "nav")!)]).toEqual(["/Chat/c", "restore"]);
      ws.close();
    } finally {
      server.stop(true);
    }
  });

  test("gives the page at a screen's address", async () => {
    const server = serveProgram(source, { port: 0, hostname: "127.0.0.1" });
    try {
      const res = await fetch(`http://127.0.0.1:${server.port}/Chat/a%20b`);
      expect(res.status).toBe(200);
      expect(res.headers.get("content-type")).toBe("text/html");
    } finally {
      server.stop(true);
    }
  });
});

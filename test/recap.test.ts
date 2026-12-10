// What the second audit found in the work after it, each as it was reproduced.
import { describe, expect, test } from "bun:test";
import { folders, serveMoved } from "./helpers.ts";
import { mistakesOf } from "./helpers.ts";
import { existsSync, statSync, writeFileSync } from "fs";
import { join } from "path";
import { attachLog } from "../src/log/disk.ts";
import { instantOf, nextAt } from "../src/runtime/calendar.ts";
import { World } from "../src/runtime/world.ts";
import { elements, load } from "./helpers.ts";
import { simulate } from "../src/runtime/simulate.ts";

import { decode, encode } from "../src/value/codec.ts";
import { field, rec, show, vint, vtext, type Value } from "../src/value/value.ts";

const folder = folders("recap");

describe("a window is told only what is its own", () => {
  test("a tell goes to the window of the person who called, and not to the next window that says hello", async () => {
    const dir = folder();
    const file = join(dir, "app.sky");
    writeFileSync(file, `effect dump() {\n  allow anyone\n  tell download "mine.txt"("anna's diary")\n}\nscreen Page { text "x" }\n`);
    const server = serveMoved(`effect dump() {\n  allow anyone\n  tell download "mine.txt"("anna's diary")\n}\n`, { file, port: 0, hostname: "127.0.0.1" });
    const got: Record<string, string[]> = { anna: [], bob: [] };
    const open = (who: string) =>
      new Promise<WebSocket>((resolve) => {
        const ws = new WebSocket(`ws://127.0.0.1:${server.port}/live`, { headers: { origin: `http://127.0.0.1:${server.port}`, cookie: `skelpy=${who}-token` } } as never);
        ws.binaryType = "arraybuffer";
        ws.onmessage = (ev) => {
          const message = decode(new Uint8Array(ev.data as ArrayBuffer));
          if (show(field(message, "k")!) === "tell") got[who]!.push(show(message));
        };
        ws.onopen = () => resolve(ws);
      });
    try {
      const hello = encode(rec({ k: vtext("hello"), seq: vint(0n), base: { t: "bool", v: false } }));
      const anna = await open("anna");
      anna.send(hello);
      const bob = await open("bob");
      await Bun.sleep(150);
      anna.send(encode(rec({ k: vtext("call"), name: vtext("dump"), args: { t: "list", xs: [] }, id: vtext("c1"), field: vtext(""), gen: vint(0n) })));
      bob.send(hello);
      for (let i = 0; i < 40 && got.anna!.length === 0; i++) await Bun.sleep(25);
      expect(got.anna!.join()).toContain("anna's diary");
      expect(got.bob).toEqual([]);
      anna.close();
      bob.close();
    } finally {
      server.stop(true);
    }
  });

  test("what one window sets, and its own rows, do not reach another window", () => {
    const world = new World(load(`record Note {\n  id: Id\n  owner: Id\n  body: Text\n}\nshared notes: List[Note] = []\nview Mine(Note) {\n  allow anyone\n  id\n  body\n}\nflow mine(notes) as Mine limit 10 where owner == caller\neffect add(body: Text) {\n  allow anyone\n  let id = Id.new()\n  notes[id] <- Note { id: id, owner: caller, body: body }\n}\nscreen Page {\n  local draft = ""\n  for n in mine {\n    text "{n.body}"\n  }\n  text "{draft}"\n}\n`));
    world.session("A");
    world.session("B");
    world.snapshot("A", true);
    world.snapshot("B", true);
    world.call("add", "A", [vtext("secret of A")]);
    world.snapshot("A", false);
    world.snapshot("B", false);
    // A types; the server tells A, and a patch for B that follows, with no commit between, holds nothing of A's.
    world.setLocal("A", "draft", vtext("typed by A"));
    expect(show(world.snapshot("A", false))).toContain("typed by A");
    const told = show(world.snapshot("B", false));
    expect(told).not.toContain("secret of A");
    expect(told).not.toContain("typed by A");
  });

  test("a value a window sets between a commit and the patches loses nothing of the commit", () => {
    const world = new World(load(`shared a = 0\nshared b = 0\neffect bump() {\n  allow anyone\n  a <- a + 1\n}\neffect later() {\n  allow anyone\n  after 1.ms set_a()\n  after 1.ms set_b()\n}\neffect set_a() {\n  allow caller == clock\n  a <- 10\n}\neffect set_b() {\n  allow caller == clock\n  b <- 20\n}\nscreen Page {\n  local draft = ""\n  text "{a} {b} {draft}"\n}\n`));
    world.session("A");
    world.session("B");
    world.snapshot("A", true);
    world.snapshot("B", true);
    world.call("bump", "A");
    world.setLocal("B", "draft", vtext("x"));
    expect(show(field(world.snapshot("A", false), "changed")!)).toContain("a: 1");
    // Two jobs the clock runs in one pass are one change: a patch after both carries what each wrote.
    world.call("later", "A");
    world.snapshot("A", false);
    world.advance(1);
    const told = show(field(world.snapshot("B", false), "changed")!);
    expect(told).toContain("a: 10");
    expect(told).toContain("b: 20");
  });

  test("a layer that back closed in one window is not closed in another", () => {
    const world = new World(load(`screen Page {\n  local open = false\n  local name = ""\n  if open { layer { text "box" } }\n  text "{name}"\n}\n`));
    world.session("A");
    world.session("B");
    world.setLocal("A", "open", { t: "bool", v: true });
    world.setLocal("B", "open", { t: "bool", v: true });
    expect(world.back("A")).toBe(true);
    world.snapshot("A", true);
    world.setLocal("B", "name", { t: "text", s: "x" });
    // B is told what it set itself, and not that A's layer closed.
    const changed = field(world.snapshot("B", false), "changed");
    expect(show(field(changed!, "open") ?? { t: "bool", v: true })).toBe("true");
  });
});

describe("a stopped server and a refused log let go of the log", () => {
  test("nothing a server scheduled writes after it stopped", async () => {
    const dir = folder();
    const file = join(dir, "app.sky");
    const source = `shared n = 0\nevery 1.s { tick() }\neffect tick() {\n  allow caller == clock\n  n <- n + 1\n}\nscreen Page { text "{n}" }\n`;
    writeFileSync(file, source);
    const server = serveMoved(source, { file, port: 0, hostname: "127.0.0.1" });
    await Bun.sleep(1200);
    server.stop(true);
    const size = existsSync(`${file}.log`) ? statSync(`${file}.log`).size : 0;
    await Bun.sleep(1500);
    expect(existsSync(`${file}.log`) ? statSync(`${file}.log`).size : 0).toBe(size);
  });

  test("a log the program cannot read is not left locked", () => {
    const dir = folder();
    const path = join(dir, "app.sky.log");
    const first = `record Foo {\n  id: Id\n  a: Int\n}\nshared foos: List[Foo] = []\neffect add() {\n  allow anyone\n  let id = Id.new()\n  foos[id] <- Foo { id: id, a: 1 }\n}\nscreen P { text "x" }\n`;
    const world = new World(load(first));
    attachLog(world, path);
    world.call("add", "s", []);
    world.flush?.();
    world.closeLog?.();
    const changed = first.replace("a: Int", "a: Text").replace("a: 1", `a: "1"`);
    expect(() => attachLog(new World(load(changed)), path)).toThrow();
    expect(existsSync(`${path}.lock`)).toBe(false);
    const again = new World(load(first));
    expect(() => attachLog(again, path)).not.toThrow();
    again.closeLog?.();
  });
});

describe("a window that wakes is there again", () => {
  test("the others are told its presence when it resumes", () => {
    const world = new World(load(`shared n = 0\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\nscreen Page {\n  presence typing = false\n  text "{presence.count} here, {n}"\n}\n`));
    world.session("A");
    world.session("B");
    world.suspend("B");
    world.resume("B");
    world.presenceMoved("B", "Page");
    const count = field(field(field(world.snapshot("A", false), "changed") as Value, "presence") as Value, "count");
    expect(count).toEqual(vint(2));
  });
});

describe("what the compiler lets through", () => {
  const notes = `record Note {\n  id: Id\n  personal body of id: Text\n}\nshared notes: List[Note] = []\n`;

  test("a personal value is not given to a window by = or by tell", () => {
    expect(() => load(`${notes}effect peek(other: Id) {\n  allow anyone\n  if notes[other] is some(n) { shown = n.body }\n}\nscreen Page {\n  local shown = ""\n  text "{shown}"\n}\n`)).toThrow(/a personal value cannot be given to a window by =/);
    expect(() => load(`${notes}effect peek(other: Id) {\n  allow anyone\n  if notes[other] is some(n) { tell download "n.txt"(n.body) }\n}\nscreen Page { text "x" }\n`)).toThrow(/personal/);
  });

  test("a screen's condition binds through and, on the window as in the checker", async () => {
    const { evalHoleBound } = await import("../src/eval/eval.ts");
    const { parse } = await import("../src/syntax/parser.ts");
    const screen = parse(`screen Page {\n  if rows[0] is some(n) and n >= 3 { text "{n}" }\n}\n`)[0] as { ui: { cond: unknown }[] };
    const cond = screen.ui[0]!.cond as Parameters<typeof evalHoleBound>[0];
    const held = evalHoleBound(cond, new Map([["rows", { t: "list", xs: [vint(4)] } as Value]]), new Map());
    expect(held.value).toEqual({ t: "bool", v: true });
    expect(held.binds).toEqual([["n", vint(4)]]);
  });

  test("the words of a form give way to a statement and a node of their own", () => {
    expect(() => load(`shared key = 0\neffect later() {\n  allow caller == clock\n}\neffect go_on() {\n  allow anyone\n  after 5.min later()\n  key <- 2\n}\ncomponent hint(t: Text) { text "{t}" }\nscreen Page {\n  local name = ""\n  input name\n  hint("x")\n}\n`)).not.toThrow();
    expect(() => load(`pure count(xs: List[Int]) -> Bool { true }\nscreen Page { text "x" }\n`)).toThrow(/count is a form of the language/);
    expect(() => load(`shared count = 0\nscreen Page { text "{count}" }\n`)).not.toThrow();
    expect(() => load(`effect e(pending: Int) {\n  allow anyone\n}\nscreen Page { text "x" }\n`)).toThrow();
  });

  test("a type nested past the limit is a mistake, not a crash", () => {
    const deep = `${"List[".repeat(5000)}Int${"]".repeat(5000)}`;
    expect(() => load(`shared xs: ${deep} = []\nscreen Page { text "x" }\n`)).toThrow(/nested deeper than 200/);
  });
});

describe("the tools act where they are told", () => {
  const CLI = join(import.meta.dir, "../src/serve/cli.ts");
  const run = (args: string[], cwd: string) => {
    const proc = Bun.spawnSync([process.execPath, CLI, ...args], { cwd, stdout: "pipe", stderr: "pipe" });
    return { code: proc.exitCode, out: new TextDecoder().decode(proc.stdout), err: new TextDecoder().decode(proc.stderr) };
  };
  const pkg = (parent: string, name: string) => {
    const dir = join(parent, name);
    require("fs").mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "sky.json"), JSON.stringify({ name, version: "1.0.0" }));
    writeFileSync(join(dir, "lib.sky"), "export pure one() -> Int { 1 }\n");
    return dir;
  };

  test("a lock of 0.2.0 takes the same version again, and add reads a relative folder from where it runs", async () => {
    const { addPackage } = await import("../src/package/package.ts");
    const { createHash } = await import("crypto");
    const root = folder();
    const app = join(root, "app");
    require("fs").mkdirSync(join(app, "src"), { recursive: true });
    writeFileSync(join(app, "sky.json"), JSON.stringify({ name: "app", version: "0.1.0", require: {} }));
    const shop = pkg(root, "shop");
    addPackage(app, shop);
    const old = createHash("sha256").update("lib.sky\0").update("export pure one() -> Int { 1 }\n").update("\0").digest("hex");
    writeFileSync(join(app, "sky.lock.json"), JSON.stringify({ packages: { shop: { version: "1.0.0", hash: old, path: "." } } }));
    expect(run(["add", "../../shop"], join(app, "src")).code).toBe(0);
  });

  test("add refuses the folder of a package", () => {
    const root = folder();
    const shop = pkg(root, "shop");
    pkg(root, "other");
    const added = run(["add", "../other"], shop);
    expect(added.code).toBe(1);
    expect(added.err).toContain("is a package");
  });

  test("copy counts events, and help after -- is an argument", () => {
    const dir = folder();
    const sky = join(dir, "app.sky");
    writeFileSync(sky, `shared n = 0\neffect add(k: Int) {\n  allow caller == operator\n  n <- n + k\n}\n`);
    run(["call", "add", sky, "1"], dir);
    run(["call", "add", sky, "2"], dir);
    expect(run(["copy", sky, join(dir, "copy.log")], dir).out).toContain(", 2 events,");
    const help = run(["call", "add", sky, "--", "-h"], dir);
    expect(help.out).not.toContain("usage:");
  });

  test("copy does not replace a log that a server is writing", async () => {
    const dir = folder();
    const a = join(dir, "a.sky");
    const source = `shared n = 0\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\nscreen Page { text "{n}" }\n`;
    writeFileSync(a, source);
    writeFileSync(join(dir, "b.sky"), source);
    const { copyLog } = await import("../src/log/disk.ts");
    const bWorld = new World(load(source));
    attachLog(bWorld, join(dir, "b.sky.log"));
    bWorld.call("bump", "anna", []);
    bWorld.flush?.();
    bWorld.closeLog?.();
    const server = serveMoved(source, { file: a, port: 0, hostname: "127.0.0.1" });
    try {
      expect(() => copyLog(join(dir, "b.sky.log"), `${a}.log`)).toThrow(/is the log that process/);
    } finally {
      server.stop(true);
    }
  });
});

describe("a log written whole keeps its salt only once it is written", () => {
  test("a rewrite that fails leaves the appends that follow readable", () => {
    const dir = folder();
    const path = join(dir, "app.sky.log");
    const source = `record Note {\n  id: Id\n  personal body of id: Text\n}\nshared notes: List[Note] = []\nshared n = 0\neffect keep(t: Text) {\n  allow anyone\n  notes[caller] <- Note { id: caller, body: t }\n}\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\neffect forget_me() {\n  allow anyone\n  forget caller\n}\nscreen Page { text "{n}" }\n`;
    const world = new World(load(source));
    attachLog(world, path);
    world.call("keep", "anna", [vtext("secret")]);
    world.call("bump", "bob", []);
    const store = world.store!;
    world.store = () => {
      throw new Error("disk full");
    };
    // The rewrite that forget makes fails; what the call answers is not what this test is about.
    try {
      world.call("forget_me", "anna", []);
    } catch {}
    world.store = store;
    world.call("bump", "bob", []);
    world.call("bump", "bob", []);
    world.flush?.();
    world.closeLog?.();
    const again = new World(load(source));
    attachLog(again, path);
    expect(again.logCut).toBeNull();
    expect(again.read("n")).toEqual(world.read("n"));
    again.closeLog?.();
  });
});

describe("the last three small problems", () => {
  test("a mistake in a hole with escaped quotes is at its column, and a form's block may end an effect", () => {
    let error: Error | undefined;
    try {
      load(`pure p() -> Text { "{\\"a\\" + zz}" }`);
    } catch (err) {
      error = err as Error;
    }
    expect(error?.message).toBe("1:30: unknown name zz");
    expect(() => load(`pure p(name: Text) -> Text { "{name + \\"!\\"}" }\n`)).not.toThrow();
    expect(() => load(`record R {\n  id: Id\n  n: Int\n}\nshared rs: List[R] = []\neffect many() -> Int locks rs {\n  allow anyone\n  count(rs) { r in r.n > 0 }\n}\n`)).not.toThrow();
  });
});

describe("holes in every text that is a value", () => {
  test("a refusal and a let show values, checked as a screen's text is", () => {
    const world = new World(load(`shared left = 2\neffect take(n: Int) {\n  allow anyone\n  if n > left { reject "only {left} left, and {n} were asked for" }\n  let said = "took {n} of {left}"\n  left <- left - n\n}\nscreen Page { text "{left}" }\n`));
    expect(world.call("take", "anna", [vint(5)])).toMatchObject({ ok: false, reject: "only 2 left, and 5 were asked for" });
    expect(() => load(`shared rows: List[Int] = []\neffect e() locks rows {\n  allow anyone\n  reject "rows {rows}"\n}\nscreen Page { text "x" }\n`)).toThrow(/a text shows a value/);
    // What a refusal reads is read by the effect: the whole collection, which it locks. It was not seen, and the
    // effect read the collection without holding it.
    expect(() => load(`shared rows: List[Int] = []\neffect e() {\n  allow anyone\n  reject "rows {count(rows) { r in r > 0 }}"\n}\nscreen Page { text "x" }\n`)).toThrow(/effect e must lock rows/);
    expect(() => load(`record N {\n  id: Id\n  personal body of id: Text\n}\nshared ns: List[N] = []\neffect e(o: Id) {\n  allow anyone\n  if ns[o] is some(x) { reject "it says {x.body}" }\n}\nscreen Page { text "x" }\n`)).toThrow(/a refusal cannot show a personal value|personal condition/);
  });
});

describe("every at a time of day", () => {
  const source = `shared runs = 0\nevery 1.day at "03:00" in "Europe/Rome" { nightly() }\neffect nightly() {\n  allow caller == clock\n  runs <- runs + 1\n}\nscreen Page { text "{runs}" }\n`;
  const utc = (iso: string) => BigInt(Date.parse(iso));

  test("it runs at that time in that zone, in winter and in summer, and a missed one runs once", () => {
    const w = new World(load(source));
    let now = utc("2026-12-05T20:00:00Z");
    w.startClock(() => now);
    now = utc("2026-12-06T01:59:00Z");
    w.tick(now);
    expect(w.read("runs")).toEqual(vint(0));
    now = utc("2026-12-06T02:00:00Z");
    w.tick(now);
    expect(w.read("runs")).toEqual(vint(1));
    now = utc("2026-12-08T03:00:00Z");
    w.tick(now);
    expect(w.read("runs")).toEqual(vint(2));
    // In summer 03:00 in Rome is 01:00 UTC.
    const s = new World(load(source));
    let then = utc("2026-07-01T12:00:00Z");
    s.startClock(() => then);
    then = utc("2026-07-02T01:00:00Z");
    s.tick(then);
    expect(s.read("runs")).toEqual(vint(1));
  });

  test("one that came while the server was down runs once when it starts", () => {
    const w = new World(load(source));
    let now = utc("2026-12-05T20:00:00Z");
    w.startClock(() => now);
    now = utc("2026-12-06T02:00:00Z");
    w.tick(now);
    const again = new World(load(source));
    // The log as it is kept on disk, read with the keys that seal its people's values.
    again.keys = w.keys;
    again.loadLog(w.exportLog());
    const later = utc("2026-12-09T10:00:00Z");
    again.startClock(() => later);
    again.tick(later);
    expect(again.read("runs")).toEqual(vint(2));
  });

  test("a time of day is for every 1.day, in a zone this system knows", () => {
    expect(() => load(source.replace("1.day", "2.day"))).toThrow(/a time of day is for every 1.day/);
    expect(() => load(source.replace("Europe/Rome", "Europe/Nowhere"))).toThrow(/not a time zone/);
    expect(() => load(source.replace('"03:00"', '"3 am"'))).toThrow(/not a time of day/);
    expect(() => load(source.replace(' in "Europe/Rome"', ""))).not.toThrow();
  });
});

describe("a log damaged at its start", () => {
  test("is refused at once, and is not opened as if it were empty", () => {
    const dir = folder();
    const path = join(dir, "app.sky.log");
    const source = `shared n = 0\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\nscreen Page { text "{n}" }\n`;
    const world = new World(load(source));
    attachLog(world, path, { store: "file" });
    for (let i = 0; i < 300; i++) world.call("bump", "anna", []);
    world.flush?.();
    world.closeLog?.();
    const bytes = require("fs").readFileSync(path) as Buffer;
    bytes[20] ^= 0xff;
    require("fs").writeFileSync(path, bytes);
    const started = performance.now();
    expect(() => attachLog(new World(load(source)), path)).toThrow(/the start of the log is unreadable/);
    expect(performance.now() - started).toBeLessThan(2000);
    expect((require("fs").readFileSync(path) as Buffer).equals(bytes)).toBe(true);
  });
});

describe("a log that opens faster reads the same", () => {
  test("a text of any length and any letters comes back as it was written", () => {
    const texts = ["", "a", "città", "x".repeat(64), "y".repeat(65), "é".repeat(40), "plain then ü", "\u0000\u007f", "日本語", "😀".repeat(20)];
    for (const s of texts) expect(decode(encode(vtext(s)))).toEqual(vtext(s));
  });

  test("the places of personal values, down to the row, are the same after the log is read again", () => {
    const source = `
      record Order {
        id: Id
        owner: Id
        personal note of owner: Text
      }
      shared orders: List[Order] = []
      effect place(personal note of caller: Text) {
        allow anyone
        let id = Id.new()
        orders[id] <- Order { id: id, owner: caller, note: note }
      }
      screen Page { text "orders" }
    `;
    const world = new World(load(source));
    for (const who of ["anna", "bruno", "anna"]) world.call("place", who, [vtext(`for ${who}`)]);
    const again = new World(load(source));
    again.keys = world.keys;
    again.loadLog(world.exportLog());
    for (const who of ["anna", "bruno"]) {
      const before = world.domains(world.session(who)).sort();
      expect(before.some((domain) => domain.startsWith("name:orders:"))).toBe(true);
      expect(again.domains(world.session(who)).sort()).toEqual(before);
    }
  });
});

describe("what the third review found", () => {
  const utc = (iso: string) => BigInt(Date.parse(iso));

  test("a pure that reads a personal field gives a personal value, to a refusal and to a plain field", () => {
    const base = `record Note {\n  id: Id\n  label: Text\n  personal body of id: Text\n}\nshared notes: List[Note] = []\npure reveal_it(n: Note) -> Text { n.body }\npure title(n: Note) -> Text { n.label }\n`;
    const peek = (line: string) => `${base}effect peek(other: Id) {\n  allow anyone\n  if notes[other] is some(n) { ${line} }\n}\nscreen Page { text "x" }\n`;
    expect(() => load(peek(`reject "seen: {reveal_it(n)}"`))).toThrow(/a refusal cannot show a personal value/);
    expect(() => load(peek(`notes[other].label <- reveal_it(n)`))).toThrow(/a personal value needs a personal field/);
    expect(() => load(peek(`reject "seen: {title(n)}"`))).not.toThrow();
  });

  const daily = (body: string) => `shared runs = 0\nshared tries = 0\nevery 1.day at "03:00" in "Europe/Rome" { nightly() }\neffect nightly() {\n  allow caller == clock\n  ${body}\n}\neffect poke() {\n  allow anyone\n  tries <- tries + 1\n}\nscreen Page { text "{runs}" }\n`;

  test("a daily run that was refused is in the log, and a restart that day does not run it again", () => {
    const source = daily(`tries <- tries\n  if runs >= 1 { reject "done already" }\n  runs <- runs + 1`);
    const w = new World(load(source));
    let now = utc("2026-12-05T20:00:00Z");
    w.startClock(() => now);
    now = utc("2026-12-06T02:00:00Z");
    w.tick(now);
    now = utc("2026-12-07T02:01:00Z");
    w.tick(now);
    const seq = w.seq;
    expect(seq).toBe(2n);
    const again = new World(load(source));
    // The log as it is kept on disk, read with the keys that seal its people's values.
    again.keys = w.keys;
    again.loadLog(w.exportLog());
    const later = utc("2026-12-07T08:01:00Z");
    again.startClock(() => later);
    again.tick(later);
    expect(again.seq).toBe(seq);
    expect(again.nextDue()).toBe(utc("2026-12-08T02:00:00Z"));
  });

  test("a clock moved by a test runs each day, and a clock that jumped runs once", () => {
    const source = daily("runs <- runs + 1");
    const moved = new World(load(source));
    moved.advance(3 * 86_400_000);
    expect(moved.read("runs")).toEqual(vint(3));
    const jumped = new World(load(source));
    let now = utc("2026-12-05T20:00:00Z");
    jumped.startClock(() => now);
    now = utc("2026-12-09T10:00:00Z");
    jumped.tick(now);
    expect(jumped.read("runs")).toEqual(vint(1));
  });

  test("a time the clocks skip runs when the skip ends", () => {
    const at = (iso: string, zone: string) => new Date(instantOf(Date.parse(iso), zone)).toISOString();
    expect(at("2026-03-29T02:30:00Z", "Europe/Rome")).toBe("2026-03-29T01:00:00.000Z");
    expect(at("2026-10-04T02:15:00Z", "Australia/Lord_Howe")).toBe("2026-10-03T15:30:00.000Z");
    expect(at("2026-10-25T02:30:00Z", "Europe/Rome")).toBe("2026-10-25T00:30:00.000Z");
    const year50 = new Date(Date.UTC(2000, 5, 1));
    year50.setUTCFullYear(50);
    expect(nextAt(year50.getTime(), 180, 1, "UTC")).toBe(year50.getTime() + 3 * 3_600_000);
  });

  test("the holes of a button's label are checked as a text's are", () => {
    const screen = (label: string) => `secret key = env("KEY")\nshared xs: List[Int] = []\nshared n = 0\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\nscreen Page {\n  button "${label}" -> bump()\n}\n`;
    expect(() => load(screen("{xs}"))).toThrow(/xs is a collection, and a screen reads its rows through a flow/);
    expect(() => load(screen("{nosuch}"))).toThrow(/unknown name nosuch/);
    expect(() => load(screen("{key}"))).toThrow(/a screen cannot read it/);
    expect(() => load(screen("{n} more"))).not.toThrow();
  });

  test("a text that starts with a byte order mark keeps it", () => {
    expect(decode(encode(vtext("﻿hello")))).toEqual(vtext("﻿hello"));
  });
});

describe("what reading the code against its rules turned up", () => {
  test("an argument of a component reaches a text with holes inside an expression", () => {
    const source = `shared said = ""\neffect say(t: Text) {\n  allow anyone\n  said <- t\n}\ncomponent Greet(who: Text) {\n  button "hi" -> say("hello {who}")\n}\nscreen Page {\n  Greet("anna")\n  text "{said}"\n}\n`;
    const world = new World(load(source));
    // It said `unknown name who`: the copy of the component did not look inside a text with holes.
    expect(show(field(world.snapshot("A"), "ui")!)).toContain("k: text, s: anna");
  });

  test("a name made inside a refusal's text does not hide another", () => {
    const source = `shared total = 0\neffect e(n: Int) {\n  allow anyone\n  reject "{fold([1, 2], 0) { n, x in n + x }}"\n}\nscreen Page { text "{total}" }\n`;
    expect(() => load(source)).toThrow(/n is already made here, and a fold variable of that name would hide it/);
  });

  test("a flow with an argument inside a for over presence is sent with its rows", () => {
    const source = `record Order {\n  id: Int\n  customer: Text\n}\nview Card(Order) {\n  allow anyone\n  id\n  customer\n}\nshared orders: List[Order] = []\nflow found(orders, q: Text) as Card limit 10 where customer == q\nscreen Page sees Card {\n  local q = "a"\n  presence here = true\n  for p in presence.here key p {\n    for item in found(q) key item.id { text "{item.customer}" }\n  }\n}\n`;
    const world = new World(load(source));
    world.session("anna");
    world.shared.set("orders", { t: "list", xs: [rec({ id: vint(1), customer: vtext("a") }), rec({ id: vint(2), customer: vtext("b") })] });
    // The window got no rows: the screen's flows were not looked for inside a for over presence.
    const found = field(field(world.snapshot("anna"), "env"), "found");
    expect(found && show(found)).toBe("[{ customer: a, id: 1 }]");
  });

  test("an action given to a component names the screen's names, and not the component's", () => {
    const source = `shared saved = ""\neffect save(t: Text) {\n  allow anyone\n  saved <- t\n}\ncomponent Field(label: Text, act: Action) {\n  button "{label}" -> act()\n}\nscreen Page {\n  local label = "typed"\n  Field("Name", { save(label) })\n  text "{saved}"\n}\n`;
    const prog = load(source);
    const button = elements(prog.screens.get("Page")!.ui).find((el) => el.tag === "button")!;
    // The button sent save("Name"): the component's own label took the place of the screen's.
    const action = button.on[0]!.action;
    expect(action.k === "call" && action.args[0]).toMatchObject({ k: "name", n: "label" });
  });
});

describe("what a caller sends and a write files as a person's", () => {
  const source = `record Note {
  id: Id
  owner: Id
  personal body of owner: Text
  tag: Text
}
shared notes: List[Note] = []
effect add(text: Text, tag: Text) {
  allow anyone
  let id = Id.new()
  let note = Note { id: id, owner: caller, body: text.trim(), tag: tag }
  notes[id] <- note
}
effect mark(id: Id, owner: Id, text: Text) {
  allow anyone
  notes[id] <- Note { id: id, owner: owner, body: "", tag: "" }
  notes[id].body <- text
}
effect erase(who: Id) {
  allow caller == operator
  forget who
}
screen Page { text "x" }
`;
  // The log as the world reads it, a person's values opened with their keys.
  const logText = (world: World) => JSON.stringify(world.log, (_, v) => (typeof v === "bigint" ? String(v) : v));

  test("is kept in the log as the person's whose field it is, and forget clears it there", () => {
    const world = new World(load(source));
    const anna = world.session("anna");
    expect(world.call("add", "anna", [vtext("  plan for tuesday "), vtext("work")]).ok).toBe(true);
    // The note's text was kept in the log as anna sent it, and a forget of anna left it there.
    expect(logText(world)).toContain("plan for tuesday");
    expect(world.call("erase", "op", [anna], world.operatorId).ok).toBe(true);
    expect(logText(world)).not.toContain("plan for tuesday");
    // What went to a field that is not personal stays as it was sent.
    expect(logText(world)).toContain("work");
  });

  test("written by one person into another's row, it is the other's", () => {
    const world = new World(load(source));
    const bruno = world.session("bruno");
    world.session("carla");
    const id = { t: "id" as const, b: new Uint8Array(16).fill(7) };
    expect(world.call("mark", "carla", [id, bruno, vtext("a mark for bruno")]).ok).toBe(true);
    expect(world.call("erase", "op", [world.session("carla")], world.operatorId).ok).toBe(true);
    expect(logText(world)).toContain("a mark for bruno");
    expect(world.call("erase", "op", [bruno], world.operatorId).ok).toBe(true);
    expect(logText(world)).not.toContain("a mark for bruno");
  });

  test("sent on to a personal parameter, it is refused, and the parameter is mended", () => {
    const program = `effect keep(personal t of caller: Text) {\n  allow anyone\n}\neffect add(text: Text) {\n  allow anyone\n  keep(text)\n}\nscreen Page { text "x" }\n`;
    const [mistake] = mistakesOf(() => load(program));
    expect(mistake?.reason).toBe("text is sent on as personal, and the log keeps it as the caller sent it to add, where forget cannot clear it");
    // Where to mend it is the parameter of add, which an agent of the measure looked for at the line it is sent on.
    expect(mistake?.help).toBe("take it as personal where add takes it: effect add(... personal text of caller: Text ...)");
    expect(mistake?.replace).toEqual([{ span: expect.anything(), old: "text", text: "personal text of caller" }]);
  });
});

describe("what the measure with DeepSeek ran into", () => {
  const shop = `shared stock = 10
effect buy() {
  allow anyone
  if stock < 1 {
    reject "sold out"
  }
  stock <- stock - 1
}
`;

  test("stock = 0 on a test's first lines is what the test starts from, and a restart keeps it", () => {
    // It did nothing: the effect read the program's 10, and the test failed though the guide shows this very line.
    const prog = load(`${shop}test "nothing left" {\n  session anna\n  stock = 0\n  buy() as anna\n  expect reject "sold out"\n  expect stock == 0\n}\n`);
    expect(new World(prog).runTests()).toEqual([]);
    expect(simulate(prog, 200).map((run) => run.broken?.reason ?? null)).toEqual([null]);
  });

  test("a test does not write the state, nor say where it starts after a call", () => {
    // `stock <- 0` in a test changed what the next line read, and a server that started again from its log lost it.
    expect(mistakesOf(() => load(`${shop}test "t" {\n  stock <- 0\n}\n`))[0]?.reason).toBe("a test does not write stock: an effect does");
    expect(mistakesOf(() => load(`${shop}test "t" {\n  session anna\n  buy() as anna\n  stock = 0\n}\n`))[0]?.reason).toBe("stock = sets what the test starts from, and line 11 has already called an effect");
  });

  test("a screen says what it keeps and who may open it in any order, and nothing after what it shows", () => {
    // `allow` before `local` said: expected interface, found local.
    expect(() => load(`shared n = 0\nscreen Desk {\n  allow caller == operator\n  local x = 1\n  text "{n} {x}"\n}\n`)).not.toThrow();
    expect(mistakesOf(() => load(`shared n = 0\nscreen Desk {\n  text "{n}"\n  local x = 1\n}\n`))[0]?.reason).toBe("local goes at the top of screen Desk, before what it shows");
    expect(mistakesOf(() => load(`shared n = 0\nscreen Desk {\n  42\n}\n`))[0]?.reason).toBe("expected something a screen shows, found 42");
  });

  test("a for over a field of a row says that a screen walks a flow", () => {
    const source = `record Book {\n  id: Id\n  tags: List[Text]\n}\nview Card(Book) {\n  allow anyone\n  id\n  tags\n}\nshared books: List[Book] = []\nflow all_books(books) as Card limit 10\nscreen Shelf sees Card {\n  for book in all_books key book.id {\n    for tag in book.tags {\n      text "{tag}"\n    }\n  }\n}\n`;
    // It said that book is not a module this file imports.
    expect(mistakesOf(() => load(source))[0]?.reason).toBe("book.tags is a field of a row, and a for in a screen walks a flow, or presence");
  });
});

describe("a forgotten value in a calculation", () => {
  test("is read as the empty value of its kind, and no longer counts", () => {
    const source = `record Note {
  id: Id
  owner: Id
  personal body of owner: Text
  personal spent of owner: Money[eur]
  personal tags of owner: List[Text]
}
shared notes: List[Note] = []
effect add(text: Text, amount: Money[eur]) {
  allow anyone
  let id = Id.new()
  notes[id] <- Note { id: id, owner: caller, body: text, spent: amount, tags: [text] }
}
effect forget_me() {
  allow anyone
  forget caller
}
screen P { text "x" }
test "what forget leaves" {
  session anna
  session bruno
  add("hello", 300 eur) as anna
  add("hi", 200 eur) as bruno
  forget_me() as anna
  expect count(notes) { n in n.body.length() > 0 } == 1
  expect sum(notes, 0 eur) { n in n.spent } == 200 eur
  expect count(notes) { n in n.body == "" and n.tags == [] } == 1
}
`;
    // It stopped with "length is not a value expression": a library call on a forgotten value.
    expect(new World(load(source)).runTests()).toEqual([]);
  });
});

describe("an argument kept in the log as one person's", () => {
  test("is not written into the personal fields of two people", () => {
    const program = (fields: string) => `record Pair {
  id: Id
  guest: Id
  host: Id
  personal guest_note of guest: Text
  personal host_note of host: Text
}
shared pairs: List[Pair] = []
effect pair(id: Id, other: Id, note: Text) {
  allow caller == operator
  pairs[id] <- Pair { id: id, ${fields} }
}
`;
    expect(mistakesOf(() => load(program("guest: caller, host: other, guest_note: note, host_note: note"))).map((one) => one.reason)).toEqual(["note is written into the personal fields of two people, caller and other, and the log would keep it as one of theirs"]);
    // One person named twice is one person.
    expect(mistakesOf(() => load(program("guest: other, host: other, guest_note: note, host_note: note")))).toEqual([]);
    expect(mistakesOf(() => load(program('guest: caller, host: other, guest_note: note, host_note: ""')))).toEqual([]);
  });
});

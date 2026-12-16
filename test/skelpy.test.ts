import { createHmac } from "crypto";
import { operatorText } from "../src/runtime/call/admit.ts";
import { describe, expect, test } from "bun:test";
import { closeSync, existsSync, fsyncSync, ftruncateSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync, writeSync } from "fs";
import { tmpdir } from "os";
import { basename, join } from "path";
import { encode, decode, sharingEncode } from "../src/value/codec.ts";
import { isDelta, applyDelta, rowDelta } from "../src/value/delta.ts";
import { evalHole } from "../src/eval/eval.ts";
import { CompileError } from "../src/errors/errors.ts";
import { direction, pointerGestures, rowIndex } from "../src/client/gestures.ts";
import { addPackage, addPackageUrl, createPackage, diskTree, mapTree, publishPackage, resolveProgram } from "../src/package/package.ts";
import { moveToViews } from "../src/tools/views.ts";
import type { Program } from "../src/check/program.ts";
import { attachLog, copyLog, keysPath, logCutLine, openLog, readLogBytes, replaceFile, trimFile } from "../src/log/disk.ts";
import { fileKeys } from "../src/log/keys.ts";
import { World } from "../src/runtime/world.ts";
import { elements, load, serveMoved } from "./helpers.ts";

// An example of the repository, a folder with its views, compiled as `skelpy dev` compiles it.
function example(name: string) {
  return resolveProgram(readFileSync(`examples/${name}/${name}.sky`, "utf8"), `examples/${name}`, `${name}.sky`);
}
import { sessionCookie, slowLink, styleSheets, thin, writeScreens } from "../src/serve/http.ts";
import { applyRowPatch, eventValue, RowFold } from "../src/log/log.ts";
import { carryRows, fingerprint, hasTwins, lookupStats, placeStats, rowAt, rowsWith, rowsWritten, sameRow } from "../src/value/rows.ts";
import { callArgs } from "../src/serve/args.ts";
import { equal, field, listOf, rec, reveal, seededIds, shortId, show, vid, vint, vtext, NONE, type Value } from "../src/value/value.ts";
import type { SExpr } from "../src/syntax/expr.ts";
import { exprValue, valueToExpr } from "../src/wire/wire.ts";

// A seeded generator that keeps all its bits, so a run can be repeated and no choice is missed.
function random(seed: number): (n: number) => number {
  let state = seed >>> 0;
  return (n) => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) % n;
  };
}

function shows(v: Value | undefined, word: string): boolean {
  if (!v) return false;
  if (v.t === "text") return v.s.includes(word);
  if (v.t === "list") return v.xs.some((item) => shows(item, word));
  if (v.t === "rec") return v.f.some(([key, item]) => key === word || shows(item, word));
  if (v.t === "some") return shows(v.v, word);
  if (v.t === "personal") return shows(v.subject, word) || shows(v.v, word);
  return false;
}

// What a log holds on disk, in whichever form: a database's file and its write-ahead log, or the file.
function rawLog(path: string): string {
  const fs = require("fs");
  const parts = [path, `${path}-wal`].filter((p) => fs.existsSync(p)).map((p) => fs.readFileSync(p).toString("latin1"));
  return parts.join("");
}

describe("codec", () => {
  test("is deterministic", () => {
    const value = { t: "rec" as const, f: [["b", vint(2)], ["a", vint(1)]] as [string, ReturnType<typeof vint>][] };
    const once = encode(value);
    const twice = encode(value);
    expect(Buffer.from(once).equals(Buffer.from(twice))).toBe(true);
    expect(equal(decode(once), value)).toBe(true);
  });

  test("a shared record is encoded once and decodes the same", () => {
    const shared = rec({ n: vint(1n) });
    const left = rec({ k: vtext("a"), changed: shared });
    const right = rec({ k: vtext("b"), changed: shared });
    const plainLeft = encode(left);
    const plainRight = encode(right);
    sharingEncode(() => {
      const child = encode(shared);
      expect(encode(left)).toEqual(plainLeft);
      expect(encode(right)).toEqual(plainRight);
      expect(encode(shared)).toBe(child);
      expect(equal(decode(encode(left)), left)).toBe(true);
    });
  });

  test("a declared length longer than the message is rejected", () => {
    const list = new Uint8Array(5);
    list[0] = 6;
    new DataView(list.buffer).setUint32(1, 1_000_000_000, true);
    expect(() => decode(list)).toThrow(/length exceeds the remaining bytes/);
    const text = new Uint8Array(5);
    text[0] = 3;
    new DataView(text.buffer).setUint32(1, 1_000_000_000, true);
    expect(() => decode(text)).toThrow(/length exceeds the remaining bytes/);
    const rec = new Uint8Array(5);
    rec[0] = 7;
    new DataView(rec.buffer).setUint32(1, 1_000_000_000, true);
    expect(() => decode(rec)).toThrow(/length exceeds the remaining bytes/);
  });
});

describe("stock", () => {
  test("two sessions see the same stock", async () => {
    const world = new World(example("stock"));
    world.session("anna");
    world.session("luigi");
    expect(world.call("buy", "anna").ok).toBe(true);
    const anna = world.patchesSince(0n)?.stock;
    const luigi = world.read("stock");
    expect(anna && luigi && equal(anna, luigi)).toBe(true);
    expect(equal(luigi!, vint(4))).toBe(true);
    world.call("buy", "luigi");
    expect(equal(world.read("stock")!, vint(3))).toBe(true);
    expect(world.patchesSince(world.seq)?.stock).toBeUndefined();
  });

  test("file tests pass", async () => {
    expect(new World(example("stock")).runTests()).toEqual([]);
  });

  test("history folds to a past instant", async () => {
    const world = new World(example("stock"));
    world.call("buy", "anna");
    const first = world.log[0]!.time;
    world.call("buy", "luigi");
    world.at = first;
    expect(equal(world.read("stock")!, vint(4))).toBe(true);
    expect(world.explain("stock")).toEqual(["buy", "buy"]);
  });

  test("a patch has a byte size", async () => {
    const world = new World(example("stock"));
    world.call("buy", "anna");
    expect(world.lastPatchBytes).toBeGreaterThan(0);
  });
});

describe("views", () => {
  test("a hidden field does not compile", () => {
    const source = `
      record Order { id: Id, total: Money[eur], internal_cost: Money[eur] }
      view Register(Order) { allow anyone, id, total }
      screen Page sees Register { text "{internal_cost}" }
    `;
    expect(() => load(source)).toThrow(CompileError);
  });

  test("a field outside the view does not reach the screen", () => {
    const source = `
      record Order { id: Id, seat: Text, hidden: Text }
      view Ticket(Order) { allow anyone, id, seat }
      shared orders = []
      flow rows(orders) as Ticket limit 4
      screen Page sees Ticket {
        for item in rows key item.id { text "{item.seat}" }
      }
      effect place() {
        allow anyone
        let id = Id.new()
        orders[id] <- Order { id: id, seat: "3", hidden: "private-row" }
      }
    `;
    const world = new World(load(source));
    world.call("place", "anna");
    const shown = world.snapshot("anna");
    expect(shows(shown, "private-row")).toBe(false);
    expect(shows(shown, "hidden")).toBe(false);
    expect(shows(world.read("orders"), "private-row")).toBe(true);
  });

  test("presence cannot be stored", () => {
    const source = `
      shared stock = 0
      screen Page { presence typing = false, text "x" }
      effect bad() { allow anyone, typing <- 1 }
    `;
    expect(() => load(source)).toThrow(CompileError);
  });

  test("preview of a server pure does not compile", () => {
    const source = `
      record Order { id: Id, internal_cost: Money[eur] }
      view Register(Order) { allow anyone, id }
      shared order = 1
      pure leak() -> Int { order.internal_cost }
      screen Page sees Register { text "{preview leak()}" }
    `;
    expect(() => load(source)).toThrow(CompileError);
  });

  test("money and id parse in records", () => {
    const source = `
      record Order { id: Id, total: Money[eur] }
      view Register(Order) { allow anyone, id, total }
      shared price = 1250 eur
      screen Page sees Register { text "{price}" }
    `;
    const world = new World(load(source));
    expect(equal(world.read("price")!, { t: "money", cents: 1250n, cur: "EUR" })).toBe(true);
  });
});

describe("nested expressions", () => {
  test("a hidden field inside an if does not compile", () => {
    const source = `
      record Order { id: Id, total: Money[eur], internal_cost: Money[eur] }
      view Register(Order) { allow anyone, id, total }
      shared orders: List[Order] = []
      flow rows(orders) as Register limit 10
      screen Page {
        for o in rows key o.id { text "{if true { o.internal_cost } else { o.total }}" }
      }
    `;
    expect(() => load(source)).toThrow(/internal_cost is not in the views this screen sees/);
  });

  test("a buried hidden field cannot be previewed", () => {
    const buried = (body: string) => `
      record Order { id: Id, internal_cost: Money[eur] }
      view Register(Order) { allow anyone, id }
      shared order = 1
      pure leak() -> Int { ${body} }
      screen Page sees Register { text "{preview leak()}" }
    `;
    expect(() => load(buried("if true { order.internal_cost } else { 0 }"))).toThrow(/reads data the screen does not have/);
    expect(() => load(buried("declassify(order.internal_cost)"))).toThrow(/reads data the screen does not have/);
    const money = `
      record Order { id: Id, internal_cost: Money[eur] }
      view Register(Order) { allow anyone, id }
      shared order = 1
      pure leak() -> Money[eur] { order.internal_cost eur }
      screen Page sees Register { text "{preview leak()}" }
    `;
    expect(() => load(money)).toThrow(/reads data the screen does not have/);
  });

  test("Id.new inside an if stays out of a screen", () => {
    expect(() => load(`screen Page { text "{if true { Id.new() } else { 0 }}" }`)).toThrow(/Id.new is only available inside an effect/);
    // A start value is read again each time the program starts, so it makes no identity. It compiled, and the server stopped as it started.
    expect(() => load(`shared owner = Id.new()\nscreen Page { text "x" }`)).toThrow(/Id.new is only available inside an effect/);
    expect(() => load(`shared n = 0\ninvariant Id.new() != Id.new()\nscreen Page { text "x" }`)).toThrow(/Id.new is only available inside an effect/);
  });

  test("a start calls a pure that reads only its arguments, and not one that reads the state", () => {
    // The start compiled, and the server stopped as it started: the pure was not a value it knew there.
    const started = `
      record Box { n: Int }
      pure doubled(n: Int) -> Int { n * 2 }
      shared limit: Int = doubled(50)
      shared boxes: List[Box] = [Box { n: doubled(2) }]
      test "the start" {
        expect limit == 100
        expect boxes == [Box { n: 4 }]
      }
    `;
    expect(new World(load(started)).runTests()).toEqual([]);
    const reads = `shared stock: Int = 3\npure left() -> Int { stock }\nshared shown: Int = left()\nscreen Page { text "x" }`;
    expect(() => load(reads)).toThrow(/left reads stock, and the start of shown is worked out before there is any state/);
  });

  test("a pure reads its arguments and the shared state, wherever it is called", () => {
    // Each compiled, and an effect that called the pure stopped: a server gives a pure nothing else.
    expect(() => load(`pure me() -> Id { caller }\nscreen Page { text "x" }`)).toThrow(/a pure reads its arguments and the shared state, and not caller/);
    expect(() => load(`secret key = env("KEY")\npure ok(t: Text) -> Bool { key.verify(t) }\nscreen Page { text "x" }`)).toThrow(/a pure reads its arguments and the shared state, and not the secret key/);
    const given = `
      shared owners: List[Id] = []
      pure mine(who: Id) -> Bool { count(owners) { o in o == who } > 0 }
      effect claim() locks owners {
        allow not mine(caller)
        owners <- append(owners, caller)
      }
      test "claim" {
        session anna
        claim() as anna
        expect count(owners) { o in true } == 1
      }
    `;
    expect(new World(load(given)).runTests()).toEqual([]);
  });

  test("money cannot be divided from a nested expression", () => {
    expect(() => load(`
      shared price = 1250 eur
      effect bad() {
        allow anyone
        at 0.ms { price <- price / 2 }
      }
      screen Page { text "x" }
    `)).toThrow(/money cannot be divided/);
    expect(() => load(`
      shared price = 1250 eur
      effect bad() {
        allow anyone
        forget price / 2
      }
      screen Page { text "x" }
    `)).toThrow(/money cannot be divided/);
    expect(() => load(`
      shared price = 1250 eur
      screen Page {
        local n = price / 2
        text "x"
      }
    `)).toThrow(/money cannot be divided/);
  });

  test("an index inside an if must lock its collection", () => {
    expect(() => load(`
      shared orders = []
      effect bad() {
        allow anyone
        let kid = caller
        let n = if true { orders[kid] } else { 0 }
      }
      screen Page { text "x" }
    `)).toThrow(/must lock orders/);
  });

  test("a call argument that indexes a collection must lock it", () => {
    expect(() => load(`
      shared orders = []
      effect other(n: Int) { allow anyone }
      effect bad() {
        allow anyone
        let kid = caller
        other(orders[kid])
      }
      screen Page { text "x" }
    `)).toThrow(/must lock orders/);
  });

  test("declassify inside at still needs a fold", () => {
    expect(() => load(`
      shared customers = []
      shared published = 0
      effect bad() locks customers {
        allow anyone
        at 0.ms { published <- declassify(1) }
      }
      screen Page { text "x" }
    `)).toThrow(/declassify publishes a sum, a count, or a mean/);
  });

  test("what is personal is a field of its record, and not every field of that name", () => {
    // Post.body is not personal although Note.body is, so a condition on it may reject.
    expect(() => load(`
      record Note { id: Id personal body of id: Text }
      record Post { id: Id, body: Text }
      shared notes: List[Note] = []
      shared posts: List[Post] = []
      effect publish(post: Id) {
        allow anyone
        if posts[post] is some(found) {
          if found.body == "" { reject "empty" }
        }
      }
      screen Page { text "x" }
    `)).not.toThrow();
    // Whether a row is there is not personal, even when the row holds a personal field.
    expect(() => load(`
      record Note { id: Id personal body of id: Text }
      shared notes: List[Note] = []
      effect need() {
        allow anyone
        if notes[caller] is none { reject "no note" }
      }
      screen Page { text "x" }
    `)).not.toThrow();
    // Two rows compared whole are compared in their personal fields too.
    expect(() => load(`
      record Note { id: Id personal body of id: Text }
      shared notes: List[Note] = []
      effect same(other: Id) {
        allow anyone
        if notes[caller] is some(mine) {
          if mine == (Note { id: other, body: "guess" }) { reject "same" }
        }
      }
      screen Page { text "x" }
    `)).toThrow(/a personal condition cannot reject or tell/);
  });

  test("a personal value cannot be passed to another effect", () => {
    expect(() => load(`
      record Note { id: Id personal body of id: Text }
      shared notes = []
      shared plain = ""
      effect other(note: Text) {
        allow anyone
        plain <- note
      }
      effect bad() {
        allow anyone
        notes[caller] <- Note { id: caller, body: "marked" }
        if notes[caller] is some(note) {
          let body = note.body
          other(body)
        }
      }
      screen Page { text "x" }
    `)).toThrow(/a personal value needs a personal field/);
  });

  // A value asked for in one effect and kept by another, with the name of the person it is for.
  test("a personal value goes to an effect that files it under the same person, marked in the message", () => {
    const app = (send: string, param = "personal name of owner: Text") => `
      record Entry { id: Id owner: Id personal name of owner: Text }
      shared entries: List[Entry] = []
      effect ask(${param}) {
        allow anyone
        ${send}
      }
      effect keep(owner: Id, ${param.includes("personal") ? "personal name of owner: Text" : "name: Text"}) {
        allow caller == clock
        entries[owner] <- Entry { id: owner, owner: owner, name: name }
      }
      effect lost() {
        allow caller == clock
      }
      effect forget_me() {
        allow anyone
        forget caller
      }
      screen Page { text "x" }
    `;
    const ok = app("after 1.min keep(caller, name) key caller else lost()", "personal name of caller: Text");
    const world = new World(load(ok));
    expect(world.call("ask", "anna", [vtext("Anna")]).ok).toBe(true);
    // The message holds the name marked as Anna's, so forget finds it before it is delivered.
    const held = world.outbox.toArray()[0]!.args[1]!;
    expect(held.t).toBe("personal");
    expect(world.call("forget_me", "anna", []).ok).toBe(true);
    expect(JSON.stringify(world.outbox.toArray()[0]?.args ?? [], (_, v) => (typeof v === "bigint" ? String(v) : v))).not.toContain("Anna");
    // Delivered, it is filed as hers.
    const other = new World(load(ok));
    other.call("ask", "anna", [vtext("Anna")]);
    other.advance(120_000);
    const row = listOf(other.read("entries")!)[0]!;
    expect(field(row, "name")?.t).toBe("personal");
    // Filed under someone else, or as a plain value, it does not compile.
    expect(() => load(app("after 1.min keep(operator, name) key caller else lost()", "personal name of caller: Text"))).toThrow(/a personal value needs a personal field/);
    expect(() => load(app("after 1.min keep(caller, name) key caller else lost()", "personal name of caller: Text").replace("effect keep(owner: Id, personal name of owner: Text)", "effect keep(owner: Id, name: Text)"))).toThrow(/a personal value needs a personal field/);
    // A message runs as the clock, so "of caller" there would be the clock's.
    expect(() => load(ok.replace("effect keep(owner: Id, personal name of owner: Text) {\n        allow caller == clock", "effect keep(owner: Id, personal name of caller: Text) {\n        allow caller == clock"))).toThrow(/a personal value needs a personal field/);
    // Only the clock, or the operator, takes a value as another person's.
    expect(() => load(ok.replace("allow caller == clock\n        entries", "allow anyone\n        entries"))).toThrow(/name would be owner's/);
  });

  test("a condition on what the caller sent as their own may refuse, and one on a stored personal value may not", () => {
    const base = (body: string) => `
      record Note { id: Id personal body of id: Text }
      shared notes: List[Note] = []
      effect save(personal text of caller: Text) {
        allow anyone
        ${body}
        notes[caller] <- Note { id: caller, body: text }
      }
      screen Page { text "x" }
    `;
    const world = new World(load(base(`if text == "" {
          reject "write something"
        }`)));
    expect(world.call("save", "anna", [vtext("")])).toMatchObject({ ok: false, reject: "write something" });
    expect(world.call("save", "anna", [vtext("hi")]).ok).toBe(true);
    // The refusal still does not show the value, and a stored one decides nothing a caller is told.
    expect(() => load(base(`if text == "" {
          reject "no {text}"
        }`))).toThrow(/a refusal cannot show a personal value/);
    expect(() => load(base(`if notes[caller] is some(held) {
          if held.body == text {
            reject "the same"
          }
        }`))).toThrow(/a personal condition cannot reject or tell/);
    expect(() => load(base(`if text == "" {
          tell back
        }`))).toThrow(/a personal condition cannot tell/);
  });

  test("a flow says where and sort in either order, each once", () => {
    const base = (tail: string) => `
      record Row { id: Id owner: Id n: Int }
      shared rows: List[Row] = []
      view Card(Row) { allow anyone id n }
      flow mine(rows) as Card limit 10 ${tail}
      screen Page sees Card { for row in mine key row.id { text "{row.n}" } }
    `;
    expect(() => load(base("where owner == caller sort n"))).not.toThrow();
    expect(() => load(base("sort n where owner == caller"))).not.toThrow();
    expect(() => load(base("sort n sort n"))).toThrow(/flow mine says sort once/);
  });

  test("locks written in an effect's body says where it goes", () => {
    expect(() => load(`
      shared rows = []
      effect e() {
        allow anyone
        locks rows
      }
      screen Page { text "x" }
    `)).toThrow(/locks is written in the effect's header, before its body/);
  });

  test("a field that is an Option is written as one, through a row read by its id", () => {
    const world = new World(load(`
      record Row { id: Id mark: Option[Int] }
      shared rows: List[Row] = []
      effect make() {
        allow anyone
        rows[caller] <- Row { id: caller, mark: none }
      }
      effect give(n: Int) {
        allow anyone
        rows[caller].mark <- some(n)
      }
      screen Page { text "x" }
    `));
    world.call("make", "anna", []);
    expect(world.call("give", "anna", [vint(7n)]).ok).toBe(true);
    expect(show(field(listOf(world.read("rows")!)[0]!, "mark")!)).toBe("some(7)");
    expect(() => load(`
      record Row { id: Id mark: Option[Int] }
      shared rows: List[Row] = []
      effect give(n: Int) {
        allow anyone
        rows[caller].mark <- "seven"
      }
      screen Page { text "x" }
    `)).toThrow(/rows\[...\]\.mark is Option\[Int\], found Text/);
  });

  test("a failed expect shows the collection forms as they are written", () => {
    const failures = new World(load(`
      shared xs = [1, 2]
      screen Page { text "x" }
      test "forms" {
        expect count(xs) { x in x > 0 } == 3
      }
      test "fold" {
        expect fold(xs, 0) { acc, x in acc + x } == 4
      }
      test "sum" {
        expect sum(xs, 0) { x in x } == 4
      }
    `)).runTests();
    expect(failures).toEqual([
      "forms: expected count(xs) { x in x > 0 } == 3 at seq 0",
      "fold: expected fold(xs, 0) { acc, x in acc + x } == 4 at seq 0",
      "sum: expected sum(xs, 0) { x in x } == 4 at seq 0",
    ]);
  });

  test("a component argument is substituted inside fold and map", () => {
    const source = `
      component Line(label: Text) {
        text "{fold([label], 0) { acc, item in acc + 1 }}"
        text "{fold(map([label]) { item in item }, \\"\\") { acc, item in acc + item }}"
      }
      screen Page {
        Line(label: "Hello")
      }
    `;
    const shown = show(field(new World(load(source)).snapshot("anna"), "ui") ?? NONE);
    expect(shown).toContain("Hello");
    expect(shown).not.toContain("n: label");
    expect(shown).toContain("n: item");
  });

  test("a secret stored inside at does not compile", () => {
    expect(() => load(`
      secret db = connect("memory://app")
      shared saved = ""
      effect bad(db: secret) {
        allow anyone
        at 0.ms { saved <- db }
      }
      screen Page { text "x" }
    `)).toThrow(/a secret cannot be stored/);
  });
});

describe("patches and presence", () => {
  test("reconnect sends only later writes", async () => {
    const world = new World(example("stock"));
    world.call("buy", "anna");
    const cursor = world.seq;
    world.call("buy", "luigi");
    const patch = world.reconnect("anna", cursor);
    expect(field(patch, "k")).toEqual(vtext("patch"));
    const changed = field(patch, "changed");
    expect(changed?.t === "rec" && equal(field(changed, "stock")!, vint(3))).toBe(true);
  });

  test("snapshot exposes presence count and locals", async () => {
    const world = new World(example("stock"));
    world.session("anna");
    world.session("luigi");
    const snap = world.snapshot("anna");
    // A window is not told how many windows the program has; a screen that reads presence.count is told its own.
    expect(field(snap, "presence")).toBeUndefined();
    const env = field(snap, "env");
    expect(env?.t === "rec" && field(env, "open")).toEqual({ t: "bool", v: false });
    expect(env?.t === "rec" && field(env, "typing")).toEqual({ t: "bool", v: false });
  });

  test("slow mode shortens event spacing", async () => {
    const world = new World(example("stock"));
    world.slow = true;
    world.call("buy", "anna");
    world.call("buy", "luigi");
    expect(world.log[1]!.time - world.log[0]!.time).toBe(250n);
  });
});

describe("flow and navigation", () => {
  test("tell go changes the screen", async () => {
    const world = new World(example("register"));
    world.call("place", "anna");
    expect(world.screen).toBe("Detail");
    expect(world.tells.some((t) => t.op === "focus")).toBe(true);
  });

  test("flow window appears in the snapshot", async () => {
    const world = new World(example("register"));
    world.shared.set("orders", {
      t: "list",
      xs: [
        { t: "rec", f: [["id", vint(1)], ["total", { t: "money", cents: 100n, cur: "eur" }]] },
        { t: "rec", f: [["id", vint(2)], ["total", { t: "money", cents: 500n, cur: "eur" }]] },
      ],
    });
    const snap = world.snapshot("anna");
    const env = field(snap, "env");
    const rows = env?.t === "rec" ? field(env, "rows") : undefined;
    expect(rows?.t === "list" && rows.xs.length).toBe(1);
  });

  test("live delay is parsed", () => {
    const source = `
      shared stock = 1
      effect search() {
        allow anyone
        stock <- 2
      }
      screen Page {
        input q live 300.ms -> search()
        text "{stock}"
      }
    `;
    const world = new World(load(source));
    const screen = [...world.prog.screens.values()][0]!;
    const input = elements(screen.ui).find((el) => el.tag === "input");
    expect(input?.liveMs).toBe(300);
  });

  test("reject and expect failure work", () => {
    const source = `
      shared stock = 0
      effect buy() {
        allow anyone
        reject "sold out"
      }
      effect admin() {
        allow false
        stock <- 1
      }
      test "reject" {
        session anna
        buy() as anna
        expect reject "sold out"
        expect stock == 0
      }
      test "forbidden" {
        session anna
        admin() as anna
        expect failure forbidden
      }
      screen Page { text "{stock}" }
    `;
    expect(new World(load(source)).runTests()).toEqual([]);
  });
});

describe("accounts and queues", () => {
  test("one token is one anonymous account", async () => {
    const world = new World(example("stock"));
    const a = world.bind("win-a", "tok");
    const b = world.bind("win-b", "tok");
    const c = world.bind("win-c", "other");
    expect(equal(a, b)).toBe(true);
    expect(equal(a, c)).toBe(false);
    world.call("buy", "win-a");
    expect(equal(world.log[0]!.caller, a)).toBe(true);
  });

  test("a full queue is busy and writes no history", () => {
    const source = `
      shared stock = 5
      effect buy() {
        allow anyone
        stock <- stock - 1
      }
      test "a full stock queue is busy" {
        session anna
        queue stock full {
          buy() as anna
          expect failure busy
          expect history.empty
        }
        buy() as anna
        expect stock == 4
      }
      screen Page { text "{stock}" }
    `;
    expect(new World(load(source)).runTests()).toEqual([]);
  });

  test("allow false does not take a queue slot", () => {
    const source = `
      shared stock = 1
      effect admin() {
        allow false
        stock <- 2
      }
      screen Page { text "{stock}" }
    `;
    const world = new World(load(source));
    world.queueCap = 0;
    const outcome = world.call("admin", "anna");
    expect(outcome).toEqual({ ok: false, failure: "forbidden" });
    expect(world.log).toHaveLength(0);
  });

  test("Id.new stays inside effects and locks a scanned collection", () => {
    const fresh = `
      shared orders = []
      effect place() locks orders {
        allow anyone
        let id = Id.new()
        orders <- [id]
      }
      test "place" {
        session anna
        place() as anna
        expect history.last.name == place
      }
      screen Page { text "x" }
    `;
    expect(new World(load(fresh)).runTests()).toEqual([]);
    const derived = `
      shared orders = []
      effect touch(id: Id) {
        allow anyone
        let other = id
        orders[other] <- 1
      }
      screen Page { text "x" }
    `;
    expect(() => load(derived)).toThrow(CompileError);
    const pure = `
      pure leak() -> Int { Id.new() }
      screen Page { text "x" }
    `;
    expect(() => load(pure)).toThrow(CompileError);
  });

  test("a row argument does not need locks", () => {
    const source = `
      shared orders = []
      effect set(id: Id) {
        allow anyone
        orders[id] <- 1
      }
      screen Page { text "x" }
    `;
    expect(() => load(source)).not.toThrow();
  });
});

describe("enum option fold", () => {
  test("a tag is not text and a missing row is none", () => {
    const source = `
      enum OrderState { Held Paid }
      shared state = Held
      shared orders = []
      shared seen = 0
      effect pay() {
        allow state is Held
        state <- Paid
      }
      effect put(id: Id) {
        allow anyone
        orders[id] <- id
      }
      effect take(id: Id) {
        allow anyone
        if orders[id] is some(order) {
          seen <- 1
        }
      }
      test "pay once" {
        session anna
        pay() as anna
        expect state is Paid
        expect orders[anna] is none
        take(anna) as anna
        expect seen == 0
        put(anna) as anna
        take(anna) as anna
        expect seen == 1
        expect orders[anna] is some(order)
      }
      screen Page { text "{state}" }
    `;
    expect(new World(load(source)).runTests()).toEqual([]);
    expect(() => load(`shared state = Held\nscreen Page { text "x" }`)).toThrow(CompileError);
    expect(() =>
      load(`
        shared stock = 1
        effect bad() {
          allow none == none
          stock <- 1
        }
        screen Page { text "x" }
      `),
    ).toThrow(CompileError);
  });

  test("fold and map build a new list", () => {
    const source = `
      shared lines = [1, 2]
      shared total = 0
      effect bump() locks lines {
        allow anyone
        lines <- map(lines) { line in line + 1 }
        lines <- append(lines, 4)
        total <- fold(lines, 0) { sum, line in sum + line }
      }
      test "sum" {
        session anna
        bump() as anna
        expect total == 9
      }
      screen Page { text "{total}" }
    `;
    expect(new World(load(source)).runTests()).toEqual([]);
  });

  test("the same tag cannot belong to two enums", () => {
    const source = `
      enum A { Held }
      enum B { Held }
      screen Page { text "x" }
    `;
    expect(() => load(source)).toThrow(CompileError);
  });
});

describe("flows", () => {
  const source = `
    record Order {
      id: Id
      owner: Id
      customer: Text
      total: Money[eur]
      internal_cost: Money[eur]
    }
    view Register(Order) {
      allow anyone
      id
      customer
      total
    }
    shared orders = []
    flow rows(orders) as Register limit 2 where owner == caller sort total
    flow found(orders, q: Text) as Register limit 10 where customer == q
    flow costly(orders) as Register limit 5 where total < 200 eur
    screen Page sees Register {
      local q = "a"
      for item in found(q) key item.id { text "{item.customer}" }
      for item in rows key item.id { text "{item.total}" }
      for item in costly key item.id { text "{item.id}" }
    }
  `;

  test("where, sort and the view window", () => {
    const world = new World(load(source));
    const anna = world.session("anna");
    const other = world.session("other");
    const row = (id: number, owner: Value, customer: string, total: bigint, cost: bigint) =>
      rec({
        id: vint(id),
        owner,
        customer: vtext(customer),
        total: { t: "money", cents: total, cur: "EUR" },
        internal_cost: { t: "money", cents: cost, cur: "EUR" },
      });
    world.shared.set("orders", {
      t: "list",
      xs: [row(1, anna, "a", 500n, 1n), row(2, anna, "b", 100n, 9n), row(3, other, "a", 50n, 1n)],
    });
    const env = field(world.snapshot("anna"), "env");
    const rows = env?.t === "rec" ? field(env, "rows") : undefined;
    expect(rows?.t === "list" && rows.xs.length).toBe(2);
    expect(rows?.t === "list" && field(rows.xs[0]!, "id")).toEqual(vint(2));
    expect(rows?.t === "list" && field(rows.xs[0]!, "internal_cost")).toBeUndefined();
    const found = env?.t === "rec" ? field(env, "found") : undefined;
    expect(found?.t === "list" && found.xs.map((r) => field(r, "id"))).toEqual([vint(1), vint(3)]);
    const costly = env?.t === "rec" ? field(env, "costly") : undefined;
    expect(costly?.t === "list" && costly.xs.length).toBe(2);
    // A filter on what the view hides would tell the window which rows have it.
    expect(() => load(source.replace("where total < 200 eur", "where internal_cost == 1 eur"))).toThrow(/internal_cost is not in view Register/);
    expect(() => load(source.replace("sort total", "sort internal_cost"))).toThrow(/a flow sorts by what its view shows/);
    world.setLocal("anna", "q", vtext(""));
    const again = field(world.snapshot("anna"), "env");
    const empty = again?.t === "rec" ? field(again, "found") : undefined;
    expect(empty?.t === "list" && empty.xs.length).toBe(0);
  });

  test("for over a shared collection does not compile", () => {
    expect(() => load(`shared orders = []\nscreen Page { for item in orders { text "x" } }`)).toThrow(CompileError);
  });
});

describe("migrate and personal", () => {
  test("an old order folds into the current shape", () => {
    const source = `
      record Order { id: Id, owner: Id, total: Money[eur], lines: List[Int] }
      migrate Order 1 -> 2 {
        Order { id: id, owner: owner, total: cents eur, lines: [] }
      }
      shared orders = []
      screen Page { text "x" }
    `;
    const world = new World(load(source));
    const when = 1_700_000_000_000n;
    world.log.push({
      seq: 1n,
      time: when,
      caller: { t: "none" },
      name: "seed",
      args: { t: "list", xs: [] },
      result: { t: "none" },
      reads: { t: "list", xs: [] },
      writes: {
        t: "rec",
        f: [[
          "orders",
          {
            t: "list",
            xs: [{ t: "rec", type: "Order", ver: 1, f: [["cents", vint(1299)], ["id", vint(1)], ["owner", vint(2)]] }],
          },
        ]],
      },
      schema: { Order: 1 },
      schedule: { t: "list", xs: [] },
      gateKey: "",
      declassify: { t: "none" },
      next: 0,
      call: "",
    });
    world.at = when;
    const orders = world.read("orders");
    const row = orders?.t === "list" ? orders.xs[0] : undefined;
    expect(row?.t === "rec" && field(row, "total")).toEqual({ t: "money", cents: 1299n, cur: "EUR" });
    expect(row?.t === "rec" && field(row, "lines")).toEqual({ t: "list", xs: [] });
    expect(row?.t === "rec" && field(row, "cents")).toBeUndefined();
    const broken = { records: world.header.records.map((record) => ({ ...record, hash: "nope" })) };
    expect(() => new World(load(source), broken)).toThrow();
    expect(() => new World(load(source), { records: [{ name: "Order", version: 1, hash: "" }] })).not.toThrow();
    expect(() => new World(load(source), { records: [{ name: "Order", version: 9, hash: "" }] })).toThrow();
  });

  test("forget removes a personal value and leaves the rest", () => {
    const source = `
      record Customer {
        id: Id
        personal name of id: Text
        city: Text
      }
      shared customers = []
      effect join(personal name of caller: Text) {
        allow anyone
        customers[caller] <- Customer { id: caller, name: name, city: "Rome" }
      }
      effect forget_me() {
        allow anyone
        forget caller
      }
      screen Page { text "x" }
    `;
    const world = new World(load(source));
    expect(world.call("join", "anna", [vtext("Ada")]).ok).toBe(true);
    expect(world.call("join", "bob", [vtext("Bob")]).ok).toBe(true);
    const anna = world.session("anna");
    const bob = world.session("bob");
    const row = (id: Value) => {
      const list = world.read("customers");
      return list?.t === "list" ? list.xs.find((item) => equal(reveal(field(item, "id")) ?? { t: "none" }, id)) : undefined;
    };
    expect(field(row(anna)!, "name")?.t).toBe("personal");
    world.call("forget_me", "anna");
    expect(field(row(anna)!, "name")).toEqual({ t: "forgotten" });
    expect(reveal(field(row(anna)!, "city"))).toEqual(vtext("Rome"));
    expect(field(row(bob)!, "name")?.t).toBe("personal");
    const leaked = (value: Value): boolean => {
      if (value.t === "personal") return equal(value.subject, anna);
      if (value.t === "list") return value.xs.some(leaked);
      if (value.t === "rec") return value.f.some((pair) => leaked(pair[1]));
      return false;
    };
    expect(world.log.some((event) => leaked(event.writes) || leaked(event.args))).toBe(false);
  });

  test("personal marks are checked before the program runs", () => {
    expect(() =>
      load(`
        effect bad(personal name of owner: Text) {
          allow anyone
          name <- name
        }
        screen Page { text "x" }
      `),
    ).toThrow(CompileError);
    expect(() =>
      load(`
        shared published = ""
        effect leak(personal name of caller: Text) {
          allow anyone
          published <- name
        }
        screen Page { text "x" }
      `),
    ).toThrow(CompileError);
    expect(() =>
      load(`
        record Order { id: Id }
        migrate Order 1 -> 3 { Order { id: id } }
        screen Page { text "x" }
      `),
    ).toThrow(CompileError);
  });
});

describe("time and gates", () => {
  const source = `
    enum State { Held Paid }
    record Order { id: Id, owner: Id, total: Money[eur], state: State }
    shared orders = []
    shared ticks = 0
    shared paid = 0
    secret stripe_secret = env("STRIPE_SECRET")
    gate stripe secret stripe_secret key event: Text {
      settled(id: Id)
    }
    every 1.day { reconcile() }
    effect hold() {
      allow anyone
      let id = Id.new()
      orders[id] <- Order { id: id, owner: caller, total: 0 eur, state: Held }
      after 15.min expire(id)
      id
    }
    effect pay(id: Id) {
      allow orders[id] is some(held) and held.owner == caller
      stop expire(id)
      orders[id].state <- Paid
    }
    effect expire(id: Id) {
      allow caller == clock
      if orders[id] is some(order) {
        if order.state is Held {
          drop orders[id]
        }
      }
    }
    effect reconcile() {
      allow caller == clock
      ticks <- ticks + 1
    }
    effect settled(id: Id) {
      allow caller == stripe
      paid <- paid + 1
    }
    test "a hold expires if it stays held" {
      session anna
      let id = hold() as anna
      at 15.min {
        expect orders[id] is none
      }
    }
    test "pay stops the expiry" {
      session anna
      let id = hold() as anna
      pay(id) as anna
      at 15.min {
        expect orders[id] is some(order)
      }
    }
    test "every day reconciles" {
      at 1.day { expect ticks == 1 }
      at 1.day { expect ticks == 2 }
    }
    test "stripe delivers once" {
      session anna
      let id = hold() as anna
      gate stripe key "evt_1" { settled(id) }
      gate stripe key "evt_1" { settled(id) }
      expect history.of(settled) == 1
      expect paid == 1
    }
    screen Page { text "x" }
  `;

  test("deadlines, clocks and gates", () => {
    expect(new World(load(source)).runTests()).toEqual([]);
  });
});

describe("disk log", () => {
  test("a reloaded log keeps the stock and the account", async () => {
    const source = await Bun.file("examples/stock/stock.sky").text();
    const world = new World(example("stock"));
    const anna = world.bind("anna", "tok");
    world.call("buy", "anna");
    world.call("buy", "anna");
    const again = new World(load(source));
    again.loadLog(world.exportLog());
    expect(equal(again.read("stock")!, vint(3))).toBe(true);
    expect(again.seq).toBe(world.seq);
    expect(equal(again.account("tok"), anna)).toBe(true);
    const fresh = again.session("new");
    expect(equal(fresh, anna)).toBe(false);
  });

  test("a deadline survives the reload", () => {
    const source = `
      shared stock = 1
      effect later() {
        allow caller == clock
        stock <- 0
      }
      effect arm() {
        allow anyone
        after 15.min later()
      }
      effect disarm() {
        allow anyone
        stop later()
      }
      screen Page { text "{stock}" }
    `;
    const armed = new World(load(source));
    armed.call("arm", "anna");
    const loaded = new World(load(source));
    loaded.loadLog(armed.exportLog());
    expect(loaded.pending).toHaveLength(1);
    loaded.advance(15 * 60 * 1000);
    expect(equal(loaded.read("stock")!, vint(0))).toBe(true);
    const stopped = new World(load(source));
    stopped.call("arm", "anna");
    stopped.call("disarm", "anna");
    const quiet = new World(load(source));
    quiet.loadLog(stopped.exportLog());
    expect(quiet.pending).toHaveLength(0);
  });

  test("an older program cannot open a newer log", () => {
    const current = `
      record Order { id: Id, owner: Id }
      migrate Order 1 -> 2 { Order { id: id, owner: owner } }
      shared n = 0
      screen Page { text "x" }
    `;
    const bytes = new World(load(current)).exportLog();
    const older = `
      record Order { id: Id, owner: Id }
      shared n = 0
      screen Page { text "x" }
    `;
    expect(() => new World(load(older)).loadLog(bytes)).toThrow();
  });

  test("a commit appends one event instead of rewriting the file", async () => {
    const source = await Bun.file("examples/stock/stock.sky").text();
    const path = join(tmpdir(), `skelpy-log-${Date.now()}`);
    const world = new World(example("stock"));
    world.store = (bytes) => writeFileSync(path, bytes);
    world.append = (bytes) => {
      const fd = openSync(path, "a");
      try {
        writeSync(fd, bytes);
        fsyncSync(fd);
      } finally {
        closeSync(fd);
      }
    };
    world.call("buy", "anna");
    const first = statSync(path).size;
    world.call("buy", "anna");
    const second = statSync(path).size;
    world.call("buy", "anna");
    const third = statSync(path).size;
    expect(third - second).toBeLessThan(first);
    expect(third - second).toBe(second - first);
    const again = new World(load(source));
    again.loadLog(new Uint8Array(readFileSync(path)));
    expect(equal(again.read("stock")!, vint(2))).toBe(true);
  });

  test("a torn tail is dropped and the last whole event remains", async () => {
    const source = await Bun.file("examples/stock/stock.sky").text();
    const path = join(tmpdir(), `skelpy-torn-${Date.now()}`);
    const world = new World(example("stock"));
    world.store = (bytes) => writeFileSync(path, bytes);
    world.append = (bytes) => {
      const fd = openSync(path, "a");
      try {
        writeSync(fd, bytes);
      } finally {
        closeSync(fd);
      }
    };
    world.call("buy", "anna");
    world.call("buy", "anna");
    const whole = new Uint8Array(readFileSync(path));
    for (const cut of [1, 7, 40]) {
      const torn = whole.slice(0, whole.length - cut);
      writeFileSync(path, torn);
      const loaded = new World(load(source));
      const end = loaded.loadLog(new Uint8Array(readFileSync(path)));
      expect(end).toBeLessThan(torn.length);
      expect(equal(loaded.read("stock")!, vint(4))).toBe(true);
      trimFile(path, end);
      const kept = new World(load(source));
      const again = kept.loadLog(new Uint8Array(readFileSync(path)));
      expect(again).toBe(statSync(path).size);
      expect(equal(kept.read("stock")!, vint(4))).toBe(true);
    }
  });

  test("every prefix keeps the last whole event", async () => {
    const prog = example("stock");
    const path = join(tmpdir(), `skelpy-every-${Date.now()}`);
    const world = new World(prog);
    world.store = (bytes) => writeFileSync(path, bytes);
    world.append = (bytes) => {
      const fd = openSync(path, "a");
      try {
        writeSync(fd, bytes);
      } finally {
        closeSync(fd);
      }
    };
    const marks: { size: number; stock: bigint }[] = [{ size: 0, stock: 5n }];
    world.call("buy", "anna");
    marks.push({ size: statSync(path).size, stock: 4n });
    world.call("buy", "anna");
    marks.push({ size: statSync(path).size, stock: 3n });
    const whole = new Uint8Array(readFileSync(path));
    for (let n = 0; n <= whole.length; n++) {
      let stock = 5n;
      for (const mark of marks) if (mark.size <= n && mark.size > 0) stock = mark.stock;
      const loaded = new World(prog);
      loaded.loadLog(whole.slice(0, n));
      expect(equal(loaded.read("stock")!, vint(stock))).toBe(true);
    }
  });

  test("a broken record with bytes after it is kept and reported", async () => {
    const source = await Bun.file("examples/stock/stock.sky").text();
    const path = join(tmpdir(), `skelpy-mid-${Date.now()}`);
    const world = new World(example("stock"));
    world.store = (bytes) => writeFileSync(path, bytes);
    world.append = (bytes) => {
      const fd = openSync(path, "a");
      try {
        writeSync(fd, bytes);
      } finally {
        closeSync(fd);
      }
    };
    world.call("buy", "anna");
    const first = statSync(path).size;
    world.call("buy", "anna");
    const whole = new Uint8Array(readFileSync(path));
    const flipped = whole.slice();
    flipped[first - 1] ^= 0xff;
    writeFileSync(path, flipped);
    expect(() => attachLog(new World(load(source)), path)).toThrow(/unreadable log record/);
    expect(statSync(path).size).toBe(flipped.length);
    expect(existsSync(`${path}.tail`)).toBe(false);
    expect(Buffer.from(readFileSync(path)).equals(Buffer.from(flipped))).toBe(true);
  });

  test("a torn tail is cut, and kept nowhere", async () => {
    const source = await Bun.file("examples/stock/stock.sky").text();
    const path = join(tmpdir(), `skelpy-tail-${Date.now()}`);
    const world = new World(example("stock"));
    world.store = (bytes) => writeFileSync(path, bytes);
    world.append = (bytes) => {
      const fd = openSync(path, "a");
      try {
        writeSync(fd, bytes);
      } finally {
        closeSync(fd);
      }
    };
    world.call("buy", "anna");
    world.call("buy", "anna");
    const whole = new Uint8Array(readFileSync(path));
    const damaged = whole.slice(0, whole.length - 40);
    writeFileSync(path, damaged);
    const loaded = new World(load(source));
    attachLog(loaded, path);
    // A frame that a crash cut was never acknowledged, and a copy of its bytes would be out of the reach of forget.
    const kept = new Uint8Array(readFileSync(path));
    expect(kept.length).toBeLessThan(damaged.length);
    expect(Buffer.from(damaged.subarray(0, kept.length)).equals(Buffer.from(kept))).toBe(true);
    expect(existsSync(`${path}.tail`)).toBe(false);
    expect(equal(loaded.read("stock")!, vint(4))).toBe(true);
  });

  test("a trimmed tail is reported at startup and by skelpy call", async () => {
    const source = await Bun.file("examples/stock/stock.sky").text();
    const dir = mkdtempSync(join(tmpdir(), "skelpy-warn-"));
    const sky = join(dir, "stock.sky");
    writeFileSync(sky, source);
    const path = `${sky}.log`;
    const world = new World(example("stock"));
    world.store = (bytes) => writeFileSync(path, bytes);
    world.append = (bytes) => {
      const fd = openSync(path, "a");
      try {
        writeSync(fd, bytes);
      } finally {
        closeSync(fd);
      }
    };
    world.call("buy", "anna");
    world.call("buy", "anna");
    const whole = new Uint8Array(readFileSync(path));
    const flipped = whole.slice();
    flipped[flipped.length - 1] ^= 0xff;
    writeFileSync(path, flipped);
    const warnings: string[] = [];
    const previous = console.warn;
    console.warn = (line?: unknown) => {
      warnings.push(String(line));
    };
    const server = serveMoved(source, { file: sky, port: 0 });
    console.warn = previous;
    server.stop(true);
    const line = warnings.find((item) => item.startsWith("log:"));
    expect(line).toBe(logCutLine({ bytes: flipped.length - new Uint8Array(readFileSync(path)).length, events: 1 }));
    expect(line).toContain("lost 1 event");
    writeFileSync(path, flipped);
    const proc = Bun.spawnSync([process.execPath, join(import.meta.dir, "../src/serve/cli.ts"), "call", "buy", sky], {
      cwd: join(import.meta.dir, ".."),
      stdout: "pipe",
      stderr: "pipe",
    });
    expect(new TextDecoder().decode(proc.stdout)).toBe("ok\n");
    expect(new TextDecoder().decode(proc.stderr)).toContain(line!);
  });

  test("commits removed from the file are counted", async () => {
    const source = await Bun.file("examples/stock/stock.sky").text();
    const dir = mkdtempSync(join(tmpdir(), "skelpy-gap-"));
    const sky = join(dir, "stock.sky");
    writeFileSync(sky, source);
    const world = new World(example("stock"));
    attachLog(world, `${sky}.log`, { store: "file" });
    world.call("buy", "anna");
    world.call("buy", "anna");
    const kept = statSync(`${sky}.log`).size;
    world.call("buy", "anna");
    world.call("buy", "anna");
    const fd = openSync(`${sky}.log`, "r+");
    try {
      ftruncateSync(fd, kept);
    } finally {
      closeSync(fd);
    }
    // The server stops, as a crash would stop it, and the next one opens the log.
    world.closeLog?.();
    const again = new World(load(source));
    const cut = attachLog(again, `${sky}.log`);
    expect(cut).toEqual({ bytes: 0, events: 2 });
    expect(again.log).toHaveLength(2);
    expect(equal(again.read("stock")!, vint(3))).toBe(true);
  });

  test("commits that are ready together share one fsync", async () => {
    const path = join(tmpdir(), `skelpy-sync-${Date.now()}`);
    replaceFile(path, new Uint8Array([1, 2, 3, 4]));
    const log = openLog(path);
    log.adopt(4);
    log.write(new Uint8Array([5]));
    log.write(new Uint8Array([6, 7]));
    await Promise.all([log.synced(), log.synced()]);
    expect(log.syncs).toBe(1);
    expect(new Uint8Array(readFileSync(path))).toEqual(new Uint8Array([1, 2, 3, 4, 5, 6, 7]));
    log.close();
  });

  test("a copied log stays when the live log moves on", async () => {
    const path = join(tmpdir(), `skelpy-copy-${Date.now()}`);
    const world = new World(example("stock"));
    world.store = (bytes) => writeFileSync(path, bytes);
    world.append = (bytes) => {
      const fd = openSync(path, "a");
      try {
        writeSync(fd, bytes);
      } finally {
        closeSync(fd);
      }
    };
    world.call("buy", "anna");
    const backup = `${path}.bak`;
    // A copy is kept in SQLite, and holds the events of the log, which is the file of 0.3 here.
    expect(copyLog(path, backup)).toEqual({ bytes: statSync(backup).size, path: backup });
    const kept = readLogBytes(backup);
    expect(kept).toEqual(new Uint8Array(readFileSync(path)));
    world.call("buy", "anna");
    expect(readLogBytes(backup)).toEqual(kept);
    expect(statSync(path).size).toBeGreaterThan(kept.length);
    // A copy goes into a folder by the log's name, replaces a log, and never anything else.
    const into = mkdtempSync(join(tmpdir(), "skelpy-copy-into-"));
    expect(copyLog(path, into).path).toBe(join(into, basename(path)));
    expect(copyLog(path, backup).path).toBe(backup);
    const program = join(into, "app.sky");
    writeFileSync(program, "screen Page { text \"x\" }\n");
    expect(() => copyLog(path, program)).toThrow(/is not a log/);
    expect(readFileSync(program, "utf8")).toContain("screen Page");
    expect(() => copyLog(path, path)).toThrow(/the log itself/);
    expect(readdirSync(into).filter((name) => name.endsWith(".tmp") || name.endsWith(".copy"))).toEqual([]);
  });
});

describe("packages", () => {
  test("package, add and publish use json", () => {
    const root = mkdtempSync(join(tmpdir(), "skelpy-pkg-"));
    const created = createPackage(root, "shop.price");
    const manifest = JSON.parse(readFileSync(join(created, "sky.json"), "utf8")) as { name: string; version: string };
    expect(manifest).toEqual({ name: "shop.price", version: "0.1.0" });
    expect(existsSync(join(created, "sky.toml"))).toBe(false);
    writeFileSync(
      join(created, "lib.sky"),
      `export pure format(value: Money[eur]) -> Text {\n  "price"\n}\n`,
    );
    writeFileSync(join(created, "Price.skyview"), "<skelpy setup>\n  props(value: Money[eur])\n</skelpy>\n\n<template>\n  <span>{value}</span>\n</template>\n");
    const app = join(root, "app");
    mkdirSync(app);
    const added = addPackage(app, created);
    const appManifest = JSON.parse(readFileSync(join(app, "sky.json"), "utf8")) as { require: Record<string, string> };
    const lock = JSON.parse(readFileSync(join(app, "sky.lock.json"), "utf8")) as { packages: Record<string, { hash: string }> };
    expect(appManifest.require["shop.price"]).toBe("0.1.0");
    expect(lock.packages["shop.price"]?.hash).toBe(added.hash);
    expect(JSON.stringify(lock).includes("\\\\")).toBe(false);
    writeFileSync(join(app, "sky.json"), JSON.stringify({ ...appManifest, main: "app.sky" }));
    writeFileSync(join(app, "Page.skyview"), `<skelpy setup screen home>\n  use shop.price.Price\n  use shop.price { format }\n</skelpy>\n\n<template>\n  <main>\n    <Price :value="1 eur" />\n    <p>{format(1 eur)}</p>\n  </main>\n</template>\n`);
    const source = "";
    const program = resolveProgram(source, app, "app.sky");
    expect(program.pures.has("shop.price.format")).toBe(true);
    const main = [...program.screens.values()][0]!.ui[0]!;
    // The component is put in its place, with what it was given.
    const given = main.k === "el" ? main.children[0] : undefined;
    expect(given?.k).toBe("given");
    expect(given?.k === "given" && given.children[0]?.k).toBe("el");
    writeFileSync(join(app, "packages", "shop.price", "lib.sky"), "export pure format(value: Money[eur]) -> Text { \"other\" }\n");
    expect(() => resolveProgram(source, app, "app.sky")).toThrow();
    publishPackage(created);
    const signed = readFileSync(join(created, "lib.sky"), "utf8");
    // A component taken away breaks those who use it.
    rmSync(join(created, "Price.skyview"));
    writeFileSync(join(created, "sky.json"), JSON.stringify({ name: "shop.price", version: "0.1.1" }));
    expect(() => publishPackage(created)).toThrow();
    writeFileSync(join(created, "sky.json"), JSON.stringify({ name: "shop.price", version: "0.2.0" }));
    writeFileSync(join(created, "lib.sky"), `${signed}\nexport pure extra() -> Int { 1 }\n`);
    writeFileSync(join(created, "Price.skyview"), "<skelpy setup>\n  props(value: Money[eur])\n</skelpy>\n\n<template>\n  <span>{value}</span>\n</template>\n");
    expect(publishPackage(created).some((item) => item.name === "extra")).toBe(true);
  });

  test("a package cannot own shared state", () => {
    const root = mkdtempSync(join(tmpdir(), "skelpy-pkg-"));
    const created = createPackage(root, "shop.bad");
    writeFileSync(join(created, "lib.sky"), "export pure ok() -> Int { 1 }\nshared stock = 1\n");
    const app = join(root, "app");
    mkdirSync(app);
    expect(() => addPackage(app, created)).toThrow(/a package cannot declare shared/);
    expect(existsSync(join(app, "packages"))).toBe(false);
    expect(existsSync(join(app, "sky.lock.json"))).toBe(false);
  });
});

describe("declassify", () => {
  const source = `
    record Customer {
      id: Id
      city: Text
      personal spent of id: Money[eur]
    }
    shared customers = []
    shared published = 0 eur
    effect add(city: Text, spent: Money[eur]) {
      allow anyone
      let id = Id.new()
      customers[id] <- Customer { id: id, city: city, spent: spent }
    }
    effect publish_total() locks customers {
      allow caller == operator
      let n = sum(customers, 0 eur) { customer in customer.spent }
      published <- declassify(n)
    }
    effect publish_city() locks customers {
      allow caller == operator
      published <- declassify(sum(customers, 0 eur) { customer in
        if customer.city == "rome" {
          customer.spent
        } else {
          0 eur
        }
      })
    }
    screen Page { text "{published}" }
  `;

  test("an operator publishes a personal total", () => {
    const plain = `
      effect publish_plain() locks customers {
        allow caller == operator
        let n = count(customers) { customer in customer.city == "rome" }
        published <- declassify(n)
      }
      screen Page { text "x" }
    `;
    expect(() => load(plain)).toThrow(CompileError);
    const world = new World(load(source));
    world.declassifyMin = 2;
    world.declassifyEvery = 0;
    expect(world.call("publish_total", "anna").failure).toBe("forbidden");
    world.call("add", "anna", [vtext("rome"), { t: "money", cents: 100n, cur: "EUR" }]);
    const early = world.call("publish_total", "operator", [], world.operatorId);
    expect(early).toEqual({ ok: false, failure: "too_few" });
    expect(world.log.some((event) => event.name === "publish_total")).toBe(false);
    world.call("add", "anna", [vtext("milan"), { t: "money", cents: 250n, cur: "EUR" }]);
    const published = world.call("publish_total", "operator", [], world.operatorId);
    expect(published.ok).toBe(true);
    expect(equal(world.read("published")!, { t: "money", cents: 350n, cur: "EUR" })).toBe(true);
    expect(field(world.log.at(-1)!.declassify, "rows")).toEqual(vint(2));
    // The same rows again would say nothing new, and a total that differs by fewer rows than the least would say them.
    expect(world.call("publish_total", "operator", [], world.operatorId)).toEqual({ ok: false, failure: "too_few" });
    world.call("add", "anna", [vtext("rome"), { t: "money", cents: 40n, cur: "EUR" }]);
    expect(world.call("publish_total", "operator", [], world.operatorId)).toEqual({ ok: false, failure: "too_few" });
    world.call("add", "anna", [vtext("rome"), { t: "money", cents: 10n, cur: "EUR" }]);
    world.declassifyEvery = 100_000;
    expect(world.call("publish_total", "operator", [], world.operatorId)).toEqual({ ok: false, failure: "quota" });
    expect(equal(world.read("published")!, { t: "money", cents: 350n, cur: "EUR" })).toBe(true);
  });

  test("a non personal condition counts only the rows that were read", () => {
    const world = new World(load(source));
    world.declassifyMin = 2;
    world.declassifyEvery = 0;
    world.call("add", "anna", [vtext("rome"), { t: "money", cents: 100n, cur: "EUR" }]);
    world.call("add", "anna", [vtext("milan"), { t: "money", cents: 900n, cur: "EUR" }]);
    expect(world.call("publish_city", "operator", [], world.operatorId).failure).toBe("too_few");
    world.declassifyMin = 1;
    expect(world.call("publish_city", "operator", [], world.operatorId).ok).toBe(true);
    expect(equal(world.read("published")!, { t: "money", cents: 100n, cur: "EUR" })).toBe(true);
  });
});

describe("the remaining v1 edges", () => {
  test("a repeated call id does not apply twice", async () => {
    const world = new World(example("stock"));
    expect(world.call("buy", "anna", [], undefined, "c1").ok).toBe(true);
    expect(world.call("buy", "anna", [], undefined, "c1").ok).toBe(true);
    expect(equal(world.read("stock")!, vint(4))).toBe(true);
    world.queueCap = 0;
    expect(world.call("buy", "anna", [], undefined, "busy").failure).toBe("busy");
    expect(world.call("buy", "anna", [], undefined, "busy").failure).toBe("busy");
    world.queueCap = 64;
    expect(world.call("buy", "anna", [], undefined, "busy").ok).toBe(true);
    expect(equal(world.read("stock")!, vint(3))).toBe(true);
  });

  test("quota, secrets, tells and indexes", () => {
    const source = `
      secret db = connect("memory://app")
      shared stock = 5
      shared published = 0
      shared orders = []
      effect buy() {
        allow anyone
        stock <- stock - 1
      }
      effect charge(db: secret, total: Int) {
        allow anyone
        published <- total
      }
      effect hold() {
        allow anyone
        let id = Id.new()
        orders[id] <- id
        tell go Detail(id)
        tell scroll "top"
        tell back
        tell download "report.txt"("the text")
        after 1.min expire()
        id
      }
      effect expire() {
        allow caller == clock
        stock <- 0
      }
      screen Detail(id: Id) { text "{id}" }
      screen Page { text "{stock}" }
    `;
    expect(() => load(`shared price = 1 eur\neffect bad() {\n allow anyone\n price <- price / 2\n}\nscreen Page { text "x" }`)).toThrow(CompileError);
    expect(() => load(`record Node { child: Node }\nscreen Page { text "x" }`)).toThrow(CompileError);
    expect(() => load(`shared orders = []\nscreen Page { text "{orders[0]}" }`)).toThrow(CompileError);
    const world = new World(load(source));
    world.callQuota = 1;
    expect(world.call("buy", "anna").ok).toBe(true);
    expect(world.call("buy", "anna").failure).toBe("quota");
    // A quota is a rate: an hour later the caller may call again.
    world.callQuota = 10;
    world.advance(3_600_000);
    // The server gives the secret; a caller sends only the other arguments, and one that sends a secret is refused.
    const secret = world.secrets.get("db")!;
    expect(world.call("charge", "anna", [vint(4)]).ok).toBe(true);
    expect(world.call("charge", "anna", [secret, vint(4)]).failure).toBe("unavailable");
    const buy = world.log[0]!;
    expect(buy.reads.t === "list" && buy.reads.xs.map((item) => field(item, "name"))).toEqual([vtext("stock")]);
    const logged = world.log.at(-1)!;
    expect(logged.args.t === "list" && logged.args.xs).toHaveLength(1);
    expect(logged.reads.t === "list" && logged.reads.xs).toHaveLength(0);
    const stockWrite = field(logged.writes, "published");
    expect(field(stockWrite!, "before")).toEqual(vint(0));
    expect(field(stockWrite!, "after")).toEqual(vint(4));
    world.call("hold", "anna");
    // `tell go Detail(id)` from Detail is another place, so `tell back` comes back to the one before, without an id.
    expect(world.screen).toBe("Detail");
    expect(world.screenArgs).toHaveLength(0);
    expect(world.tells.map((tell) => tell.op)).toEqual(["go", "scroll", "back", "download"]);
    world.afterQuota = 0;
    world.callQuota = 10;
    expect(world.call("hold", "anna").failure).toBe("quota");
  });

  test("an expired gate key is unavailable", () => {
    const source = `
      secret stripe_secret = env("STRIPE_SECRET")
      gate stripe secret stripe_secret key event: Text { settled(id: Id) }
      shared paid = 0
      effect settled(id: Id) {
        allow caller == stripe
        paid <- paid + 1
      }
      test "deliver" {
        session anna
        gate stripe key "evt" { settled(anna) }
      }
      screen Page { text "x" }
    `;
    const world = new World(load(source));
    world.execTest(world.prog.tests[0]!.body);
    expect(equal(world.read("paid")!, vint(1))).toBe(true);
    world.gateKeyTtl = 5;
    world.advance(10);
    world.execTest(world.prog.tests[0]!.body);
    expect(world.lastOutcome.failure).toBe("unavailable");
    expect(equal(world.read("paid")!, vint(1))).toBe(true);
  });

  test("a signed operator call rejects a reused nonce", () => {
    const source = `shared stock = 1\neffect ping() {\n allow caller == operator\n stock <- 2\n}\nscreen Page { text "x" }\n`;
    const world = new World(load(source));
    world.operatorKeys = [{ id: "op", secret: "key", active: true }];
    const stamp = (nonce: string, time = world.time) => ({
      key: "op",
      nonce,
      time,
      signature: createHmac("sha256", "key").update(operatorText("ping", [], time, nonce)).digest("hex"),
    });
    expect(world.call("ping", "operator", [], world.operatorId, undefined, stamp("n1")).ok).toBe(true);
    expect(world.call("ping", "operator", [], world.operatorId, undefined, stamp("n1")).failure).toBe("forbidden");
    // A stamp signs the arguments too: the same stamp for other arguments is refused.
    expect(world.call("ping", "operator", [vint(1)], world.operatorId, undefined, stamp("n3")).failure).toBe("forbidden");
    world.operatorKeys[0]!.active = false;
    expect(world.call("ping", "operator", [], world.operatorId, undefined, stamp("n2")).failure).toBe("forbidden");
  });
});

describe("the rest of v1", () => {
  test("a screen allow is the full record, and back returns only when it may", () => {
    const source = `
      record Order { id: Id, owner: Id, note: Text }
      view Shelf(Order) { allow anyone, id }
      shared orders = []
      shared stock = 5
      screen Page { text "{stock}" }
      screen Detail(id: Id) sees Shelf {
        allow orders[id] is some(held) and held.owner == caller
        text "detail"
      }
      effect stamp() {
        allow anyone
        let id = Id.new()
        orders[id] <- Order { id: id, owner: caller, note: "secret" }
        id
      }
      effect open(id: Id) {
        allow anyone
        tell go Detail(id)
      }
      effect buygo(id: Id) {
        allow anyone
        stock <- stock - 1
        tell go Detail(id)
      }
    `;
    const world = new World(load(source));
    const made = world.call("stamp", "anna");
    const id = made.ok ? made.result : { t: "none" as const };
    expect(world.call("open", "anna", [id]).ok).toBe(true);
    expect(world.sessions.get("anna")!.screen).toBe("Detail");
    expect(world.call("open", "luigi", [id]).ok).toBe(true);
    expect(world.sessions.get("luigi")!.screen).toBe("Page");
    expect(world.call("buygo", "luigi", [id]).ok).toBe(true);
    expect(equal(world.read("stock")!, vint(4))).toBe(true);
    expect(world.sessions.get("luigi")!.screen).toBe("Page");
    expect(world.back("anna")).toBe(true);
    expect(world.sessions.get("anna")!.screen).toBe("Page");
    expect(world.back("anna")).toBe(false);
    const snap = world.snapshot("anna");
    const rows = field(field(snap, "env") ?? { t: "none" }, "note");
    expect(rows).toBeUndefined();
  });

  test("layer closes before the screen, and scroll keeps only the window", () => {
    const source = `
      record Order {
        id: Id
      }
      view Line(Order) {
        allow anyone
        id
      }
      shared orders: List[Order] = []
      flow rows(orders) as Line limit 1
      screen Page sees Line {
        local open = true
        if open {
          layer { text "box" }
        }
        scroll {
          table {
            for item in rows key item.id {
              row { cell { text "{item.id}" } }
            }
          }
        }
      }
      effect shut() {
        allow anyone
        tell back
      }
    `;
    const world = new World(load(source));
    const screen = [...world.prog.screens.values()][0]!;
    expect(elements(screen.ui).some((el) => el.scroll === "rows")).toBe(true);
    world.call("shut", "anna");
    expect(world.sessions.get("anna")!.locals.get("open")).toEqual({ t: "bool", v: false });
    expect(world.sessions.get("anna")!.screen).toBe("Page");
    world.shared.set("orders", { t: "list", xs: [rec({ id: vint(1) }), rec({ id: vint(2) }), rec({ id: vint(3) })] });
    world.setScroll("anna", "rows", 1);
    const env = field(world.snapshot("anna"), "env");
    const rows = env?.t === "rec" ? field(env, "rows") : undefined;
    expect(rows?.t === "list" && rows.xs.length).toBe(1);
    expect(rows?.t === "list" && field(rows.xs[0]!, "id")).toEqual(vint(2));
  });

  test("live generation, precise patch cost, ceilings and a dropped connection", () => {
    const source = `
      secret db = connect("memory://app")
      shared stock = 5
      shared found = []
      effect search() {
        allow anyone
        stock <- stock - 1
      }
      effect lookup(id: Id) -> List {
        allow anyone
        let rows = db.query("insert into item (id) values ($1)", id)
        rows
      }
      effect load(id: Id) -> List {
        allow anyone
        let rows = db.query("select id from item where id = $1", id)
        rows
      }
      screen Page {
        input q check shown hint "required" live 300.ms -> search() else search()
        text "{stock}"
      }
      pure shown() -> Bool { true }
      pure hidden() -> Int { 2 }
    `;
    expect(() => load(`secret db = connect("x")\neffect bad(id: Id) {\n allow anyone\n id <- db.query("select " + id)\n}\nscreen Page { text "x" }`)).toThrow(CompileError);
    expect(() => load(`shared orders = []\nflow rows(orders) limit 101\nscreen Page { text "x" }`)).toThrow(CompileError);
    const world = new World(load(source));
    // The input's check is the condition its call waits on, and its hint a text shown while it does not hold.
    const ui = [...world.prog.screens.values()][0]!.ui;
    const input = elements(ui).find((el) => el.tag === "input")!;
    expect(input.on[0]?.when && JSON.stringify(input.on[0].when)).toContain('"shown"');
    expect(JSON.stringify(ui, (_k, v) => (typeof v === "bigint" ? String(v) : v))).toContain('"required"');
    world.noteLive("anna", "q", 2n);
    expect(world.call("search", "anna", [], undefined, undefined, undefined, { field: "q", gen: 1n }).ok).toBe(true);
    expect(world.log).toHaveLength(0);
    expect(world.call("search", "anna", [], undefined, "new", undefined, { field: "q", gen: 2n }).ok).toBe(true);
    expect(world.log).toHaveLength(1);
    const snap = world.snapshot("anna", false);
    expect(field(snap, "fields")).toEqual({ t: "list", xs: [vtext("stock")] });
    expect(field(snap, "effects")).toEqual({ t: "list", xs: [vtext("search")] });
    const full = world.snapshot("anna");
    const pures = field(full, "pures");
    expect(pures?.t === "list" && pures.xs.map((item) => field(item, "name"))).toEqual([vtext("shown")]);
    world.patchMax = 1;
    expect(world.call("search", "anna", [], undefined, "huge").reject).toBe("unavailable");
    expect(equal(world.read("stock")!, vint(4))).toBe(true);
    world.patchMax = 65_536;
    world.flowCap = 1;
    const id = world.session("anna");
    // A query waits on something outside, so the effect that makes it gives its rows and writes nothing.
    const inserted = world.call("lookup", "anna", [id]).result;
    expect(inserted?.t === "list" && inserted.xs).toHaveLength(1);
    expect(inserted?.t === "list" && equal(field(inserted.xs[0]!, "id")!, id)).toBe(true);
    const one = world.call("load", "anna", [id]).result;
    expect(one?.t === "list" && one.xs).toHaveLength(1);
    const none = world.call("load", "anna", [world.session("other")]).result;
    expect(none?.t === "list" && none.xs).toHaveLength(0);
    const logged = JSON.stringify(world.log.at(-1), (_key, value) => (typeof value === "bigint" ? value.toString() : value));
    expect(logged).not.toContain("select");
    expect(logged).not.toContain("insert");
    world.breakSecret("db");
    expect(world.call("lookup", "anna", [id], undefined, "down").reject).toBe("unavailable");
    expect(world.logs.some((line) => line.includes("down"))).toBe(true);
    world.store = () => {
      throw new Error("disk full");
    };
    expect(world.call("search", "anna", [], undefined, "disk").reject).toBe("unavailable");
    expect(world.logs.some((line) => line.includes("disk"))).toBe(true);
    expect(world.log.filter((event) => event.name === "search")).toHaveLength(1);
  });

  test("a gate verifies the body before the effect, and a hot queue waits one second", () => {
    process.env.SKELPY_TEST_STRIPE = "sek";
    const source = `
      secret stripe_secret = env("SKELPY_TEST_STRIPE")
      gate stripe secret stripe_secret key event: Text { settled(id: Text) }
      shared paid = 0
      shared stock = 5
      effect settled(id: Text) {
        allow caller == stripe
        paid <- paid + 1
      }
      effect buy() {
        allow anyone
        stock <- stock - 1
      }
      screen Page { text "{stock}" }
    `;
    const world = new World(load(source));
    const body = JSON.stringify({ key: "evt", call: "settled", args: ["ch_1"] });
    const signature = createHmac("sha256", "sek").update(body).digest("hex");
    expect(world.deliver("stripe", body, "0".repeat(64)).failure).toBe("forbidden");
    expect(world.deliver("stripe", body, "nope").failure).toBe("forbidden");
    expect(world.log).toHaveLength(0);
    expect(world.deliver("stripe", body, signature).ok).toBe(true);
    expect(equal(world.read("paid")!, vint(1))).toBe(true);
    // Sent again, it is the one taken, and runs no more.
    expect(world.deliver("stripe", body, signature).duplicate).toBe(true);
    expect(equal(world.read("paid")!, vint(1))).toBe(true);
    // A body that does not say a call the gate lists, or its arguments, is refused, and says why.
    const wrong = (message: unknown) => {
      const text = JSON.stringify(message);
      return world.deliver("stripe", text, createHmac("sha256", "sek").update(text).digest("hex"));
    };
    expect(wrong({ key: "e2", call: "buy", args: [] }).why).toBe("call is one of settled");
    expect(wrong({ key: "e2", call: "settled", args: [] }).why).toBe("settled takes 1 arguments, 0 given");
    expect(wrong({ call: "settled", args: ["x"] }).why).toBe("key is a text of 1 to 256 characters");
    world.pin("0:stock");
    expect(world.call("buy", "anna").waiting).toBe(true);
    expect(world.log.filter((event) => event.name === "buy")).toHaveLength(0);
    world.time += 1001n;
    world.unpin("0:stock");
    expect(world.lastOutcome.failure).toBe("busy");
    expect(equal(world.read("stock")!, vint(5))).toBe(true);
    const other = new World(load(source));
    other.pin("0:stock");
    expect(other.call("buy", "anna").waiting).toBe(true);
    other.unpin("0:stock");
    expect(equal(other.read("stock")!, vint(4))).toBe(true);
    const held = new World(load(source));
    const keeping = held.call("buy", "anna", [], undefined, "held", undefined, undefined, { keep: true });
    expect(keeping.ok).toBe(true);
    expect(held.call("buy", "luigi").waiting).toBe(true);
    held.time += 1001n;
    held.expireWaits();
    expect(held.lastOutcome.failure).toBe("busy");
    held.unlock(keeping.ok ? keeping.kept : undefined);
    expect(equal(held.read("stock")!, vint(4))).toBe(true);
    const queued = new World(load(source));
    const first = queued.call("buy", "anna", [], undefined, "q1", undefined, undefined, { keep: true });
    expect(first.ok).toBe(true);
    expect(queued.call("buy", "luigi").waiting).toBe(true);
    queued.unlock(first.ok ? first.kept : undefined);
    expect(equal(queued.read("stock")!, vint(3))).toBe(true);
    const slow = new World(load(`shared stock = 5\neffect search() {\n allow anyone\n stock <- stock - 1\n}\nscreen Page { text "{stock}" }\n`));
    expect(slow.call("search", "anna", [], undefined, "a", undefined, { field: "q", gen: 1n }, { park: true }).parked).toBe(true);
    expect(slow.log).toHaveLength(0);
    slow.noteLive("anna", "q", 2n);
    expect(slow.finishFlight("anna", "q").ok).toBe(true);
    expect(slow.log).toHaveLength(0);
    expect(equal(slow.read("stock")!, vint(5))).toBe(true);
    expect(slow.call("search", "anna", [], undefined, "b", undefined, { field: "q", gen: 2n }, { park: true }).parked).toBe(true);
    expect(slow.finishFlight("anna", "q").ok).toBe(true);
    expect(equal(slow.read("stock")!, vint(4))).toBe(true);
  });

  test("a live call holds the queue until it commits", () => {
    const source = `
      shared stock = 5
      effect buy() {
        allow anyone
        stock <- stock - 1
      }
      screen Page { text "{stock}" }
    `;
    const world = new World(load(source));
    const parked = world.call("buy", "anna", [], undefined, "live", undefined, { field: "q", gen: 1n }, { park: true });
    expect(parked.parked).toBe(true);
    expect(world.call("buy", "luigi", [], undefined, "next").waiting).toBe(true);
    expect(world.log).toHaveLength(0);
    expect(equal(world.read("stock")!, vint(5))).toBe(true);
    expect(world.finishFlight("anna", "q").ok).toBe(true);
    expect(world.log).toHaveLength(2);
    expect(equal(world.read("stock")!, vint(3))).toBe(true);
    // A window that closes while its call is held back commits it, and the queue is free.
    world.call("buy", "anna", [], undefined, "last", undefined, { field: "q", gen: 2n }, { park: true });
    expect(world.close("anna")).toBe(true);
    expect(world.log).toHaveLength(3);
    expect(world.call("buy", "luigi", [], undefined, "after").ok).toBe(true);
    expect(equal(world.read("stock")!, vint(1))).toBe(true);
    expect(world.close("luigi")).toBe(false);
  });

  test("patches name the changed row, screens travel apart, and a registry is fetched", async () => {
    const source = `
      record Order { id: Id, total: Int }
      view Shelf(Order) { allow anyone, id, total }
      shared orders = []
      flow rows(orders) as Shelf limit 2
      screen Page sees Shelf {
        text "alpha"
        for item in rows key item.id { text "{item.total}" }
      }
      screen Detail { text "beta" }
    `;
    const world = new World(load(source));
    world.shared.set("orders", { t: "list", xs: [rec({ id: vint(1), total: vint(5) }), rec({ id: vint(2), total: vint(8) })] });
    world.snapshot("anna");
    const orders = world.read("orders");
    if (orders?.t === "list") orders.xs[0] = rec({ id: vint(1), total: vint(9) });
    world.lastChanged = { orders: world.read("orders")! };
    const patch = world.snapshot("anna", false);
    const changed = field(patch, "changed");
    const rows = changed?.t === "rec" ? field(changed, "rows") : undefined;
    expect(rows && isDelta(rows)).toBe(true);
    if (rows && isDelta(rows)) {
      const merged = applyDelta({ t: "list", xs: [rec({ id: vint(1), total: vint(5) }), rec({ id: vint(2), total: vint(8) })] }, rows);
      expect(merged.t === "list" && field(merged.xs[0]!, "total")).toEqual(vint(9));
    }
    // A row put among the others, or rows in another order, come to the window where the list holds them.
    const row = (id: bigint) => rec({ id: vint(id), total: vint(id) });
    const three = { t: "list" as const, xs: [row(1n), row(3n)] };
    const ids = (list: Value) => (list.t === "list" ? list.xs.map((one) => field(one, "id")) : []);
    for (const next of [[row(1n), row(2n), row(3n)], [row(3n), row(1n)], [row(1n), row(3n), row(4n)]]) {
      const after = { t: "list" as const, xs: next };
      expect(ids(applyDelta(three, rowDelta(three, after)))).toEqual(ids(after));
    }
    expect(field(rowDelta(three, { t: "list", xs: [row(1n), row(3n), row(4n)] }), "order")).toBeUndefined();
    const dir = mkdtempSync(join(tmpdir(), "skelpy-screens-"));
    writeScreens(dir, world);
    const page = decode(new Uint8Array(readFileSync(join(dir, "Page.bin"))));
    const detail = decode(new Uint8Array(readFileSync(join(dir, "Detail.bin"))));
    expect(show(page)).toContain("alpha");
    expect(show(page)).not.toContain("beta");
    expect(show(detail)).toContain("beta");
    expect(sessionCookie("tok")).toBe("skelpy=tok; HttpOnly; Secure; SameSite=Lax; Path=/");
    expect(slowLink).toEqual({ latencyMs: 300, bandBytes: 256, tickMs: 250 });
    const slowWorld = new World(load(`shared stock = 1\nscreen Page {\n presence typing = false\n text "{stock}"\n}\n`));
    const bulky = rec({ changed: rec({ typing: vtext("x".repeat(400)), stock: vint(1) }) });
    const thinned = thin(slowWorld, bulky);
    const kept = field(thinned, "changed");
    expect(field(kept, "typing")).toBeUndefined();
    expect(field(kept, "stock")).toEqual(vint(1));
    expect(pointerGestures.hover).toBeNull();
    expect(pointerGestures.press).toBe("pointerdown");
    expect(pointerGestures.drag).toBe("pointermove");
    expect(direction(320)).toBe("column");
    expect(direction(900)).toBe("row");
    expect(rowIndex(0, 24)).toBe(0);
    expect(rowIndex(48, 24)).toBe(2);
    expect(rowIndex(10, 0)).toBe(0);
    const server = Bun.serve({
      port: 0,
      fetch(req) {
        const path = new URL(req.url).pathname;
        if (path.endsWith("/sky.json")) return Response.json({ name: "shop.demo", version: "1.2.0", files: ["lib.sky"] });
        if (path.endsWith("/lib.sky")) return new Response(`export pure hello() -> Text {\n  "hello"\n}\n`);
        return new Response("no", { status: 404 });
      },
    });
    const app = mkdtempSync(join(tmpdir(), "skelpy-reg-"));
    const added = await addPackageUrl(app, `http://127.0.0.1:${server.port}/shop.demo`);
    server.stop();
    expect(added.name).toBe("shop.demo");
    expect(readFileSync(join(app, "packages", "shop.demo", "lib.sky"), "utf8")).toContain("hello");
    expect(existsSync(join(app, "sky.lock.json"))).toBe(true);
  });
});

describe("presence and session", () => {
  test("another window sees the presence and a hidden window drops it", () => {
    const source = `
      screen Page {
        presence typing = false
        text "{presence.count} here"
      }
    `;
    const world = new World(load(source));
    world.session("anna");
    world.session("luigi");
    expect(field(field(field(world.snapshot("luigi"), "env"), "presence"), "count")).toEqual(vint(2));
    world.setLocal("anna", "typing", { t: "bool", v: true });
    const anna = field(world.snapshot("anna"), "env");
    const luigi = field(world.snapshot("luigi"), "env");
    expect(field(anna, "typing")).toEqual({ t: "bool", v: true });
    expect(field(luigi, "typing")).toEqual({ t: "bool", v: true });
    world.suspend("anna");
    expect(field(field(field(world.snapshot("luigi"), "env"), "presence"), "count")).toEqual(vint(1));
    expect(field(field(world.snapshot("luigi"), "env"), "typing")).toEqual({ t: "bool", v: false });
    const back = world.resume("anna");
    expect(field(back, "mode")).toEqual(vtext("caught_up"));
    expect(world.isAwake("anna")).toBe(true);
  });

  test("the clock and the operator, who call, are not windows that presence counts", () => {
    const world = new World(load(`
      shared n = 0
      effect bump() {
        allow anyone
        n <- n + 1
      }
      screen Page {
        text "{presence.count} here"
      }
    `));
    world.session("anna");
    expect(world.call("bump", "clock", [], world.clockId).ok).toBe(true);
    expect(world.call("bump", "operator", [], world.operatorId).ok).toBe(true);
    expect(field(field(field(world.snapshot("anna"), "env"), "presence"), "count")).toEqual(vint(1));
  });

  test("presence is shared at the same place, and across the screen when it says so", () => {
    const world = new World(load(`
      screen Home { text "home" }
      screen Chat(room: Text) {
        presence typing = false
        presence online = false across
        text "{presence.count} here"
        for on in presence.online { text "{on}" }
      }
    `));
    for (const [who, room] of [["anna", "dev"], ["luigi", "xy"], ["mario", "dev"]] as const) {
      world.session(who);
      expect(world.go(who, "Chat", [vtext(room)])).toBe(true);
    }
    const env = (who: string) => field(world.snapshot(who), "env");
    expect(field(field(env("anna"), "presence"), "count")).toEqual(vint(2));
    expect(field(field(env("luigi"), "presence"), "count")).toEqual(vint(1));
    world.setLocal("anna", "typing", { t: "bool", v: true });
    expect(field(env("mario"), "typing")).toEqual({ t: "bool", v: true });
    expect(field(env("luigi"), "typing")).toEqual({ t: "bool", v: false });
    world.setLocal("luigi", "online", { t: "bool", v: true });
    // Luigi in another room and mario in this one: an `across` presence is the whole screen's.
    expect(field(field(env("anna"), "presence"), "online")).toEqual({ t: "list", xs: [{ t: "bool", v: true }, { t: "bool", v: false }] });
    expect(world.go("mario", "Chat", [vtext("xy")])).toBe(true);
    expect(field(field(env("anna"), "presence"), "count")).toEqual(vint(1));
    expect(field(field(env("luigi"), "presence"), "count")).toEqual(vint(2));
  });

  test("a cursor stays yours and the other windows see it", () => {
    const source = `
      screen Page {
        presence cursor = 0
        for item in presence.cursor { text "{item}" }
      }
    `;
    const world = new World(load(source));
    world.session("anna");
    world.session("luigi");
    world.setLocal("anna", "cursor", vint(1));
    world.setLocal("luigi", "cursor", vint(3));
    const anna = field(world.snapshot("anna"), "env");
    const luigi = field(world.snapshot("luigi"), "env");
    expect(field(anna, "cursor")).toEqual(vint(1));
    expect(field(luigi, "cursor")).toEqual(vint(3));
    const annaOthers = field(field(anna, "presence"), "cursor");
    const luigiOthers = field(field(luigi, "presence"), "cursor");
    expect(annaOthers).toEqual({ t: "list", xs: [vint(3)] });
    expect(luigiOthers).toEqual({ t: "list", xs: [vint(1)] });
  });
});

describe("look", () => {
  test("a look of the nodes is moved to a style of its element, and an action given to a component to its event", () => {
    const source = `
      export component Open(on_press: Action) {
        button "open" paper "#112233" ink "#F7F1E6" radius 12 -> on_press()
      }
      screen Page {
        column paper "#F3EFE6" pad 8 {
          text "Hello" ink "#241C15" size 28
          Open(on_press: { go Detail })
        }
      }
      screen Detail { text "there" }
    `;
    const files = moveToViews(mapTree(new Map([["app.sky", source]])), "app.sky", "app").files;
    expect(files.get("Page.skyview")).toContain(`<div class="sky-column" style="background: #F3EFE6; border: 0; padding: 8px">\n      <p style="color: #241C15; font-size: 28px">Hello</p>\n      <Open @press="go Detail" />`);
    expect(files.get("Open.skyview")).toContain(`<button type="button" @click="on_press()" style="color: #F7F1E6; background: #112233; border: 0; border-radius: 12px">open</button>`);
    // The window is given the element and its style, and the button the screen's action.
    const world = new World(load(source));
    const page = show(field(world.snapshot("anna"), "ui")!);
    expect(page).toContain("background: #F3EFE6");
    expect(page).toContain("k: go, name: Detail");
    expect(() => load(`screen Page { text "x" ink "red" }`)).toThrow(/#RRGGBB/);
  });
});

describe("flow window", () => {
  test("scrolling past the end stays on the last rows", () => {
    const source = `
      record Item { id: Id, n: Int }
      view Row(Item) { allow anyone, id, n }
      shared items = []
      flow page(items) as Row limit 2 sort n
      screen Page sees Row {
        for item in page key item.id { text "{item.n}" }
      }
      effect add(n: Int) {
        allow anyone
        let id = Id.new()
        items[id] <- Item { id: id, n: n }
      }
    `;
    const world = new World(load(source));
    world.call("add", "anna", [vint(1)]);
    world.call("add", "anna", [vint(2)]);
    world.call("add", "anna", [vint(9)]);
    world.setScroll("anna", "page", 100);
    const snap = world.snapshot("anna");
    expect(field(field(snap, "scrolls"), "page")).toEqual(vint(1));
    const page = field(field(snap, "env"), "page");
    const nums = page?.t === "list" ? page.xs.map((row) => field(row, "n")) : [];
    expect(nums).toEqual([vint(2), vint(9)]);
  });

  test("sessions looking at the same rows share one window", () => {
    const source = `
      record Item { id: Id, n: Int }
      view Row(Item) { allow anyone, id, n }
      shared items = []
      flow page(items) as Row limit 2 sort n
      screen Page sees Row {
        for item in page key item.id { text "{item.n}" }
      }
      effect add(n: Int) {
        allow anyone
        let id = Id.new()
        items[id] <- Item { id: id, n: n }
      }
    `;
    const world = new World(load(source));
    world.call("add", "anna", [vint(1)]);
    world.call("add", "anna", [vint(2)]);
    world.call("add", "anna", [vint(9)]);
    world.snapshot("anna");
    world.snapshot("luigi");
    world.call("add", "anna", [vint(4)]);
    const anna = field(field(world.snapshot("anna", false), "changed"), "page");
    const luigi = field(field(world.snapshot("luigi", false), "changed"), "page");
    expect(equal(anna!, luigi!)).toBe(true);
    world.setScroll("luigi", "page", 100);
    const top = field(field(world.snapshot("anna"), "env"), "page");
    const scrolled = field(field(world.snapshot("luigi"), "env"), "page");
    expect(equal(top!, scrolled!)).toBe(false);
  });

  test("a where on the row is shared and a where on the caller is not", () => {
    const source = `
      record Item { id: Id, owner: Id, n: Int }
      view Row(Item) { allow anyone, id, n }
      shared items = []
      flow big(items) as Row limit 4 where n > 1
      flow mine(items) as Row limit 4 where owner == caller
      screen Page sees Row {
        for item in big key item.id { text "{item.n}" }
        for item in mine key item.id { text "{item.n}" }
      }
      effect add(n: Int) {
        allow anyone
        let id = Id.new()
        items[id] <- Item { id: id, owner: caller, n: n }
      }
    `;
    const world = new World(load(source));
    world.call("add", "anna", [vint(1)]);
    world.call("add", "anna", [vint(2)]);
    world.call("add", "luigi", [vint(9)]);
    world.fanout(() => {
      const anna = world.snapshot("anna");
      const luigi = world.snapshot("luigi");
      const big = (snap: ReturnType<typeof world.snapshot>) => field(field(snap, "env"), "big");
      const mine = (snap: ReturnType<typeof world.snapshot>) => field(field(snap, "env"), "mine");
      expect(equal(big(anna)!, big(luigi)!)).toBe(true);
      expect(equal(mine(anna)!, mine(luigi)!)).toBe(false);
      const nums = listOf(big(anna)).map((row) => field(row, "n"));
      expect(nums).toEqual([vint(2), vint(9)]);
    });
  });

  test("one stock patch is enough for every session", () => {
    const source = `
      shared stock = 5
      screen Page {
        presence typing = false
        text "{stock}"
      }
      effect buy() {
        allow anyone
        stock <- stock - 1
      }
    `;
    const world = new World(load(source));
    world.snapshot("anna");
    world.snapshot("luigi");
    world.bind("anna", "secret-a");
    world.bind("luigi", "secret-b");
    world.call("buy", "anna");
    world.fanout(() => {
      const anna = world.snapshot("anna", false);
      const luigi = world.snapshot("luigi", false);
      expect(field(field(anna, "changed"), "stock")).toEqual(vint(4));
      expect(field(field(luigi, "changed"), "stock")).toEqual(vint(4));
      expect(field(anna, "token")).toBeUndefined();
      expect(shows(anna, "secret-a")).toBe(false);
      expect(anna).toBe(luigi);
      expect(encode(anna)).toBe(encode(luigi));
    });
  });
});

describe("face", () => {
  test("a face is moved to a name its element keeps, and a stylesheet is served beside the program", () => {
    const moved = moveToViews(mapTree(new Map([["app.sky", `screen Page { text "hi" face "ticket" }`]])), "app.sky", "app").files;
    expect(moved.get("Page.skyview")).toContain(`<p data-face="ticket">hi</p>`);
    expect(() => load(`screen Page { text "hi" face "red;" }`)).toThrow(/face is a name/);
    const dir = mkdtempSync(join(tmpdir(), "skelpy-style-"));
    writeFileSync(join(dir, "app.css"), `[data-face="ticket"] { color: #112233; }\n`);
    const source = mkdtempSync(join(tmpdir(), "skelpy-style-pkg-"));
    writeFileSync(join(source, "sky.json"), JSON.stringify({ name: "shop.ui", version: "0.1.0", style: "ui.css" }));
    writeFileSync(join(source, "lib.sky"), "export pure tag() -> Text { \"card\" }\n");
    writeFileSync(join(source, "ui.css"), `[data-face="card"] { }\n`);
    addPackage(dir, source);
    const used = resolveProgram(`use shop.ui {}\n`, dir);
    const sheets = styleSheets(diskTree(dir), used);
    expect(sheets.map((sheet) => sheet.href)).toEqual(["/app.css", "/styles/shop.ui"]);
    // What is served is what was checked: a change to the file after the program was read is not served.
    writeFileSync(join(dir, "packages", "shop.ui", "ui.css"), "body { display: none }\n");
    expect(styleSheets(diskTree(dir), used).find((sheet) => sheet.href === "/styles/shop.ui")?.text).toBe(`[data-face="card"] { }\n`);
    expect(styleSheets(diskTree(dir), load(`shared n = 0`)).map((sheet) => sheet.href)).toEqual(["/app.css"]);
  });
});

describe("client runtime", () => {
  test("preview binds the arguments to the pure parameters", () => {
    const span = { line: 1, col: 1 };
    const body: SExpr = {
      k: "binop",
      op: "+",
      a: { k: "name", n: "totale", span },
      b: { k: "money", cents: 120n, cur: "EUR", span },
      span,
    };
    const shown = evalHole(
      { k: "preview", name: "con_caffe", args: [{ k: "money", cents: 500n, cur: "EUR", span }], span },
      new Map(),
      new Map([["con_caffe", { params: ["totale"], body }]]),
    );
    expect(shown).toEqual({ t: "money", cents: 620n, cur: "EUR" });
  });

  test("a field in a row survives the trip to the browser", () => {
    const span = { line: 1, col: 1 };
    const encoded = exprValue({ k: "field", a: { k: "name", n: "item", span }, name: "label", span });
    const expr = valueToExpr(encoded);
    const shown = evalHole(expr, new Map([["item", rec({ label: vtext("1") })]]), new Map());
    expect(shown).toEqual(vtext("1"));
  });

  test("stays under 150 KB", async () => {
    const built = await Bun.build({
      entrypoints: ["src/client/main.ts"],
      target: "browser",
      minify: true,
    });
    expect(built.success).toBe(true);
    const js = await built.outputs[0]!.text();
    expect(js.length).toBeLessThan(150 * 1024);
  });
});

describe("crossings", () => {
  test("a message keeps only its fields", () => {
    const source = `
      record Order {
        id: Id
        label: Text
        personal note of id: Text
        hidden: Text
      }
      message Credit(Order) {
        allow anyone
        id
        label
        note
      }
      view Slip(Order) {
        allow anyone
        id
        label
        hidden
      }
      shared orders = []
      effect send() {
        allow anyone
        let id = Id.new()
        orders[id] <- Order { id: id, label: "kept", note: "marked", hidden: "left-out" }
        after 0.ms take(Credit(orders[id])) key "a" else take(Credit(orders[id]))
      }
      effect take(label: Credit) {
        allow caller == clock
      }
      screen Page { text "x" }
    `;
    expect(() => load(`
      record Order { id: Id }
      shared orders = []
      message Credit(Order) { allow anyone id }
      flow rows(orders) as Credit limit 1
      screen Page { text "x" }
    `)).toThrow(/message, not a view/);
    expect(() => load(`
      record Order { id: Id label: Text personal note of id: Text hidden: Text }
      view Slip(Order) { allow anyone id hidden }
      shared orders = []
      effect send(id: Id) {
        allow anyone
        after 0.ms take(orders[id]) key id else take(orders[id])
      }
      effect take(id: Id) { allow caller == clock }
      screen Page { text "x" }
    `)).toThrow(/a row needs a message/);
    expect(() => load(`
      record Order { id: Id label: Text personal note of id: Text hidden: Text }
      shared orders = []
      effect send(id: Id) {
        allow anyone
        let item = orders[id]
        after 0.ms take(item) key id else take(item)
      }
      effect take(id: Id) { allow caller == clock }
      screen Page { text "x" }
    `)).toThrow(/a row needs a message/);
    expect(() => load(`
      record Order { id: Id label: Text personal note of id: Text hidden: Text }
      shared orders = []
      effect send(id: Id) {
        allow anyone
        after 0.ms take(orders[id].hidden) key "a" else take(orders[id].hidden)
      }
      effect take(hidden: Text) { allow caller == clock }
      screen Page { text "x" }
    `)).toThrow(/a row needs a message/);
    expect(() => load(`
      record Order { id: Id hidden: Text }
      shared orders = []
      effect send(id: Id) {
        allow anyone
        let hidden = orders[id].hidden
        after 0.ms take(hidden) key "a" else take(hidden)
      }
      effect take(hidden: Text) { allow caller == clock }
      screen Page { text "x" }
    `)).toThrow(/a row needs a message/);
    expect(() => load(`
      record Order { id: Id hidden: Text }
      view Slip(Order) { allow anyone id hidden }
      shared orders = []
      effect send(id: Id) {
        allow anyone
        after 0.ms take(Slip(orders[id])) key "a" else take(Slip(orders[id]))
      }
      effect take(id: Id) { allow caller == clock }
      screen Page { text "x" }
    `)).toThrow(/view, not a message/);
    expect(() => load(`
      shared n = 0
      effect send(intent: Text) {
        allow anyone
        if true { after 0.ms apply(intent) key intent }
      }
      effect apply(intent: Text) { allow caller == clock n <- 1 }
      screen Page { text "x" }
    `)).toThrow(/names the effect that runs if the other rejects/);
    const world = new World(load(source));
    expect(world.call("send", "anna").ok).toBe(true);
    const schedule = world.log[0]?.schedule;
    const op = schedule?.t === "list" ? schedule.xs[0] : undefined;
    const args = op ? field(op, "args") : undefined;
    const sent = args?.t === "list" ? args.xs[0] : undefined;
    expect(field(sent, "label")).toEqual(vtext("kept"));
    expect(field(sent, "hidden")).toBeUndefined();
    expect(field(sent, "note")?.t).toBe("personal");
    expect(shows(sent, "left-out")).toBe(false);
    expect(shows(sent, "marked")).toBe(true);
    const closed = new World(load(`
      record Order { id: Id label: Text personal note of id: Text hidden: Text }
      message Credit(Order) { allow label == "open" id label }
      shared orders = []
      effect send() {
        allow anyone
        let id = Id.new()
        orders[id] <- Order { id: id, label: "shut", note: "marked", hidden: "left-out" }
        after 0.ms take(Credit(orders[id])) key "a" else take(Credit(orders[id]))
      }
      effect take(label: Credit) { allow caller == clock }
      screen Page { text "x" }
    `));
    expect(closed.call("send", "anna").failure).toBe("forbidden");
    expect(closed.log).toHaveLength(0);
  });

  test("an effect that touches two rows does not compile", () => {
    expect(() => load(`
      shared accounts = []
      effect transfer(from: Id, to: Id) {
        allow anyone
        accounts[from] <- from
        accounts[to] <- to
      }
      screen Page { text "x" }
    `)).toThrow(/touches accounts\[from\] and accounts\[to\]/);
    expect(() => load(`
      shared orders = []
      shared payments = []
      effect bill(id: Id) {
        allow anyone
        orders[id] <- id
        payments[id] <- id
      }
      screen Page { text "x" }
    `)).toThrow(/touches orders\[id\] and payments\[id\]/);
    expect(() => load(`
      shared orders = []
      effect place() {
        allow anyone
        let a = Id.new()
        let b = Id.new()
        orders[a] <- a
        orders[b] <- b
      }
      screen Page { text "x" }
    `)).toThrow(/touches orders\[a\] and orders\[b\]/);
    expect(() => load(`
      shared orders = []
      shared stock = 5
      effect fill(id: Id) {
        allow anyone
        orders[id] <- id
        stock <- stock - 1
      }
      screen Page { text "x" }
    `)).not.toThrow();
    expect(() => load(`
      record Box { id: Id n: Int }
      shared boxes = []
      effect inner(id: Id) {
        allow anyone
        boxes[id] <- Box { id: id, n: 1 }
      }
      effect outer(a: Id, b: Id) {
        allow anyone
        boxes[a] <- Box { id: a, n: 1 }
        inner(b)
      }
      screen Page { text "x" }
    `)).toThrow(/touches boxes\[a\] and boxes\[b\]/);
    expect(() => load(`
      record Box { id: Id n: Int }
      shared boxes = []
      effect peek(id: Id) {
        allow anyone
        let n = boxes[id].n
      }
      effect outer(a: Id, b: Id) {
        allow anyone
        boxes[a] <- Box { id: a, n: 1 }
        peek(b)
      }
      screen Page { text "x" }
    `)).toThrow(/touches boxes\[a\] and boxes\[b\]/);
  });

  test("a call on the same row commits both writes", () => {
    const source = `
      record Box { id: Id n: Int }
      shared boxes = []
      effect open() {
        allow anyone
        boxes[caller] <- Box { id: caller, n: 0 }
      }
      effect inner() {
        allow anyone
        if boxes[caller] is some(held) {
          boxes[caller] <- Box { id: caller, n: held.n + 1 }
        }
      }
      effect then_call() {
        allow anyone
        if boxes[caller] is some(held) {
          boxes[caller] <- Box { id: caller, n: held.n + 10 }
        }
        inner()
      }
      effect call_then() {
        allow anyone
        inner()
        if boxes[caller] is some(held) {
          boxes[caller] <- Box { id: caller, n: held.n + 10 }
        }
      }
      screen Page { text "x" }
    `;
    const row = (world: World) => {
      const list = world.read("boxes");
      const id = world.session("anna");
      return list?.t === "list" ? list.xs.find((item) => equal(reveal(field(item, "id")) ?? { t: "none" }, id)) : undefined;
    };
    const first = new World(load(source));
    expect(first.call("open", "anna").ok).toBe(true);
    expect(first.call("then_call", "anna").ok).toBe(true);
    expect(field(row(first)!, "n")).toEqual(vint(11));
    expect(first.log.map((event) => event.name)).toEqual(["open", "then_call"]);
    const folded = new World(load(source));
    folded.loadLog(first.exportLog());
    folded.session("anna", first.session("anna"));
    expect(field(row(folded)!, "n")).toEqual(vint(11));
    const second = new World(load(source));
    expect(second.call("open", "anna").ok).toBe(true);
    expect(second.call("call_then", "anna").ok).toBe(true);
    expect(field(row(second)!, "n")).toEqual(vint(11));
    expect(second.log.map((event) => event.name)).toEqual(["open", "call_then"]);
  });

  test("a reject drops the inner call", () => {
    const source = `
      record Box { id: Id n: Int }
      shared boxes = []
      effect open() {
        allow anyone
        boxes[caller] <- Box { id: caller, n: 0 }
      }
      effect inner() {
        allow anyone
        if boxes[caller] is some(held) {
          boxes[caller] <- Box { id: caller, n: held.n + 1 }
        }
      }
      effect abort() {
        allow anyone
        if boxes[caller] is some(held) {
          boxes[caller] <- Box { id: caller, n: held.n + 10 }
        }
        inner()
        reject "no"
      }
      screen Page { text "x" }
    `;
    const world = new World(load(source));
    expect(world.call("open", "anna").ok).toBe(true);
    expect(world.call("abort", "anna").reject).toBe("no");
    const list = world.read("boxes");
    const id = world.session("anna");
    const found = list?.t === "list" ? list.xs.find((item) => equal(reveal(field(item, "id")) ?? { t: "none" }, id)) : undefined;
    expect(field(found!, "n")).toEqual(vint(0));
    expect(world.log.map((event) => event.name)).toEqual(["open"]);
  });

  test("a row write does not grow with the collection", () => {
    const source = `
      record Item { id: Id n: Int }
      shared items = []
      effect make(id: Id) {
        allow anyone
        items[id] <- Item { id: id, n: 1 }
      }
      effect touch(id: Id) {
        allow anyone
        if items[id] is some(held) {
          items[id].n <- held.n + 1
        }
      }
      screen Page { text "x" }
    `;
    const bytes = (count: number) => {
      const world = new World(load(source));
      for (let i = 0; i < count; i++) expect(world.call("make", "anna", [vid(i + 1)]).ok).toBe(true);
      expect(world.call("touch", "anna", [vid(1)]).ok).toBe(true);
      const live = world.read("items");
      expect(live?.t === "list" && live.xs.length).toBe(count);
      const liveRow = live?.t === "list" ? live.xs.find((item) => equal(field(item, "id") ?? { t: "none" }, vid(1))) : undefined;
      expect(field(liveRow!, "n")).toEqual(vint(2));
      const wrote = field(world.log.at(-1)!.writes, "items");
      const rows = wrote ? field(wrote, "rows") : undefined;
      expect(rows?.t === "list" && rows.xs.length).toBe(1);
      const again = new World(load(source));
      again.loadLog(world.exportLog());
      const folded = again.read("items");
      expect(folded?.t === "list" && folded.xs.length).toBe(count);
      const touched = folded?.t === "list" ? folded.xs.find((item) => equal(field(item, "id") ?? { t: "none" }, vid(1))) : undefined;
      expect(field(touched!, "n")).toEqual(vint(2));
      if (count > 1) {
        const kept = folded?.t === "list" ? folded.xs.find((item) => equal(field(item, "id") ?? { t: "none" }, vid(count))) : undefined;
        expect(field(kept!, "n")).toEqual(vint(1));
      }
      return encode(eventValue(world.log.at(-1)!)).length;
    };
    const one = bytes(1);
    const many = bytes(160);
    expect(many).toBeLessThan(one * 3);
    expect(many).toBeLessThan(2048);
  });

  const source = `
    shared debit = 0
    shared credit = 0
    shared refunds = 0
    effect transfer(intent: Text) {
      allow anyone
      debit <- debit + 1
      after 0.ms apply(intent) key intent else undo(intent)
    }
    effect apply(intent: Text) {
      allow caller == clock
      credit <- credit + 1
    }
    effect undo(intent: Text) {
      allow caller == clock
      refunds <- refunds + 1
    }
    screen Page { text "{debit}" }
  `;

  test("a crossing key is Text, Int, or Id", () => {
    expect(() => load(`
      shared n = 0
      effect send(amount: Money[eur]) {
        allow anyone
        after 0.ms apply() key amount else undo()
      }
      effect apply() { allow anyone n <- 1 }
      effect undo() { allow anyone n <- 0 }
      screen Page { text "x" }
    `)).toThrow(/crossing key/);
    expect(() => load(`
      shared n = 0
      effect send() {
        allow anyone
        after 0.ms apply() else undo()
      }
      effect apply() { allow anyone n <- 1 }
      effect undo() { allow anyone n <- 0 }
      screen Page { text "x" }
    `)).toThrow(/names a key/);
  });

  test("the same key does not append twice", () => {
    const world = new World(load(source));
    world.call("transfer", "anna", [vtext("a")]);
    expect(world.read("credit")).toEqual(vint(1));
    expect(world.again()).toBe("duplicate");
    expect(world.read("credit")).toEqual(vint(1));
    expect(world.log.filter((event) => event.name === "apply")).toHaveLength(1);
  });

  test("the same key and the same arguments stay idempotent", () => {
    const program = `
      shared sender = 1000
      shared receiver = 0
      effect pay(intent: Text, amount: Int) {
        allow anyone
        sender <- sender - amount
        after 0.ms credit(amount) key intent else undo(amount)
      }
      effect credit(amount: Int) {
        allow caller == clock
        receiver <- receiver + amount
      }
      effect undo(amount: Int) {
        allow caller == clock
        sender <- sender + amount
      }
      screen Page { text "x" }
    `;
    const check = (autoDeliver: boolean) => {
      const world = new World(load(program));
      world.autoDeliver = autoDeliver;
      expect(world.call("pay", "anna", [vtext("k"), vint(100)]).ok).toBe(true);
      const length = world.log.length;
      expect(world.call("pay", "anna", [vtext("k"), vint(100)]).ok).toBe(true);
      expect(world.log).toHaveLength(length);
      expect(world.read("sender")).toEqual(vint(900));
      if (!autoDeliver) {
        expect(world.read("receiver")).toEqual(vint(0));
        expect(world.deliverCrossings()).toBe(1);
      }
      expect(world.read("sender")).toEqual(vint(900));
      expect(world.read("receiver")).toEqual(vint(100));
      expect(world.log.filter((event) => event.name === "credit")).toHaveLength(1);
      expect(world.log.filter((event) => event.name === "undo")).toHaveLength(0);
      expect(world.again()).toBe("duplicate");
      expect(world.log.filter((event) => event.name === "credit")).toHaveLength(1);
      expect(world.call("pay", "anna", [vtext("fresh"), vint(50)]).ok).toBe(true);
      if (!autoDeliver) expect(world.deliverCrossings()).toBe(1);
      expect(world.read("sender")).toEqual(vint(850));
      expect(world.read("receiver")).toEqual(vint(150));
    };
    check(true);
    check(false);
  });

  test("a duplicate key beside a new key commits only the new one", () => {
    const world = new World(load(`
      shared sender = 1000
      shared receiver = 0
      effect pay(left: Text, right: Text, amount: Int) {
        allow anyone
        sender <- sender - amount
        after 0.ms credit(amount) key left else undo(amount)
        after 0.ms credit(amount) key right else undo(amount)
      }
      effect credit(amount: Int) {
        allow caller == clock
        receiver <- receiver + amount
      }
      effect undo(amount: Int) {
        allow caller == clock
        sender <- sender + amount
      }
      screen Page { text "x" }
    `));
    world.autoDeliver = false;
    const keys = (index: number) => {
      const schedule = world.log[index]?.schedule;
      const ops = schedule?.t === "list" ? schedule.xs : [];
      return ops.map((op) => field(op, "key"));
    };
    expect(world.call("pay", "anna", [vtext("k"), vtext("n"), vint(100)]).ok).toBe(true);
    expect(world.read("sender")).toEqual(vint(900));
    expect(keys(0)).toEqual([vtext("credit|t:k"), vtext("credit|t:n")]);
    expect(world.call("pay", "anna", [vtext("k"), vtext("m"), vint(100)]).ok).toBe(true);
    expect(world.read("sender")).toEqual(vint(800));
    expect(world.log).toHaveLength(2);
    expect(keys(1)).toEqual([vtext("credit|t:m")]);
    const length = world.log.length;
    expect(world.call("pay", "anna", [vtext("k"), vtext("m"), vint(100)]).ok).toBe(true);
    expect(world.log).toHaveLength(length);
    expect(world.read("sender")).toEqual(vint(800));
    expect(world.deliverCrossings()).toBe(3);
    expect(world.read("sender")).toEqual(vint(800));
    expect(world.read("receiver")).toEqual(vint(300));
    expect(world.log.filter((event) => event.name === "credit")).toHaveLength(3);
    expect(world.log.filter((event) => event.name === "undo")).toHaveLength(0);
  });

  test("the same key with different arguments fails and runs else once", () => {
    const program = `
      shared sender = 1000
      shared receiver = 0
      effect pay(intent: Text, amount: Int) {
        allow anyone
        sender <- sender - amount
        after 0.ms credit(amount) key intent else undo(amount)
      }
      effect credit(amount: Int) {
        allow caller == clock
        receiver <- receiver + amount
      }
      effect undo(amount: Int) {
        allow caller == clock
        sender <- sender + amount
      }
      screen Page { text "x" }
    `;
    const world = new World(load(program));
    world.autoDeliver = false;
    expect(world.call("pay", "anna", [vtext("k"), vint(100)]).ok).toBe(true);
    expect(world.deliverCrossings()).toBe(1);
    expect(world.read("sender")).toEqual(vint(900));
    expect(world.read("receiver")).toEqual(vint(100));
    expect(world.call("pay", "anna", [vtext("k"), vint(350)]).ok).toBe(true);
    expect(world.read("sender")).toEqual(vint(550));
    expect(world.read("receiver")).toEqual(vint(100));
    const held = new World(load(program));
    held.autoDeliver = false;
    held.loadLog(world.exportLog());
    expect(held.read("receiver")).toEqual(vint(100));
    expect(held.deliverCrossings()).toBe(1);
    expect(held.read("receiver")).toEqual(vint(100));
    expect(held.read("sender")).toEqual(vint(900));
    expect(held.log.filter((event) => event.name === "credit")).toHaveLength(1);
    expect(held.log.filter((event) => event.name === "undo")).toHaveLength(1);
    expect(held.deliverCrossings()).toBe(0);
    expect(held.again()).toBe("duplicate");
    expect(held.log.filter((event) => event.name === "undo")).toHaveLength(1);
    const kept = new World(load(program));
    kept.loadLog(held.exportLog());
    expect(kept.read("sender")).toEqual(vint(900));
    expect(kept.read("receiver")).toEqual(vint(100));
    expect(kept.log.filter((event) => event.name === "undo")).toHaveLength(1);
    expect(kept.deliverCrossings()).toBe(0);
  });

  test("a crash between the commits delivers the message once", () => {
    const world = new World(load(source));
    world.autoDeliver = false;
    world.call("transfer", "anna", [vtext("a")]);
    expect(world.read("debit")).toEqual(vint(1));
    expect(world.read("credit")).toEqual(vint(0));
    expect(field(world.snapshot("anna"), "open")).toEqual({ t: "list", xs: [vtext("transfer")] });
    const bytes = world.exportLog();
    const next = new World(load(source));
    next.autoDeliver = false;
    next.loadLog(bytes);
    expect(next.read("credit")).toEqual(vint(0));
    expect(next.deliverCrossings()).toBe(1);
    expect(next.read("credit")).toEqual(vint(1));
    expect(next.again()).toBe("duplicate");
    expect(next.log.filter((event) => event.name === "apply")).toHaveLength(1);
  });

  test("a dropped delivery stays until a later one commits", () => {
    const world = new World(load(source));
    world.autoDeliver = false;
    world.call("transfer", "anna", [vtext("a")]);
    expect(world.miss()).toBe("drop");
    expect(world.read("credit")).toEqual(vint(0));
    expect(world.deliverCrossings()).toBe(1);
    expect(world.read("credit")).toEqual(vint(1));
    expect(world.openEffects("anna")).toEqual([]);
  });

  test("a later message waits for the earlier one", () => {
    const world = new World(load(`
      shared first = 0
      shared second = 0
      effect send(a: Text, b: Text) {
        allow anyone
        after 0.ms left(a) key a else left(a)
        after 0.ms right(b) key b else right(b)
      }
      effect left(a: Text) {
        allow caller == clock
        first <- 1
      }
      effect right(b: Text) {
        allow caller == clock
        second <- first
      }
      screen Page { text "{first}" }
    `));
    world.autoDeliver = false;
    world.call("send", "anna", [vtext("a"), vtext("b")]);
    expect(world.step(world.outbox.toArray()[1]!)).toBe("held");
    expect(world.read("second")).toEqual(vint(0));
    expect(world.step(world.outbox.toArray()[0]!)).toBe("done");
    expect(world.step(world.outbox.toArray()[0]!)).toBe("done");
    expect(world.read("first")).toEqual(vint(1));
    expect(world.read("second")).toEqual(vint(1));
  });

  test("a rejection runs the other effect once", () => {
    const world = new World(load(`
      shared refunds = 0
      effect transfer(intent: Text) {
        allow anyone
        after 0.ms apply(intent) key intent else undo(intent)
      }
      effect apply(intent: Text) {
        allow caller == clock
        reject "no"
      }
      effect undo(intent: Text) {
        allow caller == clock
        refunds <- refunds + 1
      }
      screen Page { text "{refunds}" }
    `));
    world.autoDeliver = false;
    world.call("transfer", "anna", [vtext("a")]);
    expect(world.deliverCrossings()).toBe(1);
    expect(world.read("refunds")).toEqual(vint(1));
    expect(world.again()).toBe("duplicate");
    expect(world.read("refunds")).toEqual(vint(1));
    expect(world.log.map((event) => event.name)).toEqual(["transfer", "undo"]);
  });

  test("a delayed message waits for its time", () => {
    const world = new World(load(`
      shared credit = 0
      effect transfer(intent: Text) {
        allow anyone
        after 1.min apply(intent) key intent else undo(intent)
      }
      effect apply(intent: Text) {
        allow caller == clock
        credit <- 1
      }
      effect undo(intent: Text) {
        allow caller == clock
        credit <- 0
      }
      screen Page { text "{credit}" }
    `));
    world.autoDeliver = false;
    world.call("transfer", "anna", [vtext("a")]);
    expect(world.deliverCrossings()).toBe(0);
    world.autoDeliver = true;
    world.advance(60_000);
    expect(world.read("credit")).toEqual(vint(1));
  });

  test("a nested call keeps the caller's after", () => {
    const world = new World(load(`
      shared n = 0
      effect inner() {
        allow anyone
        n <- n + 1
      }
      effect outer() {
        allow anyone
        after 0.ms later()
        inner()
      }
      effect later() {
        allow caller == clock
        n <- n + 10
      }
      screen Page { text "x" }
    `));
    expect(world.call("outer", "anna").ok).toBe(true);
    expect(world.read("n")).toEqual(vint(1));
    expect(world.pending).toHaveLength(1);
    world.advance(0);
    expect(world.read("n")).toEqual(vint(11));
  });

  test("stop removes a crossing that has not run", () => {
    const world = new World(load(`
      shared credit = 0
      effect transfer(intent: Text) {
        allow anyone
        after 1.min apply(intent) key intent else undo(intent)
      }
      effect cancel(intent: Text) {
        allow anyone
        stop apply(intent)
      }
      effect apply(intent: Text) {
        allow caller == clock
        credit <- 1
      }
      effect undo(intent: Text) {
        allow caller == clock
        credit <- 0
      }
      screen Page { text "x" }
    `));
    world.autoDeliver = false;
    world.call("transfer", "anna", [vtext("a")]);
    world.call("cancel", "anna", [vtext("a")]);
    world.autoDeliver = true;
    world.advance(60_000);
    expect(world.read("credit")).toEqual(vint(0));
    expect(world.outbox.size).toBe(0);
  });
});

describe("replicas", () => {
  const source = `
    shared price = 5
    replica listed of price = 5
    shared orders = []
    effect copy() {
      allow anyone
      listed <- price
    }
    effect nudge() {
      allow anyone
      listed <- listed + 1
    }
    screen Page { text "{listed}" }
  `;

  test("a replica stays apart from the current value", () => {
    expect(() => load(`replica listed of missing = 1\nscreen Page { text "x" }`)).toThrow(/unknown shared missing/);
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      effect put() {
        allow anyone
        price <- listed
      }
      screen Page { text "x" }
    `)).toThrow(/a replica of price is not written into price/);
    // A copy may be old, and it is written into a row like any value: a quote is charged as it was quoted.
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      shared orders = []
      effect bill(id: Id) reads listed {
        allow anyone
        orders[id] <- listed
      }
      screen Page { text "x" }
    `)).not.toThrow();
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      effect same() {
        allow listed == price
        price <- 1
      }
      screen Page { text "x" }
    `)).toThrow(/listed is a replica of price/);
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      effect alias() {
        allow anyone
        let current = listed
        price <- current
      }
      screen Page { text "x" }
    `)).toThrow(/a replica of price is not written into price/);
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      effect send(intent: Text) {
        allow anyone
        after 0.ms apply(listed) key intent else apply(listed)
      }
      effect apply(n: Int) {
        allow caller == clock
        price <- n
      }
      screen Page { text "x" }
    `)).toThrow(/n of apply is Int, and this is Replica\[Int\], a copy that may be old/);
    // An effect that takes a copy says so, and does not write it into a value that has a copy.
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      effect send(intent: Text) {
        allow anyone
        after 0.ms apply(listed) key intent else apply(listed)
      }
      effect apply(n: Replica[Int]) {
        allow caller == clock
        price <- n
      }
      screen Page { text "x" }
    `)).toThrow(/a copy that may be old is not written into price/);
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      shared quotes: List[Int] = []
      effect send(intent: Text) reads listed {
        allow anyone
        after 0.ms apply(listed) key intent else apply(listed)
      }
      effect apply(n: Replica[Int]) {
        allow caller == clock
        if n == price {
          reject "same"
        }
      }
      screen Page { text "x" }
    `)).toThrow(/a copy that may be old is not compared with price/);
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      shared quoted = 0
      effect send(intent: Text) reads listed {
        allow anyone
        after 0.ms apply(listed) key intent else apply(listed)
      }
      effect apply(n: Replica[Int]) {
        allow caller == clock
        quoted <- n
      }
      screen Page { text "x" }
    `)).not.toThrow();
    expect(() => load(`shared x: Replica[Int] = 5\nscreen Page { text "x" }`)).toThrow(/x holds what is written into it, and Replica\[...\] is the kind of a parameter/);
    const world = new World(load(source));
    expect(world.call("nudge", "anna").ok).toBe(true);
    expect(world.read("listed")).toEqual(vint(6));
    expect(world.read("price")).toEqual(vint(5));
    const reads = world.log[0]!.reads;
    const names = reads.t === "list" ? reads.xs.map((item) => field(item, "name")) : [];
    expect(names).toEqual([vtext("listed")]);
    expect(world.call("copy", "anna").ok).toBe(true);
    expect(world.read("listed")).toEqual(vint(5));
    expect(world.read("price")).toEqual(vint(5));
  });

  test("a replica stays a replica through if, a list, and a comparison", () => {
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      effect alias() {
        allow anyone
        let current = if true { listed } else { 0 }
        price <- current
      }
      screen Page { text "x" }
    `)).toThrow(/a replica of price is not written into price/);
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      effect alias() {
        allow anyone
        let current = [listed]
        price <- current
      }
      screen Page { text "x" }
    `)).toThrow(/a replica of price is not written into price/);
    expect(() => load(`
      shared price = 5
      replica listed of price = 5
      effect alias() {
        allow anyone
        let same = listed == price
        allow same
        listed <- 1
      }
      screen Page { text "x" }
    `)).toThrow(/listed is a replica of price/);
  });
});

describe("forget across copies", () => {
  test("forget clears a personal copy that is still waiting", () => {
    const source = `
      record Note {
        id: Id
        personal body of id: Text
      }
      message Copy(Note) {
        allow anyone
        id
        body
      }
      shared notes = []
      shared slips = []
      effect keep() {
        allow anyone
        notes[caller] <- Note { id: caller, body: "marked" }
      }
      effect send() {
        allow anyone
        after 0.ms file(caller, Copy(notes[caller])) key caller else file(caller, Copy(notes[caller]))
      }
      effect file(id: Id, copy: Copy) {
        allow caller == clock
        slips[id] <- copy
      }
      effect forget_me() {
        allow anyone
        forget caller
      }
      screen Page { text "x" }
    `;
    const world = new World(load(source));
    world.autoDeliver = false;
    expect(world.call("keep", "anna").ok).toBe(true);
    expect(world.call("send", "anna").ok).toBe(true);
    const anna = world.session("anna");
    expect(world.domains(anna).length).toBeGreaterThan(1);
    expect(world.forgotten(anna)).toBe(false);
    expect(shows(world.outbox.toArray()[0]?.args[1], "marked")).toBe(true);
    expect(world.call("forget_me", "anna").ok).toBe(true);
    expect(world.forgotten(anna)).toBe(true);
    expect(world.domains(anna)).toEqual([]);
    expect(shows(world.outbox.toArray()[0]?.args[1], "marked")).toBe(false);
    expect(world.deliverCrossings()).toBe(1);
    const slips = world.read("slips");
    const row = slips?.t === "list" ? slips.xs.find((item) => equal(reveal(field(item, "id")) ?? { t: "none" }, anna)) : undefined;
    expect(field(row, "body")).toEqual({ t: "forgotten" });
    expect(shows(row, "marked")).toBe(false);
    const notes = world.read("notes");
    const note = notes?.t === "list" ? notes.xs.find((item) => equal(reveal(field(item, "id")) ?? { t: "none" }, anna)) : undefined;
    expect(field(note, "body")).toEqual({ t: "forgotten" });
    const kept = new World(load(source));
    kept.autoDeliver = false;
    expect(kept.call("keep", "anna").ok).toBe(true);
    expect(kept.call("forget_me", "anna").ok).toBe(true);
    const reloaded = new World(load(source));
    reloaded.loadLog(kept.exportLog());
    expect(shows(reloaded.read("notes"), "marked")).toBe(false);
    expect(reloaded.forgotten(kept.session("anna"))).toBe(true);
    expect(() => load(`
      record Note { id: Id personal body of id: Text }
      shared notes = []
      effect keep() {
        allow anyone
        notes[caller] <- Note { id: caller, body: "marked" }
        let body = notes[caller].body
        body
      }
      screen Page { text "x" }
    `)).toThrow(/a personal value needs a personal field/);
  });

  test("a waiting timer is cleared with the log", () => {
    const source = `
      record Note { id: Id personal body of id: Text }
      message Copy(Note) { allow anyone id body }
      shared notes = []
      shared slips = []
      effect keep() {
        allow anyone
        notes[caller] <- Note { id: caller, body: "marked" }
      }
      effect send() {
        allow anyone
        after 1.min file(caller, Copy(notes[caller]))
      }
      effect file(id: Id, copy: Copy) {
        allow caller == clock
        slips[id] <- copy
      }
      effect forget_me() {
        allow anyone
        forget caller
      }
      screen Page { text "x" }
    `;
    const world = new World(load(source));
    expect(world.call("keep", "anna").ok).toBe(true);
    expect(world.call("send", "anna").ok).toBe(true);
    const anna = world.session("anna");
    expect(world.call("forget_me", "anna").ok).toBe(true);
    expect(world.forgotten(anna)).toBe(true);
    expect(shows(world.pending[0]?.args[1], "marked")).toBe(false);
    world.advance(60_000);
    expect(world.forgotten(anna)).toBe(true);
    expect(shows(world.read("slips"), "marked")).toBe(false);
    expect(shows(world.log[0]?.writes, "marked")).toBe(false);
  });

  test("a rejected effect does not forget", () => {
    const source = `
      record Note { id: Id personal body of id: Text }
      shared notes = []
      effect keep() {
        allow anyone
        notes[caller] <- Note { id: caller, body: "marked" }
      }
      effect forget_me() {
        allow anyone
        forget caller
        reject "no"
      }
      screen Page { text "x" }
    `;
    const world = new World(load(source));
    expect(world.call("keep", "anna").ok).toBe(true);
    const anna = world.session("anna");
    expect(world.call("forget_me", "anna").reject).toBe("no");
    expect(world.forgotten(anna)).toBe(false);
    expect(shows(world.read("notes"), "marked")).toBe(true);
    expect(world.log.map((event) => event.name)).toEqual(["keep"]);
  });

  test("forget clears a personal value wrapped in some", () => {
    const source = `
      record Note { id: Id personal body of id: Text }
      shared notes = []
      shared slot = none
      effect keep() {
        allow anyone
        notes[caller] <- Note { id: caller, body: "marked" }
        slot <- some(notes[caller])
      }
      effect forget_me() {
        allow anyone
        forget caller
      }
      screen Page { text "x" }
    `;
    const world = new World(load(source));
    expect(world.call("keep", "anna").ok).toBe(true);
    const anna = world.session("anna");
    expect(shows(world.read("slot"), "marked")).toBe(true);
    expect(world.call("forget_me", "anna").ok).toBe(true);
    expect(world.forgotten(anna)).toBe(true);
    expect(shows(world.read("slot"), "marked")).toBe(false);
    expect(shows(world.read("notes"), "marked")).toBe(false);
  });

  test("forget in the same effect clears the write it just made", () => {
    const source = `
      record Note { id: Id personal body of id: Text }
      shared notes = []
      effect both() {
        allow anyone
        notes[caller] <- Note { id: caller, body: "marked" }
        forget caller
      }
      screen Page { text "x" }
    `;
    const world = new World(load(source));
    expect(world.call("both", "anna").ok).toBe(true);
    const anna = world.session("anna");
    expect(world.forgotten(anna)).toBe(true);
    expect(shows(world.read("notes"), "marked")).toBe(false);
    expect(shows(world.log[0]?.writes, "marked")).toBe(false);
  });

  test("forget of a delivered copy waits until the other log confirms", () => {
    const source = `
      record Note {
        id: Id
        personal body of id: Text
      }
      message Copy(Note) {
        allow anyone
        id
        body
      }
      shared notes = []
      shared slips = []
      effect keep() {
        allow anyone
        notes[caller] <- Note { id: caller, body: "marked" }
      }
      effect send() {
        allow anyone
        after 0.ms file(caller, Copy(notes[caller])) key caller else file(caller, Copy(notes[caller]))
      }
      effect file(id: Id, copy: Copy) {
        allow caller == clock
        slips[id] <- copy
      }
      effect forget_me() {
        allow anyone
        forget caller
      }
      screen Page { text "x" }
    `;
    const sender = new World(load(source));
    const receiver = new World(load(source));
    sender.autoDeliver = false;
    receiver.autoDeliver = false;
    expect(sender.call("keep", "anna").ok).toBe(true);
    expect(sender.call("send", "anna").ok).toBe(true);
    expect(sender.hand(receiver)).toBe("done");
    const anna = sender.session("anna");
    expect(shows(receiver.read("slips"), "marked")).toBe(true);
    expect(sender.call("forget_me", "anna").ok).toBe(true);
    expect(shows(sender.read("notes"), "marked")).toBe(false);
    expect(shows(receiver.read("slips"), "marked")).toBe(true);
    expect(sender.forgotten(anna)).toBe(false);
    const resumed = new World(load(source));
    resumed.autoDeliver = false;
    resumed.loadLog(sender.exportLog());
    expect(resumed.forgotten(anna)).toBe(false);
    expect(resumed.miss()).toBe("drop");
    expect(resumed.forgotten(anna)).toBe(false);
    expect(shows(receiver.read("slips"), "marked")).toBe(true);
    const job = resumed.outbox.toArray()[0]!;
    const before = receiver.log.length;
    expect(receiver.accept(job)).toBe("done");
    expect(shows(receiver.read("slips"), "marked")).toBe(false);
    expect(receiver.forgotten(anna)).toBe(true);
    expect(resumed.forgotten(anna)).toBe(false);
    expect(receiver.accept(job)).toBe("duplicate");
    expect(receiver.log.length).toBe(before + 1);
    expect(resumed.hand(receiver)).toBe("duplicate");
    expect(resumed.forgotten(anna)).toBe(true);
    expect(shows(receiver.read("slips"), "marked")).toBe(false);
  });

  test("a personal field cannot ride an after without its mark", () => {
    expect(() => load(`
      record Note { id: Id personal body of id: Text }
      shared notes = []
      shared slip = ""
      effect send() {
        allow anyone
        if notes[caller] is some(note) { after 1.min file(note.body) }
      }
      effect file(copy: Text) {
        allow caller == clock
        slip <- copy
      }
      screen Page { text "x" }
    `)).toThrow(/a personal value needs a personal field/);
  });
});

describe("two logs", () => {
  const source = `
    shared debit = 0
    shared credit = 0
    effect transfer(intent: Text) {
      allow anyone
      debit <- debit + 1
      after 0.ms apply(intent) key intent else undo(intent)
    }
    effect apply(intent: Text) {
      allow caller == clock
      credit <- credit + 1
    }
    effect undo(intent: Text) {
      allow caller == clock
      credit <- 0
    }
    screen Page { text "{debit}" }
  `;

  test("the second commit lands on the other log", () => {
    const sender = new World(load(source));
    sender.autoDeliver = false;
    expect(sender.call("transfer", "anna", [vtext("a")]).ok).toBe(true);
    const crashed = new World(load(source));
    crashed.autoDeliver = false;
    crashed.loadLog(sender.exportLog());
    const receiver = new World(load(source));
    receiver.autoDeliver = false;
    expect(crashed.read("debit")).toEqual(vint(1));
    expect(crashed.read("credit")).toEqual(vint(0));
    const job = crashed.outbox.toArray()[0]!;
    expect(receiver.accept(job)).toBe("done");
    expect(receiver.accept(job)).toBe("duplicate");
    expect(receiver.read("credit")).toEqual(vint(1));
    expect(receiver.read("debit")).toEqual(vint(0));
    expect(crashed.hand(receiver)).toBe("duplicate");
    expect(crashed.read("credit")).toEqual(vint(0));
    expect(crashed.outbox.size).toBe(0);
  });

  test("a dropped message waits on the sender", () => {
    const sender = new World(load(source));
    const receiver = new World(load(source));
    sender.autoDeliver = false;
    receiver.autoDeliver = false;
    sender.call("transfer", "anna", [vtext("a")]);
    expect(sender.miss()).toBe("drop");
    expect(receiver.read("credit")).toEqual(vint(0));
    expect(sender.hand(receiver)).toBe("done");
    expect(receiver.read("credit")).toEqual(vint(1));
  });

  test("a rejection is committed on the receiving log", () => {
    const program = source.replace("credit <- credit + 1", "reject \"no\"").replace("credit <- 0", "credit <- credit + 1");
    const sender = new World(load(program));
    const receiver = new World(load(program));
    sender.autoDeliver = false;
    receiver.autoDeliver = false;
    sender.call("transfer", "anna", [vtext("a")]);
    expect(sender.hand(receiver)).toBe("done");
    expect(sender.read("debit")).toEqual(vint(1));
    expect(sender.read("credit")).toEqual(vint(0));
    expect(receiver.read("credit")).toEqual(vint(1));
    expect(receiver.log.map((event) => event.name)).toEqual(["undo"]);
  });

  test("a sender hands a later message only once the earlier one is on the other log", () => {
    const program = `
      shared first = 0
      shared second = 0
      effect send(a: Text, b: Text) {
        allow anyone
        after 0.ms left(a) key a else left(a)
        after 0.ms right(b) key b else right(b)
      }
      effect left(a: Text) {
        allow caller == clock
        first <- 1
      }
      effect right(b: Text) {
        allow caller == clock
        second <- first
      }
      screen Page { text "{first}" }
    `;
    const sender = new World(load(program));
    const receiver = new World(load(program));
    sender.autoDeliver = false;
    receiver.autoDeliver = false;
    sender.call("send", "anna", [vtext("a"), vtext("b")]);
    // The order of an intention is the sender's: it hands the first of it, and the next once that one was taken.
    expect(sender.outbox.toArray().map((job) => job.name)).toEqual(["left", "right"]);
    expect(sender.hand(receiver)).toBe("done");
    expect(receiver.read("first")).toEqual(vint(1));
    expect(sender.hand(receiver)).toBe("done");
    expect(receiver.read("second")).toEqual(vint(1));
    expect(sender.read("first")).toEqual(vint(0));
    const restarted = new World(load(program));
    restarted.autoDeliver = false;
    sender.call("send", "anna", [vtext("c"), vtext("d")]);
    expect(sender.hand(restarted)).toBe("done");
    restarted.loadLog(restarted.exportLog());
    expect(sender.hand(restarted)).toBe("done");
    expect(restarted.read("second")).toEqual(vint(1));
  });

  test("two senders do not block each other", () => {
    const left = new World(load(source));
    const right = new World(load(source));
    const receiver = new World(load(source));
    left.autoDeliver = false;
    right.autoDeliver = false;
    receiver.autoDeliver = false;
    left.call("transfer", "anna", [vtext("a")]);
    right.call("transfer", "anna", [vtext("b")]);
    expect(left.hand(receiver)).toBe("done");
    expect(right.hand(receiver)).toBe("done");
    expect(receiver.read("credit")).toEqual(vint(2));
  });
});

describe("commit cost", () => {
  const source = `
    shared stock = 0
    effect restock() {
      allow anyone
      stock <- stock + 1
    }
    screen Page { text "{stock}" }
  `;

  function commitMs(world: World, count: number): number {
    const times: number[] = [];
    for (let i = 0; i < count; i++) {
      const start = performance.now();
      expect(world.call("restock", "anna", []).ok).toBe(true);
      times.push(performance.now() - start);
    }
    return times.sort((a, b) => a - b)[Math.floor(count / 2)]!;
  }

  test("a commit does not get slower as the log grows", () => {
    const world = new World(load(source));
    const early = commitMs(world, 101);
    for (let i = 0; i < 3000; i++) world.call("restock", "anna", []);
    const late = commitMs(world, 101);
    expect(late).toBeLessThan(early * 4 + 0.2);
  });
});

describe("patch size", () => {
  const source = `
    record Note { id: Id body: Text }
    shared notes = []
    effect add(body: Text) locks notes {
      allow anyone
      let id = Id.new()
      notes[id] <- Note { id: id, body: body }
    }
    screen Page { text "x" }
  `;

  test("a collection larger than the cap still takes a small write", () => {
    const world = new World(load(source));
    world.patchMax = 600;
    for (let i = 0; i < 40; i++) expect(world.call("add", "anna", [vtext(`note ${i}`)]).ok).toBe(true);
    expect(encode(world.read("notes")!).length).toBeGreaterThan(world.patchMax);
    expect(world.call("add", "anna", [vtext("one more")]).ok).toBe(true);
  });

  test("a single write above the cap is refused", () => {
    const world = new World(load(source));
    world.patchMax = 600;
    expect(world.call("add", "anna", [vtext("x".repeat(2000))]).reject).toBe("unavailable");
    expect(world.read("notes")).toEqual({ t: "list", xs: [] });
  });
});

describe("personal marks", () => {
  const source = `
    record Customer {
      id: Id
      personal name of id: Text
      city: Text
    }
    shared customers = []
    effect join(personal name of caller: Text) {
      allow anyone
      customers[caller] <- Customer { id: caller, name: name, city: "Rome" }
    }
    effect move(city: Text) {
      allow anyone
      customers[caller].city <- city
    }
    effect leave() {
      allow anyone
      drop customers[caller]
    }
    effect forget_me() {
      allow anyone
      forget caller
    }
    screen Page { text "x" }
  `;

  // The marks that a commit swaps in place must be the marks that a rebuild from the state, the
  // log and the outbox finds.
  test("a commit leaves the same marks as a full rebuild", () => {
    const world = new World(load(source));
    const people = Array.from({ length: 8 }, (_, n) => `user${n}`);
    const marks = () => new Map(people.map((who) => [who, world.domains(world.session(who)).sort().join(",")]));
    const next = random(7);
    for (let step = 0; step < 300; step++) {
      const who = people[next(people.length)]!;
      const pick = next(10);
      if (pick < 4) world.call("join", who, [vtext(`name ${step}`)]);
      else if (pick < 7) world.call("move", who, [vtext(`city ${step}`)]);
      else if (pick < 9) world.call("leave", who, []);
      else world.call("forget_me", who, []);
      const live = marks();
      const forgotten = people.map((p) => world.forgotten(world.session(p)));
      (world as unknown as { reindex(): void }).reindex();
      expect(marks()).toEqual(live);
      expect(people.map((p) => world.forgotten(world.session(p)))).toEqual(forgotten);
    }
  });
});

describe("rows by place", () => {
  const next = random(11);
  const keys: Value[] = [vtext("7"), vint(7), vint(8), vtext("a"), vid(3), vid(4)];
  const row = (key: Value, n: number): Value => rec({ id: key, n: vint(n) });

  // What a scan finds is what the places must find, for every kind of key and row, after any run
  // of writes that carry the places from one list to the next.
  test("the place of a row is the place a scan finds", () => {
    // Each disagreement is kept and the test asserts once, so the count of checks, not of assertions, sets its time.
    const wrong: string[] = [];
    const check = (list: Value[], key: Value) => {
      const found = rowAt(list, key);
      const scanned = list.findIndex((item) => sameRow(item, key));
      if (found !== scanned && wrong.length < 5) wrong.push(`${JSON.stringify(key, (_, v) => (typeof v === "bigint" ? String(v) : v))}: ${found} and ${scanned}`);
    };
    for (let round = 0; round < 40; round++) {
      let xs: Value[] = Array.from({ length: 40 + next(40) }, (_, n) => (n % 3 === 0 ? keys[n % keys.length]! : row(vint(100 + n), n)));
      const siblings: Value[][] = [];
      for (let step = 0; step < 120; step++) {
        const key = next(3) === 0 ? vint(100 + next(120)) : next(3) === 0 ? vint(500 + next(20)) : keys[next(keys.length)]!;
        check(xs, key);
        const at = rowAt(xs, key);
        if (next(5) === 0 && xs.length > 0) {
          // A row dropped: the rows after it move up, and the places say so without a pass over the list.
          const gone = next(xs.length);
          const shorter = xs.filter((_, n) => n !== gone);
          carryRows(xs, shorter, gone, gone);
          siblings.push(xs);
          xs = shorter;
          continue;
        }
        const copy = xs.slice();
        const place = at >= 0 ? at : copy.length;
        // A new row for the same key, or another row that answers to another key.
        copy[place] = next(5) === 0 ? row(vint(500 + next(20)), step) : next(2) === 0 ? row(key, step) : key;
        carryRows(xs, copy, place, place + 1);
        if (next(4) === 0) {
          // Another list made from the same one, with another row at the same place.
          const other = xs.slice();
          other[other.length] = row(vint(900 + step), step);
          carryRows(xs, other, xs.length, xs.length + 1);
          siblings.push(other);
        }
        siblings.push(xs);
        xs = copy;
      }
      // A list that shares its places with a sibling still answers as a scan does.
      const asked = [...keys, ...Array.from({ length: 20 }, (_, n) => vint(500 + n)), ...Array.from({ length: 70 }, (_, n) => vint(900 + n))];
      // Each sibling is asked a sample of the keys, which the seed chooses, so the test does a bounded count of checks.
      for (const old of siblings) for (let n = 0; n < 24; n++) check(old, asked[next(asked.length)]!);
    }
    expect(wrong).toEqual([]);
  });

  // The places are checked before they are used, so a wrong place would still give the right answer, a
  // scan later. This counts the wrong places, and a list that was made by one write after another has none.
  test("a run of writes, drops and additions keeps every place right", () => {
    for (let round = 0; round < 20; round++) {
      let xs: Value[] = Array.from({ length: 40 + next(40) }, (_, n) => row(vid(1000 + n), n));
      let fresh = 5000;
      placeStats.wrong = 0;
      rowAt(xs, vid(1000), true);
      for (let step = 0; step < 300; step++) {
        const present = xs.length ? (xs[next(xs.length)] as Value & { t: "rec" }) : undefined;
        const pick = next(3);
        const at = pick === 2 && present ? rowAt(xs, field(present, "id")!, true) : -1;
        if (pick === 0 || !present) {
          // A row added.
          const copy = xs.slice();
          copy.push(row(vid(fresh++), step));
          carryRows(xs, copy, xs.length, copy.length);
          xs = copy;
        } else if (pick === 1) {
          // A row put back where it was, written again.
          const place = rowAt(xs, field(present, "id")!, true);
          const copy = xs.slice();
          copy[place] = row(field(present, "id")!, step);
          carryRows(xs, copy, place, place + 1);
          xs = copy;
        } else {
          const shorter = xs.filter((_, n) => n !== at);
          carryRows(xs, shorter, at, at);
          xs = shorter;
        }
        for (const probe of [vid(1000 + next(100)), vid(5000 + next(300)), ...xs.slice(0, 3).map((item) => field(item, "id")!)]) {
          expect(rowAt(xs, probe, true)).toBe(xs.findIndex((item) => sameRow(item, probe)));
        }
      }
      expect(placeStats.wrong).toBe(0);
    }
  });

  test("the rows written as a text are found, and a list with two of them says it cannot tell", () => {
    const xs = Array.from({ length: 50 }, (_, n) => rec({ id: n % 2 ? vint(n) : vtext(String(n)), n: vint(n) }));
    expect(rowsWritten(xs, "7")).toEqual([7]);
    expect(rowsWritten(xs, "8")).toEqual([8]);
    expect(rowsWritten(xs, "99")).toEqual([]);
    const twice = [...xs, rec({ id: vint(7), n: vint(0) })];
    expect(rowsWritten(twice, "7")).toBeNull();
    expect(rowsWritten(twice.slice(0, 20), "7")).toEqual([7]);
  });

  // A read by index goes through the same places as a write, and answers as a scan does, including
  // the first time a list is asked and the times after.
  test("reading a row by its id finds the row a scan finds, before and after the places are built", () => {
    const xs: Value[] = Array.from({ length: 80 }, (_, n) => (n % 4 === 0 ? vid(n) : rec({ id: vid(n), n: vint(n) })));
    const list: Value = { t: "list", xs };
    const env = new Map<string, Value>([["xs", list]]);
    const read = (key: Value) => {
      env.set("key", key);
      return evalHole({ k: "index", a: { k: "name", n: "xs" }, i: { k: "name", n: "key" } } as never, env, new Map());
    };
    for (let round = 0; round < 3; round++) {
      for (let n = 0; n < 85; n++) {
        const found = xs.find((item) => sameRow(item, vid(n)));
        expect(read(vid(n))).toEqual(found ? { t: "some", v: found } : { t: "none" });
      }
    }
  });

  test("a list of text and a list of numbers do not share a key", () => {
    const xs = Array.from({ length: 50 }, (_, n) => rec({ id: n % 2 ? vint(n) : vtext(String(n)), n: vint(n) }));
    expect(rowAt(xs, vtext("7"))).toBe(-1);
    expect(rowAt(xs, vint(7))).toBe(7);
    expect(rowAt(xs, vtext("8"))).toBe(8);
    expect(rowAt(xs, vint(8))).toBe(-1);
  });

  const source = `
    record Customer {
      id: Id
      personal name of id: Text
      city: Text
    }
    shared customers = []
    effect join(personal name of caller: Text) {
      allow anyone
      customers[caller] <- Customer { id: caller, name: name, city: "Rome" }
    }
    effect move(city: Text) {
      allow anyone
      customers[caller].city <- city
    }
    effect leave() {
      allow anyone
      drop customers[caller]
    }
    screen Page { text "x" }
  `;

  // The collection that commits leave behind is the collection that the same calls make with a
  // plain list: the same rows, in the same order, with the same cities.
  test("a collection of 100 people ends as a model of it does", () => {
    const world = new World(load(source));
    const people = Array.from({ length: 100 }, (_, n) => `user${n}`);
    const model: { who: string; city: string }[] = [];
    placeStats.built = 0;
    placeStats.wrong = 0;
    for (let step = 0; step < 600; step++) {
      const who = people[next(people.length)]!;
      const at = model.findIndex((m) => m.who === who);
      const pick = next(10);
      if (pick < 4) {
        expect(world.call("join", who, [vtext(`name ${step}`)]).ok).toBe(true);
        if (at < 0) model.push({ who, city: "Rome" });
        else model[at]!.city = "Rome";
      } else if (pick < 8) {
        // A field is written on a row that is there; with no row, the call is refused and nothing is made.
        const moved = world.call("move", who, [vtext(`city ${step}`)]);
        expect(moved.ok).toBe(at >= 0);
        if (at >= 0) model[at]!.city = `city ${step}`;
      } else {
        expect(world.call("leave", who, []).ok).toBe(true);
        if (at >= 0) model.splice(at, 1);
      }
    }
    const rows = (world.read("customers") as Value & { t: "list" }).xs;
    expect(rows).toHaveLength(model.length);
    // The places went from one commit to the next. They were built again only after many rows had been dropped, and never found wrong.
    expect(placeStats.wrong).toBe(0);
    expect(placeStats.built).toBeLessThan(8);
    expect(hasTwins(rows)).toBe(false);
    model.forEach((m, n) => {
      expect(equal(field(rows[n]!, "id")!, world.session(m.who))).toBe(true);
      expect(show(reveal(field(rows[n]!, "city")!))).toBe(m.city);
    });
  });
});

describe("forget finds every mark", () => {
  const source = `
    record Note {
      id: Id
      personal body of id: Text
      city: Text
    }
    message Copy(Note) {
      allow anyone
      id
      body
    }
    shared notes = []
    shared slips = []
    effect keep(personal body of caller: Text) {
      allow anyone
      notes[caller] <- Note { id: caller, body: body, city: "Rome" }
    }
    effect move(city: Text) {
      allow anyone
      notes[caller].city <- city
    }
    effect send() {
      allow anyone
      after 0.ms file(caller, Copy(notes[caller])) key caller else file(caller, Copy(notes[caller]))
    }
    effect file(id: Id, copy: Copy) {
      allow caller == clock
      slips[id] <- copy
    }
    effect forget_me() {
      allow anyone
      forget caller
    }
    screen Page { text "x" }
  `;

  // The same, on a disk, with the server stopped and started between the calls. What was there before a restart is
  // there after it, and what a person wrote and then asked to be forgotten is in no byte of the file.
  // Each step that flushes waits for the disk, which on Windows takes 2 to 5 s for the 300 steps: the time is the
  // disk's, so it is given more than the 5 s a test has by default.
  // The log at a path as it reads with the keys kept beside it: every event and the state, as text.
  const readable = (path: string): string => {
    const reader = new World(load(source));
    reader.keys = fileKeys(keysPath(path));
    reader.loadLog(readLogBytes(path));
    const text = JSON.stringify([reader.log, reader.read("notes"), reader.read("slips")], (_, v) => (typeof v === "bigint" ? String(v) : v));
    reader.keys.close();
    return text;
  };

  for (const seed of [3, 4, 5, 6]) test(`restarts and forgets leave the state as it was, and the file without the forgotten (seed ${seed})`, () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-disk-"));
    const path = join(dir, "app.sky.log");
    let world!: World;
    try {
      const open = () => {
        world?.closeLog?.();
        const opened = new World(load(source));
        opened.autoDeliver = false;
        attachLog(opened, path);
        return opened;
      };
      world = open();
      const people = Array.from({ length: 12 }, (_, n) => `user${n}`);
      const written = new Map<string, string[]>(people.map((who) => [who, []]));
      const state = (w: World) => [w.read("notes"), w.read("slips")];
      // A person is a cookie, so that the same one comes back after a restart.
      const act = (who: string, effect: string, args: Value[]) => {
        world.bind(who, `token-${who}`);
        return world.call(effect, who, args);
      };
      const next = random(seed);
      for (let step = 0; step < 300; step++) {
        const who = people[next(people.length)]!;
        const pick = next(14);
        if (pick < 4) {
          const word = `secret-${who}-${step}`;
          written.get(who)!.push(word);
          act(who, "keep", [vtext(word)]);
        } else if (pick < 6) act(who, "move", [vtext(`city ${step}`)]);
        else if (pick < 8) act(who, "send", []);
        else if (pick < 9) world.deliverCrossings();
        else if (pick < 11) {
          act(who, "forget_me", []);
          world.flush?.();
          // Neither in the bytes of the file, nor in the log as it is read with the keys beside it.
          const bytes = rawLog(path);
          const opened = readable(path);
          for (const word of written.get(who)!) expect(bytes.includes(word) || opened.includes(word)).toBe(false);
          written.set(who, []);
        } else {
          world.flush?.();
          const before = state(world);
          const seq = world.seq;
          world = open();
          const after = state(world);
          // The same data. A row that came from a message has its version put on it when it is read back.
          before.forEach((value, n) => expect(show(after[n] ?? NONE)).toBe(show(value ?? NONE)));
          expect(world.seq).toBe(seq);
        }
      }
      world.flush?.();
      // The search above finds what is there: the words of the people not forgotten, read with their keys.
      const opened = readable(path);
      expect(people.some((who) => written.get(who)!.some((word) => opened.includes(word)))).toBe(true);
    } finally {
      world?.closeLog?.();
      rmSync(dir, { recursive: true, force: true });
    }
  }, 30_000);

  // The index says where a person is, and a forget clears only there. So the search that proves it
  // does not use the index: it reads the log, the state, the messages, the pending jobs and the
  // snapshot for the words that the person wrote, and finds none.
  // With 6 people the rows are read one by one. With 60 the collection is long enough to keep the
  // place of each row, and a forget clears the rows that hold the person and no others.
  for (const count of [6, 60]) test(`after a forget nothing the person wrote is left in the log, the state, or a message (${count} people)`, () => {
    const world = new World(load(source));
    world.autoDeliver = false;
    const people = Array.from({ length: count }, (_, n) => `user${n}`);
    const written = new Map<string, string[]>(people.map((who) => [who, []]));
    const inside = world as unknown as { pending: { args: Value[] }[]; lastCrossing: { args: Value[]; elseArgs: Value[] } | null };
    const everywhere = (word: string): boolean => {
      const hit = (value: Value | undefined) => shows(value, word);
      for (const event of world.log) if ([event.args, event.result, event.writes, event.schedule, event.declassify, event.reads].some(hit)) return true;
      for (const name of ["notes", "slips"]) if (hit(world.read(name))) return true;
      for (const job of world.outbox) if (job.args.some(hit) || job.elseArgs.some(hit)) return true;
      for (const job of inside.pending) if (job.args.some(hit)) return true;
      if (inside.lastCrossing && (inside.lastCrossing.args.some(hit) || inside.lastCrossing.elseArgs.some(hit))) return true;
      return false;
    };
    const marks = () => new Map(people.map((who) => [who, world.domains(world.session(who)).sort().join(",")]));
    const next = random(5);
    for (let step = 0; step < count * 60; step++) {
      const who = people[next(people.length)]!;
      const pick = next(12);
      if (pick < 4) {
        const word = `secret-${who}-${step}`;
        written.get(who)!.push(word);
        world.call("keep", who, [vtext(word)]);
      } else if (pick < 6) world.call("move", who, [vtext(`city ${step}`)]);
      else if (pick < 8) world.call("send", who, []);
      else if (pick < 9) world.deliverCrossings();
      else if (pick >= 10) {
        world.call("forget_me", who, []);
        const left = written.get(who)!.filter(everywhere);
        expect(left).toEqual([]);
        written.set(who, []);
      }
      // The index of marks is rebuilt from the log and compared, on a count of steps, since the log keeps every event.
      if (pick >= 10 || step % 50 === 0) {
        const live = marks();
        (world as unknown as { reindex(): void }).reindex();
        expect(marks()).toEqual(live);
      }
    }
    // The words of the people who were not forgotten are still there.
    expect(people.some((who) => written.get(who)!.some(everywhere))).toBe(true);
  }, 30_000);
});

describe("rows by what a field holds", () => {
  // Every row whose field has that fingerprint, and every row that has none, in the order of the list.
  const expected = (xs: readonly Value[], name: string, print: string) =>
    xs.filter((row) => {
      const own = field(row, name);
      const found = own ? fingerprint(reveal(own)) : null;
      return found === null || found === print;
    });
  const prints = Array.from({ length: 6 }, (_, n) => fingerprint(vint(n))!);

  test("a list made by writes keeps its lookup right without building it again", () => {
    const next = random(5);
    for (let round = 0; round < 12; round++) {
      const row = (n: number): Value => rec({ id: vid(n), k: next(9) === 0 ? { t: "list", xs: [] } : vint(next(6)) });
      let xs: Value[] = Array.from({ length: 70 + next(40) }, (_, n) => row(n));
      let fresh = 1000;
      // The lookup is built once, then carried.
      for (const print of prints) expect(rowsWith(xs, "k", print)).toEqual(expected(xs, "k", print));
      const built = lookupStats.built;
      for (let step = 0; step < 80; step++) {
        const prev = xs;
        const kind = next(5);
        const at = next(xs.length);
        const copy = xs.slice();
        if (kind === 0) {
          // A row is replaced.
          copy[at] = rec({ id: field(xs[at]!, "id")!, k: vint(next(6)) });
          carryRows(prev, copy, at, at + 1);
        } else if (kind === 1) {
          // A row is added at the end.
          copy.push(row(fresh++));
          carryRows(prev, copy, prev.length, copy.length);
        } else if (kind === 2) {
          // A row is dropped.
          copy.splice(at, 1);
          carryRows(prev, copy, at, at);
        } else if (kind === 3) {
          // A sibling made from the same list is set aside, as a write that is not kept is.
          const aside = prev.slice();
          aside[at] = rec({ id: field(xs[at]!, "id")!, k: vint(next(6)) });
          carryRows(prev, aside, at, at + 1);
          copy[at] = rec({ id: field(xs[at]!, "id")!, k: vint(next(6)) });
          carryRows(prev, copy, at, at + 1);
        } else {
          // A row is put in the middle, which moves the rest and is not carried.
          copy.splice(at, 0, row(fresh++));
          carryRows(prev, copy, at, at + 1);
        }
        xs = copy;
        for (const print of prints) expect(rowsWith(xs, "k", print)).toEqual(expected(xs, "k", print));
        // The list that was left behind still answers as it did.
        for (const print of prints) expect(rowsWith(prev, "k", print)).toEqual(expected(prev, "k", print));
      }
      // Only a row in the middle, a sibling, and a list read after it was left may build again: a quarter of the steps at most.
      expect(lookupStats.built - built).toBeLessThan(80 * 2);
    }
  });

  test("a row that stands in two places is not lost", () => {
    // Rows may be tested that do not match, and none that match may be missing.
    const covers = (got: Value[], want: Value[]) => {
      const rest = got.filter((row) => want.includes(row));
      return rest.length === want.length && rest.every((row, i) => row === want[i]);
    };
    const twice = rec({ id: vid(1), k: vint(2) });
    const xs: Value[] = [...Array.from({ length: 80 }, (_, n) => rec({ id: vid(n + 10), k: vint(n % 6) })), twice, twice];
    for (const print of prints) expect(covers(rowsWith(xs, "k", print), expected(xs, "k", print))).toBe(true);
    const copy = xs.slice();
    copy[3] = rec({ id: vid(13), k: vint(2) });
    carryRows(xs, copy, 3, 4);
    for (const print of prints) expect(covers(rowsWith(copy, "k", print), expected(copy, "k", print))).toBe(true);
  });

  test("writes one after another build the lookup once", () => {
    let xs: Value[] = Array.from({ length: 200 }, (_, n) => rec({ id: vid(n), k: vint(n % 6) }));
    rowsWith(xs, "k", prints[0]!);
    const built = lookupStats.built;
    for (let step = 0; step < 100; step++) {
      const copy = xs.slice();
      const at = (step * 7) % xs.length;
      copy[at] = rec({ id: field(xs[at]!, "id")!, k: vint((step + 1) % 6) });
      carryRows(xs, copy, at, at + 1);
      xs = copy;
      rowsWith(xs, "k", prints[step % 6]!);
    }
    // A row dropped and a row added keep it too.
    for (let step = 0; step < 60; step++) {
      const copy = xs.slice();
      const at = (step * 11) % xs.length;
      if (step % 2 === 0) {
        copy.splice(at, 1);
        carryRows(xs, copy, at, at);
      } else {
        copy.push(rec({ id: vid(5000 + step), k: vint(step % 6) }));
        carryRows(xs, copy, xs.length, copy.length);
      }
      xs = copy;
      expect(rowsWith(xs, "k", prints[step % 6]!)).toEqual(expected(xs, "k", prints[step % 6]!));
    }
    expect(lookupStats.built).toBe(built);
  });
});

describe("a window that depends on who is looking", () => {
  // A `where` the index cannot take apart, with the same meaning: the window it gives is the one to match.
  const source = `
    record Item {
      id: Id
      owner: Id
      kind: Int
    }
    view Card(Item) {
      allow anyone
      id
      owner
      kind
    }
    shared items = []
    flow mine(items) as Card limit 6 where owner == caller sort kind
    flow mine_slow(items) as Card limit 6 where (owner == caller) == true sort kind
    flow odd(items) as Card limit 6 where caller == owner and kind > 40 sort kind
    flow odd_slow(items) as Card limit 6 where (caller == owner) == true and kind > 40 sort kind
    flow none_found(items) as Card limit 6 where kind == 7 and owner == caller
    flow none_found_slow(items) as Card limit 6 where (kind == 7) == true and (owner == caller) == true
    effect add(kind: Int) {
      allow anyone
      let id = Id.new()
      items[id] <- Item { id: id, owner: caller, kind: kind }
    }
    effect drop_first() {
      allow anyone
      items[caller] <- Item { id: caller, owner: caller, kind: 0 }
    }
    screen Page sees Card {
      for c in mine key c.id {
        text "{c.kind}"
      }
      for c in mine_slow key c.id {
        text "{c.kind}"
      }
      for c in odd key c.id {
        text "{c.kind}"
      }
      for c in odd_slow key c.id {
        text "{c.kind}"
      }
      for c in none_found key c.id {
        text "{c.kind}"
      }
      for c in none_found_slow key c.id {
        text "{c.kind}"
      }
    }
  `;

  test("the window found by the person's rows is the one found by reading every row", () => {
    const next = random(11);
    const world = new World(load(source));
    const people = ["ada", "bo", "cy", "di", "ed"];
    for (const name of people) {
      world.session(name);
      world.arrive(name, 0n);
    }
    for (let round = 0; round < 40; round++) {
      for (let i = 0; i < 8; i++) {
        const who = people[next(people.length)]!;
        expect(world.call("add", who, [vint(next(80))]).ok).toBe(true);
      }
      world.fanout(() => {
        for (const name of people) {
          const env = field(world.snapshot(name), "env");
          for (const [fast, slow] of [["mine", "mine_slow"], ["odd", "odd_slow"], ["none_found", "none_found_slow"]] as const) {
            expect(field(env, fast)).toBeDefined();
            expect(field(env, fast)).toEqual(field(env, slow));
          }
        }
      });
    }
    // The comparison is not between empty windows.
    world.fanout(() => {
      const env = field(world.snapshot("ada"), "env");
      const mine = field(env, "mine");
      const odd = field(env, "odd");
      expect(mine?.t === "list" && mine.xs.length).toBe(6);
      expect(odd?.t === "list" && odd.xs.length).toBeGreaterThan(0);
    });
  });
});

describe("reading a log by id", () => {
  // The way a patch was applied before the log was read in one pass: one list copied and scanned for each row.
  const longhand = (current: Value, rows: Value[]): Value => {
    const xs = current.t === "list" ? [...current.xs] : [];
    for (const item of rows) {
      const id = field(item, "id")!;
      const after = field(item, "after")!;
      const at = xs.findIndex((row) => {
        const found = row.t === "rec" ? reveal(field(row, "id")) : row;
        return found && (found.t === "id" || found.t === "int" || found.t === "text") ? equal(found, id) : equal(row, id);
      });
      if (after.t === "none") {
        if (at >= 0) xs.splice(at, 1);
      } else if (at >= 0) xs[at] = after;
      else xs.push(after);
    }
    return { t: "list", xs };
  };

  test("a fold of patches ends as the same patches applied one at a time do", () => {
    const next = random(3);
    for (let round = 0; round < 60; round++) {
      const ids = [...Array.from({ length: 12 }, (_, n) => vid(n)), vint(3), vtext("3"), vtext("a")];
      const start: Value = { t: "list", xs: round % 3 === 0 ? [] : Array.from({ length: 5 }, (_, n) => rec({ id: vid(n), n: vint(n) })) };
      const patches: Value[][] = Array.from({ length: 10 }, () =>
        Array.from({ length: 1 + next(4) }, () => {
          const id = ids[next(ids.length)]!;
          // Most rows keep the id they are written under. One in eight is another row put in that place.
          const written = next(8) === 0 ? ids[next(ids.length)]! : id;
          const after: Value = next(3) === 0 ? { t: "none" } : next(4) === 0 ? written : rec({ id: written, n: vint(next(100)) });
          return rec({ id, before: { t: "none" }, after });
        }),
      );
      let slow: Value = start;
      const fold = new RowFold(start);
      for (const rows of patches) {
        slow = longhand(slow, rows);
        fold.apply(rec({ k: vtext("rows"), rows: { t: "list", xs: rows } }));
        expect(applyRowPatch(slow, rec({ k: vtext("rows"), rows: { t: "list", xs: [] } }))).toEqual(slow);
      }
      expect(fold.finish()).toEqual(slow);
    }
  });

  test("the state at the end of a long log is what the commits left, and it is read in a time that follows the log", () => {
    const source = `
      record Item {
        id: Id
        label: Text
      }
      shared items = []
      effect add(label: Text) {
        allow anyone
        items[caller] <- Item { id: caller, label: label }
      }
      effect leave() {
        allow anyone
        drop items[caller]
      }
      screen Page { text "x" }
    `;
    const grow = (events: number) => {
      const next = random(9);
      const made = new World(load(source));
      for (let step = 0; step < events; step++) {
        const who = `user${next(4) === 0 ? next(step + 1) : step}`;
        if (next(8) === 0) made.call("leave", who, []);
        else made.call("add", who, [vtext(`label ${step}`)]);
      }
      return made;
    };
    // The best of a few reads, so that a machine that was busy once does not decide it.
    const read = (made: World) => {
      let best = Infinity;
      for (let i = 0; i < 4; i++) {
        const start = performance.now();
        made.folded(null);
        best = Math.min(best, performance.now() - start);
      }
      return best;
    };
    const world = grow(6000);
    expect(world.folded(null).get("items")).toEqual(world.read("items"));
    const again = new World(load(source));
    again.loadLog(world.exportLog());
    expect(again.read("items")).toEqual(world.read("items"));
    // Read one patch at a time, 6000 events took seconds and four times the events took sixteen times as long.
    // A read that follows the log takes about four times as long. The bound is on how it grows, not on the machine.
    const small = read(grow(1500));
    const large = read(world);
    expect(large).toBeLessThan(small * 12 + 25);
  });
});

describe("is some without a name", () => {
  const source = `
    record Order {
      id: Id
      total: Int
    }
    shared orders = []
    shared seen = 0
    effect open(total: Int) {
      allow anyone
      orders[caller] <- Order { id: caller, total: total }
    }
    effect count() {
      allow anyone
      if orders[caller] is some {
        seen <- seen + 1
      } else {
        seen <- seen + 100
      }
    }
    effect keep(extra: Int) {
      allow anyone
      if orders[caller] is some(found) {
        seen <- found.total + extra
      }
    }
    test "a row is there or it is not" {
      session anna
      expect orders[anna] is none
      count() as anna
      expect seen == 100
      open(5) as anna
      expect orders[anna] is some
      expect orders[anna].total == 5
      count() as anna
      expect seen == 101
      keep(2) as anna
      expect seen == 7
    }
    screen Page {
      text "orders"
    }
  `;

  test("it asks whether the row is there, and is some(found) still names what is in it", () => {
    expect(new World(load(source)).runTests()).toEqual([]);
  });

  test("a field of a row that is not there says what to do, in a test", () => {
    const missing = source.replace("expect orders[anna].total == 5", "expect orders[Id.new()].total == 5");
    const errors = new World(load(missing)).runTests();
    expect(errors).toHaveLength(1);
    expect(errors[0]).toContain("orders[Id.new()] is not there");
  });
});

describe("test blocks and the operator", () => {
  const source = `
    shared opened = 0
    effect open() {
      allow caller == operator
      opened <- opened + 1
    }
    test "the operator opens" {
      session anna
      open() as operator
      expect opened == 1
      open() as anna
      expect failure forbidden
      expect opened == 1
    }
    screen Page { text "{opened}" }
  `;

  test("as operator calls an effect as the operator", () => {
    expect(new World(load(source)).runTests()).toEqual([]);
  });
});

describe("crossing keys", () => {
  const program = (key: string, before = "") => `
    shared total = 0
    effect send(n: Int) {
      allow anyone
      ${before}
      after 0.ms apply(n) key ${key} else undo(n)
    }
    effect apply(n: Int) {
      allow caller == clock
      total <- total + n
    }
    effect undo(n: Int) {
      allow caller == clock
      total <- 0
    }
    screen Page { text "{total}" }
  `;

  test("a fresh Id bound with let is a key, and another let is not", () => {
    expect(() => load(program("ticket", "let ticket = Id.new()"))).not.toThrow();
    expect(() => load(program("ticket", "let ticket = n + 1"))).toThrow(/a crossing key is a literal Text or Int/);
    expect(() => load(program("ticket"))).toThrow(/a crossing key is a literal Text or Int/);
  });

  test("a fresh Id key keeps two sends with different arguments apart", () => {
    const world = new World(load(program("ticket", "let ticket = Id.new()")));
    expect(world.call("send", "anna", [vint(2)]).ok).toBe(true);
    expect(world.call("send", "anna", [vint(3)]).ok).toBe(true);
    expect(world.read("total")).toEqual(vint(5));
  });
});

describe("hidden field names on a screen", () => {
  const program = (ui: string) => `
    record Member {
      id: Id
      phone: Text
      city: Text
    }
    view Card(Member) {
      allow anyone
      id
      city
    }
    shared members = []
    flow cards(members) as Card limit 5
    screen Page sees Card {
      local phone = ""
      ${ui}
    }
  `;

  test("a local or a loop variable may share the name of a hidden field", () => {
    expect(() => load(program(`text "{phone}"`))).not.toThrow();
    expect(() => load(program(`for city in cards key city.id { text "{city.city}" }`))).not.toThrow();
    expect(() => load(program(`for member in cards key member.id { text "{member.city}" }`))).not.toThrow();
  });

  test("the hidden field itself stays out of reach", () => {
    expect(() => load(program(`for card in cards key card.id { text "{card.phone}" }`))).toThrow(/phone is not in the views this screen sees/);
  });
});

describe("skelpy call arguments", () => {
  const source = `
    shared total = 0
    effect add(label: Text, n: Int, price: Money[eur], who: Id) {
      allow caller == operator
      total <- total + n
    }
    screen Page { text "{total}" }
  `;
  const params = () => [...load(source).effects.get("add")!.params];

  test("words become the effect's arguments by type", () => {
    const id = "00000000000000000000000001000000";
    const args = callArgs("add", params(), ["19:00", "4", "1000", id]);
    expect(args[0]).toEqual(vtext("19:00"));
    expect(args[1]).toEqual(vint(4));
    expect(args[2]).toEqual({ t: "money", cents: 1000n, cur: "EUR" });
    const world = new World(load(source));
    expect(world.call("add", "operator", args, world.operatorId).ok).toBe(true);
    expect(world.read("total")).toEqual(vint(4));
  });

  test("a wrong count or a wrong word says what the effect takes", () => {
    expect(() => callArgs("add", params(), ["a"])).toThrow(/add takes 4 arguments, 1 given. usage: skelpy call add <file.sky> <label: Text> <n: Int> <price: Money> <who: Id>/);
    expect(() => callArgs("add", params(), ["a", "x", "1", "0".repeat(32)])).toThrow(/n is Int: "x" is not a whole number/);
    expect(() => callArgs("add", params(), ["a", "1", "1", "zz"])).toThrow(/who is Id: "zz" is not 32 hex digits/);
  });
});

describe("patches after a crossing", () => {
  const source = `
    record Pool {
      id: Id
      size: Int
    }
    record Held {
      id: Id
      ok: Bool
    }
    view PoolCard(Pool) {
      allow anyone
      id
      size
    }
    view HeldCard(Held) {
      allow anyone
      id
      ok
    }
    shared pools = []
    shared held = []
    flow open_pools(pools) as PoolCard limit 5
    flow holds(held) as HeldCard limit 5
    effect open() {
      allow caller == operator
      let id = Id.new()
      pools[id] <- Pool { id: id, size: 4 }
      id
    }
    effect ask(pool: Id) {
      allow anyone
      held[caller] <- Held { id: caller, ok: false }
      let attempt = Id.new()
      after 0.ms take(pool, caller) key attempt else drop_hold(caller)
    }
    effect take(pool: Id, who: Id) {
      allow caller == clock
      if pools[pool] is some(found) {
        pools[pool].size <- found.size - 1
        let ticket = Id.new()
        after 0.ms confirm(who) key ticket else drop_hold(who)
      }
    }
    effect confirm(who: Id) {
      allow caller == clock
      held[who].ok <- true
    }
    effect drop_hold(who: Id) {
      allow caller == clock
      drop held[who]
    }
    screen Page sees PoolCard, HeldCard {
      for item in open_pools key item.id { text "{item.size}" }
      for mine in holds key mine.id { text "held" }
    }
  `;

  test("a patch carries every collection that a chain of commits changed", () => {
    const world = new World(load(source));
    const pool = (world.call("open", "host", [], world.operatorId) as { result: Value }).result;
    world.session("luigi");
    world.snapshot("luigi");
    expect(world.call("ask", "anna", [pool]).ok).toBe(true);
    expect(world.log.map((event) => event.name)).toEqual(["open", "ask", "take", "confirm"]);
    expect(Object.keys(world.lastChanged).sort()).toEqual(["held", "pools"]);
    const patch = world.snapshot("luigi", false);
    const flows = field(patch, "flows");
    expect(flows?.t === "list" && flows.xs.map((item) => (item.t === "text" ? item.s : ""))).toContain("open_pools");
  });

  test("the same holds when the browser's call is kept and the chain is delivered after", () => {
    const world = new World(load(source));
    const pool = (world.call("open", "host", [], world.operatorId) as { result: Value }).result;
    world.session("luigi");
    world.snapshot("luigi");
    const asked = world.call("ask", "anna", [pool], undefined, undefined, undefined, undefined, { keep: true });
    expect(asked.ok).toBe(true);
    world.unlock(asked.ok ? asked.kept : undefined);
    expect(world.log.map((event) => event.name)).toEqual(["open", "ask", "take", "confirm"]);
    expect(Object.keys(world.lastChanged).sort()).toEqual(["held", "pools"]);
  });
});

describe("forget and the people watching", () => {
  const source = `
    record Member {
      id: Id
      personal name of id: Text
      city: Text
    }
    view Card(Member) {
      allow anyone
      id
      name
      city
    }
    shared members = []
    flow cards(members) as Card limit 5
    effect join(personal name of caller: Text) {
      allow anyone
      members[caller] <- Member { id: caller, name: name, city: "Rome" }
    }
    effect leave() {
      allow anyone
      forget caller
    }
    screen Page sees Card {
      for card in cards key card.id { text "{card.name}" }
    }
  `;

  test("a forget sends the collection it cleared to the windows", () => {
    const world = new World(load(source));
    world.session("luigi");
    expect(world.call("join", "anna", [vtext("Anna")]).ok).toBe(true);
    world.snapshot("luigi");
    expect(world.call("leave", "anna").ok).toBe(true);
    expect(Object.keys(world.lastChanged)).toEqual(["members"]);
    const patch = world.snapshot("luigi", false);
    const flows = field(patch, "flows");
    expect(flows?.t === "list" && flows.xs.map((item) => (item.t === "text" ? item.s : ""))).toContain("cards");
  });

  test("a deletion that arrives from another log does the same", () => {
    const source = `
      record Note {
        id: Id
        personal body of id: Text
      }
      message Copy(Note) {
        allow anyone
        id
        body
      }
      shared notes = []
      shared slips = []
      effect keep() {
        allow anyone
        notes[caller] <- Note { id: caller, body: "marked" }
        after 0.ms file(caller, Copy(notes[caller])) key caller else file(caller, Copy(notes[caller]))
      }
      effect file(id: Id, copy: Copy) {
        allow caller == clock
        slips[id] <- copy
      }
      effect forget_me() {
        allow anyone
        forget caller
      }
      screen Page { text "x" }
    `;
    const sender = new World(load(source));
    sender.autoDeliver = false;
    const receiver = new World(load(source));
    receiver.autoDeliver = false;
    expect(sender.call("keep", "anna").ok).toBe(true);
    expect(sender.hand(receiver)).toBe("done");
    expect(shows(receiver.read("slips"), "marked")).toBe(true);
    expect(sender.call("forget_me", "anna").ok).toBe(true);
    receiver.lastChanged = {};
    expect(sender.hand(receiver)).toBe("done");
    expect(shows(receiver.read("slips"), "marked")).toBe(false);
    expect(Object.keys(receiver.lastChanged)).toEqual(["slips"]);
  });
});

describe("a failed expect says what it expected", () => {
  const source = (expect: string) => `
    enum State { Held Paid }
    shared stock = 5
    shared orders = []
    effect buy() {
      allow anyone
      stock <- stock - 1
    }
    test "t" {
      session anna
      buy() as anna
      ${expect}
    }
    screen Page { text "{stock}" }
  `;
  const failure = (line: string) => new World(load(source(line))).runTests()[0];

  test("the message shows the expression, not only its kind", () => {
    expect(failure("expect stock == 5")).toBe("t: expected stock == 5 at seq 1");
    expect(failure('expect orders[anna].state is Paid')).toBe("t: expected orders[anna].state is Paid at seq 1");
    expect(failure("expect orders[anna] is some(found)")).toBe("t: expected orders[anna] is some(found) at seq 1");
    expect(failure('expect stock == 7 and history.last.name == "sell"')).toBe('t: expected stock == 7 and history.last.name == "sell" at seq 1');
  });
});

describe("a pure inside an effect or a test", () => {
  const source = (body: string, extra = "") => `
    shared n = 1
    pure twice(x: Int) -> Int { x * 2 }
    pure both(x: Int) -> Int { twice(x) + twice(x) }
    pure seen() -> Int { n }
    pure mixed(x: Int) -> Int { twice(x) + seen() }
    ${extra}
    effect e() {
      allow anyone
      ${body}
    }
    screen Page { text "{n} {preview twice(n)}" }
  `;

  test("a pure of its arguments alone is called in an effect, and runs the same there", () => {
    const world = new World(load(source("n <- twice(n) + both(1)")));
    expect(world.call("e", "anna").ok).toBe(true);
    expect(world.read("n")).toEqual(vint(6));
    expect(() => load(source("n <- preview twice(n)"))).not.toThrow();
  });

  test("a pure that reads shared state runs in an effect, on what the effect has written so far", () => {
    const world = new World(load(source("n <- seen() + 1\n      n <- mixed(1) + seen()")));
    expect(world.call("e", "anna").ok).toBe(true);
    // seen() is 1, n becomes 2, then mixed(1) = 2 + 2 = 4, plus seen() = 2
    expect(world.read("n")).toEqual(vint(6));
  });

  test("an effect that calls a pure reading a list has to lock it, through the pures that pure calls", () => {
    const list = (lock: string, body: string) => `
      shared items = []
      shared total = 0
      pure has(k: Id) -> Bool { items[k] is some }
      pure wrapped(k: Id) -> Bool { has(k) }
      effect add(x: Int) ${lock} {
        allow anyone
        ${body}
      }
      screen Page { text "{total}" }
    `;
    expect(() => load(list("", "if wrapped(caller) {\n          total <- 1\n        }"))).toThrow(/effect add must lock items/);
    expect(() => load(list("locks items", "if wrapped(caller) {\n          total <- 1\n        }"))).not.toThrow();
  });

  test("a pure does not see the names of the effect that calls it", () => {
    expect(() => load(source("let y = 5\n      n <- leak(1)", "pure leak(x: Int) -> Int { x + y }"))).toThrow(/unknown name y/);
  });

  test("a pure that calls itself does not compile", () => {
    expect(() => load(source("n <- forever(1)", "pure forever(x: Int) -> Int { forever(x) }"))).toThrow(/pure forever calls forever, which calls back/);
    expect(() => load(source("n <- ping(1)", "pure ping(x: Int) -> Int { pong(x) }\npure pong(x: Int) -> Int { ping(x) }"))).toThrow(/which calls back: ping -> pong -> ping/);
  });

  test("a test calls any pure, and the state it reads is the state at that line", () => {
    const body = `
      test "pures in a test" {
        session anna
        expect twice(2) == 4
        expect seen() == 1
        e()
        expect seen() == 6
        expect mixed(1) == 8
      }
    `;
    expect(new World(load(source("n <- twice(n) + both(1)", body))).runTests()).toEqual([]);
  });
});

describe("an input with a placeholder", () => {
  const source = (clauses: string) => `
    shared last = ""
    effect rename(next: Text) {
      allow anyone
      last <- next
    }
    pure filled(value: Text) -> Bool { value != "" }
    screen Page {
      local name = ""
      input name ${clauses} -> rename(name)
    }
  `;
  const placeholder = (clauses: string) => {
    const ui = field(new World(load(source(clauses))).snapshot("anna"), "ui");
    return JSON.stringify(ui, (_, v) => (typeof v === "bigint" ? String(v) : v));
  };

  test("the placeholder reaches the window, in any order with check and hint", () => {
    expect(placeholder(`placeholder "Your name"`)).toContain("Your name");
    const both = placeholder(`hint "fill it in" placeholder "Your name" check filled`);
    expect(both).toContain("Your name");
    expect(both).toContain("fill it in");
    expect(placeholder(`check filled placeholder "Your name" hint "fill it in"`)).toContain("Your name");
  });

  test("an input says its placeholder once, and without one it is empty", () => {
    expect(() => load(source(`placeholder "a" placeholder "b"`))).toThrow();
    expect(placeholder("")).not.toContain("Your name");
  });
});

describe("a tag before a block", () => {
  const source = (cond: string) => `
    enum State { Held Paid }
    record Order {
      id: Id
      state: State
    }
    shared orders = []
    effect pay() {
      allow anyone
      if orders[caller] is some(found) {
        if ${cond} {
          reject "already paid"
        }
      }
      orders[caller] <- Order { id: caller, state: Paid }
    }
    screen Page { text "x" }
  `;

  test("a tag that ends a condition is not a record", () => {
    expect(() => load(source("found.state == Paid"))).not.toThrow();
    expect(() => load(source("found.state is Paid"))).not.toThrow();
    expect(() => load(source("(found.state is Held) or (found.state is Paid)"))).not.toThrow();
    const world = new World(load(source("found.state == Paid")));
    expect(world.call("pay", "anna").ok).toBe(true);
    expect(world.call("pay", "anna").reject).toBe("already paid");
  });
});

describe("crossing keys are scoped to the effect they call", () => {
  const source = `
    shared taken = 0
    shared confirmed = 0
    effect request() {
      allow anyone
      after 0.ms take(caller) key caller else release(caller)
    }
    effect take(who: Id) {
      allow caller == clock
      taken <- taken + 1
      after 0.ms confirm(who) key who else release(who)
    }
    effect confirm(who: Id) {
      allow caller == clock
      confirmed <- confirmed + 1
    }
    effect release(who: Id) {
      allow caller == clock
      taken <- 0
    }
    screen Page { text "{taken} {confirmed}" }
  `;

  test("the same key value to two effects is two keys", () => {
    const world = new World(load(source));
    expect(world.call("request", "anna").ok).toBe(true);
    expect(world.log.map((event) => event.name)).toEqual(["request", "take", "confirm"]);
    expect(world.read("taken")).toEqual(vint(1));
    expect(world.read("confirmed")).toEqual(vint(1));
  });

  test("the same key to the same effect with other arguments is still a conflict", () => {
    const world = new World(load(`
      shared total = 0
      effect send(n: Int) {
        allow anyone
        after 0.ms apply(n) key caller else undo(n)
      }
      effect apply(n: Int) {
        allow caller == clock
        total <- total + n
      }
      effect undo(n: Int) {
        allow caller == clock
        total <- 0
      }
      screen Page { text "{total}" }
    `));
    expect(world.call("send", "anna", [vint(2)]).ok).toBe(true);
    expect(world.call("send", "anna", [vint(3)]).ok).toBe(true);
    expect(world.read("total")).toEqual(vint(0));
  });

  test("one effect may send the same key to two effects, but not twice to one", () => {
    const two = (second: string) => `
      shared n = 0
      effect fan(k: Text) {
        allow anyone
        after 0.ms a(1) key k else b(1)
        after 0.ms ${second} key k else b(1)
      }
      effect a(x: Int) { allow caller == clock
        n <- x }
      effect b(x: Int) { allow caller == clock
        n <- 0 }
      effect c(x: Int) { allow caller == clock
        n <- x }
      screen Page { text "{n}" }
    `;
    expect(() => load(two("c(1)"))).not.toThrow();
    expect(() => load(two("a(2)"))).toThrow(/a crossing key is used twice/);
  });

  test("a log written before the keys were scoped still loads and delivers", () => {
    const sender = new World(load(source));
    sender.autoDeliver = false;
    expect(sender.call("request", "anna").ok).toBe(true);
    // The old format kept the key as written, without the name of the effect in front of it.
    const unscope = (value: Value): Value => {
      if (value.t === "text") return value.s.startsWith("take|") ? vtext(value.s.slice("take|".length)) : value;
      if (value.t === "list") return { t: "list", xs: value.xs.map(unscope) };
      if (value.t === "rec") return { ...value, f: value.f.map(([key, item]) => [key, key === "key" ? unscope(item) : item] as [string, Value]) };
      return value;
    };
    for (const event of sender.log) event.schedule = unscope(event.schedule);
    const old = new World(load(source));
    old.autoDeliver = false;
    old.loadLog(sender.exportLog());
    expect(old.outbox.toArray().map((job) => job.key.startsWith("d:"))).toEqual([true]);
    expect(old.deliverCrossings()).toBeGreaterThan(0);
    expect(old.outbox.size).toBe(0);
    expect(old.read("taken")).toEqual(vint(1));
    expect(old.read("confirmed")).toEqual(vint(1));
  });
});

describe("a server built into one file", () => {
  test("it serves the client it was built with, and reads no file beside it", async () => {
    const server = serveMoved(await Bun.file("examples/stock/stock.sky").text(), { embedded: true, runtime: "/* the client */", port: 0, tree: diskTree("examples/stock"), entry: "stock.sky" });
    try {
      const res = await fetch(`http://localhost:${server.port}/runtime.js`);
      expect(res.status).toBe(200);
      expect(await res.text()).toBe("/* the client */");
    } finally {
      server.stop(true);
    }
  });
});

describe("identities (roadmap 3.1)", () => {
  const source = `record Order {\n  id: Id\n  n: Int\n}\nshared orders: List[Order] = []\nshared last = ""\neffect place(n: Int) -> Id {\n  allow anyone\n  let id = Id.new()\n  orders[id] <- Order { id: id, n: n }\n  last <- id.short()\n  id\n}\nscreen Page {\n  text "{last}"\n}\n`;

  test("a new identity is random, and the log keeps it, so a world read from the log has the same one", () => {
    const world = new World(load(source));
    const ids = [1n, 2n, 3n].map((n) => world.call("place", "anna", [vint(n)]).result!);
    // Not one after another: no two share their first twelve bytes, as counted ones did.
    const heads = new Set(ids.map((id) => (id.t === "id" ? Buffer.from(id.b.slice(0, 12)).toString("hex") : "")));
    expect(heads.size).toBe(3);
    const other = new World(load(source));
    expect(other.call("place", "anna", [vint(1n)]).result).not.toEqual(ids[0]);
    const again = new World(load(source));
    again.loadLog(world.exportLog());
    expect(again.read("orders")).toEqual(world.read("orders"));
  });

  test("a seed's identities are the same for the same count, so two worlds of one seed hand out the same", () => {
    const ids = seededIds(7);
    expect(ids(3)).toEqual(seededIds(7)(3));
    expect(ids(3)).not.toEqual(ids(4));
    expect(seededIds(8)(3)).not.toEqual(ids(3));
    const a = new World(load(source), undefined, { ids: seededIds(7) });
    const b = new World(load(source), undefined, { ids: seededIds(7) });
    expect(a.call("place", "anna", [vint(1n)]).result).toEqual(b.call("place", "anna", [vint(1n)]).result);
  });

  test("id.short() is eight letters to read, in two groups, without letters mistaken for others", () => {
    const world = new World(load(source));
    world.call("place", "anna", [vint(1n)]);
    const last = world.read("last");
    expect(last?.t === "text" && last.s).toMatch(/^[0-9A-HJKMNP-TV-Z]{4}-[0-9A-HJKMNP-TV-Z]{4}$/);
    // An identity of an older log, counted, has its count in these bits too, so two of them read apart.
    expect(shortId(vid(1))).toBe("000G-0000");
    expect(shortId(vid(2))).not.toBe(shortId(vid(1)));
    expect(shortId({ t: "id", b: new Uint8Array(16).fill(255) })).toBe("ZZZZ-ZZZZ");
    expect(() => load(source.replace("id.short()", "\"x\".short()"))).toThrow(/short is asked of an Id/);
  });
});

describe("the library (roadmap 3.2)", () => {
  // A value of the library, read through a shared value that an effect writes: `out <- <expr>`.
  const value = (expr: string, declare = "") => {
    const world = new World(load(`${declare}\nshared out = [] \neffect make() locks out {\n  allow anyone\n  out <- [${expr}]\n}\nscreen Page {\n  text "x"\n}\n`));
    const done = world.call("make", "anna", []);
    if (!done.ok) throw new Error(done.failure ?? done.reject ?? "refused");
    const out = world.read("out");
    return show(out?.t === "list" ? out.xs[0]! : NONE);
  };
  const refused = (expr: string, declare = "") => () => load(`${declare}\nshared out = []\neffect make() locks out {\n  allow anyone\n  out <- [${expr}]\n}\nscreen Page {\n  text "x"\n}\n`);

  test("Text: length in characters, trim, lower, upper, starts_with, ends_with", () => {
    expect(value(`"caffè ☕".length()`)).toBe("7");
    expect(value(`"  a b  ".trim()`)).toBe("a b");
    expect(value(`"ÀbC".lower()`)).toBe("àbc");
    expect(value(`"àbc".upper()`)).toBe("ÀBC");
    expect(value(`"order-12".starts_with("order-")`)).toBe("true");
    expect(value(`"order-12".ends_with("13")`)).toBe("false");
  });

  test("Int.parse gives the number a text writes, or none", () => {
    expect(value(`Int.parse("42")`)).toBe("some(42)");
    expect(value(`Int.parse("-7")`)).toBe("some(-7)");
    for (const text of ["", " 42", "4 2", "+1", "1.5", "12a", "9223372036854775808"]) expect(value(`Int.parse("${text}")`)).toBe("none");
    expect(value(`Int.parse("9223372036854775807")`)).toBe("some(9223372036854775807)");
    expect(refused(`Int.parse(3)`)).toThrow(/Int.parse takes the Text to read/);
    expect(refused(`Int.read("3")`)).toThrow(/Int has parse, and not read/);
    expect(refused(`Int`)).toThrow(/Int is a kind, and is not a value/);
  });

  test("min and max of two values of one kind", () => {
    expect(value(`max(3, 7)`)).toBe("7");
    expect(value(`min(3 eur, 7 eur)`)).toBe(show({ t: "money", cents: 3n, cur: "EUR" }));
    expect(value(`min("b", "a")`)).toBe("a");
    expect(refused(`max(3, "a")`)).toThrow(/max takes two Ints, two amounts of one currency, two Times, or two Texts, found Int and Text/);
    expect(refused(`max(3 eur, 3 usd)`)).toThrow(/max takes two Ints/);
    expect(refused(`min(3)`)).toThrow(/min takes two values, found 1/);
    expect(() => load(`pure max(a: Int) -> Int { a }\nscreen Page {\n  text "x"\n}\n`)).toThrow(/max is a form of the language, and a pure cannot take its name/);
  });

  test("List: length, first, last", () => {
    expect(value(`[4, 5, 6].length()`)).toBe("3");
    expect(value(`[4, 5, 6].first()`)).toBe("some(4)");
    expect(value(`[4, 5, 6].last()`)).toBe("some(6)");
    expect(value(`append([0], 1).first()`)).toBe("some(0)");
  });

  test("an amount: a percent rounded as it says, and a split whose parts sum back", () => {
    const eur = (cents: bigint) => show({ t: "money", cents, cur: "EUR" });
    // 22% of 1.05 EUR is 23.1 cents; of 0.25 EUR it is 5.5, halfway.
    expect(value(`105 eur.percent(22, "half_even")`)).toBe(eur(23n));
    expect(value(`25 eur.percent(22, "half_even")`)).toBe(eur(6n));
    expect(value(`75 eur.percent(22, "half_even")`)).toBe(eur(16n));
    expect(value(`75 eur.percent(22, "half_up")`)).toBe(eur(17n));
    expect(value(`105 eur.percent(22, "down")`)).toBe(eur(23n));
    expect(value(`105 eur.percent(22, "up")`)).toBe(eur(24n));
    expect(value(`(-75 eur).percent(22, "half_up")`)).toBe(eur(-17n));
    expect(value(`(-105 eur).percent(22, "down")`)).toBe(eur(-23n));
    expect(value(`(-105 eur).percent(22, "up")`)).toBe(eur(-24n));
    // A minus reads after a method, as in arithmetic: -100 eur.split(3) is the minus of a list, and does not compile.
    expect(refused(`-100 eur.split(3)`)).toThrow(/a minus wants an Int or an amount, found List\[Money\[eur\]\]/);
    expect(value(`100 eur.split(3)`)).toBe(`[${eur(34n)}, ${eur(33n)}, ${eur(33n)}]`);
    expect(value(`(-100 eur).split(3)`)).toBe(`[${eur(-34n)}, ${eur(-33n)}, ${eur(-33n)}]`);
    expect(value(`sum(1000 eur.split(7), 0 eur) { p in p }`)).toBe(eur(1000n));
    expect(refused(`100 eur.percent(22)`)).toThrow(/percent takes Int and rounding, found 1 argument/);
    expect(refused(`100 eur.percent(22, "nearest")`)).toThrow(/percent says how it rounds, as one of "half_even", "half_up", "down", "up"/);
    // A split into no parts is refused when it runs, and the server log says why.
    const split = new World(load(`shared out = []\neffect make(n: Int) locks out {\n  allow anyone\n  out <- 100 eur.split(n)\n}\nscreen Page {\n  text "x"\n}\n`));
    expect(split.call("make", "anna", [vint(0n)]).ok).toBe(false);
    expect(split.logs.join("\n")).toContain("an amount is split into one part or more");
  });

  test("first and last find a row by a condition, ordered by a field, and none when no row holds", () => {
    const declare = `record W {\n  id: Id\n  turn: Int\n  name: Text\n}\nshared line: List[W] = []\neffect add(turn: Int, name: Text) {\n  allow anyone\n  let id = Id.new()\n  line[id] <- W { id: id, turn: turn, name: name }\n}`;
    const world = new World(load(`${declare}\nshared out = ""\neffect pick(least: Int) locks line {\n  allow anyone\n  let a = first(line) { w in w.turn >= least } by turn\n  let b = last(line) { w in w.turn >= least } by turn\n  let c = first(line) { w in w.turn >= least }\n  let d = last(line) { w in w.turn > 100 }\n  out <- "{a is some} {b is some} {c is some} {d is some}"\n  if a is some(x) {\n    if b is some(y) {\n      if c is some(z) {\n        out <- "{x.name} {y.name} {z.name} {d is some}"\n      }\n    }\n  }\n}\nscreen Page {\n  text "x"\n}\n`));
    for (const [turn, name] of [[5, "e"], [2, "b"], [9, "i"], [2, "b2"], [9, "i2"]] as const) world.call("add", "anna", [vint(turn), vtext(name)]);
    world.call("pick", "anna", [vint(2n)]);
    // The smallest turn, the earliest of a tie; the largest, the latest of a tie; the first in order; none.
    expect(show(world.read("out")!)).toBe("b i2 e false");
    expect(() => load(`${declare}\nshared out = 0\neffect pick() locks line {\n  allow anyone\n  if first(line) { w in w.turn } by turn is some(x) {\n    out <- x.turn\n  }\n}\nscreen Page {\n  text "x"\n}\n`)).toThrow(/first finds a row for which its body is true, and it is Int/);
    expect(() => load(`${declare}\nshared out = 0\neffect pick() locks line {\n  allow anyone\n  if first(line) { w in true } by id is some(x) {\n    out <- x.turn\n  }\n}\nscreen Page {\n  text "x"\n}\n`)).toThrow(/first orders by a field that is an Int, an amount, a Time, or a Text, and id is Id/);
    expect(() => load(`${declare}\nshared out = 0\neffect pick() {\n  allow anyone\n  if first(line) { w in true } is some(x) {\n    out <- x.turn\n  }\n}\nscreen Page {\n  text "x"\n}\n`)).toThrow(/must lock line/);
  });

  test("a method not on the list of its kind does not compile, and says the list", () => {
    expect(refused(`"a".reverse()`)).toThrow(/Text has no method reverse/);
    expect(refused(`3.length()`)).toThrow(/Int has no methods/);
    try {
      refused(`"a".reverse()`)();
    } catch (err) {
      expect((err as CompileError).help).toBe("the methods of Text are contains, length, trim, lower, upper, starts_with, ends_with");
    }
    // A slip of the keys in a method is mended as a name is.
    try {
      refused(`"a".lenght()`)();
    } catch (err) {
      expect((err as CompileError).help).toBe("did you mean `length`?");
      expect((err as CompileError).replace).toEqual([{ span: (err as CompileError).span, old: "lenght", text: "length" }]);
    }
  });
});

describe("the order and the window of a flow (roadmap 3.3)", () => {
  const chat = (flow: string) => `record Message {\n  id: Id\n  n: Int\n  body: Text\n}\nview Line(Message) {\n  allow anyone\n  id\n  n\n  body\n}\nshared messages: List[Message] = []\nshared said = 0\n${flow}\neffect say(body: Text) {\n  allow anyone\n  said <- said + 1\n  let id = Id.new()\n  messages[id] <- Message { id: id, n: said, body: body }\n}\nscreen Chat sees Line {\n  for m in recent key m.id {\n    text "{m.body}"\n  }\n}\n`;
  const bodies = (world: World, who: string) => (show(world.snapshot(who, true)).match(/m[0-9]+/g) ?? []).join(" ");
  const said = (world: World, from: number, to: number) => {
    for (let n = from; n <= to; n++) world.call("say", "anna", [vtext(`m${n}`)]);
  };

  test("limit from end shows the last rows, in their order, and goes on showing the last as rows come", () => {
    const world = new World(load(chat("flow recent(messages) as Line limit 3 from end sort n")));
    world.session("bruno");
    said(world, 1, 5);
    expect(bodies(world, "bruno")).toBe("m3 m4 m5");
    said(world, 6, 6);
    expect(bodies(world, "bruno")).toBe("m4 m5 m6");
    // A window that scrolled to the top stays there.
    world.setScroll("bruno", "recent", 0);
    said(world, 7, 7);
    expect(bodies(world, "bruno")).toBe("m1 m2 m3");
  });

  test("sort desc orders from the largest, and the first rows of it are the latest", () => {
    const world = new World(load(chat("flow recent(messages) as Line limit 3 sort n desc")));
    world.session("bruno");
    said(world, 1, 5);
    expect(bodies(world, "bruno")).toBe("m5 m4 m3");
    expect(() => load(chat("flow recent(messages) as Line limit 3 from start sort n"))).toThrow(/limit 3 from end shows the last rows/);
  });

  test("a flow neither filters nor sorts by a personal field, whose value the order would tell", () => {
    const personal = chat("flow recent(messages) as Line limit 3 sort body").replace("  body: Text\n}\nview", "  personal body of id: Text\n}\nview");
    expect(() => load(personal)).toThrow(/body is personal, and the order of the rows would tell every window something of it/);
    expect(() => load(personal.replace("sort body", "where body == \"x\""))).toThrow(/body is personal, and which rows a window gets would tell it something of it/);
  });
});

describe("forms (roadmap 3.4)", () => {
  const program = (screen: string, extra = "") => `shared opened = 0\n${extra}\neffect add_item(title: Text, qty: Int) {\n  allow anyone\n  if qty < 1 {\n    reject "an item has a quantity"\n  }\n  opened <- opened + 1\n}\nscreen Items {\n  local title = ""\n  local qty = 1\n${screen}\n}\n`;
  const form = `  form {\n    input title label "Title"\n    input qty: Int label "Quantity"\n    button "Open" -> add_item(title, qty)\n    if refusal add_item is some(why) {\n      text "{why}"\n    }\n  }`;

  test("a form tells the window what each input is cleared to, and an input what it reads", () => {
    const world = new World(load(program(form)));
    world.session("anna");
    const sent = show(world.snapshot("anna", true));
    expect(sent).toContain("form: true, k: el");
    expect(sent).toContain("resets: [{ init: { k: text, s:  }, name: title }, { init: { k: int, n: 1 }, name: qty }]");
    expect(sent).toContain("kind: Int");
    expect(sent).toContain("k: refusal, name: add_item");
  });

  test("an input holds the kind of what it binds: a Text, or an Int", () => {
    const kinds = (prog: Program) => elements([...prog.screens.values()][0]!.ui).flatMap((el) => (el.model ? [`${el.model.name}: ${el.model.kind ?? "Text"}`] : []));
    expect(kinds(load(program(`  input title\n  input qty`)))).toEqual(["title: Text", "qty: Int"]);
    expect(() => load(program(`  local price = 1 eur\n  input price`))).toThrow(/price is Money\[eur\], and an input holds Text or an Int/);
  });

  test("refusal names an effect, is read on a screen, and is a word only before a name", () => {
    expect(() => load(program(`  if refusal add_iten is some(why) {\n    text "{why}"\n  }`))).toThrow(/unknown effect add_iten/);
    expect(() => load(program(`  text "x"`, `shared last = ""\neffect note() {\n  allow anyone\n  if refusal add_item is some(why) {\n    last <- why\n  }\n}`))).toThrow(/refusal add_item is what a window was told, and a screen reads it/);
    expect(() => load(program(`  text "{refusal}"`, `shared refusal = 2`))).not.toThrow();
    // Inside a condition too, and not only as the whole of it.
    expect(() => load(program(`  text "x"`, `pure quiet() -> Bool { true and refusal add_item is none }`))).toThrow(/refusal add_item is what a window was told, and a screen reads it/);
  });
});

// A new version checked against the log before it runs (roadmap 6.1, docs/design/updates.md): what the log holds that
// the program would lose is refused when the log is opened and by `skelpy check --log`, each with its fix, and a name
// given up on purpose is said with `retired`.
import { describe, expect, test } from "bun:test";
import { join } from "path";
import { writeFileSync } from "fs";
import { World } from "../src/runtime/world.ts";
import { vint } from "../src/value/value.ts";
import { folders, load, mistakesOf } from "./helpers.ts";

const CLI = join(import.meta.dir, "../src/serve/cli.ts");
const folder = folders("update");

const orders = `record Order {
  id: Id
  n: Int
}

shared orders: List[Order] = []
shared count = 0

effect place(n: Int) -> Id {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, n: n }
  count <- count + 1
  after 60000.ms remind(id)
  id
}

effect remind(id: Id) {
  allow caller == clock
  count <- count + 1
}
`;

// A log the first version wrote: an order placed, and a reminder waiting for its time.
function written(): Uint8Array {
  const world = new World(load(orders));
  expect(world.call("place", "anna", [vint(3n)]).ok).toBe(true);
  return world.exportLog();
}

const opened = (source: string, bytes: Uint8Array) => () => new World(load(source)).loadLog(bytes);

describe("a new version against the log", () => {
  test("a version that only adds reads the log", () => {
    const bytes = written();
    const world = new World(load(`${orders}\nshared notes = ""\n`));
    world.loadLog(bytes);
    expect(world.read("count")).toEqual(vint(1n));
  });

  test("a stored name the program no longer declares is refused, and retired gives it up", () => {
    const bytes = written();
    const without = orders.replace("shared count = 0\n", "").replaceAll("  count <- count + 1\n", "");
    expect(opened(without, bytes)).toThrow("the log holds count, which the program no longer declares: declare it, name it with was, or give it up with retired count");
    const world = new World(load(`${without}\nretired count\n`));
    world.loadLog(bytes);
    expect(world.shared.has("count")).toBe(false);
    // Its history stays.
    expect(world.log.length).toBe(1);
  });

  test("a record the log holds rows of that the program no longer has is refused, with its collection, and both may be retired", () => {
    const bytes = written();
    const without = orders.replace(/record Order \{[^}]*\}\n\nshared orders: List\[Order\] = \[\]\n/, "").replace("  orders[id] <- Order { id: id, n: n }\n", "");
    expect(opened(without, bytes)).toThrow("the log holds record Order, which the program no longer has; declare it, name it with was, or give it up with retired Order");
    expect(opened(`${without}\nretired Order\n`, bytes)).toThrow("the log holds orders, which the program no longer declares");
    const world = new World(load(`${without}\nretired Order, orders\n`));
    world.loadLog(bytes);
    expect(world.shared.has("orders")).toBe(false);
  });

  test("a message waiting for an effect the program dropped, or that takes other arguments now, is refused", () => {
    const bytes = written();
    const dropped = orders.replace("  after 60000.ms remind(id)\n", "").replace(/effect remind[\s\S]*$/, "");
    expect(opened(dropped, bytes)).toThrow("a job of remind waits in the log, and the program no longer has remind: keep it, or name it with was, until what waits for it has run");
    const changed = orders.replace("after 60000.ms remind(id)", "after 60000.ms remind(id, 1)").replace("effect remind(id: Id)", "effect remind(id: Id, times: Int)");
    expect(opened(changed, bytes)).toThrow("a job of remind waits in the log with what remind no longer takes: remind takes 2 arguments, 1 given");
    // Renamed with was, it is the same effect.
    const renamed = orders.replace("after 60000.ms remind(id)", "after 60000.ms nudge(id)").replace("effect remind(id: Id)", "effect nudge(id: Id) was remind");
    expect(() => new World(load(renamed)).loadLog(bytes)).not.toThrow();
  });

  test("a write waiting for a connection the program dropped is refused", () => {
    const source = `secret shop = connect("memory://shop")
shared sold = 0
effect sell(shop: secret, n: Int) {
  allow anyone
  sold <- sold + n
  after 0.ms shop.exec("insert into sales (n) values ($1)", n) key n else refused(n)
}
effect refused(n: Int) {
  allow caller == clock
  sold <- sold - n
}
`;
    const world = new World(load(source));
    world.autoDeliver = false;
    expect(world.call("sell", "anna", [vint(2n)]).ok).toBe(true);
    const bytes = world.exportLog();
    const without = `shared sold = 0\neffect sell(n: Int) {\n  allow anyone\n  sold <- sold + n\n}\neffect refused(n: Int) {\n  allow caller == clock\n  sold <- sold - n\n}\n`;
    expect(opened(without, bytes)).toThrow("a write to shop waits in the log, and the program no longer has the connection shop");
  });

  test("every problem is said at once", () => {
    const bytes = written();
    const without = orders.replace("shared count = 0\n", "").replaceAll("  count <- count + 1\n", "").replace("  after 60000.ms remind(id)\n", "").replace(/effect remind[\s\S]*$/, "");
    let message = "";
    try {
      opened(without, bytes)();
    } catch (err) {
      message = (err as Error).message;
    }
    expect(message.split("\n")).toHaveLength(2);
  });

  test("a log read by a tool runs nothing that waits in it", () => {
    const world = new World(load(orders));
    world.autoDeliver = false;
    world.call("place", "anna", [vint(1n)]);
    world.advance(120_000);
    const bytes = world.exportLog();
    const read = World.reading(load(orders), bytes);
    expect(read.log.length).toBe(world.log.length);
    expect(read.read("count")).toEqual(world.read("count"));
  });
});

describe("retired", () => {
  test("names what the log knew, not a name of the program, nor one a was reads, and each once", () => {
    const reasons = (source: string) => mistakesOf(() => load(source)).map((err) => err.reason);
    expect(reasons(`${orders}\nretired count\n`)).toEqual(["count is a name of the program, and retired names one the program gave up"]);
    expect(reasons(orders.replace("shared count = 0", "shared total = 0 was count").replaceAll("count <- count", "total <- total") + "\nretired count\n")).toEqual(["count is read as total, by its was"]);
    expect(reasons(`${orders}\nretired old, old\n`)).toEqual(["old is already retired"]);
  });
});

describe("skelpy check --log", () => {
  test("says what of a log the program would lose, and changes nothing", () => {
    const dir = folder();
    const bytes = written();
    writeFileSync(join(dir, "app.sky"), orders);
    // The log as the version that made it wrote it.
    const log = join(dir, "app.sky.log");
    writeFileSync(log, bytes);
    const run = (args: string[]) => {
      const proc = Bun.spawnSync([process.execPath, CLI, ...args], { cwd: dir, stdout: "pipe", stderr: "pipe" });
      return { code: proc.exitCode, out: new TextDecoder().decode(proc.stdout), err: new TextDecoder().decode(proc.stderr) };
    };
    const ok = run(["check", "app.sky", "--log", "app.sky.log"]);
    expect(ok.code).toBe(0);
    expect(ok.out).toContain("app.sky.log: the program reads it whole (1 event)");
    writeFileSync(join(dir, "next.sky"), orders.replace("shared count = 0\n", "").replaceAll("  count <- count + 1\n", ""));
    const lost = run(["check", "next.sky", "--log", "app.sky.log"]);
    expect(lost.code).toBe(1);
    expect(lost.err).toContain("app.sky.log: the log holds count, which the program no longer declares");
    expect(run(["check", "app.sky", "--log", "none.log"]).code).toBe(2);
  });
});

// A new version checked against the log before it runs (roadmap 6.1, docs/design/updates.md): what the log holds that
// the program would lose is refused when the log is opened and by `skelpy check --log`, each with its fix, and a name
// given up on purpose is said with `retired`.
import { describe, expect, test } from "bun:test";
import { join } from "path";
import { writeFileSync } from "fs";
import { World } from "../src/runtime/world.ts";
import { decode, encode } from "../src/value/codec.ts";
import { field, rec, vint, vtext, type Value } from "../src/value/value.ts";
import { logHolder, readLogBytes } from "../src/log/disk.ts";
import { serveProgram, takeOver } from "../src/serve/http.ts";
import { folders, load, mistakesOf, serveMoved } from "./helpers.ts";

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

describe("a new version that takes over", () => {
  const first = `shared n = 0

effect add(k: Int) {
  allow anyone
  n <- n + k
}
`;
  const second = `${first}\nshared notes = ""\n`;

  // A window of a server: what it was sent, and a way to say something and wait for the answer.
  async function window(port: number) {
    const got: Value[] = [];
    let closed: number | null = null;
    const ws = await new Promise<WebSocket>((resolve, reject) => {
      const socket = new WebSocket(`ws://127.0.0.1:${port}/live`, { headers: { origin: `http://127.0.0.1:${port}`, cookie: "skelpy=anna-token" } } as never);
      socket.binaryType = "arraybuffer";
      socket.onmessage = (ev) => got.push(decode(new Uint8Array(ev.data as ArrayBuffer)));
      socket.onclose = (ev) => (closed = ev.code);
      socket.onopen = () => resolve(socket);
      socket.onerror = () => reject(new Error("no socket"));
    });
    const say = (fields: Record<string, Value>) => ws.send(encode(rec(fields)));
    const answer = async (id: string) => {
      for (let i = 0; i < 200; i++) {
        const found = got.find((msg) => field(msg, "id")?.t === "text" && (field(msg, "id") as { s: string }).s === id);
        if (found) return found;
        await Bun.sleep(10);
      }
      return null;
    };
    say({ k: vtext("hello"), seq: vint(0n), base: { t: "bool", v: false } });
    const add = async (id: string, k: bigint) => {
      say({ k: vtext("call"), id: vtext(id), name: vtext("add"), args: { t: "list", xs: [vint(k)] }, field: vtext(""), gen: vint(0n) });
      return answer(id);
    };
    return { ws, add, answer, closed: () => closed };
  }

  test("takes the log and the port, and the windows come to it; one that would lose something, or a refused hand-over, leaves the old one going", async () => {
    const dir = folder({ "app.sky": first });
    const file = join(dir, "app.sky");
    let replaced = false;
    const old = serveProgram(first, { file, port: 0, hostname: "127.0.0.1", replaced: () => (replaced = true) });
    const port = old.port!;
    let next: ReturnType<typeof serveProgram> | null = null;
    try {
      const anna = await window(port);
      expect(field((await anna.add("one", 2n))!, "k")).toEqual(vtext("ok"));
      // A version that would lose n stops before the old one is asked anything.
      await expect(takeOver(`effect add(k: Int) {\n  allow anyone\n}\n`, { file, port, hostname: "127.0.0.1" })).rejects.toThrow("the log holds n, which the program no longer declares");
      // Asked for the log and then given it back, the old one goes on, and answers what came meanwhile.
      const holder = logHolder(`${file}.log`)!;
      const step = (name: string) => fetch(`http://127.0.0.1:${holder.control}/${name}`, { method: "POST", headers: { "x-skelpy-operator": holder.token! } });
      expect((await step("let-go")).status).toBe(200);
      const held = anna.add("two", 3n);
      await Bun.sleep(50);
      expect((await step("resume")).status).toBe(200);
      expect(field((await held)!, "k")).toEqual(vtext("ok"));
      // And taken over, the log and the port are the new version's, and the window is told to connect again.
      next = await takeOver(second, { file, port, hostname: "127.0.0.1" });
      for (let i = 0; i < 100 && anna.closed() === null; i++) await Bun.sleep(10);
      expect(anna.closed()).toBe(1012);
      for (let i = 0; i < 100 && !replaced; i++) await Bun.sleep(10);
      expect(replaced).toBe(true);
      const again = await window(port);
      expect(field((await again.add("three", 4n))!, "k")).toEqual(vtext("ok"));
      // What the old version wrote is the new one's.
      const page = await fetch(`http://127.0.0.1:${port}/`);
      expect(page.status).toBe(200);
      expect(logHolder(`${file}.log`)!.control).not.toBe(holder.control);
      const read = World.reading(load(second), readLogBytes(`${file}.log`));
      expect(read.read("n")).toEqual(vint(9n));
      again.ws.close();
    } finally {
      next?.stop(true);
      old.stop(true);
    }
  });
});

describe("skelpy dev --take-over", () => {
  test("a second process takes the place of the first, which ends", async () => {
    const dir = folder({ "app.sky": `shared n = 0\n\neffect add(k: Int) {\n  allow anyone\n  n <- n + k\n}\n` });
    const port = String(20000 + Math.floor(Math.random() * 20000));
    const started = (args: string[]) => {
      const proc = Bun.spawn([process.execPath, CLI, "dev", "app.sky", "--port", port, ...args], { cwd: dir, stdout: "pipe", stderr: "pipe" });
      const seen = (async () => {
        let out = "";
        const decoder = new TextDecoder();
        for await (const chunk of proc.stdout) {
          out += decoder.decode(chunk);
          if (out.includes(`localhost:${port}`)) return true;
        }
        return false;
      })();
      return { proc, seen };
    };
    const old = started([]);
    let next: ReturnType<typeof started> | null = null;
    try {
      expect(await old.seen).toBe(true);
      next = started(["--take-over"]);
      expect(await next.seen).toBe(true);
      expect(await old.proc.exited).toBe(0);
      expect((await fetch(`http://127.0.0.1:${port}/`)).status).toBe(200);
    } finally {
      // Ended before the folder is removed: on Windows a process holds its folder until it has.
      old.proc.kill();
      next?.proc.kill();
      await old.proc.exited;
      await next?.proc.exited;
    }
  }, 30000);
});

describe("a window drawn with another version", () => {
  test("is sent its screen whole, and one of another page is told to load it again", async () => {
    const server = serveMoved(`shared n = 0\neffect add() {\n  allow anyone\n  n <- n + 1\n}\nscreen Page {\n  text "{n}"\n}\n`, { port: 0, hostname: "127.0.0.1" });
    try {
      const hello = async (fields: Record<string, Value>, call = false) => {
        const got: Value[] = [];
        const ws = await new Promise<WebSocket>((resolve) => {
          const socket = new WebSocket(`ws://127.0.0.1:${server.port}/live`, { headers: { origin: `http://127.0.0.1:${server.port}`, cookie: "skelpy=anna-token" } } as never);
          socket.binaryType = "arraybuffer";
          socket.onmessage = (ev) => got.push(decode(new Uint8Array(ev.data as ArrayBuffer)));
          socket.onopen = () => resolve(socket);
        });
        ws.send(encode(rec({ k: vtext("hello"), base: { t: "bool", v: true }, ...fields })));
        // A call, so the server has an event a window connecting again is brought up to date from.
        if (call) ws.send(encode(rec({ k: vtext("call"), id: vtext("one"), name: vtext("add"), args: { t: "list", xs: [] }, field: vtext(""), gen: vint(0n) })));
        for (let i = 0; i < 80 && got.length < (call ? 3 : 1); i++) await Bun.sleep(25);
        ws.close();
        return got[0]!;
      };
      const first = await hello({ seq: vint(0n) }, true);
      const text = (msg: Value, name: string) => (field(msg, name) as { s: string } | undefined)?.s ?? "";
      expect(text(first, "k")).toBe("snap");
      const drawn = text(first, "drawn");
      const page = text(first, "page");
      expect(drawn).not.toBe("");
      // The same version is brought up to date; another is sent its screen whole; another page is loaded again.
      expect(text(await hello({ seq: vint(1n), drawn: vtext(drawn), page: vtext(page) }), "k")).toBe("patch");
      expect(text(await hello({ seq: vint(1n), drawn: vtext("another"), page: vtext(page) }), "k")).toBe("snap");
      expect(text(await hello({ seq: vint(1n), drawn: vtext(drawn), page: vtext("another") }), "k")).toBe("reload");
    } finally {
      server.stop(true);
    }
  });
});

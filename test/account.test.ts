import { describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { attachLog } from "../src/log/disk.ts";
import { typedCode } from "../src/runtime/call/admit.ts";
import { World } from "../src/runtime/world.ts";
import { load, serveMoved } from "./helpers.ts";
import { loopback, sessionCookie } from "../src/serve/http.ts";
import { vtext, type Value } from "../src/value/value.ts";

const source = `
  record Note { id: Id, body: Text }
  shared notes = []
  effect write(body: Text) {
    allow anyone
    notes[caller] <- Note { id: caller, body: body }
  }
  screen Page { text "x" }
`;

const rows = (world: World): Value[] => {
  const notes = world.read("notes");
  return notes?.t === "list" ? notes.xs : [];
};

function worldWithClock() {
  const world = new World(load(source));
  let now = 1_000_000;
  world.now = () => now;
  return { world, tick: (ms: number) => void (now += ms) };
}

// What a log holds on disk, in whichever form: a database's file and its write-ahead log, or the file.
function rawLog(path: string): string {
  const fs = require("fs");
  const parts = [path, `${path}-wal`].filter((p) => fs.existsSync(p)).map((p) => fs.readFileSync(p).toString("latin1"));
  return parts.join("");
}

describe("one person on two devices", () => {
  test("a code makes a second device the same person", () => {
    const { world } = worldWithClock();
    const first = world.bind("w1", "laptop");
    world.call("write", "w1", [vtext("from the laptop")]);
    const code = world.linkCode("laptop")!;
    const joined = world.join(code, "1.2.3.4");
    expect(joined).not.toBeNull();
    expect(joined).not.toBe("busy");
    const token = (joined as { token: string }).token;
    expect(token).not.toBe("laptop");
    const second = world.bind("w2", token);
    expect(second).toEqual(first);
    world.call("write", "w2", [vtext("from the phone")]);
    expect(rows(world).length).toBe(1);
  });

  test("a code is typed by a person, so how it is typed does not matter", () => {
    const { world } = worldWithClock();
    world.bind("w1", "laptop");
    const code = world.linkCode("laptop")!;
    expect(code).toMatch(/^[0-9A-Z]{5}-[0-9A-Z]{5}$/);
    const loose = ` ${code.toLowerCase().replace("-", " ")} `;
    expect(typedCode(loose)).toBe(typedCode(code));
    expect(world.join(loose, "a")).not.toBeNull();
  });

  test("a code is used once", () => {
    const { world } = worldWithClock();
    world.bind("w1", "laptop");
    const code = world.linkCode("laptop")!;
    expect(world.join(code, "a")).toHaveProperty("token");
    expect(world.join(code, "b")).toBeNull();
  });

  test("a code runs out after five minutes", () => {
    const { world, tick } = worldWithClock();
    world.bind("w1", "laptop");
    const code = world.linkCode("laptop")!;
    tick(5 * 60_000 - 1);
    const fresh = world.linkCode("laptop")!;
    tick(2);
    expect(world.join(code, "a")).toBeNull();
    expect(world.join(fresh, "a")).toHaveProperty("token");
  });

  test("a window that was never opened is nobody to link", () => {
    const { world } = worldWithClock();
    expect(world.linkCode("never-seen")).toBeNull();
  });

  test("a person has a few live codes, and the oldest goes", () => {
    const { world } = worldWithClock();
    world.bind("w1", "laptop");
    const codes = Array.from({ length: 6 }, () => world.linkCode("laptop")!);
    expect(world.join(codes[0]!, "a")).toBeNull();
    expect(world.join(codes[5]!, "a")).toHaveProperty("token");
  });

  test("guessing is slowed: ten wrong codes from one address, and it is told to wait", () => {
    const { world, tick } = worldWithClock();
    world.bind("w1", "laptop");
    const code = world.linkCode("laptop")!;
    for (let i = 0; i < 10; i++) expect(world.join("ABCDE-FGHJ" + i, "9.9.9.9")).toBeNull();
    expect(world.join(code, "9.9.9.9")).toBe("busy");
    // Another address is not held back, and the first is let in again later.
    expect(world.join("ZZZZZ-ZZZZZ", "8.8.8.8")).toBeNull();
    tick(10 * 60_000);
    // The code itself ran out too, so a new one is made.
    expect(world.join(code, "9.9.9.9")).toBeNull();
    expect(world.join(world.linkCode("laptop")!, "9.9.9.9")).toHaveProperty("token");
  });

  test("the other devices can be signed out, and the one that asked stays", () => {
    const { world } = worldWithClock();
    const person = world.bind("w1", "laptop");
    const phone = (world.join(world.linkCode("laptop")!, "a") as { token: string }).token;
    const tablet = (world.join(world.linkCode("laptop")!, "a") as { token: string }).token;
    expect(world.signedOut(phone)).toBe(false);
    expect(world.signOutOthers("laptop")).toBe(2);
    expect(world.signedOut(phone)).toBe(true);
    expect(world.signedOut(tablet)).toBe(true);
    expect(world.signedOut("laptop")).toBe(false);
    expect(world.bind("w2", "laptop")).toEqual(person);
    expect(world.bind("w3", phone)).not.toEqual(person);
  });

  test("a person's devices are listed, with this one first, and one is signed out on its own", () => {
    const { world, tick } = worldWithClock();
    world.bind("w1", "laptop");
    world.seen("laptop");
    const phone = (world.join(world.linkCode("laptop")!, "a") as { token: string }).token;
    const tablet = (world.join(world.linkCode("laptop")!, "a") as { token: string }).token;
    tick(60_000);
    world.seen(phone);
    world.bind("w9", "stranger");
    const listed = world.devices("laptop");
    expect(listed.map((d) => d.current)).toEqual([true, false, false]);
    expect(listed[1]!.seen).toBe(1_060_000);
    expect(listed[2]!.seen).toBeNull();
    // A device is named by the hash of its token, which lets no one in, and no device of another person is there.
    expect(listed.some((d) => d.device === phone || d.device === tablet)).toBe(false);
    expect(world.signOutOthers("laptop", listed[2]!.device)).toBe(1);
    expect(world.signedOut(tablet)).toBe(true);
    expect(world.signedOut(phone)).toBe(false);
    // A device of another person is not signed out by naming it.
    expect(world.signOutOthers("stranger", listed[1]!.device)).toBe(0);
    expect(world.signedOut(phone)).toBe(false);
  });

  test("a code made before the others were signed out does not bring one back", () => {
    const { world } = worldWithClock();
    world.bind("w1", "laptop");
    const code = world.linkCode("laptop")!;
    (world.join(world.linkCode("laptop")!, "a") as { token: string }).token;
    world.signOutOthers("laptop");
    expect(world.join(code, "a")).toBeNull();
  });
});

describe("and it is still so after a restart", () => {
  // A file that is open cannot be removed on Windows, and a server that starts again is a process that ended.
  const held: World[] = [];
  function inDir<T>(use: (path: string) => T): T {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-account-"));
    try {
      return use(join(dir, "app.sky.log"));
    } finally {
      for (const world of held.splice(0)) world.closeLog?.();
      rmSync(dir, { recursive: true, force: true });
    }
  }
  const open = (path: string) => {
    held.at(-1)?.closeLog?.();
    const world = new World(load(source));
    attachLog(world, path);
    held.push(world);
    return world;
  };

  test("the second device is the same person, and the log has no token in it", () => {
    inDir((path) => {
      const first = open(path);
      const person = first.bind("w1", "laptop");
      first.call("write", "w1", [vtext("a")]);
      const phone = (first.join(first.linkCode("laptop")!, "a") as { token: string }).token;
      first.flush?.();
      const text = rawLog(path);
      expect(text).not.toContain(phone);
      const again = open(path);
      expect(again.bind("w2", phone)).toEqual(person);
    });
  });

  test("a device that was signed out stays signed out", () => {
    inDir((path) => {
      const first = open(path);
      const person = first.bind("w1", "laptop");
      first.call("write", "w1", [vtext("a")]);
      const phone = (first.join(first.linkCode("laptop")!, "a") as { token: string }).token;
      first.signOutOthers("laptop");
      first.flush?.();
      const again = open(path);
      expect(again.bind("w2", "laptop")).toEqual(person);
      expect(again.bind("w3", phone)).not.toEqual(person);
    });
  });
});

describe("the page and its routes", () => {
  async function serve<T>(use: (base: string) => Promise<T>): Promise<T> {
    const server = serveMoved(source, { embedded: true, runtime: "/* the client */", port: 0 });
    try {
      return await use(`http://localhost:${server.port}`);
    } finally {
      server.stop(true);
    }
  }
  const same = (base: string) => ({ origin: base, "content-type": "application/json" });
  const cookieOf = (res: Response) => /skelpy=([^;]+)/.exec(res.headers.get("set-cookie") ?? "")?.[1] ?? "";

  test("/account is a page, and it gives a cookie to a device that has none", async () => {
    await serve(async (base) => {
      const res = await fetch(`${base}/account`);
      expect(res.status).toBe(200);
      expect(await res.text()).toContain("Sign out the other devices");
      expect(cookieOf(res)).not.toBe("");
    });
  });

  test("a post from another origin, or from none, is refused", async () => {
    await serve(async (base) => {
      for (const path of ["/account/link", "/account/join", "/account/others", "/account/devices"]) {
        expect((await fetch(`${base}${path}`, { method: "POST" })).status).toBe(403);
        expect((await fetch(`${base}${path}`, { method: "POST", headers: { origin: "https://elsewhere.example" } })).status).toBe(403);
      }
    });
  });

  test("a body larger than its route takes is refused before it is read, and a window's frame too", async () => {
    await serve(async (base) => {
      const big = new Uint8Array((1 << 20) + 1);
      expect((await fetch(`${base}/operator`, { method: "POST", body: big })).status).toBe(413);
      // A code is a few bytes: a body of more is read as none.
      const join = await fetch(`${base}/account/join`, { method: "POST", headers: same(base), body: JSON.stringify({ code: "x".repeat(8000) }) });
      expect(join.status).toBe(404);
      const host = base.replace("http://", "ws://");
      const ws = new WebSocket(`${host}/live`, { headers: { origin: base } } as unknown as string[]);
      await new Promise((resolve) => ws.addEventListener("open", resolve));
      const closed = new Promise<number>((resolve) => ws.addEventListener("close", (event) => resolve(event.code)));
      ws.send(new Uint8Array((1 << 20) + 1));
      expect(await closed).toBe(1009);
    });
  });

  test("a device that was never opened has nobody to link", async () => {
    await serve(async (base) => {
      const res = await fetch(`${base}/account/link`, { method: "POST", headers: { ...same(base), cookie: "skelpy=nothing-yet" } });
      expect(res.status).toBe(409);
    });
  });

  test("a wrong code is 404 and a right one gives the new device its cookie", async () => {
    await serve(async (base) => {
      // A window that opens the app is a person: it connects, and then it can link.
      const socket = new WebSocket(`${base.replace("http", "ws")}/live`, { headers: { origin: base, cookie: "skelpy=laptop-token" } } as never);
      await new Promise((resolve, reject) => {
        socket.onopen = resolve;
        socket.onerror = reject;
      });
      const link = await fetch(`${base}/account/link`, { method: "POST", headers: { ...same(base), cookie: "skelpy=laptop-token" } });
      expect(link.status).toBe(200);
      const { code } = (await link.json()) as { code: string };
      const wrong = await fetch(`${base}/account/join`, { method: "POST", headers: same(base), body: JSON.stringify({ code: "AAAAA-AAAAA" }) });
      expect(wrong.status).toBe(404);
      const joined = await fetch(`${base}/account/join`, { method: "POST", headers: same(base), body: JSON.stringify({ code }) });
      expect(joined.status).toBe(200);
      expect(cookieOf(joined)).not.toBe("");
      expect(cookieOf(joined)).not.toBe("laptop-token");
      const reused = await fetch(`${base}/account/join`, { method: "POST", headers: same(base), body: JSON.stringify({ code }) });
      expect(reused.status).toBe(404);
      socket.close();
    });
  });
});

describe("the cookie", () => {
  test("is Secure when it is asked for, and the machine itself is told apart", () => {
    expect(sessionCookie("t")).toContain("Secure");
    expect(sessionCookie("t", false)).not.toContain("Secure");
    for (const host of ["localhost:4173", "127.0.0.1:4173", "[::1]:4173", "app.localhost", "localhost"]) expect(loopback(host)).toBe(true);
    for (const host of ["example.com", "localhost.example.com", "10.0.0.5:4173", "192.168.1.2", null]) expect(loopback(host)).toBe(false);
  });

  test("is Secure when the request came over https, and a browser on plain http can keep it", async () => {
    const warned: string[] = [];
    const previous = console.warn;
    console.warn = (line: string) => warned.push(line);
    const server = serveMoved(source, { embedded: true, runtime: "/* the client */", port: 0, trustProxy: true });
    try {
      const res = await fetch(`http://localhost:${server.port}/account`);
      const cookie = res.headers.get("set-cookie") ?? "";
      expect(cookie).toContain("HttpOnly");
      expect(cookie).not.toContain("Secure");
      // A server reached by a name over plain http sets a cookie the browser sends back, and says why it is not Secure.
      const named = await fetch(`http://127.0.0.1:${server.port}/account`, { headers: { host: "example.com" } });
      expect(named.headers.get("set-cookie") ?? "").not.toContain("Secure");
      expect(warned.some((line) => line.includes("example.com is served over plain http"))).toBe(true);
      const proxied = await fetch(`http://127.0.0.1:${server.port}/account`, { headers: { host: "example.com", "x-forwarded-proto": "https" } });
      expect(proxied.headers.get("set-cookie") ?? "").toContain("Secure");
    } finally {
      server.stop(true);
      console.warn = previous;
    }
  });

  test("a window whose first request is the socket is given its cookie on the upgrade", async () => {
    const server = serveMoved(source, { embedded: true, runtime: "/* the client */", port: 0 });
    try {
      let answer = "";
      const socket = await Bun.connect({
        hostname: "127.0.0.1",
        port: server.port!,
        socket: {
          data(_, bytes) {
            answer += new TextDecoder().decode(bytes);
          },
        },
      });
      socket.write(`GET /live HTTP/1.1\r\nHost: localhost:${server.port}\r\nOrigin: http://localhost:${server.port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n`);
      for (let i = 0; i < 50 && !answer.includes("\r\n\r\n"); i++) await Bun.sleep(20);
      socket.end();
      expect(answer).toStartWith("HTTP/1.1 101");
      expect(answer.toLowerCase()).toContain("set-cookie: skelpy=");
    } finally {
      server.stop(true);
    }
  });
});

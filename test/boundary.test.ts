import { describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { attachLog } from "../src/log/disk.ts";
import { World } from "../src/runtime/world.ts";
import { load, serveMoved } from "./helpers.ts";
import { addressOf, portOf, sameOrigin } from "../src/serve/http.ts";
import { decode, encode } from "../src/value/codec.ts";
import { kindError } from "../src/value/kind.ts";
import { field, rec, vid, vint, vtext, type Value } from "../src/value/value.ts";

const source = `
  enum Mood { Happy Sad }
  record Note { id: Id
    personal body of id: Text }
  message Brief(Note) { allow anyone
    body }
  shared count = 0
  shared note: Text = ""
  shared total: Money[eur] = 0 eur
  shared mood = Happy
  shared ids: List[Id] = []
  shared notes = []
  effect bump() {
    allow anyone
    count <- count + 1
  }
  effect say(t: Text) {
    allow anyone
    note <- t
  }
  effect add(n: Int) {
    allow anyone
    count <- count + n
  }
  effect pay(m: Money[eur]) {
    allow anyone
    total <- total + m
  }
  effect feel(m: Mood) {
    allow anyone
    mood <- m
  }
  effect keep(xs: List[Id]) locks ids {
    allow anyone
    ids <- xs
  }
  effect maybe(o: Option[Int]) {
    allow anyone
    count <- 7
  }
  effect write(personal body of caller: Text) {
    allow anyone
    notes[caller] <- Note { id: caller, body: body }
  }
  screen Page { text "{count}" }
`;

const world = () => new World(load(source));
const refused = (w: World, effect: string, args: Value[]) => {
  const before = w.log.length;
  const outcome = w.call(effect, "anna", args);
  expect(outcome.ok).toBe(false);
  expect(w.log.length).toBe(before);
};

describe("what a window sends is checked against what the effect asks for", () => {
  test("a value of another kind never reaches the program", () => {
    const w = world();
    refused(w, "say", [vint(5)]);
    refused(w, "say", [{ t: "list", xs: [] }]);
    refused(w, "add", [vtext("3")]);
    refused(w, "add", [{ t: "none" }]);
    expect(w.read("note")).toEqual(vtext(""));
    expect(w.read("count")).toEqual(vint(0));
  });

  test("the number of arguments is the number of parameters", () => {
    const w = world();
    refused(w, "add", []);
    refused(w, "add", [vint(1), vint(2)]);
    refused(w, "bump", [vint(1)]);
    expect(w.call("bump", "anna", []).ok).toBe(true);
  });

  test("a Money has the currency that was asked for", () => {
    const w = world();
    refused(w, "pay", [{ t: "money", cents: 100n, cur: "USD" }]);
    refused(w, "pay", [{ t: "money", cents: 100n, cur: "eur" }]);
    refused(w, "pay", [vint(100)]);
    expect(w.call("pay", "anna", [{ t: "money", cents: 100n, cur: "EUR" }]).ok).toBe(true);
    expect(w.read("total")).toEqual({ t: "money", cents: 100n, cur: "EUR" });
  });

  test("a tag is one of the enum, an Id is sixteen bytes, and a list is a list of what it says", () => {
    const w = world();
    refused(w, "feel", [{ t: "tag", name: "Angry" }]);
    refused(w, "feel", [vtext("Happy")]);
    expect(w.call("feel", "anna", [{ t: "tag", name: "Sad" }]).ok).toBe(true);
    refused(w, "keep", [{ t: "list", xs: [vid(1), vtext("x")] }]);
    refused(w, "keep", [{ t: "list", xs: [{ t: "id", b: new Uint8Array(3) }] }]);
    expect(w.call("keep", "anna", [{ t: "list", xs: [vid(1), vid(2)] }]).ok).toBe(true);
  });

  test("an Option takes none, some, or the value", () => {
    const w = world();
    for (const arg of [{ t: "none" } as Value, { t: "some", v: vint(1) } as Value, vint(1)]) expect(w.call("maybe", "anna", [arg]).ok).toBe(true);
    refused(w, "maybe", [vtext("x")]);
  });

  test("a personal value is checked for what it holds, and is still the caller's", () => {
    const w = world();
    refused(w, "write", [vint(1)]);
    // A mark of a person is made by the server, so one sent from outside is refused, and so is a forgotten value.
    const forged: Value = { t: "personal", subject: vid(77), v: vtext("EVIL") };
    expect(w.call("write", "anna", [forged]).failure).toBe("unavailable");
    expect(w.call("write", "anna", [{ t: "forgotten" }]).failure).toBe("unavailable");
    expect(w.call("write", "anna", [vtext("mine")]).ok).toBe(true);
    const rows = w.read("notes");
    const stored = rows?.t === "list" ? rows.xs[0] : undefined;
    const body = stored?.t === "rec" ? stored.f.find(([key]) => key === "body")?.[1] : undefined;
    expect(body?.t === "personal" && body.subject).not.toEqual(vid(77));
  });

  test("a record has the fields of its record and no others", () => {
    const w = world();
    const prog = w.prog;
    const type = { name: "Note", span: { line: 1, col: 1 } };
    expect(kindError(prog, rec({ id: vid(1), body: vtext("x") }), type)).toBeNull();
    expect(kindError(prog, rec({ id: vid(1), body: vint(1) }), type)).toMatch(/body of Note/);
    expect(kindError(prog, rec({ id: vid(1), body: vtext("x"), secret: vtext("x") }), type)).toMatch(/secret is not a field of Note/);
    expect(kindError(prog, rec({ id: vid(1) }), type)).toMatch(/Note has no body/);
    expect(kindError(prog, { ...rec({ id: vid(1), body: vtext("x") }), type: "Other" }, type)).toMatch(/Other where Note/);
    expect(kindError(prog, rec({ body: vtext("x"), id: vid(1) }), { name: "Brief", span: type.span })).toMatch(/id is not a field of Brief/);
  });
});

describe("a call that was answered is not run again", () => {
  function inDir<T>(use: (path: string) => T): T {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-boundary-"));
    const worlds: World[] = [];
    try {
      return use(join(dir, "app.sky.log"));
    } finally {
      for (const w of opened.splice(0)) w.closeLog?.();
      void worlds;
      rmSync(dir, { recursive: true, force: true });
    }
  }
  const opened: World[] = [];
  const reopen = (path: string): World => {
    const w = world();
    attachLog(w, path);
    opened.push(w);
    return w;
  };

  test("the same id after a restart gives the same answer and writes nothing", () => {
    inDir((path) => {
      const first = reopen(path);
      first.bind("w1", "a".repeat(32));
      expect(first.call("add", "w1", [vint(5)], undefined, "call-1").ok).toBe(true);
      first.closeLog?.();
      const second = reopen(path);
      second.bind("w1", "a".repeat(32));
      expect(second.read("count")).toEqual(vint(5));
      const again = second.call("add", "w1", [vint(5)], undefined, "call-1");
      expect(again.ok).toBe(true);
      expect(second.read("count")).toEqual(vint(5));
      expect(second.call("add", "w1", [vint(5)], undefined, "call-2").ok).toBe(true);
      expect(second.read("count")).toEqual(vint(10));
    });
  });

  test("the answer belongs to the person who made the call", () => {
    const w = world();
    w.bind("w1", "a".repeat(32));
    w.bind("w2", "b".repeat(32));
    w.call("add", "w1", [vint(1)], undefined, "shared-id");
    w.call("add", "w2", [vint(1)], undefined, "shared-id");
    expect(w.read("count")).toEqual(vint(2));
  });

  test("an id is a few characters, and the answers kept are bounded", () => {
    const w = world();
    expect(w.call("bump", "anna", [], undefined, "x".repeat(65)).ok).toBe(false);
    expect(w.call("bump", "anna", [], undefined, "x".repeat(64)).ok).toBe(true);
    w.callQuota = Number.MAX_SAFE_INTEGER;
    for (let i = 0; i < 10_050; i++) w.call("bump", "anna", [], undefined, `id-${i}`);
    expect(w.memo.size).toBe(10_000);
  });
});

describe("the server reads who is asking from the socket", () => {
  const req = (headers: Record<string, string>) => new Request("http://localhost/", { headers });

  test("x-forwarded-for is read only behind a proxy that is trusted", () => {
    expect(addressOf(req({ "x-forwarded-for": "6.6.6.6" }), "10.0.0.1", false)).toBe("10.0.0.1");
    expect(addressOf(req({ "x-forwarded-for": "6.6.6.6, 9.9.9.9" }), "10.0.0.1", true)).toBe("9.9.9.9");
    expect(addressOf(req({}), "10.0.0.1", true)).toBe("10.0.0.1");
    expect(addressOf(req({}), null, false)).toBe("local");
  });

  test("an origin that is not a URL is another origin", () => {
    expect(sameOrigin("http://localhost:1", "localhost:1")).toBe(true);
    expect(sameOrigin("null", "localhost:1")).toBe(false);
    expect(sameOrigin("not a url", "localhost:1")).toBe(false);
    expect(sameOrigin(null, "localhost:1")).toBe(false);
    expect(sameOrigin("http://evil.example", "localhost:1")).toBe(false);
  });
});

describe("the routes and the socket answer a bad request with a refusal", () => {
  async function serve<T>(use: (base: string, port: number) => Promise<T>): Promise<T> {
    const server = serveMoved(source, { embedded: true, runtime: "/* the client */", port: 0 });
    try {
      return await use(`http://localhost:${portOf(server)}`, portOf(server));
    } finally {
      server.stop(true);
    }
  }

  test("a screen that does not exist is 404, and a path that is not text is 400", async () => {
    await serve(async (base) => {
      expect((await fetch(`${base}/screens/Page.bin`)).status).toBe(200);
      expect((await fetch(`${base}/screens/Nope.bin`)).status).toBe(404);
      expect((await fetch(`${base}/screens/%E0%A4%A.bin`)).status).toBe(400);
    });
  });

  test("what is only read answers a change with 405", async () => {
    await serve(async (base) => {
      for (const [method, path] of [["DELETE", "/"], ["POST", "/app.css"], ["PUT", "/screens/Page.bin"], ["POST", "/runtime.js"]] as const) {
        const res = await fetch(`${base}${path}`, { method });
        expect([method, path, res.status, res.headers.get("allow")]).toEqual([method, path, 405, "GET, HEAD"]);
      }
      expect((await fetch(`${base}/`, { method: "HEAD" })).status).toBe(200);
    });
  });

  test("an origin of null is 403, and a cookie that is not text is a new person", async () => {
    await serve(async (base) => {
      expect((await fetch(`${base}/account/link`, { method: "POST", headers: { origin: "null" } })).status).toBe(403);
      expect((await fetch(`${base}/`, { headers: { cookie: "skelpy=%E0%A4%A" } })).status).toBe(200);
    });
  });

  test("a frame that is not a value closes the socket, and the next window is served", async () => {
    await serve(async (base, port) => {
      const open = () =>
        new Promise<WebSocket>((resolve, reject) => {
          const socket = new WebSocket(`ws://localhost:${port}/live`, { headers: { origin: base } } as never);
          socket.binaryType = "arraybuffer";
          socket.onopen = () => resolve(socket);
          socket.onerror = reject;
        });
      const bad = await open();
      const closed = new Promise<number>((resolve) => (bad.onclose = (ev) => resolve(ev.code)));
      bad.send(new Uint8Array([255, 255, 255, 255, 1, 2, 3]));
      expect(await closed).toBe(1003);
      const good = await open();
      const heard = new Promise<string>((resolve) => (good.onmessage = () => resolve("snapshot")));
      good.send(encode(rec({ k: vtext("hello"), seq: vint(0), base: { t: "bool", v: false } })));
      expect(await heard).toBe("snapshot");
      good.close();
    });
  });
});

describe("a window sets only what its screen keeps", () => {
  const program = `
    shared stock = 0
    shared price = 5
    effect set_price(p: Int) {
      allow caller == operator
      price <- p
    }
    effect buy() {
      allow stock > 0
      stock <- stock - 1
      q = "bought"
    }
    screen Page {
      local q = ""
      presence cursor = 0
      text "{stock} {q}"
    }
  `;

  test("a name the screen does not keep, or a value of another kind, is refused", () => {
    const w = new World(load(program));
    w.session("anna");
    expect(w.windowValueError("anna", "caller", vint(1))).toContain("not a local or a presence");
    expect(w.windowValueError("anna", "operator", vint(1))).toContain("not a local or a presence");
    expect(w.windowValueError("anna", "stock", vint(1000000))).toContain("not a local or a presence");
    expect(w.windowValueError("anna", "q", vint(5))).toContain("Text is asked for");
    expect(w.windowValueError("anna", "cursor", vtext("x"))).toContain("Int is asked for");
    expect(w.windowValueError("anna", "q", { t: "personal", subject: { t: "id", b: new Uint8Array(16) }, v: vtext("x") } as Value)).toContain("only the server makes");
    expect(w.windowValueError("anna", "q", { t: "forgotten" } as Value)).toContain("only the server makes");
    expect(w.windowValueError("anna", "q", vtext("x".repeat(70_000)))).toContain("at most");
    expect(w.windowValueError("anna", "q", vtext("a draft"))).toBeNull();
    expect(w.windowValueError("anna", "cursor", vint(3))).toBeNull();
  });

  test("what a window keeps is not among the names an effect reads", () => {
    const w = new World(load(program));
    w.session("mallory");
    // Even set past the check, a window name does not reach the effect: the language's names and shared state do.
    w.setLocal("mallory", "q", vtext("operator"));
    expect(w.call("set_price", "mallory", [vint(1)]).failure).toBe("forbidden");
    expect(w.call("buy", "mallory", []).failure).toBe("forbidden");
  });

  test("the socket closes on an assign of a name the screen does not keep", async () => {
    const server = serveMoved(program, { embedded: true, runtime: "/* the client */", port: 0 });
    try {
      const base = `http://localhost:${server.port}`;
      const socket = await new Promise<WebSocket>((resolve, reject) => {
        const s = new WebSocket(`ws://localhost:${server.port}/live`, { headers: { origin: base } } as never);
        s.binaryType = "arraybuffer";
        s.onopen = () => resolve(s);
        s.onerror = reject;
      });
      const closed = new Promise<number>((resolve) => (socket.onclose = (ev) => resolve(ev.code)));
      socket.send(encode(rec({ k: vtext("hello"), seq: vint(0), base: { t: "bool", v: false } })));
      socket.send(encode(rec({ k: vtext("assign"), name: vtext("caller"), value: { t: "id", b: new Uint8Array(16) }, gen: vint(0) })));
      expect(await closed).toBe(1003);
    } finally {
      server.stop(true);
    }
  });

  test("the compiler holds the names a screen keeps", () => {
    const wrong = (src: string) => {
      try {
        load(src);
        return "";
      } catch (err) {
        return String(err);
      }
    };
    expect(wrong(`screen Page {\n presence caller = 0\n text "x"\n}`)).toContain("caller is the identity");
    expect(wrong(`shared n = 0\nscreen Page {\n presence n = 0\n text "x"\n}`)).toContain("presence cannot use a shared name");
    expect(wrong(`screen Page {\n local x = 0\n presence x = 0\n text "x"\n}`)).toContain("already made here");
    expect(wrong(`effect e() {\n allow anyone\n x = 5\n}\nscreen Page {\n local x = "a"\n text "{x}"\n}`)).toContain("x is Text on screen Page, found Int");
  });
});

describe("a row reaches a window only through a view that allows it", () => {
  const program = `
    record Member {
      id: Id
      name: Text
      salary: Int
    }
    view Pub(Member) {
      allow anyone
      id
      name
    }
    view Own(Member) {
      allow id == caller
      id
      salary
    }
    view Admin(Member) {
      allow caller == operator
      id
      salary
    }
    shared members: List[Member] = []
    flow everyone(members) as Pub limit 10
    flow mine(members) as Own limit 10
    flow all(members) as Admin limit 10
    effect join(name: Text, salary: Int) {
      allow anyone
      members[caller] <- Member { id: caller, name: name, salary: salary }
    }
    screen Page sees Pub, Own, Admin {
      for g in everyone key g.id { text "{g.name}" }
      for g in mine key g.id { text "{g.salary}" }
      for g in all key g.id { text "{g.salary}" }
    }
  `;
  const bytes = (w: World, who: string) => new TextDecoder().decode(encode(w.snapshot(who, true)));

  test("a field the view does not list is not on the wire, and a row the view does not allow is not sent", () => {
    const w = new World(load(program));
    w.session("anna");
    w.session("bob");
    w.call("join", "anna", [vtext("anna"), vint(250001)]);
    w.call("join", "bob", [vtext("bob"), vint(30001)]);
    const env = field(w.snapshot("bob", true), "env")!;
    const rows = (name: string) => (field(env, name) as { xs: Value[] }).xs;
    expect(rows("everyone").map((row) => (row as { f: [string, Value][] }).f.map(([key]) => key))).toEqual([["id", "name"], ["id", "name"]]);
    expect(rows("mine").length).toBe(1);
    expect(field(rows("mine")[0]!, "salary")).toEqual(vint(30001));
    expect(rows("all").length).toBe(0);
    expect(bytes(w, "bob")).toContain("anna");
  });

  test("a flow names its view, a view says who may see it, and a screen sees what it names", () => {
    const wrong = (src: string) => {
      try {
        load(src);
        return "";
      } catch (err) {
        return String(err);
      }
    };
    const base = `record G {\n id: Id\n n: Int\n}\nshared gs: List[G] = []\n`;
    expect(wrong(`${base}flow raw(gs) limit 10\nscreen Page { text "x" }`)).toContain("names the view it sends");
    expect(wrong(`${base}view V(G) {\n id\n}\nflow f(gs) as V limit 10\nscreen Page sees V { text "x" }`)).toContain("view V must allow");
    expect(wrong(`${base}view V(H) {\n allow anyone\n id\n}\nscreen Page { text "x" }`)).toContain("unknown record H");
    expect(wrong(`${base}view V(G) {\n allow anyone\n nope\n}\nscreen Page { text "x" }`)).toContain("nope is not a field of G");
    // What a screen reads of a flow is worked out from its template: it does not say sees.
    expect(wrong(`${base}view V(G) {\n allow anyone\n id\n}\nflow f(gs) as V limit 10\nscreen Page {\n for g in f key g.id { text "{g.id}" }\n}`)).toBe("");
  });
});

describe("a window receives only what its screen reads", () => {
  const program = `
    record Config {
      api_key: Text
      fee: Int
    }
    shared config = Config { api_key: "sk-live-123", fee: 3 }
    shared door_code = "4711"
    shared stock = 5
    shared hidden_total = 0
    pure left() -> Int { stock }
    effect open(code: Text) {
      allow code == door_code
      config.fee <- 4
    }
    screen Page {
      text "fee {config.fee}, {preview left()} left"
    }
  `;

  test("a shared name no screen reads is not sent, and of a record only the fields it reads", () => {
    const w = new World(load(program));
    w.session("eve");
    const env = field(w.snapshot("eve", true), "env")!;
    expect(field(env, "door_code")).toBeUndefined();
    expect(field(env, "hidden_total")).toBeUndefined();
    expect(field(env, "stock")).toEqual(vint(5));
    expect((field(env, "config") as { f: [string, Value][] }).f.map(([key]) => key)).toEqual(["fee"]);
    expect(new TextDecoder().decode(encode(w.snapshot("eve", true)))).not.toContain("sk-live-123");
    w.call("open", "eve", [vtext("4711")]);
    const changed = field(w.snapshot("eve", false), "changed")!;
    expect(new TextDecoder().decode(encode(changed))).not.toContain("sk-live-123");
    expect(field(field(changed, "config")!, "fee")).toEqual(vint(4));
  });
});

describe("a person's value reaches only that person's window", () => {
  const program = `
    record Card {
      id: Id
      title: Text
      personal note of id: Text
    }
    view CardView(Card) {
      allow anyone
      id
      title
      note
    }
    shared cards: List[Card] = []
    shared last: Option[Card] = none
    flow board(cards) as CardView limit 10
    effect add(title: Text, personal note of caller: Text) {
      allow anyone
      cards[caller] <- Card { id: caller, title: title, note: note }
    }
    effect peek(g: Id) {
      allow anyone
      if cards[g] is some(held) {
        last <- some(held)
      }
    }
    screen Page sees CardView {
      for c in board key c.id { text "{c.title} {c.note}" }
      if last is some(l) { text "{l.title} {l.note}" }
    }
  `;
  const wire = (w: World, who: string) => new TextDecoder().decode(encode(w.snapshot(who, true)));

  test("in a flow and in a shared value, someone else's personal value is sealed, and one's own is not", () => {
    const w = new World(load(program));
    const anna = w.session("anna");
    w.session("bob");
    w.call("add", "anna", [vtext("report"), vtext("SECRET-ANNA-NOTE")]);
    w.call("peek", "bob", [anna]);
    expect(wire(w, "anna")).toContain("SECRET-ANNA-NOTE");
    expect(wire(w, "bob")).not.toContain("SECRET-ANNA-NOTE");
    expect(wire(w, "bob")).toContain("report");
    w.call("add", "anna", [vtext("report"), vtext("SECOND-NOTE")]);
    expect(new TextDecoder().decode(encode(w.snapshot("bob", false)))).not.toContain("SECOND-NOTE");
  });

  test("a caller sends only its own personal values, and no allow reads one", () => {
    const wrong = (src: string) => {
      try {
        load(src);
        return "";
      } catch (err) {
        return String(err);
      }
    };
    const base = `record G {\n id: Id\n personal email of id: Text\n}\nshared gs: List[G] = []\nshared hits = 0\nscreen Page { text "x" }\n`;
    expect(wrong(`${base}effect post(who: Id, personal b of who: Text) {\n allow anyone\n gs[who] <- G { id: who, email: b }\n}`)).toContain("what a caller sends is the caller's");
    expect(wrong(`${base}effect post(who: Id, personal b of who: Text) {\n allow caller == operator\n gs[who] <- G { id: who, email: b }\n}`)).toBe("");
    expect(wrong(`${base}effect probe(g: Id) {\n allow gs[g] is some(held) and held.email.contains("@gmail")\n hits <- hits + 1\n}`)).toContain("an allow cannot read a personal value");
    expect(wrong(`${base}view V(G) {\n allow email == "x"\n id\n}`)).toContain("which is personal");
  });
});

describe("a secret is used on the server and never sent, stored, or shown", () => {
  const wrong = (src: string) => {
    try {
      load(src);
      return "";
    } catch (err) {
      return String(err);
    }
  };

  test("a secret parameter names a declared secret, and a window cannot choose it", () => {
    const program = `
      secret shop = connect("memory://shop")
      secret admin = connect("memory://admin")
      effect count(shop: secret) -> List {
        allow anyone
        let rows = shop.query("select k from keys")
        rows
      }
      screen Page { text "x" }
    `;
    const w = new World(load(program));
    w.session("eve");
    expect(w.call("count", "eve", []).ok).toBe(true);
    expect(w.call("count", "eve", [w.secrets.get("admin")!]).failure).toBe("unavailable");
    expect(wrong(`effect e(nope: secret) {\n allow anyone\n}\nscreen Page { text "x" }`)).toContain("nope is not a declared secret");
  });

  test("a secret is not stored, compared, combined, or read by a screen", () => {
    const base = `secret api = env("SKELPY_TEST_API")\nshared note = ""\n`;
    expect(wrong(`${base}effect e() {\n allow anyone\n let k = api\n note <- k\n}\nscreen Page { text "x" }`)).toContain("a secret cannot be stored");
    expect(wrong(`${base}effect e(pin: Text) {\n allow pin == api\n note <- "x"\n}\nscreen Page { text "x" }`)).toContain("a secret is not compared");
    expect(wrong(`${base}effect e() {\n allow anyone\n note <- api + ""\n}\nscreen Page { text "x" }`)).toContain("a secret is not combined");
    expect(wrong(`${base}screen Page { text "{api}" }`)).toContain("a screen cannot read it");
    expect(wrong(`secret db = connect("memory://x")\nshared n = 0\neffect e() {\n allow anyone\n let r = db.query("select 1")\n n <- 1\n}\nscreen Page { text "x" }`)).toContain("queries a secret and writes shared state");
  });

  test("verify compares a text with a secret", () => {
    process.env.SKELPY_TEST_PIN = "1234";
    const w = new World(load(`
      secret pin = env("SKELPY_TEST_PIN")
      shared admins = 0
      effect become(code: Text) {
        allow pin.verify(code)
        admins <- admins + 1
      }
      screen Page { text "x" }
    `));
    w.session("anna");
    expect(w.call("become", "anna", [vtext("0000")]).failure).toBe("forbidden");
    expect(w.call("become", "anna", [vtext("1234")]).ok).toBe(true);
    delete process.env.SKELPY_TEST_PIN;
  });
});

describe("an Int and a Money are 64-bit, in memory, in the log, and on the wire", () => {
  const program = `
    shared n = 9223372036854775807
    shared total: Money[eur] = 0 eur
    effect up() {
      allow anyone
      n <- n + 1
    }
    effect times(x: Int) {
      allow anyone
      n <- x * 4611686018427387904
    }
    effect half(x: Int) {
      allow anyone
      n <- 10 / x
    }
    effect pay(m: Money[eur]) {
      allow anyone
      total <- total + m
    }
    screen Page { text "{n}" }
  `;

  test("a result outside 64 bits ends the effect with nothing written", () => {
    const w = new World(load(program));
    w.session("anna");
    expect(w.call("up", "anna", []).reject).toBe("unavailable");
    expect(w.call("times", "anna", [vint(2)]).reject).toBe("unavailable");
    expect(w.call("half", "anna", [vint(0)]).reject).toBe("unavailable");
    expect(w.log).toHaveLength(0);
    expect(w.read("n")).toEqual(vint(9223372036854775807n));
    expect(w.logs.some((line) => line.includes("outside 64 bits"))).toBe(true);
    expect(w.logs.some((line) => line.includes("division by zero"))).toBe(true);
  });

  test("a literal or an argument outside 64 bits is refused", () => {
    expect(() => load(`shared n = 99999999999999999999999\nscreen Page { text "x" }`)).toThrow(/larger than an Int holds/);
    const w = new World(load(program));
    w.session("anna");
    expect(w.call("times", "anna", [vint(1n << 70n)]).failure).toBe("unavailable");
    expect(w.call("pay", "anna", [{ t: "money", cents: 1n << 70n, cur: "EUR" }]).failure).toBe("unavailable");
    expect(() => encode(vint(1n << 70n))).toThrow(/outside 64 bits/);
  });
});

describe("a call that committed is never run again", () => {
  const program = `
    shared n = 0
    effect bump() -> Int {
      allow anyone
      n <- n + 1
      n + 1
    }
    screen Page { text "{n}" }
  `;

  test("an answer that left the memory is read from its event, after a restart too", () => {
    const w = new World(load(program));
    const anna = w.session("anna");
    const first = w.call("bump", "anna", [], undefined, "first");
    expect(first.ok).toBe(true);
    w.memo.clear();
    expect(w.call("bump", "anna", [], undefined, "first")).toEqual(first);
    expect(w.log).toHaveLength(1);
    const second = w.call("bump", "anna", [], undefined, "second");
    w.memo.clear();
    expect(w.call("bump", "anna", [], undefined, "first")).toEqual(first);
    expect(w.read("n")).toEqual(vint(2));
    const again = new World(load(program));
    again.loadLog(w.exportLog());
    // The same person, after a restart: their cookie gives the same Id, and the call is not run again.
    expect(again.call("bump", "anna", [], anna, "second")).toEqual(second);
    expect(again.read("n")).toEqual(vint(2));
  });
});

describe("a quota is a rate, and it bounds what is open at once", () => {
  test("the clock is not charged, and jobs that ran no longer count", () => {
    const w = new World(load(`
      shared ticks = 0
      shared expired = 0
      effect tick() {
        allow caller == clock
        ticks <- ticks + 1
      }
      effect hold() {
        allow anyone
        after 1.ms expire()
      }
      effect expire() {
        allow caller == clock
        expired <- expired + 1
      }
      every 1.min { tick() }
      screen Page { text "{ticks}" }
    `));
    w.callQuota = 5;
    w.advance(10 * 60_000);
    expect(w.read("ticks")).toEqual(vint(10));
    w.callQuota = 10_000;
    w.afterQuota = 2;
    w.session("anna");
    for (let i = 0; i < 5; i++) {
      expect(w.call("hold", "anna", []).ok).toBe(true);
      w.advance(10);
    }
    expect(w.read("expired")).toEqual(vint(5));
  });

  test("an address brings in so many new people an hour, and holds so many sockets at once", () => {
    const w = new World(load(`screen Page { text "x" }`));
    w.addressQuota = 2;
    w.socketsPerPerson = 2;
    expect(w.admit("10.0.0.1", "a")).toBe(true);
    expect(w.admit("10.0.0.1", "b")).toBe(true);
    expect(w.admit("10.0.0.1", "c")).toBe(false);
    w.advance(3_600_000);
    expect(w.admit("10.0.0.1", "c")).toBe(true);
    w.bind("window-1", "a");
    expect(w.admit("10.0.0.2", "a")).toBe(true);
    expect(w.admit("10.0.0.3", "a")).toBe(false);
    w.leave("10.0.0.1", "a");
    expect(w.admit("10.0.0.3", "a")).toBe(true);
  });
});

describe("calls that keep what they hold each give back their own", () => {
  test("two calls kept at once on different names both let go", () => {
    const w = new World(load(`
      shared x = 0
      shared y = 0
      effect bx() {
        allow anyone
        x <- x + 1
      }
      effect by() {
        allow anyone
        y <- y + 1
      }
      screen Page { text "{x} {y}" }
    `));
    const a = w.call("bx", "anna", [], undefined, "a", undefined, undefined, { keep: true });
    const b = w.call("by", "bob", [], undefined, "b", undefined, undefined, { keep: true });
    w.unlock(b.ok ? b.kept : undefined);
    w.unlock(a.ok ? a.kept : undefined);
    expect(w.call("bx", "anna", []).ok).toBe(true);
    expect(w.call("by", "bob", []).ok).toBe(true);
  });
});

describe("two writers of one row take turns", () => {
  const program = `
    record Acct {
      id: Id
      bal: Int
    }
    shared accts: List[Acct] = []
    shared total = 0
    effect open() {
      allow anyone
      accts[caller] <- Acct { id: caller, bal: 0 }
    }
    effect deposit(who: Id, n: Int) {
      allow anyone
      accts[who].bal <- n
    }
    effect sum() locks accts {
      allow anyone
      total <- fold(accts, 0) { acc, a in acc + a.bal }
    }
    screen Page { text "{total}" }
  `;

  test("a second write of a held row waits, a write of another row does not, and locks waits for both", () => {
    const w = new World(load(program));
    const anna = w.session("anna");
    const bob = w.session("bob");
    w.call("open", "anna", []);
    w.call("open", "bob", []);
    const first = w.call("deposit", "anna", [anna, vint(100)], undefined, "d1", undefined, undefined, { keep: true });
    expect(first.ok).toBe(true);
    expect(w.call("deposit", "bob", [anna, vint(5)]).waiting).toBe(true);
    expect(w.call("deposit", "bob", [bob, vint(7)]).ok).toBe(true);
    expect(w.call("sum", "luigi", []).waiting).toBe(true);
    w.unlock(first.ok ? first.kept : undefined);
  });
});

describe("declassify publishes what many people made, and not one of them", () => {
  test("a fold does not compile, and a sum that one row makes is too few", () => {
    const source = `
      record Customer {
        id: Id
        personal spent of id: Int
      }
      shared customers: List[Customer] = []
      shared published = 0
      effect add(personal spent of caller: Int) {
        allow anyone
        customers[caller] <- Customer { id: caller, spent: spent }
      }
      effect one(who: Id) locks customers {
        allow caller == operator
        published <- declassify(sum(customers) { c in if c.id == who { c.spent } else { 0 } })
      }
      screen Page { text "x" }
    `;
    expect(() => load(source.replace("sum(customers) { c in if c.id == who { c.spent } else { 0 } }", "fold(customers, 0) { acc, c in acc * 0 + c.spent }"))).toThrow(/declassify publishes a sum, a count, or a mean/);
    const w = new World(load(source));
    w.declassifyEvery = 0;
    for (const who of ["a", "b", "c", "d", "e", "f"]) w.call("add", who, [vint(100)]);
    const anna = w.session("a");
    expect(w.call("one", "operator", [anna], w.operatorId).failure).toBe("too_few");
  });
});

describe("a window is told only what a committed effect said, and is forgotten when it closes", () => {
  test("a refused effect moves no window, and a closed window leaves nothing behind", () => {
    const w = new World(load(`shared n = 0\neffect e() {\n allow anyone\n tell go Other\n n <- n + 1\n reject "no"\n}\neffect ok() {\n allow anyone\n tell go Other\n n <- n + 1\n}\nscreen Page { text "x" }\nscreen Other { text "y" }`));
    w.session("a");
    expect(w.call("e", "a", []).reject).toBe("no");
    expect(w.tells).toHaveLength(0);
    expect(w.sessions.get("a")?.screen).toBe("Page");
    expect(w.call("ok", "a", []).ok).toBe(true);
    expect(w.sessions.get("a")?.screen).toBe("Other");
    for (let i = 0; i < 50; i++) {
      w.session(`window-${i}`);
      w.close(`window-${i}`);
    }
    expect([...w.sessions.keys()].filter((name) => name.startsWith("window-"))).toHaveLength(0);
    for (let i = 0; i < 1500; i++) w.serverLog(`line ${i}`);
    expect(w.logs.length).toBeLessThanOrEqual(1000);
  });
});

describe("the operator", () => {
  test("a stamp that is not checked opens no operation: a copy of the log is asked only from this machine", async () => {
    const { mkdtempSync, writeFileSync, existsSync, rmSync } = await import("fs");
    const { join } = await import("path");
    const { tmpdir } = await import("os");
    const { encode } = await import("../src/value/codec.ts");
    const { rec, vtext, vint } = await import("../src/value/value.ts");
    const dir = mkdtempSync(join(tmpdir(), "skelpy-op-"));
    const file = join(dir, "app.sky");
    writeFileSync(file, source);
    const server = serveMoved(source, { file, port: 0, hostname: "127.0.0.1" });
    try {
      const fake = rec({ key: vtext("x"), nonce: vtext("y"), time: vint(1n), signature: vtext("z") });
      const stolen = join(dir, "stolen.log");
      for (const op of ["copy", "operator-link", "operator-unlink"]) {
        const res = await fetch(`http://127.0.0.1:${portOf(server)}/operator`, { method: "POST", body: encode(rec({ op: vtext(op), dest: vtext(stolen), stamp: fake })) });
        expect(res.status).toBe(403);
      }
      expect(existsSync(stolen)).toBe(false);
    } finally {
      server.stop(true);
      rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
    }
  });

  test("a window becomes the operator by a code given once, keeps it after a restart, and loses it when unlinked", async () => {
    const { mkdtempSync, rmSync } = await import("fs");
    const { join } = await import("path");
    const { tmpdir } = await import("os");
    const { attachLog } = await import("../src/log/disk.ts");
    const program = `shared n = 0\neffect bump() {\n  allow caller == operator\n  n <- n + 1\n}\n`;
    const dir = mkdtempSync(join(tmpdir(), "skelpy-op-"));
    const path = join(dir, "app.sky.log");
    try {
      const world = new World(load(program));
      attachLog(world, path);
      world.bind("w1", "stranger");
      expect(world.call("bump", "w1", []).ok).toBe(false);
      const code = world.operatorCode();
      const joined = world.join(code, "1.2.3.4");
      expect(joined && joined !== "busy").toBe(true);
      const token = (joined as { token: string }).token;
      expect(world.isOperator(token)).toBe(true);
      world.bind("w2", token);
      expect(world.call("bump", "w2", []).ok).toBe(true);
      // A code works once.
      expect(world.join(code, "1.2.3.4")).toBeNull();
      world.flush?.();
      world.closeLog?.();
      const again = new World(load(program));
      attachLog(again, path);
      expect(again.isOperator(token)).toBe(true);
      expect(again.unlinkOperator()).toBe(1);
      expect(again.isOperator(token)).toBe(false);
      again.bind("w3", token);
      expect(again.call("bump", "w3", []).ok).toBe(false);
      again.closeLog?.();
    } finally {
      rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
    }
  });
});

describe("each window's call is answered when many windows call at once", () => {
  test("a call that waits behind another is answered once it runs, and none is lost", async () => {
    // With a log, each commit is on disk before it is answered, and the calls of the others come meanwhile.
    const dir = mkdtempSync(join(tmpdir(), "skelpy-many-"));
    const server = serveMoved(`
      shared count = 0
      effect add() {
        allow anyone
        count <- count + 1
      }
    `, { embedded: true, runtime: "/* the client */", port: 0, log: join(dir, "app.sky.log") });
    const WINDOWS = 6;
    const CALLS = 10;
    try {
      const base = `http://localhost:${server.port}`;
      // Each window sends its calls one after another, each once the one before is answered, as a window does.
      const window = async (): Promise<string[]> => {
        const socket = await new Promise<WebSocket>((resolve, reject) => {
          const s = new WebSocket(`ws://localhost:${server.port}/live`, { headers: { origin: base } } as never);
          s.binaryType = "arraybuffer";
          s.onopen = () => resolve(s);
          s.onerror = reject;
        });
        const waiting = new Map<string, (kind: string) => void>();
        socket.onmessage = (ev) => {
          const said = decode(new Uint8Array(ev.data as ArrayBuffer));
          const k = field(said, "k");
          const id = field(said, "id");
          if (k?.t === "text" && (k.s === "ok" || k.s === "fail") && id?.t === "text") waiting.get(id.s)?.(k.s);
        };
        socket.send(encode(rec({ k: vtext("hello"), seq: vint(0), base: { t: "bool", v: false } })));
        const answers: string[] = [];
        for (let n = 0; n < CALLS; n++) {
          const id = `c${n}`;
          const answered = new Promise<string>((resolve) => {
            waiting.set(id, resolve);
            setTimeout(() => resolve("lost"), 3000);
          });
          socket.send(encode(rec({ k: vtext("call"), name: vtext("add"), args: { t: "list", xs: [] }, id: vtext(id) })));
          answers.push(await answered);
        }
        socket.close();
        return answers;
      };
      const answers = (await Promise.all(Array.from({ length: WINDOWS }, window))).flat();
      expect(answers.filter((answer) => answer !== "ok")).toEqual([]);
    } finally {
      server.stop(true);
      rmSync(dir, { recursive: true, force: true });
    }
  }, 60_000);
});

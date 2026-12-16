// A model and a service over HTTP (roadmap 4.5, docs/design/outside.md): a person's data goes to another system only
// by a call that says what for, a purpose of the effect and of each field it was made from; the call waits as a
// query does; what comes back is a text, a person's when what went was.
import { afterAll, describe, expect, test } from "bun:test";
import { load, World } from "../src/runtime/world.ts";
import { clientOf, pathOf, ServiceError } from "../src/outside/outside.ts";
import { processingOf, processingText } from "../src/tools/processing.ts";
import { mapText, programMap } from "../src/tools/map.ts";
import { field, idKey, listOf, vtext, type Value } from "../src/value/value.ts";
import { mistakesOf } from "./helpers.ts";

// A desk whose notes are kept for support and cards for billing; `body` is the effect that asks the model.
const desk = (body: string, extra = "") => `purpose support "Answering a person's questions"
purpose billing "Charging for an order"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
  personal card of owner: Text for billing
  title: Text
}

record Answer {
  id: Id
  owner: Id
  personal text of owner: Text for support
}

shared tickets: List[Ticket] = []
shared answers: List[Answer] = []
secret helper = model("memory://helper") keeps nothing
secret crm = http("memory://crm") keeps nothing

pure brief(note: Text) -> Text { "Answer briefly: {note}" }

effect open(personal note of caller: Text, personal card of caller: Text, title: Text) for support, billing {
  allow anyone
  let id = Id.new()
  tickets[id] <- Ticket { id: id, owner: caller, note: note, card: card, title: title }
}

effect answered(who: Id, personal text of who: Text) for support {
  allow caller == clock
  answers[who] <- Answer { id: who, owner: who, text: text }
}

${body}
${extra}`;

const reasons = (source: string) => mistakesOf(() => load(source)).map((one) => `${one.span.line}: ${one.reason}`);

const asking = `effect ask_help(personal question of caller: Text) for support {
  allow anyone
  let said = helper.ask(brief(question)) for support
  after 0.ms answered(caller, said)
}`;

describe("a person's data sent to another system", () => {
  test("goes only by a call that says a purpose of the effect and of each field it was made from", () => {
    expect(reasons(desk(asking))).toEqual([]);
    expect(reasons(desk(asking.replace(" for support\n  after", "\n  after")))).toEqual(["38: helper.ask(...) sends a person's data to helper, and says no purpose"]);
    expect(reasons(desk(asking.replace(") for support {", ") {")))).toEqual(["38: effect ask_help sends to helper for support, and says no purpose"]);
    // A row's field, through a let and a pure: the card is kept for billing, not for support.
    const card = `effect check(id: Id) for support, billing {
  allow caller == operator
  if tickets[id] is some(t) {
    let text = brief(t.card)
    let said = crm.post("/review", text) for support
  }
}`;
    expect(reasons(desk(card))).toEqual(["40: crm.post(...) sends Ticket.card, which is kept for billing, for support"]);
    expect(reasons(desk(card.replace("for support\n  }", "for billing\n  }")))).toEqual([]);
    // A record that holds a person's value is a person's data too, and its fields are what it was made from.
    const row = card.replace("let text = brief(t.card)\n    let said = crm.post(\"/review\", text) for support", "let said = crm.post(\"/tickets\", t) for support");
    expect(reasons(desk(row))).toEqual(["39: crm.post(...) sends Ticket.card, which is kept for billing, for support"]);
  });

  test("a call that sends nothing of a person's says no purpose, and only a call to another system says one", () => {
    const plain = `effect hello(topic: Text) -> Text {
  allow anyone
  helper.ask("Say hello about {topic}")
}`;
    expect(reasons(desk(plain))).toEqual([]);
    expect(reasons(desk(plain.replace('{topic}")', '{topic}") for support')))).toEqual(["38: helper.ask(...) sends nothing of a person's, and needs no purpose"]);
    expect(reasons(desk(plain.replace('helper.ask("Say hello about {topic}")', "topic.trim() for support")))).toEqual(["38: for says what a call to another system sends a person's data for, and topic.trim(...) is not one"]);
    expect(reasons(desk(asking.replace("for support\n  after", "for nope\n  after")))).toEqual(["38: nope is not a purpose"]);
  });

  test("a query of a database is a call to another system too", () => {
    const query = `secret shop = connect("memory://shop")
record Person {
  id: Int
}

effect lookup(personal email of caller: Text) -> Int for support {
  allow anyone
  let rows = shop.query[Person]("select id from people where email = $1", email)
  0
}`;
    expect(reasons(desk(query))).toEqual(["43: shop.query(...) sends a person's data to shop, and says no purpose"]);
    expect(reasons(desk(query.replace("email)\n", "email) for support\n")))).toEqual([]);
    // The stand-in runs a query that names no kind as it is, an insert too, so it could keep what it is sent.
    expect(reasons(desk(query.replace("shop.query[Person](", "shop.query(").replace("email)\n", "email) for support\n")))).toEqual(["43: shop.query(...) sends a person's data to shop, which may keep it where forget does not reach"]);
  });

  test("an effect that waits for a model writes no shared state, and is not called by another effect", () => {
    const writes = `effect both(personal question of caller: Text) for support {
  allow anyone
  let said = helper.ask(question) for support
  answers[caller] <- Answer { id: caller, owner: caller, text: question }
}`;
    expect(reasons(desk(writes))).toContain("39: effect both waits for helper and writes shared state");
    const called = `${asking}

effect again(personal question of caller: Text) for support {
  allow anyone
  ask_help(question)
}`;
    expect(reasons(desk(called))).toContain("44: ask_help waits for helper, and an effect does not call it");
  });

  test("the address is the program's, https or this machine, and the key the environment's", () => {
    const secret = (line: string) => reasons(desk("", line).replace('secret helper = model("memory://helper") keeps nothing\n', ""));
    expect(secret('secret helper = model("https://api.anthropic.com/v1/messages", "claude-haiku-5-5", env("HELPER_KEY"))')).toEqual([]);
    expect(secret('secret helper = model("http://example.com/v1/messages", "m", env("K"))')).toEqual(["36: http://example.com/v1/messages is not an address of a model: it is https, or http on this machine, or memory://helper in tests"]);
    expect(secret('secret helper = model("https://user:pw@example.com", "m", env("K"))')).toEqual(["36: an address holds no password: the key is read from the environment"]);
    expect(secret('secret helper = model("https://example.com", "m", "sk-123")')).toEqual(["36: a key is read from the environment"]);
    expect(secret('secret helper = model("https://example.com", "m", env("K")) keeps everything')).toEqual(["36: a model or a service keeps nothing of what it is sent, or the program does not say it"]);
  });
});

describe("a call to another system, run", () => {
  const worlds: World[] = [];
  afterAll(async () => {
    for (const world of worlds) await world.closeDatabases();
  });
  const make = (body: string) => {
    const world = new World(load(desk(body)));
    worlds.push(world);
    return world;
  };

  test("the answer of a model asked about a person is filed under that person", async () => {
    const world = make(asking);
    expect(world.call("ask_help", "anna", [vtext("Where is my order?")])).toMatchObject({ ok: true });
    world.advance(1);
    const answers = listOf(world.shared.get("answers"));
    expect(answers.length).toBe(1);
    const text = field(answers[0]!, "text") as Value & { t: "personal" };
    // The stand-in answers the prompt it was asked, so what went out is what came back.
    expect(text).toMatchObject({ t: "personal", v: { t: "text", s: "Answer briefly: Where is my order?" } });
  });

  test("a client that answers later suspends the call, which is run again with its answer, and asked once", async () => {
    const world = make(`effect hello(topic: Text) -> Text {
  allow anyone
  helper.ask("Say hello about {topic}")
}`);
    const asked: unknown[] = [];
    world.useClient("helper", async (call) => {
      asked.push(call);
      return "Hello!";
    });
    expect(await world.callAndWait("hello", "anna", [vtext("cats")])).toMatchObject({ ok: true, result: { t: "text", s: "Hello!" } });
    expect(asked).toEqual([{ method: "ask", prompt: "Say hello about cats" }]);
  });

  test("an amount below zero goes to a service with its sign, and comes back the same", () => {
    const world = make(`record Shown {
  price: Money[eur]
}

effect send() -> Text {
  allow anyone
  crm.post("/refund", Shown { price: 0 eur - 1250 eur })
}

effect read() -> Shown {
  allow anyone
  crm.get[Shown]("/refund")
}

test "a refund goes to the service and back" {
  session anna
  send() as anna
  read() as anna
}`);
    expect(world.call("send", "anna", [])).toMatchObject({ ok: true, result: { t: "text", s: '{"price":{"amount":"-12.50","currency":"EUR"}}' } });
    expect(field(world.call("read", "anna", []).result, "price")).toEqual({ t: "money", cents: -1250n, cur: "EUR" });
  });

  test("a service is sent a value as JSON, its answer is read as a record, and a failure fails the call", async () => {
    const world = make(`record Shown {
  title: Text
  count: Int
  price: Money[eur]
  at: Option[Id]
}

effect send(title: Text) -> Text {
  allow anyone
  crm.post("/tickets/1", Shown { title: title, count: 2, price: 1250 eur, at: none })
}

effect read() -> Shown {
  allow anyone
  crm.get[Shown]("/tickets/1")
}

effect all() -> List[Shown] {
  allow anyone
  crm.get[List[Shown]]("/tickets")
}

effect status() -> Text {
  allow anyone
  crm.get("/status")
}`);
    // The stand-in keeps what is posted to a path, and gives it back to a get of it, read as the record it was.
    expect(world.call("send", "anna", [vtext("Late")])).toMatchObject({ ok: true, result: { t: "text", s: '{"at":null,"count":2,"price":{"amount":"12.50","currency":"EUR"},"title":"Late"}' } });
    const read = world.call("read", "anna", []).result!;
    expect([field(read, "title"), field(read, "count"), field(read, "price"), field(read, "at")]).toEqual([vtext("Late"), { t: "int", n: 2n }, { t: "money", cents: 1250n, cur: "EUR" }, { t: "none" }]);
    // A path nothing was posted to is a 404, and an answer that is not the kind asked for fails the call too.
    expect(world.call("status", "anna", [])).toEqual({ ok: false, failure: "unavailable" });
    expect(world.logs.at(-1)).toContain("crm: the service answered 404");
    world.useClient("crm", async () => '[{"title":"A","count":1,"price":{"amount":"1","currency":"EUR"}},{"title":"B","count":true,"price":5}]');
    expect(await world.callAndWait("all", "anna", [])).toEqual({ ok: false, failure: "unavailable" });
    expect(world.logs.at(-1)).toContain("crm: count of item 2 of the answer of crm is a boolean");
    world.useClient("crm", async () => '[{"title":"A","count":1,"price":{"amount":"1","currency":"EUR"}},{"title":"B","count":2,"price":5}]');
    const all = listOf((await world.callAndWait("all", "anna", [])).result);
    expect(all.map((row) => [field(row, "title"), field(row, "price")])).toEqual([[vtext("A"), { t: "money", cents: 100n, cur: "EUR" }], [vtext("B"), { t: "money", cents: 5n, cur: "EUR" }]]);
    world.useClient("crm", async () => {
      throw new Error("the service answered 503");
    });
    expect(await world.callAndWait("status", "anna", [])).toEqual({ ok: false, failure: "unavailable" });
    expect(world.logs.at(-1)).toContain("crm: the service answered 503");
  });

  test("an answer is read with records and lists inside, and the kind of each field is checked", async () => {
    const world = make(`record Item {
  name: Text
  qty: Int
}

record Order {
  id: Id
  items: List[Item]
  note: Option[Text]
  total: Money[eur]
}

effect order() -> Order {
  allow anyone
  crm.get[Order]("/orders/1")
}

effect count() -> Int {
  allow anyone
  crm.get[Int]("/count")
}`);
    const id = "0123456789abcdef0123456789abcdef";
    world.useClient("crm", async (call) => ("path" in call && call.path === "/count" ? "3" : JSON.stringify({ id, items: [{ name: "pen", qty: 2 }, { name: "ink", qty: 1 }], note: null, total: { amount: "4.20", currency: "EUR" } })));
    const read = (await world.callAndWait("order", "anna", [])).result!;
    expect(listOf(field(read, "items")).map((item) => [field(item, "name"), field(item, "qty")])).toEqual([[vtext("pen"), { t: "int", n: 2n }], [vtext("ink"), { t: "int", n: 1n }]]);
    expect([field(read, "note"), field(read, "total")]).toEqual([{ t: "none" }, { t: "money", cents: 420n, cur: "EUR" }]);
    expect(idKey(field(read, "id")!)).toBe(id);
    expect((await world.callAndWait("count", "anna", [])).result).toEqual({ t: "int", n: 3n });
    world.useClient("crm", async () => JSON.stringify({ id, items: [{ name: "pen", qty: 2, colour: "red" }], total: 5 }));
    expect(await world.callAndWait("order", "anna", [])).toEqual({ ok: false, failure: "unavailable" });
    expect(world.logs.at(-1)).toContain("crm: item 1 of items of the answer of crm has colour, which is not a field of Item");
  });

  test("a model asked and a path read are asked again when the other system was busy, and a post is not", async () => {
    const real = globalThis.fetch;
    const statuses = [503, 429, 200];
    let calls = 0;
    globalThis.fetch = (async () => {
      calls++;
      const status = statuses.shift() ?? 503;
      return new Response(status === 200 ? "fine" : "busy", { status });
    }) as unknown as typeof fetch;
    try {
      const crm = clientOf({ name: "crm", source: "http", address: "https://crm.example.com", env: "CRM_TOKEN" }, "token");
      expect(await crm({ method: "get", path: "/status" })).toBe("fine");
      expect(calls).toBe(3);
      calls = 0;
      statuses.push(503);
      await expect(crm({ method: "post", path: "/tickets", body: {} })).rejects.toThrow("the service answered 503");
      expect(calls).toBe(1);
    } finally {
      globalThis.fetch = real;
    }
  }, 10_000);

  test("a redirect is not followed: it fails the call with its status, and is not asked again", async () => {
    let calls = 0;
    const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => (calls++, new Response("", { status: 302, headers: { location: "http://127.0.0.1:1/elsewhere" } })) });
    try {
      const crm = clientOf({ name: "crm", source: "http", address: `http://127.0.0.1:${server.port}`, env: "CRM_TOKEN" }, "token");
      await expect(crm({ method: "get", path: "/status" })).rejects.toThrow("the service answered 302");
      expect(calls).toBe(1);
      const helper = clientOf({ name: "helper", source: "model", address: `http://127.0.0.1:${server.port}/v1/messages`, model: "m", env: "HELPER_KEY" }, "key");
      await expect(helper({ method: "ask", prompt: "Hi" })).rejects.toThrow("the model answered 302");
      expect(calls).toBe(2);
    } finally {
      void server.stop(true);
    }
  });

  test("a path stays under the service's address", () => {
    expect(pathOf("https://crm.example.com/api", "/tickets/1")).toBe("https://crm.example.com/api/tickets/1");
    expect(() => pathOf("https://crm.example.com/api", "tickets")).toThrow(/starts with \//);
    expect(() => pathOf("https://crm.example.com/api", "/../admin")).toThrow(/leaves/);
    expect(new URL(pathOf("https://crm.example.com", "//evil.example.com/x")).host).toBe("crm.example.com");
    expect(() => pathOf("https://crm.example.com", "/x#y")).toThrow(/leaves/);
  });
});

describe("who receives a person's data", () => {
  test("the record of processing and the map name each system a purpose sends to, and from which effect", () => {
    const prog = load(desk(asking));
    const record = processingOf(prog);
    expect(record.purposes.find((purpose) => purpose.purpose === "support")?.sentTo).toEqual([{ system: "helper", kind: "model", address: "memory://helper", by: "ask_help", keeps: "keeps nothing of it, as the program says" }]);
    expect(processingText(record)).toContain("sent to helper, a model at memory://helper, by ask_help, which keeps nothing of it, as the program says");
    const text = mapText(programMap(prog));
    expect(text).toContain("  sends to another system: helper, a model at memory://helper, which keeps nothing of it, as the program says: ask, a person's data for support");
    expect(text).toContain("- ask_help sends a person's data it is given to helper, a model at memory://helper, which keeps nothing of it, as the program says, for support");
  });
});

describe("a field sent to another system", () => {
  test("goes only to one the program says keeps nothing of it, and is said to reach it", () => {
    expect(reasons(desk(asking).replace("model(\"memory://helper\") keeps nothing", "model(\"memory://helper\")"))).toEqual(["38: helper.ask(...) sends a person's data to helper, which may keep it where forget does not reach"]);
    const prog = load(desk(`effect check(id: Id) -> Text for support {
  allow caller == operator
  if tickets[id] is some(t) {
    let said = helper.ask(brief(t.note)) for support
  }
  ""
}`));
    expect(programMap(prog).guarantees).toContain("Ticket.note is personal data of owner, kept for support, which forget clears; it reaches helper, a model at memory://helper, which keeps nothing of it, as the program says, through effect check, for support, and no one else");
    expect(programMap(prog).guarantees).toContain("check sends Ticket.note to helper, a model at memory://helper, which keeps nothing of it, as the program says, for support");
  });
});

describe("a service that deletes a person on request", () => {
  const program = (secret: string) => `purpose support "Answering a person's questions"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
}

shared tickets: List[Ticket] = []
${secret}

effect file(personal note of caller: Text) for support {
  allow anyone
  let said = crm.post("/tickets", note) for support
}
`;
  const forgetting = 'secret crm = http("memory://crm") forget "/people/{id}"';

  test("may be sent a person's data, and the path holds the person's Id once", () => {
    expect(reasons(program(forgetting))).toEqual([]);
    expect(reasons(program('secret crm = http("memory://crm")'))).toEqual(["14: crm.post(...) sends a person's data to crm, which may keep it where forget does not reach"]);
    expect(reasons(program('secret crm = http("memory://crm") forget "/people"'))).toEqual(["10: the path where a service deletes a person starts with / and holds {id} once, where the person's Id goes"]);
    expect(reasons(program('secret crm = model("memory://crm") forget "/people/{id}"').replace(/crm\.post\("\/tickets", note\)/, "crm.ask(note)"))).toEqual(["10: a model forgets nothing on request: it is sent a person's data only if it keeps nothing"]);
  });

  test("is asked to delete the person when they are forgotten, and they are forgotten once it says it did", async () => {
    const world = new World(load(program(forgetting)));
    const anna = world.session("anna");
    expect(world.call("file", "anna", [vtext("my phone is 555")])).toMatchObject({ ok: true });
    // The first delete fails as a service that is busy, and is tried again; the person is not forgotten until then.
    const asked: string[] = [];
    let busy = true;
    world.useClient("crm", async (call) => {
      asked.push(`${call.method} ${"path" in call ? call.path : ""}`);
      if (busy) {
        busy = false;
        throw new ServiceError(503);
      }
      return "";
    });
    expect(world.call("forget", "operator", [anna], world.operatorId).ok).toBe(true);
    expect(world.erasing(anna)).toEqual(["crm"]);
    expect(world.forgotten(anna)).toBe(false);
    for (let i = 0; i < 20 && world.erasing(anna).length; i++) {
      world.advance(60_000);
      await new Promise((done) => setTimeout(done, 5));
      world.advance(1);
    }
    expect(asked.length).toBe(2);
    expect(asked[0]).toBe(`delete /people/${idKey(anna)}`);
    expect(world.erasing(anna)).toEqual([]);
    expect(world.forgotten(anna)).toBe(true);
    expect(world.logs.some((line) => line.includes("crm: the service answered 503"))).toBe(true);
  });

  test("the map and the record of processing say how it forgets", () => {
    const prog = load(program(forgetting));
    expect(processingText(processingOf(prog))).toContain("sent to crm, a service at memory://crm, by file, which deletes a person's data when forget asks it, at /people/{id}");
    expect(mapText(programMap(prog))).toContain("crm, a service at memory://crm, which deletes a person's data when forget asks it, at /people/{id}");
  });
});

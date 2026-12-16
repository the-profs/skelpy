// Many domains on many nodes (roadmap 5.3, docs/design/domains.md): where each domain is placed, and a message
// handed to the node of its effect's domain over a network that delays, duplicates, loses, reorders, and restarts.
import { describe, expect, test } from "bun:test";
import { createHmac } from "crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "fs";
import { CLUSTER, clusterRecord } from "../scripts/cluster.ts";
import { encode } from "../src/value/codec.ts";
import { tmpdir } from "os";
import { dirname, join } from "path";
import { placeOf, placeText } from "../src/check/place.ts";
import { nodeOf, parseNodes, Placed, rowDomain, signedBy, signMessage } from "../src/runtime/cluster.ts";
import { SimNetwork } from "../src/runtime/network.ts";
import { clusterRun } from "../src/runtime/simulate.ts";
import { World } from "../src/runtime/world.ts";
import { answerMs, clusterOf, clusterRoute, devicesElsewhere, toNode, forwardCall, forwardGate, joinAt, misplaced, placedOf, resolveAccount, signOutEverywhere, startSender } from "../src/serve/cluster.ts";
import { tokenKey } from "../src/runtime/call/admit.ts";
import { field, listOf, randomId, seededIds, show, vint, vtext, type Value } from "../src/value/value.ts";
import { load, programOf } from "./helpers.ts";

const bank = `record Account {
  id: Id
  owner: Id
  balance: Int
}

shared accounts: List[Account] = []
shared opened = 0

effect open_account() -> Id {
  allow anyone
  let id = Id.new()
  accounts[id] <- Account { id: id, owner: caller, balance: 100 }
  id
}

effect count_open() {
  allow anyone
  opened <- opened + 1
}

effect send(from: Id, to: Id, amount: Int) {
  allow accounts[from] is some(a) and a.owner == caller
  if accounts[from] is some(a) {
    if a.balance < amount {
      reject "not enough"
    }
    accounts[from].balance <- a.balance - amount
    let k = Id.new()
    after 0.ms receive(to, amount) key k else refund(from, amount)
  }
}

effect receive(to: Id, amount: Int) {
  allow caller == clock
  if accounts[to] is some(t) {
    accounts[to].balance <- t.balance + amount
  }
}

effect refund(from: Id, amount: Int) {
  allow caller == clock
  if accounts[from] is some(a) {
    accounts[from].balance <- a.balance + amount
  }
}
`;

describe("where a domain is", () => {
  test("a collection nothing joins is spread by row, a scalar is one domain, and a call follows its arguments", () => {
    const plan = placeOf(load(bank));
    expect(plan.names.get("accounts")).toEqual({ k: "row" });
    expect(plan.names.get("opened")).toEqual({ k: "group", name: "opened" });
    expect(plan.routes.get("send")).toEqual({ k: "row", param: 0 });
    expect(plan.routes.get("receive")).toEqual({ k: "row", param: 0 });
    expect(plan.routes.get("open_account")).toEqual({ k: "here" });
    expect(plan.routes.get("count_open")).toEqual({ k: "group", name: "opened" });
  });

  test("what an effect keeps in one transaction stays together", () => {
    const joined = load(`${bank}
record Room {
  id: Id
  title: Text
}

shared rooms: List[Room] = []
shared logs: List[Room] = []

effect open_room(title: Text) {
  allow anyone
  let id = Id.new()
  rooms[id] <- Room { id: id, title: title }
  opened <- opened + 1
}

effect tally() -> Int locks logs {
  allow anyone
  count(logs) { r in true }
}
`);
    const plan = placeOf(joined);
    expect(plan.names.get("rooms")).toEqual({ k: "group", name: "opened" });
    expect(plan.groups.get("opened")).toEqual(["opened", "rooms"]);
    expect(plan.names.get("logs")).toEqual({ k: "group", name: "logs" });
    expect(plan.routes.get("open_room")).toEqual({ k: "group", name: "opened" });
    expect(placeText(joined)).toContain("rooms: group opened; effect open_room keeps it with opened");
    expect(placeText(joined)).toContain("logs: group logs; effect tally locks it");
  });

  test("in a program that keeps organisations apart, an organisation is one domain with its rows", () => {
    const prog = programOf({
      "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }',
      "app.sky": `record Org {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
}

record Item {
  id: Id
  label: Text
}

shared orgs: List[Org] = []
shared members: List[Member] = []
shared items: List[Item] = []

tenant Org members Member

effect add(label: Text) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, label: label }
}
`,
      "Home.skyview": "<skelpy setup screen home>\n  outside tenant\n</skelpy>\n\n<template>\n  <p>home</p>\n</template>\n",
    });
    const plan = placeOf(prog);
    expect(plan.names.get("items")).toEqual({ k: "org" });
    expect(plan.names.get("orgs")).toEqual({ k: "org" });
    expect(plan.routes.get("add")).toEqual({ k: "org" });
  });

  test("an effect across the organisations runs on the node of the one it names, and does not lock their rows", () => {
    const files = (effects: string) => ({
      "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }',
      "app.sky": `record Org {\n  id: Id\n  name: Text\n}\n\nrecord Member {\n  id: Id\n  person: Id\n}\n\nrecord Item {\n  id: Id\n  label: Text\n}\n\nshared orgs: List[Org] = []\nshared members: List[Member] = []\nshared items: List[Item] = []\n\ntenant Org members Member\n\n${effects}`,
      "Home.skyview": "<skelpy setup screen home>\n  outside tenant\n</skelpy>\n\n<template>\n  <p>home</p>\n</template>\n",
    });
    const rename = placeOf(programOf(files(`effect rename(org: Id, name: Text) across tenants {\n  allow caller == operator\n  orgs[org].name <- name\n}\n`)));
    expect(rename.problems).toEqual([]);
    expect(rename.routes.get("rename")).toEqual({ k: "row", param: 0 });
    const all = placeOf(programOf(files(`effect stamp() -> Int across tenants locks orgs {\n  allow caller == operator\n  count(orgs) { o in true }\n}\n\neffect sweep(id: Id) across tenants {\n  allow caller == operator\n  items[id].label <- "swept"\n}\n`)));
    expect(all.problems).toEqual([
      "effect stamp locks orgs across the organisations, whose rows are each on the node of its organisation, so no node holds it whole; a replica of it is read whole on every node",
      "effect sweep finds a row of items by its own Id across the organisations, and the node of its organisation does not follow from it",
    ]);
  });

  test("the hash spreads rows over the nodes, and a node added takes only rows it wins", () => {
    const ids = Array.from({ length: 3000 }, () => rowDomain(randomId()));
    const three = ids.map((id) => nodeOf(["a", "b", "c"], id));
    for (const node of ["a", "b", "c"]) expect(three.filter((one) => one === node).length).toBeGreaterThan(800);
    const four = ids.map((id) => nodeOf(["a", "b", "c", "d"], id));
    expect(four.every((node, i) => node === three[i] || node === "d")).toBe(true);
    // The order of the list does not matter.
    expect(ids.every((id) => nodeOf(["c", "a", "b"], id) === nodeOf(["a", "b", "c"], id))).toBe(true);
  });

  test("the list of nodes, and a message signed with the key of the cluster", () => {
    expect(parseNodes("a=http://127.0.0.1:9001, b=http://127.0.0.1:9002")).toEqual([
      { name: "a", url: "http://127.0.0.1:9001" },
      { name: "b", url: "http://127.0.0.1:9002" },
    ]);
    expect(() => parseNodes("a=x,a=y")).toThrow("node a is listed twice");
    expect(() => parseNodes("a b=x")).toThrow("a b is not the name of a node");
    const signature = signMessage("key", "a", "body");
    expect(signedBy("key", "a", "body", signature)).toBe(true);
    expect(signedBy("key", "b", "body", signature)).toBe(false);
    expect(signedBy("other", "a", "body", signature)).toBe(false);
    expect(signedBy("key", "a", "body", "00")).toBe(false);
  });
});

// The balance of an account on the node that holds it.
const balance = (net: SimNetwork, node: string, id: Value): number => balanceIn(net.node(node), id);

const balanceIn = (world: World, id: Value): number => {
  const rows = world.read("accounts");
  const row = rows?.t === "list" ? rows.xs.find((one) => show(field(one, "id")!) === show(id)) : undefined;
  const value = row ? field(row, "balance") : undefined;
  return value?.t === "int" ? Number(value.n) : -1;
};

describe("a message to another node", () => {
  const accountsOn = (net: SimNetwork, node: string) => {
    const rows = net.node(node).read("accounts");
    return rows?.t === "list" ? rows.xs.length : 0;
  };

  test("a row is made on the node that makes it, and a call of another node's row is refused there", () => {
    const net = new SimNetwork(load(bank), ["a", "b"]);
    const made = net.node("a").call("open_account", "anna");
    if (!made.ok) throw new Error("not made");
    expect(net.node("a").placed!.holds(made.result)).toBe(true);
    expect(net.node("b").call("send", "anna", [made.result, made.result, vint(1n)])).toEqual({ ok: false, failure: "elsewhere" });
    expect(() => new Placed(load(bank), "c", ["a", "b"])).toThrow("node c is not in the list of nodes");
  });

  test("is handed to the node of its effect's domain, which takes it once", () => {
    const net = new SimNetwork(load(bank), ["a", "b"]);
    const from = net.node("a").call("open_account", "anna");
    const to = net.node("b").call("open_account", "bruno");
    if (!from.ok || !to.ok) throw new Error("not made");
    expect(net.node("a").call("send", "anna", [from.result, to.result, vint(30n)]).ok).toBe(true);
    // The message waits on a for b, and b has not run it.
    expect(net.pending().map(({ from, to, job }) => `${from}>${to} ${job.name}`)).toEqual(["a>b receive"]);
    expect(balance(net, "b", to.result)).toBe(100);
    net.settle();
    expect(balance(net, "a", from.result)).toBe(70);
    expect(balance(net, "b", to.result)).toBe(130);
    expect(net.pending()).toEqual([]);
    expect(accountsOn(net, "a")).toBe(1);
    expect(accountsOn(net, "b")).toBe(1);
  });

  test("a refusal there runs the else here", () => {
    const net = new SimNetwork(load(bank), ["a", "b"]);
    const from = net.node("a").call("open_account", "anna");
    if (!from.ok) throw new Error("not made");
    // An account no node has: the Id of a row of b that was never made.
    let gone = randomId();
    while (nodeOf(["a", "b"], rowDomain(gone)) !== "b") gone = randomId();
    expect(net.node("a").call("send", "anna", [from.result, gone, vint(30n)]).ok).toBe(true);
    net.settle();
    expect(balance(net, "a", from.result)).toBe(70);
  });

  test("over a network that delays, reorders, duplicates, loses, and restarts, every transfer lands once", () => {
    for (let seed = 1; seed <= 60; seed++) {
      let state = seed;
      const roll = () => {
        state = (Math.imul(state, 1103515245) + 12345) >>> 0;
        return state / 4294967296;
      };
      const net = new SimNetwork(load(bank), ["a", "b", "c"], roll, (node) => seededIds(seed * 31 + node.charCodeAt(0)));
      const accounts: { node: string; id: Value }[] = [];
      for (const node of ["a", "b", "c"]) {
        for (const who of ["anna", "bruno"]) {
          const made = net.node(node).call("open_account", who);
          if (made.ok) accounts.push({ node, id: made.result });
        }
      }
      let sent = 0;
      for (let i = 0; i < 12; i++) {
        const from = accounts[Math.floor(roll() * accounts.length)]!;
        const to = accounts[Math.floor(roll() * accounts.length)]!;
        const owner = accounts.indexOf(from) % 2 === 0 ? "anna" : "bruno";
        if (net.node(from.node).call("send", owner, [from.id, to.id, vint(5n)]).ok) sent++;
        for (let j = 0; j < 3; j++) net.step();
      }
      while (net.step()) {
        if (net.trace.length > 5000) throw new Error(`seed ${seed} does not settle`);
      }
      const total = accounts.reduce((sum, { node, id }) => sum + balance(net, node, id), 0);
      expect({ seed, total }).toEqual({ seed, total: 100 * accounts.length });
      expect(sent).toBeGreaterThan(0);
      for (const node of ["a", "b", "c"]) expect(net.node(node).outbox.size).toBe(0);
      // Every node's windows see every account, as it is on the node that holds it.
      const truth = accounts.map(({ node, id }) => `${show(id)}=${balance(net, node, id)}`).sort();
      for (const node of ["a", "b", "c"]) {
        const seen = net.node(node).readSeen("accounts");
        const rows = seen?.t === "list" ? seen.xs.map((row) => `${show(field(row, "id")!)}=${show(field(row, "balance")!)}`).sort() : [];
        expect({ seed, node, rows }).toEqual({ seed, node, rows: truth });
      }
    }
  });
});

describe("what a window of a node reads, and where a call runs", () => {
  const ids = (value: Value | undefined) => (value?.t === "list" ? value.xs.map((row) => show(field(row, "id")!)).sort() : []);

  test("a window reads this node's rows and the copy of the others', which follows their commits", () => {
    const net = new SimNetwork(load(bank), ["a", "b"]);
    const one = net.node("a").call("open_account", "anna");
    const two = net.node("b").call("open_account", "bruno");
    if (!one.ok || !two.ok) throw new Error("not made");
    // Before the copy, each node sees its own.
    expect(ids(net.node("a").readSeen("accounts"))).toEqual([show(one.result)]);
    net.settle();
    const both = [show(one.result), show(two.result)].sort();
    expect(ids(net.node("a").readSeen("accounts"))).toEqual(both);
    expect(ids(net.node("b").readSeen("accounts"))).toEqual(both);
    // And in the same order at each node, node a's rows first.
    const order = (node: string) => listOf(net.node(node).readSeen("accounts")).map((row) => show(field(row, "id")!));
    expect(order("b")).toEqual([show(one.result), show(two.result)]);
    expect(order("a")).toEqual(order("b"));
    // What an effect reads, and what the node holds, is its own.
    expect(ids(net.node("a").read("accounts"))).toEqual([show(one.result)]);
    // A node started again has no copy, and is sent all of it.
    net.restart("b");
    expect(ids(net.node("b").readSeen("accounts"))).toEqual([show(two.result)]);
    net.settle();
    expect(ids(net.node("b").readSeen("accounts"))).toEqual(both);
  });

  test("the windows of a node that stopped saying them leave the others' presence", () => {
    const net = new SimNetwork(load(`${bank}\nscreen Page { text "{presence.count} here" }\n`), ["a", "b"]);
    net.node("b").session("bruno");
    net.settle();
    const a = net.node("a");
    const remote = () => [...a.sessions.keys()].filter((name) => name.startsWith("@b/"));
    expect(remote()).toHaveLength(1);
    // Said again within thirty seconds, they stay; past it, they go, and their screen is told.
    expect(a.expirePresence(Date.now() + 10_000)).toEqual([]);
    expect(a.expirePresence(Date.now() + 40_000)).toHaveLength(1);
    expect(remote()).toHaveLength(0);
  });

  test("a call made at one node runs on the node of its domain, and the window of the first sees it once the copy comes", () => {
    const net = new SimNetwork(load(bank), ["a", "b"]);
    const from = net.node("a").call("open_account", "anna");
    const to = net.node("b").call("open_account", "bruno");
    if (!from.ok || !to.ok) throw new Error("not made");
    // Anna, the same person, at a window of node b.
    net.node("b").session("anna", net.node("a").session("anna"));
    expect(net.node("b").routeOf("send", "anna", [from.result, to.result, vint(10n)])).toBe("a");
    expect(net.call("b", "send", "anna", [from.result, to.result, vint(10n)]).ok).toBe(true);
    expect(balance(net, "a", from.result)).toBe(90);
    net.settle();
    expect(balance(net, "b", to.result)).toBe(110);
    const seen = net.node("b").readSeen("accounts");
    const mine = seen?.t === "list" ? seen.xs.find((row) => show(field(row, "id")!) === show(from.result)) : undefined;
    expect(show(field(mine!, "balance")!)).toBe("90");
    // Someone else at node b is refused on node a, by the allow of a's row.
    expect(net.call("b", "send", "bruno", [from.result, to.result, vint(10n)]).ok).toBe(false);
  });

  test("a replica is written on the node of its group and read on every node from the copy", () => {
    const prog = load(`${bank}
shared fee = 5
replica listed of fee = 5

effect set_fee(n: Int) {
  allow anyone
  fee <- n
}

effect publish_fee() {
  allow anyone
  listed <- fee
}

effect charge(id: Id) reads listed {
  allow anyone
  if accounts[id] is some(a) {
    accounts[id].balance <- a.balance - listed
  }
}
`);
    expect(placeOf(prog).names.get("listed")).toEqual({ k: "group", name: "fee" });
    const net = new SimNetwork(prog, ["a", "b", "c"]);
    const holder = nodeOf(["a", "b", "c"], "group:fee");
    expect(net.call("a", "set_fee", "op", [vint(7n)]).ok).toBe(true);
    expect(net.call("b", "publish_fee", "op").ok).toBe(true);
    expect(show(net.node(holder).read("listed")!)).toBe("7");
    // Every other node charges with the copy, once it came.
    net.settle();
    for (const node of ["a", "b", "c"]) {
      const made = net.node(node).call("open_account", "anna");
      if (!made.ok) throw new Error("not made");
      expect(net.call(node, "charge", "anna", [made.result]).ok).toBe(true);
      expect(balance(net, node, made.result)).toBe(93);
    }
  });

  test("a window of a node is sent the change a copy brings, though nothing was committed there", () => {
    const prog = programOf({
      "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }',
      "app.sky": `${bank}
view AccountRow(Account) {
  allow anyone
  id
  balance
}

flow all_accounts(accounts) as AccountRow limit 50
`,
      "Home.skyview": "<skelpy setup screen home>\n</skelpy>\n\n<template>\n  <p s-for=\"x in all_accounts key x.id\">{x.balance}</p>\n</template>\n",
    });
    const net = new SimNetwork(prog, ["a", "b"]);
    net.node("b").session("watcher");
    net.node("b").snapshot("watcher", true);
    const made = net.node("a").call("open_account", "anna");
    if (!made.ok) throw new Error("not made");
    net.settle();
    const changed = field(net.node("b").snapshot("watcher", false), "changed");
    expect(changed && field(changed, "all_accounts")).toBeTruthy();
    const rows = field(field(net.node("b").snapshot("watcher", true), "env")!, "all_accounts");
    expect(rows?.t === "list" ? rows.xs.length : 0).toBe(1);
  });
});

describe("two nodes over HTTP", () => {
  const key = "a key of the cluster, long enough to sign with";

  test("a node hands a message to the other, signed, and a message not signed with the key is refused", async () => {
    const prog = load(bank);
    const servers: ReturnType<typeof Bun.serve>[] = [];
    const worlds = new Map<string, World>();
    const nodes = [
      { name: "a", url: "" },
      { name: "b", url: "" },
    ];
    for (const node of nodes) {
      const cluster = { self: node.name, nodes, key };
      const world = new World(prog, undefined, { node: placedOf(prog, cluster) });
      worlds.set(node.name, world);
      const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: (req) => clusterRoute(world, cluster, req, { told: () => {}, signedOut: () => {} }) });
      servers.push(server);
      node.url = `http://127.0.0.1:${server.port}`;
    }
    const senders = nodes.map((node) => startSender(worlds.get(node.name)!, { self: node.name, nodes, key }));
    try {
      const a = worlds.get("a")!;
      const b = worlds.get("b")!;
      const from = a.call("open_account", "anna");
      const to = b.call("open_account", "bruno");
      if (!from.ok || !to.ok) throw new Error("not made");
      expect(a.call("send", "anna", [from.result, to.result, vint(25n)]).ok).toBe(true);
      for (let i = 0; i < 100 && balanceIn(b, to.result) !== 125; i++) await Bun.sleep(20);
      expect(balanceIn(b, to.result)).toBe(125);
      for (let i = 0; i < 100 && a.outbox.size; i++) await Bun.sleep(20);
      expect(a.outbox.size).toBe(0);
      // A message signed with another key, or by a node not in the list, is refused, and changes nothing.
      const body = new Uint8Array([1, 2, 3]);
      const text = `/cluster/accept\0${Buffer.from(body).toString("base64")}`;
      const wrong = await fetch(`${nodes[1]!.url}/cluster/accept`, { method: "POST", headers: { "x-skelpy-node": "a", "x-skelpy-signature": signMessage("another key", "a", text) }, body });
      expect(wrong.status).toBe(403);
      const stranger = await fetch(`${nodes[1]!.url}/cluster/accept`, { method: "POST", headers: { "x-skelpy-node": "z", "x-skelpy-signature": signMessage(key, "z", text) }, body });
      expect(stranger.status).toBe(403);
      expect(balanceIn(b, to.result)).toBe(125);
      // A request has a time to be answered in, after which the other node is taken as not answering.
      let signal: AbortSignal | null | undefined;
      await toNode({ self: "a", nodes, key }, "b", "/cluster/presence", { t: "list", xs: [] }, ((url: string | URL, init?: RequestInit) => {
        signal = init?.signal;
        return fetch(url, init);
      }) as typeof fetch);
      expect(signal?.aborted).toBe(false);
      expect(answerMs("/cluster/call")).toBeGreaterThan(answerMs("/cluster/copy"));
      // A request taken once is not taken again, nor one signed long ago.
      let caught: { url: string; init: RequestInit } | null = null;
      const catcher = ((url: string | URL, init?: RequestInit) => {
        caught = { url: String(url), init: init! };
        return fetch(url, init);
      }) as typeof fetch;
      await toNode({ self: "a", nodes, key }, "b", "/cluster/presence", { t: "list", xs: [] }, catcher);
      const again = await fetch(caught!.url, caught!.init);
      expect(again.status).toBe(403);
      const old = String(Date.now() - 10 * 60_000);
      const word = "0".repeat(32);
      const oldBody = encode({ t: "list", xs: [] });
      const stale = await fetch(`${nodes[1]!.url}/cluster/presence`, {
        method: "POST",
        headers: { "x-skelpy-node": "a", "x-skelpy-time": old, "x-skelpy-word": word, "x-skelpy-signature": signMessage(key, "a", `/cluster/presence\0${old}\0${word}\0${Buffer.from(oldBody).toString("base64")}`) },
        body: oldBody,
      });
      expect(stale.status).toBe(403);
      // A signature for one route does not open another.
      const moved = await fetch(`${nodes[1]!.url}/cluster/call`, { method: "POST", headers: { "x-skelpy-node": "a", "x-skelpy-signature": signMessage(key, "a", text) }, body });
      expect(moved.status).toBe(403);
      // Each node's copy of the other follows its commits.
      for (let i = 0; i < 100 && b.copySeq("a") < a.seq; i++) await Bun.sleep(20);
      const seen = b.readSeen("accounts");
      expect(seen?.t === "list" ? seen.xs.length : 0).toBe(2);
      // A call made at b of a's account runs on a, as the person who made it, and b's copy has its commit when b
      // answers.
      const anna = a.session("anna");
      const done = await forwardCall(b, { self: "b", nodes, key }, "a", "send", anna, [from.result, to.result, vint(5n)], undefined, null);
      expect(done.ok).toBe(true);
      expect(balanceIn(a, from.result)).toBe(70);
      const mine = b.readSeen("accounts");
      const row = mine?.t === "list" ? mine.xs.find((one) => show(field(one, "id")!) === show(from.result)) : undefined;
      expect(show(field(row!, "balance")!)).toBe("70");
      const refused = await forwardCall(b, { self: "b", nodes, key }, "a", "send", b.session("bruno"), [from.result, to.result, vint(5n)], undefined, null);
      expect(refused.ok).toBe(false);
      // A call sent on while a call at a holds the account's place in the queue waits there, and is answered when it
      // runs.
      expect(a.call("send", "anna", [from.result, to.result, vint(1n)], undefined, "held", undefined, { field: "q", gen: 1n }, { park: true }).parked).toBe(true);
      const behind = forwardCall(b, { self: "b", nodes, key }, "a", "send", anna, [from.result, to.result, vint(5n)], undefined, null);
      await Bun.sleep(50);
      a.finishFlight("anna", "q");
      expect((await behind).ok).toBe(true);
      expect(balanceIn(a, from.result)).toBe(64);
    } finally {
      for (const sender of senders) sender.stop();
      for (const server of servers) server.stop(true);
    }
  });

  test("the list of nodes from the environment", () => {
    expect(clusterOf({})).toBeNull();
    const env = { SKELPY_NODES: "a=http://127.0.0.1:9001,b=https://two.example:9002", SKELPY_NODE: "a", SKELPY_CLUSTER_KEY: key };
    expect(clusterOf(env)!.self).toBe("a");
    expect(() => clusterOf({ ...env, SKELPY_NODE: "c" })).toThrow("SKELPY_NODE names the node this server is, one of a, b");
    expect(() => clusterOf({ ...env, SKELPY_CLUSTER_KEY: "short" })).toThrow("at least 32 characters");
    expect(() => clusterOf({ ...env, SKELPY_NODES: "a=http://127.0.0.1:9001,b=http://two.example:9002" })).toThrow("node b is reached over http:, and a message between nodes carries people's values: https only, but on this machine");
  });

  test("a gate's message that reaches a node not holding its domain says the node, which takes it once for its key", async () => {
    process.env.SKELPY_TEST_CLUSTER_HOOK = "whsec_test";
    const prog = load(`secret hook = env("SKELPY_TEST_CLUSTER_HOOK")\ngate payments secret hook key event: Text {\n  paid(cents: Int)\n}\nshared total = 0\neffect paid(cents: Int) {\n  allow caller == payments\n  total <- total + cents\n}\n`);
    // Nothing listens at b's address.
    const nodes = [{ name: "a", url: "http://127.0.0.1:9" }, { name: "b", url: "http://127.0.0.1:9" }];
    const holder = nodeOf(["a", "b"], "group:total");
    const other = holder === "a" ? "b" : "a";
    const reached = new World(prog, undefined, { node: placedOf(prog, { self: other, nodes, key }) });
    const held = new World(prog, undefined, { node: placedOf(prog, { self: holder, nodes, key }) });
    const body = JSON.stringify({ key: "evt_1", call: "paid", args: ["250"] });
    const signature = createHmac("sha256", "whsec_test").update(body).digest("hex");
    const delivered = reached.deliver("payments", body, signature);
    expect(delivered.failure).toBe("elsewhere");
    expect(delivered.away).toEqual({ node: holder, gate: "payments", effect: "paid", args: [vint(250n)], key: "payments\0evt_1" });
    expect(reached.read("total")).toEqual(vint(0n));
    // Taken where its domain is, once for its key, from whichever node it reached.
    const away = delivered.away!;
    expect(held.takeFromGate(away.gate, away.effect, away.args, away.key).ok).toBe(true);
    expect(held.takeFromGate(away.gate, away.effect, away.args, away.key).duplicate).toBe(true);
    expect(held.deliver("payments", body, signature).duplicate).toBe(true);
    expect(held.read("total")).toEqual(vint(250n));
    // A node of its domain that does not answer fails it so its sender sends it again later.
    const sent = await forwardGate(reached, { self: other, nodes, key }, away);
    expect(sent).toEqual({ ok: false, failure: "elsewhere", why: `node ${holder}, which holds what paid changes, does not answer` });
  });

  test("a node does not open a log that holds rows another node holds", () => {
    const prog = load(bank);
    const alone = new World(prog);
    let made: Value | undefined;
    for (let i = 0; i < 20 && !made; i++) {
      const one = alone.call("open_account", "anna");
      if (one.ok && nodeOf(["a", "b"], rowDomain(one.result)) === "b") made = one.result;
    }
    const world = new World(prog, undefined, { node: new Placed(prog, "a", ["a", "b"]) });
    const initial = new Map([...prog.shared.keys()].map((name) => [name, world.read(name)!] as const));
    world.loadLog(alone.exportLog());
    expect(misplaced(world, initial)).toBe("the log holds a row of accounts that the list of nodes places on another node");
  });

  test("nor one that holds an organisation another node holds", () => {
    const prog = programOf({
      "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }',
      "app.sky": `record Org {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
}

shared orgs: List[Org] = []
shared members: List[Member] = []

tenant Org members Member

effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  let member = Id.new()
  members[member] <- Member { id: member, person: caller, org: id }
  id
}
`,
      "Home.skyview": "<skelpy setup screen home>\n  outside tenant\n</skelpy>\n\n<template>\n  <p>home</p>\n</template>\n",
    });
    const alone = new World(prog);
    for (let i = 0; i < 20; i++) {
      const made = alone.call("open_org", "anna", [vtext(`org ${i}`)]);
      if (made.ok && nodeOf(["a", "b"], rowDomain(made.result)) === "b") break;
    }
    const world = new World(prog, undefined, { node: new Placed(prog, "a", ["a", "b"]) });
    const initial = new Map([...prog.shared.keys()].map((name) => [name, world.read(name)!] as const));
    world.loadLog(alone.exportLog());
    expect(misplaced(world, initial)).toMatch(/^the log holds a row of (orgs|members) that the list of nodes places on another node$/);
  });
});

describe("two processes", () => {
  test("two servers, each a node, run a call where its domain is and hand each other a message over HTTP", async () => {
    const root = mkdtempSync(join(tmpdir(), "skelpy-cluster-"));
    const cli = join(import.meta.dir, "..", "src", "serve", "cli.ts");
    const base = 20000 + Math.floor(Math.random() * 20000);
    const ports = { a: base, b: base + 1 };
    const env = { ...process.env, SKELPY_NODES: `a=http://127.0.0.1:${ports.a},b=http://127.0.0.1:${ports.b}`, SKELPY_CLUSTER_KEY: "a key of the cluster, long enough to sign with" };
    const files = { a: join(root, "a", "app.sky"), b: join(root, "b", "app.sky") };
    for (const file of Object.values(files)) {
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, bank);
    }
    const servers = (["a", "b"] as const).map((node) => Bun.spawn([process.execPath, cli, "dev", files[node], "--port", String(ports[node])], { env: { ...env, SKELPY_NODE: node }, stdout: "pipe", stderr: "pipe" }));
    const run = (...args: string[]) => {
      const done = Bun.spawnSync([process.execPath, cli, ...args], { env });
      return done.stdout.toString().trim().split("\n").at(-1) ?? "";
    };
    try {
      for (const node of ["a", "b"] as const) {
        for (let i = 0; i < 100; i++) {
          const up = await fetch(`http://127.0.0.1:${ports[node]}/`).then(() => true, () => false);
          if (up) break;
          await Bun.sleep(50);
        }
      }
      const from = run("call", "open_account", files.a);
      const to = run("call", "open_account", files.b);
      expect(from).toMatch(/^[0-9a-f]{32}$/);
      // Called at b, the call of a's account runs on a.
      expect(run("call", "send", files.b, from, to, "25")).toBe("ok");
      let balance = "";
      for (let i = 0; i < 100 && !balance.includes('"balance": 125'); i++) {
        await Bun.sleep(50);
        balance = Bun.spawnSync([process.execPath, cli, "person", to, files.b], { env }).stdout.toString();
      }
      expect(balance).toContain('"balance": 125');
      expect(Bun.spawnSync([process.execPath, cli, "person", from, files.a], { env }).stdout.toString()).toContain('"balance": 75');
    } finally {
      for (const server of servers) server.kill();
      await Promise.all(servers.map((server) => server.exited));
      rmSync(root, { recursive: true, force: true });
    }
  }, 30_000);
});

describe("a person on every node", () => {
  const key = "a key of the cluster, long enough to sign with";

  test("a device is the same person at any node, a code of one node links a device at another, and signing out reaches every node", async () => {
    const prog = load(bank);
    const servers: ReturnType<typeof Bun.serve>[] = [];
    const worlds = new Map<string, World>();
    const closed: string[] = [];
    const nodes = [
      { name: "a", url: "" },
      { name: "b", url: "" },
    ];
    for (const node of nodes) {
      const cluster = { self: node.name, nodes, key };
      const world = new World(prog, undefined, { node: placedOf(prog, cluster) });
      worlds.set(node.name, world);
      const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: (req) => clusterRoute(world, cluster, req, { told: () => {}, signedOut: (keys) => closed.push(...keys) }) });
      servers.push(server);
      node.url = `http://127.0.0.1:${server.port}`;
    }
    const at = (name: string) => ({ self: name, nodes, key });
    try {
      const a = worlds.get("a")!;
      const b = worlds.get("b")!;
      // A new device's token is made where its account will be.
      const laptop = a.freshToken();
      expect(a.accountHome(tokenKey(laptop))).toBeNull();
      expect(b.accountHome(tokenKey(laptop))).toBe("a");
      const person = a.account(laptop);
      // At b, the same device is the same person, once b asked a.
      expect(() => b.account(laptop)).toThrow("on another node");
      expect(await resolveAccount(b, at("b"), laptop)).toBe(true);
      expect(show(b.account(laptop))).toBe(show(person));
      // A code made at a links a phone that gives it at b; the phone's account is b's.
      const code = a.linkCode(laptop)!;
      const phone = await joinAt(b, at("b"), code, "phone");
      if (!phone || typeof phone === "string") throw new Error("not joined");
      expect(b.accountHome(tokenKey(phone.token))).toBeNull();
      expect(show(b.account(phone.token))).toBe(show(person));
      expect(await joinAt(b, at("b"), code, "phone")).toBeNull();
      // Each node lists both devices.
      b.seen(laptop);
      const listed = b.devices(phone.token, await devicesElsewhere(b, at("b"), person));
      expect(listed.map((one) => one.device).sort()).toEqual([tokenKey(laptop), tokenKey(phone.token)].sort());
      expect(listed[0]!.current).toBe(true);
      // The phone signs out every other device: the laptop's account on a goes, and b forgets what a said of it.
      expect(await signOutEverywhere(b, at("b"), person, tokenKey(phone.token), undefined, (keys) => closed.push(...keys))).toBe(2);
      expect(a.signedOut(laptop)).toBe(true);
      expect(b.signedOut(laptop)).toBe(true);
      expect(b.signedOut(phone.token)).toBe(false);
      expect(closed.filter((one) => one === tokenKey(laptop)).length).toBeGreaterThan(0);
      // A node that does not answer: the device waits.
      servers[0]!.stop(true);
      const other = a.freshToken();
      expect(await resolveAccount(b, at("b"), other)).toBe(false);
    } finally {
      for (const server of servers) server.stop(true);
    }
  });
});

describe("forget on many nodes", () => {
  const notes = `record Note {
  id: Id
  author: Id
  personal body of author: Text
}

shared notes: List[Note] = []

effect write(body: Text) {
  allow anyone
  let id = Id.new()
  notes[id] <- Note { id: id, author: caller, body: body }
}

effect forget_me() {
  allow anyone
  forget caller
}
`;
  const holds = (world: World, text: string) => JSON.stringify(world.readSeen("notes"), (_, v) => (typeof v === "bigint" ? String(v) : v)).includes(text);

  test("a forget at one node deletes what every node holds, and forgotten waits for each", () => {
    const net = new SimNetwork(load(notes), ["a", "b", "c"]);
    const anna = net.node("a").session("anna");
    for (const node of ["b", "c"]) net.node(node).session("anna", anna);
    for (const node of ["a", "b", "c"]) expect(net.node(node).call("write", "anna", [vtext(`secret at ${node}`)]).ok).toBe(true);
    net.settle();
    expect(holds(net.node("c"), "secret at a")).toBe(true);
    expect(net.node("a").call("forget_me", "anna").ok).toBe(true);
    expect(net.node("a").forgotten(anna)).toBe(false);
    expect(net.node("a").outbox.toArray().filter((job) => job.kind === "forget").map((job) => job.node).sort()).toEqual(["b", "c"]);
    net.settle();
    expect(net.node("a").forgotten(anna)).toBe(true);
    for (const node of ["a", "b", "c"]) expect({ node, holds: holds(net.node(node), "secret") }).toEqual({ node, holds: false });
  });

  test("over a network that loses, duplicates, reorders, and restarts, every node ends holding nothing of the person", () => {
    for (let seed = 1; seed <= 30; seed++) {
      let state = seed;
      const roll = () => {
        state = (Math.imul(state, 1103515245) + 12345) >>> 0;
        return state / 4294967296;
      };
      const net = new SimNetwork(load(notes), ["a", "b", "c"], roll, (node) => seededIds(seed * 17 + node.charCodeAt(0)));
      const anna = net.node("a").session("anna");
      for (const node of ["b", "c"]) net.node(node).session("anna", anna);
      for (const node of ["a", "b", "c"]) net.node(node).call("write", "anna", [vtext(`secret at ${node}`)]);
      for (let i = 0; i < 5; i++) net.step();
      net.node("a").call("forget_me", "anna");
      while (net.step()) {
        if (net.trace.length > 5000) throw new Error(`seed ${seed} does not settle`);
      }
      expect({ seed, forgotten: net.node("a").forgotten(anna) }).toEqual({ seed, forgotten: true });
      for (const node of ["a", "b", "c"]) expect({ seed, node, holds: holds(net.node(node), "secret") }).toEqual({ seed, node, holds: false });
    }
  });
});

describe("organisations on many nodes", () => {
  test("a member opens the screens of an organisation another node holds", () => {
    const prog = programOf({
      "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }',
      "app.sky": `record Org {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
}

shared orgs: List[Org] = []
shared members: List[Member] = []

tenant Org members Member

effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  let member = Id.new()
  members[member] <- Member { id: member, person: caller, org: id }
  id
}

effect close_org() locks orgs {
  allow anyone
  drop orgs[tenant]
}
`,
      "Home.skyview": "<skelpy setup screen home>\n  outside tenant\n</skelpy>\n\n<template>\n  <p>home</p>\n</template>\n",
      "Room.skyview": "<skelpy setup screen>\n</skelpy>\n\n<template>\n  <p>room</p>\n</template>\n",
    });
    const net = new SimNetwork(prog, ["a", "b"]);
    const org = net.node("a").call("open_org", "anna", [vtext("Acme")]);
    if (!org.ok) throw new Error("not made");
    net.node("b").session("bruno");
    net.settle();
    // Anna's window at node b, whose copy holds a's members.
    expect(net.node("b").go("anna", "Room", [], true, org.result)).toBe(true);
    expect(net.node("b").go("bruno", "Room", [], true, org.result)).toBe(false);
    // The organisation taken away at its node, Anna's window at node b goes home once the copy comes.
    expect(net.call("b", "close_org", "anna").ok).toBe(true);
    net.settle();
    expect(net.node("b").screenName("anna")).toBe("Home");
  });
});

describe("a test on many nodes", () => {
  // Each test holds on one server, and on a cluster of two and of three nodes for every seed.
  const holds = (source: string) => {
    const prog = load(source);
    for (const test of prog.tests) {
      for (const nodes of [2, 3]) {
        for (let seed = 1; seed <= 12; seed++) expect([test.name, nodes, seed, clusterRun(prog, test, seed, nodes).reason]).toEqual([test.name, nodes, seed, null]);
      }
    }
  };

  test("the messages of one intention to rows on different nodes are each taken, in the order they were sent", () => {
    holds(`record Product {\n  id: Id\n  stock: Int\n}\nshared products: List[Product] = []\nshared asked = 0\neffect stock_up(id: Id, n: Int) {\n  allow caller == operator\n  products[id] <- Product { id: id, stock: n }\n}\neffect order(a: Id, b: Id, c: Id) {\n  allow anyone\n  after 0.ms take(a) key a else short()\n  after 0.ms take(b) key b else short()\n  after 0.ms take(c) key c else short()\n  asked <- asked + 3\n}\neffect take(id: Id) {\n  allow caller == clock\n  if products[id] is some(p) {\n    products[id].stock <- p.stock - 1\n  }\n}\neffect short() {\n  allow caller == clock\n  reject "short"\n}\ntest "each line is taken" {\n  let a = Id.new()\n  let b = Id.new()\n  let c = Id.new()\n  stock_up(a, 5) as operator\n  stock_up(b, 5) as operator\n  stock_up(c, 5) as operator\n  order(a, b, c) as anna\n  expect products[a].stock == 4\n  expect products[b].stock == 4\n  expect products[c].stock == 4\n}\n`);
  });

  test("the state a test starts from is on the node that holds it, and a held queue is that node's", () => {
    holds(`shared stock = 10\neffect buy() {\n  allow anyone\n  if stock < 1 {\n    reject "sold out"\n  }\n  stock <- stock - 1\n}\ntest "nothing left" {\n  session anna\n  stock = 0\n  buy() as anna\n  expect reject "sold out"\n  expect stock == 0\n}\ntest "a full queue is busy" {\n  session anna\n  queue stock full {\n    buy() as anna\n    expect failure busy\n  }\n  buy() as anna\n  expect stock == 9\n}\n`);
  });

  test("a gate's message runs on the node of its domain, once for its key", () => {
    holds(`shared paid = 0\nsecret key = env("PAY_KEY")\ngate pay secret key key event: Text {\n  settled()\n}\neffect settled() {\n  allow caller == pay\n  paid <- paid + 1\n}\ntest "delivered once" {\n  gate pay key "e1" { settled() }\n  gate pay key "e1" { settled() }\n  expect paid == 1\n  expect history.of(settled) == 1\n}\n`);
  });

  test("a program with no screen counts the windows of every node", () => {
    holds(`shared n = 0\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\ntest "two windows are present" {\n  session anna\n  session luigi\n  expect presence.count == 2\n}\n`);
  });
});

// The record of what a simulated cluster does with the tests of the cases (conformance/spec/cluster.jsonl), which the
// simulated network of the build in Rust is held to, is what it does today: a change of the network, of the runtime, or
// of the cases writes it again, with `bun scripts/cluster.ts`.
test("the record of what a simulated cluster does is current", () => {
  const written = readFileSync(CLUSTER, "utf8").replaceAll("\r\n", "\n");
  const now = clusterRecord();
  const lines = written.split("\n");
  const differs = now.split("\n").find((line, i) => line !== lines[i]) ?? null;
  expect({ current: written === now, first: differs?.slice(0, 300) ?? null }).toEqual({ current: true, first: null });
}, 120_000);

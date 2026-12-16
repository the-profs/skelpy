// A server that is one node of a cluster (docs/design/domains.md): the list of nodes from the operator, the route
// where it takes a message another node hands it, and the loop that hands its own messages to the nodes of their
// effects' domains, signed with the key of the cluster.

import type { Program } from "../check/program.ts";
import { placeOf } from "../check/place.ts";
import { groupDomain, nodeOf, parseNodes, Placed, signedBy, signMessage, type Node } from "../runtime/cluster.ts";
import { crossingOfValue, crossingValue } from "../runtime/journal/checkpoint.ts";
import type { GateAway, World } from "../runtime/world.ts";
import { decode, encode } from "../value/codec.ts";
import { codeKey, newToken, tokenKey } from "../runtime/call/admit.ts";
import { field, NONE, rec, vbool, vint, vtext, type Value } from "../value/value.ts";
import type { Outcome } from "../runtime/call/outcome.ts";
import { readBody } from "./body.ts";
import { MODEL_MS } from "../outside/outside.ts";

// The routes of one node of a cluster to another.
export const CLUSTER_ROUTES = {
  accept: "/cluster/accept",
  copy: "/cluster/copy",
  call: "/cluster/call",
  account: "/cluster/account",
  join: "/cluster/join",
  devices: "/cluster/devices",
  signout: "/cluster/signout",
  presence: "/cluster/presence",
  gate: "/cluster/gate",
} as const;

// What a node does for the requests of the others beyond its state: tell its windows what changed, and close the
// windows of the devices that were signed out.
export type NodeHooks = { told(): void; signedOut(keys: string[]): void };

export type Cluster = { self: string; nodes: Node[]; key: string };

// The cluster a server is a node of, from `SKELPY_NODES`, `SKELPY_NODE`, and `SKELPY_CLUSTER_KEY`: null when none is
// given. A node's address is https, but on this machine; the key is long enough not to be guessed.
export function clusterOf(env: Record<string, string | undefined>): Cluster | null {
  const list = env.SKELPY_NODES?.trim();
  if (!list) return null;
  const nodes = parseNodes(list);
  const self = env.SKELPY_NODE?.trim() ?? "";
  if (!nodes.some((node) => node.name === self)) throw new Error(`SKELPY_NODE names the node this server is, one of ${nodes.map((node) => node.name).join(", ")}`);
  const key = env.SKELPY_CLUSTER_KEY ?? "";
  if (key.length < 32) throw new Error("SKELPY_CLUSTER_KEY is the key the nodes sign their messages with, at least 32 characters");
  for (const node of nodes) {
    let url: URL;
    try {
      url = new URL(node.url);
    } catch {
      throw new Error(`node ${node.name} has no address: ${node.name}=https://host:port`);
    }
    const local = url.hostname === "localhost" || url.hostname === "127.0.0.1" || url.hostname === "[::1]";
    if (url.protocol !== "https:" && !local) throw new Error(`node ${node.name} is reached over ${url.protocol}, and a message between nodes carries people's values: https only, but on this machine`);
  }
  return { self, nodes, key };
}

export function placedOf(prog: Program, cluster: Cluster): Placed {
  return new Placed(prog, cluster.self, cluster.nodes.map((node) => node.name));
}

// What of a log this node does not hold: a row of a collection spread by row whose Id falls on another node, or a
// value of a group another node holds that is not as the program starts it. A list of nodes changed under a log is
// a move, which a node does not do by itself.
export function misplaced(world: World, initial: Map<string, Value>): string | null {
  const placed = world.placed;
  if (!placed) return null;
  const plan = placeOf(world.prog);
  for (const [name, place] of plan.names) {
    const value = world.read(name);
    if (!value) continue;
    // A row is placed by its Id, and a row of an organisation by the organisation's.
    const by = place.k === "row" ? "id" : place.k === "org" ? (world.prog.tenant!.organisations.has(name) ? "id" : world.prog.tenant!.field) : null;
    if (by && value.t === "list") {
      const away = value.xs.find((row) => {
        const id = field(row, by);
        return id && id.t !== "none" ? !placed.holds(id) : false;
      });
      if (away) return `the log holds a row of ${name} that the list of nodes places on another node`;
    }
    if (place.k === "group" && nodeOf(placed.names, groupDomain(place.name)) !== placed.self) {
      const start = initial.get(name);
      if (start && Buffer.compare(Buffer.from(encode(start)), Buffer.from(encode(value))) !== 0) return `the log holds ${name}, which the list of nodes places on another node`;
    }
  }
  return null;
}

// How far apart the clocks of two nodes may be, and how long a request is taken: one older, or from later, is
// refused, and one seen before within it is too, so a request caught on the way cannot be sent again.
export const CLUSTER_SKEW_MS = 5 * 60_000;

// The most a request between nodes may hold: a node's copy of its whole state, to a node that holds none.
export const CLUSTER_BYTES = 256 << 20;

// The single-use words of the requests each node took, with when each may be forgotten.
const usedWords = new WeakMap<Cluster, Map<string, number>>();

function freshWord(cluster: Cluster, word: string, now: number): boolean {
  let used = usedWords.get(cluster);
  if (!used) usedWords.set(cluster, (used = new Map()));
  for (const [seen, until] of used) {
    if (until > now) break;
    used.delete(seen);
  }
  if (used.has(word)) return false;
  used.set(word, now + 2 * CLUSTER_SKEW_MS);
  return true;
}

// What a request between nodes signs: the sending node's name, its time, a word used once, its route, and its body,
// so a signature for one route opens no other and a request is taken once.
function signedText(path: string, time: string, word: string, body: Uint8Array): string {
  return `${path}\0${time}\0${word}\0${Buffer.from(body).toString("base64")}`;
}

// A request of another node of the cluster: signed with the key by the node it names, which is in the list and not
// this one, within the time two clocks may differ, with a word not used before; or refused, with nothing said of
// why. The body is the value it carries.
async function fromNode(cluster: Cluster, req: Request, now = Date.now()): Promise<{ from: string; value: Value } | Response> {
  if (req.method !== "POST") return new Response("", { status: 405 });
  const from = req.headers.get("x-skelpy-node") ?? "";
  const signature = req.headers.get("x-skelpy-signature") ?? "";
  const time = req.headers.get("x-skelpy-time") ?? "";
  const word = req.headers.get("x-skelpy-word") ?? "";
  const body = await readBody(req, CLUSTER_BYTES);
  if (!body) return new Response("", { status: 413 });
  const text = signedText(new URL(req.url).pathname, time, word, body);
  const at = Number(time);
  if (!cluster.nodes.some((node) => node.name === from && node.name !== cluster.self) || !signedBy(cluster.key, from, text, signature)) return new Response("", { status: 403 });
  if (!Number.isFinite(at) || Math.abs(now - at) > CLUSTER_SKEW_MS || !/^[0-9a-f]{32}$/.test(word) || !freshWord(cluster, `${from}\0${word}`, now)) return new Response("", { status: 403 });
  try {
    return { from, value: decode(body) };
  } catch {
    return new Response("", { status: 400 });
  }
}

// A request to another node, signed, over its time, a word used once, its path, and its body.
// How long a node waits for another's answer before it takes the other as not answering, as when it is down: a call
// there may wait for a model, so it waits twice as long as a model is given; anything else, 30 s, a copy whole
// included. A node that takes a request and never answers then holds nothing up for good: a window's calls, which go
// one after another, or the copies and messages the sender sends it.
export function answerMs(path: string): number {
  return path === CLUSTER_ROUTES.call ? 2 * MODEL_MS : 30_000;
}

export async function toNode(cluster: Cluster, node: string, path: string, value: Value, fetcher: typeof fetch = fetch): Promise<Response> {
  const url = cluster.nodes.find((one) => one.name === node)?.url;
  if (!url) throw new Error(`node ${node} is not in the list of nodes`);
  const body = encode(value);
  const time = String(Date.now());
  const word = newToken();
  const res = await fetcher(new URL(path, url), {
    method: "POST",
    headers: {
      "x-skelpy-node": cluster.self,
      "x-skelpy-time": time,
      "x-skelpy-word": word,
      "x-skelpy-signature": signMessage(cluster.key, cluster.self, signedText(path, time, word, body)),
      "content-type": "application/octet-stream",
    },
    body,
    signal: AbortSignal.timeout(answerMs(path)),
  });
  if (!res.ok) throw new Error(`node ${node} answered ${res.status}`);
  return res;
}

// What another node sends: a message it hands this one, answered with what this node did with it, done,
// duplicate, held, or retry; a copy of its state, answered with the number of its commit this node's copy holds; or
// a call of a domain this node holds, run as the person who made it and answered with its outcome and the number of
// the commit it made.
export async function clusterRoute(world: World, cluster: Cluster, req: Request, hooks: NodeHooks): Promise<Response> {
  const told = hooks.told;
  const path = new URL(req.url).pathname;
  const got = await fromNode(cluster, req);
  if (got instanceof Response) return got;
  const { from, value } = got;
  try {
    // The accounts of devices, each on the node its token's hash falls on: the person of a device, made when new;
    // the person a code of /account was made for, once; the devices of a person this node holds or saw; and the
    // devices of a person signed out, whose windows here are closed.
    if (path === CLUSTER_ROUTES.account) {
      const key = field(value, "key");
      if (key?.t !== "text" || world.accountHome(key.s) !== null) return new Response("", { status: 400 });
      return new Response(encode(world.accountOfKey(key.s)));
    }
    if (path === CLUSTER_ROUTES.join) {
      const code = field(value, "code");
      const address = field(value, "address");
      if (code?.t !== "text" || address?.t !== "text") return new Response("", { status: 400 });
      const id = world.takeCode(code.s, `${from}:${address.s}`);
      return new Response(encode(id === null ? NONE : id === "busy" ? vtext("busy") : { t: "some", v: id }));
    }
    if (path === CLUSTER_ROUTES.devices) {
      const id = field(value, "id");
      if (!id) return new Response("", { status: 400 });
      return Response.json(world.devicesOf(id));
    }
    if (path === CLUSTER_ROUTES.signout) {
      const id = field(value, "id");
      const keep = field(value, "keep");
      const only = field(value, "only");
      if (!id) return new Response("", { status: 400 });
      const gone = world.signOut(id, keep?.t === "text" ? keep.s : undefined, only?.t === "text" ? only.s : undefined);
      hooks.signedOut(gone);
      return Response.json(gone.length);
    }
    if (path === CLUSTER_ROUTES.accept) {
      const named = field(value, "group");
      const group = named?.t === "text" ? named.s : "";
      if (!group) return new Response("", { status: 400 });
      const result = world.accept(crossingOfValue(field(value, "job")!), group);
      told();
      return new Response(result);
    }
    if (path === CLUSTER_ROUTES.copy) {
      const seq = world.applyCopy(from, value);
      told();
      return new Response(String(seq));
    }
    if (path === CLUSTER_ROUTES.presence) {
      world.applyPresence(from, value);
      told();
      return new Response("");
    }
    // A gate's message another node took, whose effect's domain this node holds: run here once for its key.
    if (path === CLUSTER_ROUTES.gate) {
      const gate = field(value, "gate");
      const effect = field(value, "effect");
      const args = field(value, "args");
      const key = field(value, "key");
      if (gate?.t !== "text" || effect?.t !== "text" || args?.t !== "list" || key?.t !== "text") return new Response("", { status: 400 });
      const taken = world.takeFromGate(gate.s, effect.s, args.xs, key.s);
      const outcome = await world.ended(taken);
      if (world.afterCommit) await world.afterCommit();
      told();
      return new Response(encode(rec({
        ok: vbool(outcome.ok),
        failure: vtext(outcome.failure ?? ""),
        reject: vtext(outcome.reject ?? ""),
        result: outcome.ok ? outcome.result : NONE,
        duplicate: vbool(taken.duplicate === true),
      })));
    }
    if (path === CLUSTER_ROUTES.call) {
      const effect = field(value, "effect");
      const caller = field(value, "caller");
      const args = field(value, "args");
      const callId = field(value, "callId");
      const tenant = field(value, "tenant");
      if (effect?.t !== "text" || !caller || args?.t !== "list") return new Response("", { status: 400 });
      const called = world.callFrom(effect.s, caller, args.xs, callId?.t === "text" && callId.s ? callId.s : undefined, tenant && tenant.t !== "none" ? tenant : null);
      const outcome = await world.ended(called.outcome);
      const seq = outcome === called.outcome ? called.seq : world.seq;
      if (world.afterCommit) await world.afterCommit();
      told();
      return new Response(encode(rec({
        ok: vbool(outcome.ok),
        failure: vtext(outcome.failure ?? ""),
        reject: vtext(outcome.reject ?? ""),
        result: outcome.ok ? outcome.result : NONE,
        seq: vint(seq),
      })));
    }
  } catch {
    return new Response("", { status: 400 });
  }
  return new Response("", { status: 404 });
}

// A call this node routes to the node of its domain: the outcome there, once this node's copy holds the commit it
// made, so the window that made it sees what it did, or after two seconds, when the copy is late.
export async function forwardCall(world: World, cluster: Cluster, node: string, effect: string, caller: Value, args: Value[], callId: string | undefined, tenant: Value | null, fetcher: typeof fetch = fetch): Promise<Outcome> {
  let answer: Value;
  try {
    const res = await toNode(cluster, node, CLUSTER_ROUTES.call, rec({ effect: vtext(effect), caller, args: { t: "list", xs: args }, callId: vtext(callId ?? ""), tenant: tenant ?? NONE }), fetcher);
    answer = decode(new Uint8Array(await res.arrayBuffer()));
  } catch {
    world.serverLog(`node ${node}, where ${effect} runs, did not answer`);
    return { ok: false, failure: "unavailable" };
  }
  const seq = field(answer, "seq");
  for (let i = 0; i < 100 && seq?.t === "int" && world.copySeq(node) < seq.n; i++) await Bun.sleep(20);
  const ok = field(answer, "ok");
  if (ok?.t === "bool" && ok.v) return { ok: true, result: field(answer, "result") ?? NONE };
  const failure = field(answer, "failure");
  const reject = field(answer, "reject");
  return { ok: false, ...(failure?.t === "text" && failure.s ? { failure: failure.s } : {}), ...(reject?.t === "text" && reject.s ? { reject: reject.s } : {}) };
}

// A gate's message sent on to the node of its effect's domain: how it ended there, or, when that node does not answer,
// a failure its sender sends again later.
export async function forwardGate(world: World, cluster: Cluster, away: GateAway, fetcher: typeof fetch = fetch): Promise<Outcome & { duplicate?: boolean; why?: string }> {
  let answer: Value;
  try {
    const res = await toNode(cluster, away.node, CLUSTER_ROUTES.gate, rec({ gate: vtext(away.gate), effect: vtext(away.effect), args: { t: "list", xs: away.args }, key: vtext(away.key) }), fetcher);
    answer = decode(new Uint8Array(await res.arrayBuffer()));
  } catch {
    world.serverLog(`node ${away.node}, where ${away.effect} runs, did not answer`);
    return { ok: false, failure: "elsewhere", why: `node ${away.node}, which holds what ${away.effect} changes, does not answer` };
  }
  const ok = field(answer, "ok");
  const duplicate = field(answer, "duplicate");
  if (ok?.t === "bool" && ok.v) return { ok: true, result: field(answer, "result") ?? NONE, ...(duplicate?.t === "bool" && duplicate.v ? { duplicate: true } : {}) };
  const failure = field(answer, "failure");
  const reject = field(answer, "reject");
  if (reject?.t === "text" && reject.s) return { ok: false, reject: reject.s };
  return { ok: false, failure: failure?.t === "text" && failure.s ? failure.s : "elsewhere" };
}

// The loop that hands this node's messages to the nodes of their effects' domains, each first of its intention, one
// at a time, and its copy to every other node after each commit. A node that does not answer is tried again, longer
// each time, up to 10 s.
export function startSender(world: World, cluster: Cluster, fetcher: typeof fetch = fetch): { stop(): void; kick(): void } {
  const flying = new Set<string>();
  const waitUntil = new Map<string, number>();
  const backoff = new Map<string, number>();
  // What each other node's copy of this one holds, as it last said, and what it was last told of this node's
  // windows, with when, since a node started again knows none and is told again within ten seconds.
  const theirs = new Map<string, bigint>();
  const told = new Map<string, { windows: string; at: number }>();
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const attempt = async (id: string, node: string, run: () => Promise<void>) => {
    if (flying.has(id) || (waitUntil.get(node) ?? 0) > Date.now()) return;
    flying.add(id);
    try {
      await run();
      backoff.delete(node);
    } catch {
      const wait = Math.min(10_000, (backoff.get(node) ?? 100) * 2);
      backoff.set(node, wait);
      waitUntil.set(node, Date.now() + wait);
    } finally {
      flying.delete(id);
    }
  };

  const pass = () => {
    if (stopped) return;
    for (const { job, node } of world.remoteHeads()) {
      void attempt(`job:${job.intent}:${job.ord}:${job.key}`, node, async () => {
        const res = await toNode(cluster, node, CLUSTER_ROUTES.accept, rec({ group: vtext(world.handGroup(job)), job: crossingValue(job) }), fetcher);
        world.settleHanded(job, await res.text());
      });
    }
    for (const node of cluster.nodes) {
      if (node.name === cluster.self) continue;
      const copy = world.copyFor(theirs.get(node.name) ?? 0n);
      if (!copy) continue;
      void attempt(`copy:${node.name}`, node.name, async () => {
        const res = await toNode(cluster, node.name, CLUSTER_ROUTES.copy, copy, fetcher);
        const held = BigInt(await res.text());
        // A node whose copy went back started again, and knows nothing of this node's windows either.
        if (held < (theirs.get(node.name) ?? 0n)) told.delete(node.name);
        theirs.set(node.name, held);
      });
    }
    const summary = world.presenceSummary();
    const windows = Buffer.from(encode(summary)).toString("base64");
    for (const node of cluster.nodes) {
      if (node.name === cluster.self) continue;
      const last = told.get(node.name);
      if (last && last.windows === windows && Date.now() - last.at < 10_000) continue;
      void attempt(`presence:${node.name}`, node.name, async () => {
        await toNode(cluster, node.name, CLUSTER_ROUTES.presence, summary, fetcher);
        told.set(node.name, { windows, at: Date.now() });
      });
    }
    timer = setTimeout(pass, 100);
  };
  pass();
  return {
    stop() {
      stopped = true;
      if (timer) clearTimeout(timer);
    },
    kick() {
      if (stopped) return;
      if (timer) clearTimeout(timer);
      pass();
    },
  };
}

// ---- the accounts of devices on many nodes

// The person of a device whose account is on another node, asked of that node and known here from then on: false
// when that node does not answer, and the window waits and asks again.
export async function resolveAccount(world: World, cluster: Cluster, token: string, fetcher: typeof fetch = fetch): Promise<boolean> {
  const key = tokenKey(token);
  const home = world.accountHome(key);
  if (home === null) return true;
  try {
    const res = await toNode(cluster, home, CLUSTER_ROUTES.account, rec({ key: vtext(key) }), fetcher);
    world.knowAccount(token, decode(new Uint8Array(await res.arrayBuffer())));
    return true;
  } catch {
    world.serverLog(`node ${home}, which holds the account of a device, did not answer`);
    return false;
  }
}

// A code of /account, given at this node, taken on the node it is on: the token of the new device, null when there
// is no such code, busy when the address gave too many, or unreachable when that node does not answer.
export async function joinAt(world: World, cluster: Cluster, code: string, address: string, fetcher: typeof fetch = fetch): Promise<{ token: string } | "busy" | "unreachable" | null> {
  const home = world.accountHome(codeKey(code));
  if (home === null) return world.join(code, address);
  try {
    const res = await toNode(cluster, home, CLUSTER_ROUTES.join, rec({ code: vtext(code), address: vtext(address) }), fetcher);
    const answer = decode(new Uint8Array(await res.arrayBuffer()));
    if (answer.t === "text") return "busy";
    return answer.t === "some" ? world.newDevice(answer.v) : null;
  } catch {
    return "unreachable";
  }
}

// What every other node says of a person's devices; a node that does not answer says nothing.
export async function devicesElsewhere(world: World, cluster: Cluster, id: Value, fetcher: typeof fetch = fetch): Promise<{ device: string; seen: number | null }[]> {
  const answers = await Promise.all(
    cluster.nodes
      .filter((node) => node.name !== cluster.self)
      .map((node) =>
        toNode(cluster, node.name, CLUSTER_ROUTES.devices, rec({ id }), fetcher).then(
          (res) => res.json() as Promise<{ device: string; seen: number | null }[]>,
          () => [],
        ),
      ),
  );
  return answers.flat();
}

// A person's devices signed out on every node, but the one `keep` names, or only the one `only` names. The count is
// how many went on the nodes that answered within five seconds; a node that does not answer is asked again, after the
// answer too, until it does, since a device it holds is still the person there.
export async function signOutEverywhere(world: World, cluster: Cluster, id: Value, keep: string | undefined, only: string | undefined, here: (keys: string[]) => void, fetcher: typeof fetch = fetch): Promise<number> {
  const gone = world.signOut(id, keep, only);
  here(gone);
  const body = rec({ id, keep: keep === undefined ? NONE : vtext(keep), only: only === undefined ? NONE : vtext(only) });
  let count = gone.length;
  const others = cluster.nodes.filter((node) => node.name !== cluster.self).map((node) => node.name);
  const all = Promise.all(
    others.map(async (node) => {
      for (let wait = 100; ; wait = Math.min(wait * 2, 10_000)) {
        try {
          const res = await toNode(cluster, node, CLUSTER_ROUTES.signout, body, fetcher);
          count += Number(await res.json());
          return;
        } catch {
          await Bun.sleep(wait);
        }
      }
    }),
  );
  await Promise.race([all, Bun.sleep(5000)]);
  return count;
}

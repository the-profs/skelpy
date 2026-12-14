// A server that is one node of a cluster (docs/design/domains.md): the list of nodes from the operator, the route
// where it takes a message another node hands it, and the loop that hands its own messages to the nodes of their
// effects' domains, signed with the key of the cluster.

import type { Program } from "../check/program.ts";
import { placeOf } from "../check/place.ts";
import { groupDomain, nodeOf, parseNodes, Placed, signedBy, signMessage, type Node } from "../runtime/cluster.ts";
import { crossingOfValue, crossingValue } from "../runtime/journal/checkpoint.ts";
import type { World } from "../runtime/world.ts";
import { decode, encode } from "../value/codec.ts";
import { field, NONE, rec, vbool, vint, vtext, type Value } from "../value/value.ts";
import type { Outcome } from "../runtime/call/outcome.ts";

// The routes of one node of a cluster to another.
export const CLUSTER_ROUTES = { accept: "/cluster/accept", copy: "/cluster/copy", call: "/cluster/call" } as const;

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
    if (place.k === "row" && value.t === "list") {
      const away = value.xs.find((row) => {
        const id = field(row, "id");
        return id ? !placed.holds(id) : false;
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

// A request of another node of the cluster: signed with the key by the node it names, which is in the list and not
// this one, or refused, with nothing said of why. The body is the value it carries.
async function fromNode(cluster: Cluster, req: Request): Promise<{ from: string; value: Value } | Response> {
  if (req.method !== "POST") return new Response("", { status: 405 });
  const from = req.headers.get("x-skelpy-node") ?? "";
  const signature = req.headers.get("x-skelpy-signature") ?? "";
  const body = new Uint8Array(await req.arrayBuffer());
  const text = `${new URL(req.url).pathname}\0${Buffer.from(body).toString("base64")}`;
  if (!cluster.nodes.some((node) => node.name === from && node.name !== cluster.self) || !signedBy(cluster.key, from, text, signature)) return new Response("", { status: 403 });
  try {
    return { from, value: decode(body) };
  } catch {
    return new Response("", { status: 400 });
  }
}

// A request to another node, signed, over its path and its body, so a signature for one route does not open another.
export async function toNode(cluster: Cluster, node: string, path: string, value: Value, fetcher: typeof fetch = fetch): Promise<Response> {
  const url = cluster.nodes.find((one) => one.name === node)?.url;
  if (!url) throw new Error(`node ${node} is not in the list of nodes`);
  const body = encode(value);
  const text = `${path}\0${Buffer.from(body).toString("base64")}`;
  const res = await fetcher(new URL(path, url), {
    method: "POST",
    headers: { "x-skelpy-node": cluster.self, "x-skelpy-signature": signMessage(cluster.key, cluster.self, text), "content-type": "application/octet-stream" },
    body,
  });
  if (!res.ok) throw new Error(`node ${node} answered ${res.status}`);
  return res;
}

// What another node sends: a message it hands this one, answered with what this node did with it, done,
// duplicate, held, or retry; a copy of its state, answered with the number of its commit this node's copy holds; or
// a call of a domain this node holds, run as the person who made it and answered with its outcome and the number of
// the commit it made.
export async function clusterRoute(world: World, cluster: Cluster, req: Request, told: () => void): Promise<Response> {
  const path = new URL(req.url).pathname;
  const got = await fromNode(cluster, req);
  if (got instanceof Response) return got;
  const { from, value } = got;
  try {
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
    if (path === CLUSTER_ROUTES.call) {
      const effect = field(value, "effect");
      const caller = field(value, "caller");
      const args = field(value, "args");
      const callId = field(value, "callId");
      const tenant = field(value, "tenant");
      if (effect?.t !== "text" || !caller || args?.t !== "list") return new Response("", { status: 400 });
      let { outcome, seq } = world.callFrom(effect.s, caller, args.xs, callId?.t === "text" && callId.s ? callId.s : undefined, tenant && tenant.t !== "none" ? tenant : null);
      if (outcome.ok === false && outcome.until) {
        outcome = await outcome.until;
        seq = world.seq;
      }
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

// The loop that hands this node's messages to the nodes of their effects' domains, each first of its intention, one
// at a time, and its copy to every other node after each commit. A node that does not answer is tried again, longer
// each time, up to 10 s.
export function startSender(world: World, cluster: Cluster, fetcher: typeof fetch = fetch): { stop(): void; kick(): void } {
  const flying = new Set<string>();
  const waitUntil = new Map<string, number>();
  const backoff = new Map<string, number>();
  // What each other node's copy of this one holds, as it last said.
  const theirs = new Map<string, bigint>();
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
        theirs.set(node.name, BigInt(await res.text()));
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

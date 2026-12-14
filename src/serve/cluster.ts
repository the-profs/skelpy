// A server that is one node of a cluster (docs/design/domains.md): the list of nodes from the operator, the route
// where it takes a message another node hands it, and the loop that hands its own messages to the nodes of their
// effects' domains, signed with the key of the cluster.

import type { Program } from "../check/program.ts";
import { placeOf } from "../check/place.ts";
import { groupDomain, nodeOf, parseNodes, Placed, signedBy, signMessage, type Node } from "../runtime/cluster.ts";
import { crossingOfValue, crossingValue } from "../runtime/journal/checkpoint.ts";
import type { World } from "../runtime/world.ts";
import { decode, encode } from "../value/codec.ts";
import { field, rec, vtext, type Value } from "../value/value.ts";
import type { Crossing } from "../log/log.ts";

export const CLUSTER_ROUTE = "/cluster/accept";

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

// A message another node hands this one: signed with the key of the cluster by the node it names, or refused, with
// nothing said of why. The answer is what this node did with it: done, duplicate, held, or retry.
export async function acceptRoute(world: World, cluster: Cluster, req: Request): Promise<Response> {
  if (req.method !== "POST") return new Response("", { status: 405 });
  const from = req.headers.get("x-skelpy-node") ?? "";
  const signature = req.headers.get("x-skelpy-signature") ?? "";
  const body = new Uint8Array(await req.arrayBuffer());
  const text = Buffer.from(body).toString("base64");
  if (!cluster.nodes.some((node) => node.name === from && node.name !== cluster.self) || !signedBy(cluster.key, from, text, signature)) return new Response("", { status: 403 });
  let job: Crossing;
  let group: string;
  try {
    const value = decode(body);
    job = crossingOfValue(field(value, "job")!);
    const named = field(value, "group");
    group = named?.t === "text" ? named.s : "";
  } catch {
    return new Response("", { status: 400 });
  }
  if (!group) return new Response("", { status: 400 });
  return new Response(world.accept(job, group));
}

// The loop that hands this node's messages to the nodes of their effects' domains: each first of its intention, one
// at a time, the answer settled here. A node that does not answer is tried again, longer each time, up to 10 s.
export function startSender(world: World, cluster: Cluster, fetcher: typeof fetch = fetch): { stop(): void; kick(): void } {
  const urls = new Map(cluster.nodes.map((node) => [node.name, node.url]));
  const flying = new Set<string>();
  const waitUntil = new Map<string, number>();
  const backoff = new Map<string, number>();
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const send = async (job: Crossing, node: string) => {
    const id = `${job.intent}:${job.ord}:${job.key}`;
    if (flying.has(id) || (waitUntil.get(node) ?? 0) > Date.now()) return;
    flying.add(id);
    try {
      const body = encode(rec({ group: vtext(world.handGroup(job)), job: crossingValue(job) }));
      const text = Buffer.from(body).toString("base64");
      const res = await fetcher(new URL(CLUSTER_ROUTE, urls.get(node)!), {
        method: "POST",
        headers: { "x-skelpy-node": cluster.self, "x-skelpy-signature": signMessage(cluster.key, cluster.self, text), "content-type": "application/octet-stream" },
        body,
      });
      if (!res.ok) throw new Error(`node ${node} answered ${res.status}`);
      const result = await res.text();
      backoff.delete(node);
      world.settleHanded(job, result);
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
    for (const { job, node } of world.remoteHeads()) void send(job, node);
    timer = setTimeout(pass, 200);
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

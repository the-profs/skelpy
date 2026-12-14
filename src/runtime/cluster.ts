// A program on many nodes (docs/design/domains.md): which node holds a domain, and the messages a node hands to
// another, the node of their effect's domain.
//
// A domain is hashed to a node by rendezvous hashing: each node scores the domain by a hash of its own name and the
// domain's, and the highest score holds it. Every node computes the same answer from the program and the list of
// nodes, without asking any other; a node added takes only the domains it now wins.

import { createHash, createHmac, timingSafeEqual } from "node:crypto";
import type { Program } from "../check/program.ts";
import { placeOf, type Route } from "../check/place.ts";
import type { Crossing } from "../log/log.ts";
import { idKey, type Value } from "../value/value.ts";

export type Node = { name: string; url: string };

// `a=https://one.example:8080,b=https://two.example:8080`, as `SKELPY_NODES` gives it: names of letters, digits, and
// `-`, each once, in any order, since the hash does not read the order.
export function parseNodes(text: string): Node[] {
  const nodes: Node[] = [];
  for (const part of text.split(",").map((one) => one.trim()).filter(Boolean)) {
    const at = part.indexOf("=");
    const name = at < 0 ? part : part.slice(0, at);
    const url = at < 0 ? "" : part.slice(at + 1);
    if (!/^[A-Za-z0-9-]+$/.test(name)) throw new Error(`${name} is not the name of a node: letters, digits, and - only`);
    if (nodes.some((node) => node.name === name)) throw new Error(`node ${name} is listed twice`);
    nodes.push({ name, url });
  }
  if (!nodes.length) throw new Error("the list of nodes is empty");
  return nodes;
}

function score(node: string, domain: string): bigint {
  return createHash("sha256").update(node).update("\0").update(domain).digest().readBigUInt64BE(0);
}

// The node that holds a domain.
export function nodeOf(nodes: readonly string[], domain: string): string {
  let best = nodes[0]!;
  let top = -1n;
  for (const node of nodes) {
    const value = score(node, domain);
    if (value > top || (value === top && node < best)) {
      best = node;
      top = value;
    }
  }
  return best;
}

// The domain of a row, by its Id: the rows of every collection spread by row with one Id are one place.
export function rowDomain(id: Value): string {
  return `row:${idKey(id)}`;
}

export function groupDomain(name: string): string {
  return `group:${name}`;
}

// The domain a call of an effect touches, from its arguments: null when it touches only rows it makes, and runs
// where it is called.
export function domainOf(route: Route | undefined, args: Value[], caller: Value, tenant?: Value | null): string | null {
  if (!route) return null;
  switch (route.k) {
    case "group":
      return groupDomain(route.name);
    case "row": {
      const id = args[route.param];
      return id ? rowDomain(id) : null;
    }
    case "caller":
      return rowDomain(caller);
    // An organisation is on the node its Id falls on, where the call that made it ran.
    case "org":
      return tenant ? rowDomain(tenant) : null;
    case "here":
      return null;
  }
}

// What a node of a cluster knows: its name, the names of all, and the program's plan.
export class Placed {
  readonly names: string[];
  constructor(
    readonly prog: Program,
    readonly self: string,
    nodes: readonly string[],
  ) {
    if (!nodes.includes(self)) throw new Error(`node ${self} is not in the list of nodes`);
    this.names = [...nodes];
    const problems = placeOf(prog).problems;
    if (problems.length) throw new Error(`the program cannot be placed on many nodes: ${problems.join("; ")}`);
  }

  // The node a call of an effect runs on: its domain's, or this one when it touches only rows it makes.
  nodeOfCall(effect: string, args: Value[], caller: Value, tenant: Value | null): string {
    const domain = domainOf(placeOf(this.prog).routes.get(effect), args, caller, tenant);
    return domain === null ? this.self : nodeOf(this.names, domain);
  }

  // The node of a message: its effect's, which the clock calls; a forget's, the node it is for; a write to a
  // database, this one.
  nodeOfJob(job: Crossing, clock: Value): string {
    if (job.kind === "forget") return job.node ?? this.self;
    if (job.kind === "exec") return this.self;
    return this.nodeOfCall(job.name, job.args, clock, job.tenant ?? null);
  }

  // Whether a new Id falls on this node, so a row made with it is made where it will stay.
  holds(id: Value): boolean {
    return nodeOf(this.names, rowDomain(id)) === this.self;
  }
}

// A message between nodes is signed with the key of the cluster, over the sending node's name and the body; a node
// takes one only when the signature is the key's.
export function signMessage(key: string, from: string, body: string): string {
  return createHmac("sha256", key).update(from).update("\0").update(body).digest("hex");
}

export function signedBy(key: string, from: string, body: string, signature: string): boolean {
  const want = Buffer.from(signMessage(key, from, body), "hex");
  const got = Buffer.from(signature, "hex");
  return got.length === want.length && timingSafeEqual(got, want);
}

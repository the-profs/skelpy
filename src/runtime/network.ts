// A network between the nodes of a cluster in one process, for tests (docs/design/domains.md): each node is a world
// with its own log, and a message whose effect runs on another node crosses this network, which, by a seed, delays
// it, delivers another first, loses it on the way there or its answer on the way back, delivers it twice, or stops
// a node and starts it again from its log. A sender keeps a message until the other node has said it took it, so
// nothing is lost: what the network loses is sent again.

import type { Program } from "../check/program.ts";
import type { Crossing } from "../log/log.ts";
import { field, type Value } from "../value/value.ts";
import { encode } from "../value/codec.ts";
import type { Outcome } from "./call/outcome.ts";
import { placeOf } from "../check/place.ts";
import { nodeOf, Placed, rowDomain } from "./cluster.ts";
import { World } from "./world.ts";

export type Fault = "deliver" | "twice" | "lose" | "lose answer" | "restart" | "copy" | "lose copy" | "local" | "silent";

export class SimNetwork {
  readonly nodes = new Map<string, World>();
  readonly trace: string[] = [];
  private readonly names: string[];
  // The people of the nodes, each the same person at every node, as a person is whose account every node finds.
  readonly people = new Map<string, Value>();
  // The nodes that do not answer now: what is sent to them, or from them, is lost until they answer again.
  readonly silent = new Set<string>();
  // The node the last call routed over this network ran on.
  ranOn: string | null = null;
  // What each node last said of its windows to each other node, by `from>to`.
  private presenceSent = new Map<string, string>();

  constructor(
    readonly prog: Program,
    names: readonly string[],
    private readonly roll: () => number = Math.random,
    private readonly ids?: (node: string) => (n: number) => Value,
  ) {
    this.names = [...names];
    for (const name of names) this.nodes.set(name, this.start(name));
  }

  // A node's world: its own messages wait to be delivered by a step, as another node's do, and a call of a test made
  // there reaches the node of its domain over this network, which a window waits for when it does not answer. A
  // network of a seed names each node's world by the node, so the seed replays the same in every build.
  private start(name: string): World {
    const seeded = this.ids ? { ids: this.ids(name), origin: `node ${name}` } : {};
    return this.hook(name, new World(this.prog, undefined, { node: new Placed(this.prog, name, this.names), ...seeded }));
  }

  private hook(name: string, world: World): World {
    world.autoDeliver = false;
    // The nodes reach the same databases, as servers of one program do.
    const first = this.nodes.get(this.names[0]!);
    if (first && first !== world) world.shareOutside(first);
    world.people = this.people;
    world.router = (node, call) => {
      const outcome = this.node(node).takeRouted(call);
      this.ranOn = node;
      this.trace.push(`call ${call.effect} from ${name} on ${node}: ${outcome.ok ? "ok" : (outcome.failure ?? outcome.reject)}`);
      return outcome;
    };
    world.startRouter = (shared, value) => this.placeStart(shared, value);
    return world;
  }

  // A test's start, `stock = 5`: a collection whose rows are placed by row or by organisation is put row by row on
  // the node each row is on, and a value of a group on every node, which reads it from the node that holds it.
  private placeStart(name: string, value: Value) {
    const place = placeOf(this.prog).names.get(name);
    const tenant = this.prog.tenant;
    const owner = (row: Value): Value | undefined => {
      if (place?.k === "org" && tenant && !tenant.organisations.has(name)) return field(row, tenant.field);
      return field(row, "id");
    };
    for (const [node, world] of this.nodes) {
      if ((place?.k !== "row" && place?.k !== "org") || value.t !== "list") {
        world.startAt(name, value);
        continue;
      }
      const xs = value.xs.filter((row) => {
        // A row is on the node its Id, or its organisation's, falls on; one without is on the first.
        const id = owner(row);
        return id ? nodeOf(this.names, rowDomain(id)) === node : node === this.names[0];
      });
      world.startAt(name, { t: "list", xs });
    }
  }

  node(name: string): World {
    return this.nodes.get(name)!;
  }

  // A node stopped and started again from its log, as after a crash between two commits.
  restart(name: string) {
    this.nodes.set(name, this.hook(name, this.node(name).restarted()));
    // A node started again knows nothing of the other nodes' windows, and is told again.
    for (const key of [...this.presenceSent.keys()]) if (key.endsWith(`>${name}`)) this.presenceSent.delete(key);
    this.trace.push(`restart ${name}`);
  }

  // A call made at a node, as a window or the operator there makes it: run on the node of its domain, which the
  // network carries it to and back.
  call(node: string, effect: string, as: string, args: Value[] = []): Outcome {
    const here = this.node(node);
    const to = here.routeOf(effect, as, args);
    return to ? here.router!(to, here.routed(effect, as, here.session(as), args, here.tenantOfSession(as))) : here.call(effect, as, args);
  }

  // The messages first of their intention whose effect runs on the node that sent them.
  private local(): { node: string; job: Crossing }[] {
    const out: { node: string; job: Crossing }[] = [];
    for (const [node, world] of this.nodes) for (const job of world.localHeads()) out.push({ node, job });
    return out;
  }

  // The copies a node has not had of another node's commits, each pair once.
  // The copies, of state or of windows, a node has not had of another node, each pair once.
  stale(): { from: string; to: string }[] {
    const out: { from: string; to: string }[] = [];
    for (const [from, world] of this.nodes) {
      const windows = this.windowsOf(from);
      for (const to of this.nodes.keys()) {
        if (to !== from && (this.node(to).copySeq(from) < world.seq || this.presenceSent.get(`${from}>${to}`) !== windows)) out.push({ from, to });
      }
    }
    return out;
  }

  private windowsOf(node: string): string {
    return Buffer.from(encode(this.node(node).presenceSummary())).toString("base64");
  }

  private copy(from: string, to: string): string {
    const windows = this.windowsOf(from);
    if (this.presenceSent.get(`${from}>${to}`) !== windows) {
      this.node(to).applyPresence(from, this.node(from).presenceSummary());
      this.presenceSent.set(`${from}>${to}`, windows);
    }
    const copy = this.node(from).copyFor(this.node(to).copySeq(from));
    return copy ? `${this.node(to).applyCopy(from, copy)}` : "up to date";
  }

  // The messages waiting to cross, each with the node it is for.
  pending(): { from: string; to: string; job: Crossing }[] {
    const out: { from: string; to: string; job: Crossing }[] = [];
    for (const [from, world] of this.nodes) for (const { job, node } of world.remoteHeads()) out.push({ from, to: node, job });
    return out;
  }

  // One step of the network: a message waiting, chosen by the seed, meets one fault, or none. False when none waits.
  step(faults: Fault[] = ["deliver", "twice", "lose", "lose answer", "restart", "copy", "lose copy", "local", "silent"]): boolean {
    // A node that stops answering, or one that answers again.
    if (faults.includes("silent") && this.roll() < 0.05) {
      const node = this.names[Math.floor(this.roll() * this.names.length)]!;
      if (this.silent.has(node)) this.silent.delete(node);
      else this.silent.add(node);
      this.trace.push(`${node} ${this.silent.has(node) ? "stops answering" : "answers again"}`);
      return true;
    }
    const local = faults.includes("local") ? this.local() : [];
    const deliverLocal = () => {
      const { node, job } = local[Math.floor(this.roll() * local.length)]!;
      this.trace.push(`deliver ${job.name} (${job.key}) at ${node}: ${this.node(node).step(job)}`);
      return true;
    };
    if (local.length && this.roll() < 0.4) return deliverLocal();
    const reachable = (from: string, to: string) => !this.silent.has(from) && !this.silent.has(to);
    const waiting = this.pending().filter(({ from, to }) => reachable(from, to));
    const stale = this.stale().filter(({ from, to }) => reachable(from, to));
    if (!waiting.length && !stale.length) {
      if (local.length) return deliverLocal();
      if (this.silent.size && (this.pending().length || this.stale().length)) {
        // What waits is for a node that does not answer: it answers again, as a node that came back.
        const node = [...this.silent][0]!;
        this.silent.delete(node);
        this.trace.push(`${node} answers again`);
        return true;
      }
      return false;
    }
    const copying = faults.filter((one) => one === "copy" || one === "lose copy");
    if (stale.length && copying.length && (!waiting.length || this.roll() < 0.5)) {
      const { from, to } = stale[Math.floor(this.roll() * stale.length)]!;
      const fault = copying[Math.floor(this.roll() * copying.length)]!;
      this.trace.push(fault === "copy" ? `copy ${from} to ${to}: ${this.copy(from, to)}` : `lose the copy of ${from} to ${to}`);
      return true;
    }
    if (!waiting.length) return local.length ? deliverLocal() : false;
    faults = faults.filter((one) => one === "deliver" || one === "twice" || one === "lose" || one === "lose answer" || one === "restart");
    if (!faults.length) return local.length ? deliverLocal() : false;
    const { from, to, job } = waiting[Math.floor(this.roll() * waiting.length)]!;
    const fault = faults[Math.floor(this.roll() * faults.length)]!;
    const sender = this.node(from);
    const receiver = this.node(to);
    const what = `${job.name} (${job.key}) from ${from} to ${to}`;
    switch (fault) {
      case "lose":
        this.trace.push(`lose ${what}`);
        break;
      case "lose answer":
        this.trace.push(`lose the answer to ${what}: ${receiver.accept(job, sender.handGroup(job))}`);
        break;
      case "twice": {
        const first = receiver.accept(job, sender.handGroup(job));
        this.trace.push(`deliver ${what} twice: ${first}, ${sender.handJob(job, receiver)}`);
        break;
      }
      case "restart":
        this.restart(Math.floor(this.roll() * 2) === 0 ? from : to);
        break;
      case "deliver":
        this.trace.push(`deliver ${what}: ${sender.handJob(job, receiver)}`);
        break;
    }
    return true;
  }

  // Every message delivered, with no fault, until none waits; at most so many steps, for a program whose messages
  // never end.
  settle(limit = 10_000): number {
    this.silent.clear();
    let steps = 0;
    while (steps < limit && this.step(["deliver", "copy", "local"])) steps++;
    if (steps >= limit) throw new Error(`the messages did not end after ${limit} steps`);
    return steps;
  }
}

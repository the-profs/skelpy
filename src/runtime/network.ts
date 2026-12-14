// A network between the nodes of a cluster in one process, for tests (docs/design/domains.md): each node is a world
// with its own log, and a message whose effect runs on another node crosses this network, which, by a seed, delays
// it, delivers another first, loses it on the way there or its answer on the way back, delivers it twice, or stops
// a node and starts it again from its log. A sender keeps a message until the other node has said it took it, so
// nothing is lost: what the network loses is sent again.

import type { Program } from "../check/program.ts";
import type { Crossing } from "../log/log.ts";
import type { Value } from "../value/value.ts";
import type { Outcome } from "./call/outcome.ts";
import { Placed } from "./cluster.ts";
import { World } from "./world.ts";

export type Fault = "deliver" | "twice" | "lose" | "lose answer" | "restart" | "copy" | "lose copy";

export class SimNetwork {
  readonly nodes = new Map<string, World>();
  readonly trace: string[] = [];
  private readonly names: string[];

  constructor(
    readonly prog: Program,
    names: readonly string[],
    private readonly roll: () => number = Math.random,
    private readonly ids?: (node: string) => (n: number) => Value,
  ) {
    this.names = [...names];
    for (const name of names) this.nodes.set(name, this.start(name));
  }

  private start(name: string): World {
    return new World(this.prog, undefined, { node: new Placed(this.prog, name, this.names), ...(this.ids ? { ids: this.ids(name) } : {}) });
  }

  node(name: string): World {
    return this.nodes.get(name)!;
  }

  // A node stopped and started again from its log, as after a crash between two commits.
  restart(name: string) {
    const old = this.node(name);
    const world = this.start(name);
    world.loadLog(old.exportLog());
    this.nodes.set(name, world);
    this.trace.push(`restart ${name}`);
  }

  // A call made at a node, as a window or the operator there makes it: run on the node of its domain, which the
  // network carries it to and back.
  call(node: string, effect: string, as: string, args: Value[] = []): Outcome {
    const here = this.node(node);
    const to = here.routeOf(effect, as, args);
    if (!to) return here.call(effect, as, args);
    const { outcome } = this.node(to).callFrom(effect, here.session(as), args, undefined, null);
    this.trace.push(`call ${effect} from ${node} on ${to}: ${outcome.ok ? "ok" : (outcome.failure ?? outcome.reject)}`);
    return outcome;
  }

  // The copies a node has not had of another node's commits, each pair once.
  stale(): { from: string; to: string }[] {
    const out: { from: string; to: string }[] = [];
    for (const [from, world] of this.nodes) for (const to of this.nodes.keys()) if (to !== from && this.node(to).copySeq(from) < world.seq) out.push({ from, to });
    return out;
  }

  private copy(from: string, to: string): string {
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
  step(faults: Fault[] = ["deliver", "twice", "lose", "lose answer", "restart", "copy", "lose copy"]): boolean {
    const waiting = this.pending();
    const stale = this.stale();
    if (!waiting.length && !stale.length) return false;
    const copying = faults.filter((one) => one === "copy" || one === "lose copy");
    if (stale.length && copying.length && (!waiting.length || this.roll() < 0.5)) {
      const { from, to } = stale[Math.floor(this.roll() * stale.length)]!;
      const fault = copying[Math.floor(this.roll() * copying.length)]!;
      this.trace.push(fault === "copy" ? `copy ${from} to ${to}: ${this.copy(from, to)}` : `lose the copy of ${from} to ${to}`);
      return true;
    }
    if (!waiting.length) return false;
    faults = faults.filter((one) => one !== "copy" && one !== "lose copy");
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
    let steps = 0;
    while (steps < limit && this.step(["deliver", "copy"])) steps++;
    return steps;
  }
}

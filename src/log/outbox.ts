// The messages that wait to be delivered, found without reading the others: by their key, by their intention and
// its first message, by who sent them, and by the earliest time one is due. Each delivery takes one message out and
// may put others in, so a queue of n messages drains in a time that grows as n, and not as n times n, as a list
// walked for each message did. It remembers what came in and went out since it was last asked, so the marks of a
// person's values in the messages are changed for those alone.
import type { Crossing } from "./log.ts";

export class Outbox implements Iterable<Crossing> {
  private jobs = new Set<Crossing>();
  private keys = new Map<string, Set<Crossing>>();
  private intents = new Map<bigint, Set<Crossing>>();
  private callers = new Map<string, Set<Crossing>>();
  // The first message of each intention, and those firsts by what delivers them, a database's writes or the others,
  // each in the order of their intentions: a pass reads the writes a database can take now, and not every write.
  private firsts = new Map<bigint, Crossing>();
  private groups = new Map<string, Crossing[]>();
  // A heap of the times messages are due, with the message each was put in with; one taken out since, or put in
  // again at another time, is passed over when it comes to the top.
  private due: [bigint, Crossing][] = [];
  private added = new Set<Crossing>();
  private removed = new Set<Crossing>();

  static from(jobs: Iterable<Crossing>): Outbox {
    const box = new Outbox();
    for (const job of jobs) box.add(job);
    box.added.clear();
    return box;
  }

  get size(): number {
    return this.jobs.size;
  }

  [Symbol.iterator](): Iterator<Crossing> {
    return this.jobs.values();
  }

  toArray(): Crossing[] {
    return [...this.jobs];
  }

  has(job: Crossing): boolean {
    return this.jobs.has(job);
  }

  add(job: Crossing) {
    if (this.jobs.has(job)) return;
    this.jobs.add(job);
    put(this.keys, job.key, job);
    put(this.intents, job.intent, job);
    put(this.callers, job.callerKey, job);
    this.push([job.at, job]);
    this.settleHead(job.intent);
    if (this.removed.has(job)) this.removed.delete(job);
    else this.added.add(job);
  }

  delete(job: Crossing): boolean {
    if (!this.jobs.delete(job)) return false;
    take(this.keys, job.key, job);
    take(this.intents, job.intent, job);
    take(this.callers, job.callerKey, job);
    this.settleHead(job.intent);
    if (this.added.has(job)) this.added.delete(job);
    else this.removed.add(job);
    return true;
  }

  withKey(key: string): Crossing[] {
    return [...(this.keys.get(key) ?? [])];
  }

  ofCaller(key: string): Crossing[] {
    return [...(this.callers.get(key) ?? [])];
  }

  // The first message of an intention, which the ones after it wait for.
  head(intent: bigint): Crossing | undefined {
    return this.firsts.get(intent);
  }

  // The first message of each intention.
  heads(): Crossing[] {
    return [...this.firsts.values()];
  }

  // The firsts of the intentions a group delivers, in the order of the intentions: `""` for the messages to effects
  // and the forgets, and a database's name for its writes. The list is the box's own, to be read and not changed.
  headsOf(group: string): readonly Crossing[] {
    return this.groups.get(group) ?? [];
  }

  // The groups that have a first message: the messages to effects, and each database written to.
  headGroups(): string[] {
    return [...this.groups.keys()];
  }

  // The first message of an intention found again after one of its messages came or went.
  private settleHead(intent: bigint) {
    let first: Crossing | undefined;
    for (const job of this.intents.get(intent) ?? []) if (!first || job.ord < first.ord) first = job;
    const was = this.firsts.get(intent);
    if (was === first) return;
    if (was) {
      const list = this.groups.get(groupOf(was))!;
      list.splice(placeOf(list, intent), 1);
      if (!list.length) this.groups.delete(groupOf(was));
    }
    if (!first) {
      this.firsts.delete(intent);
      return;
    }
    this.firsts.set(intent, first);
    const group = groupOf(first);
    const list = this.groups.get(group) ?? this.groups.set(group, []).get(group)!;
    list.splice(placeOf(list, intent), 0, first);
  }

  // When the earliest message is due, or null for none.
  earliest(): bigint | null {
    while (this.due.length) {
      const [at, job] = this.due[0]!;
      if (this.jobs.has(job) && job.at === at) return at;
      this.pop();
    }
    return null;
  }

  // What came in and went out since the last time this was asked.
  takeChanges(): { added: Crossing[]; removed: Crossing[] } {
    const changes = { added: [...this.added], removed: [...this.removed] };
    this.added.clear();
    this.removed.clear();
    return changes;
  }

  private push(entry: [bigint, Crossing]) {
    // The entries of messages taken out are passed over at the top; when they come to outnumber the messages, the
    // heap is made again of the messages there are.
    if (this.due.length > 2 * this.jobs.size + 64) {
      const live = [...this.jobs];
      this.due = [];
      for (const job of live) if (job !== entry[1]) this.push([job.at, job]);
    }
    const heap = this.due;
    heap.push(entry);
    let i = heap.length - 1;
    while (i > 0) {
      const parent = (i - 1) >> 1;
      if (heap[parent]![0] <= heap[i]![0]) break;
      [heap[parent], heap[i]] = [heap[i]!, heap[parent]!];
      i = parent;
    }
  }

  private pop() {
    const heap = this.due;
    const last = heap.pop()!;
    if (!heap.length) return;
    heap[0] = last;
    let i = 0;
    for (;;) {
      const left = 2 * i + 1;
      const right = left + 1;
      let least = i;
      if (left < heap.length && heap[left]![0] < heap[least]![0]) least = left;
      if (right < heap.length && heap[right]![0] < heap[least]![0]) least = right;
      if (least === i) return;
      [heap[least], heap[i]] = [heap[i]!, heap[least]!];
      i = least;
    }
  }
}

// What delivers a message: its database, for a write, or `""`.
function groupOf(job: Crossing): string {
  return job.exec ? job.exec.db : "";
}

// Where an intention is, or goes, in a list of firsts in the order of their intentions: new intentions come last, so
// this is mostly the end.
function placeOf(list: readonly Crossing[], intent: bigint): number {
  let low = 0;
  let high = list.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (list[mid]!.intent < intent) low = mid + 1;
    else high = mid;
  }
  return low;
}

function put<K>(map: Map<K, Set<Crossing>>, key: K, job: Crossing) {
  const set = map.get(key);
  if (set) set.add(job);
  else map.set(key, new Set([job]));
}

function take<K>(map: Map<K, Set<Crossing>>, key: K, job: Crossing) {
  const set = map.get(key);
  if (!set) return;
  set.delete(job);
  if (!set.size) map.delete(key);
}

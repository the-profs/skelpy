import { CROSS, type Crossing, type Event } from "../../log/log.ts";

// The first message of the earliest intention that is due. The head of each intention is found in one pass, so a
// pass over an outbox of n messages is n steps and not n².
export function headCrossing(outbox: Crossing[], time: bigint, allow?: (job: Crossing) => boolean): Crossing | undefined {
  const heads = new Map<bigint, number>();
  for (const item of outbox) {
    const seen = heads.get(item.intent);
    if (seen === undefined || item.ord < seen) heads.set(item.intent, item.ord);
  }
  let best: Crossing | undefined;
  for (const job of outbox) {
    if (job.at > time) continue;
    if (job.ord !== heads.get(job.intent)) continue;
    if (allow && !allow(job)) continue;
    if (!best || job.intent < best.intent || (job.intent === best.intent && job.ord < best.ord)) best = job;
  }
  return best;
}

// The first message of each intention that is due, earliest intention first, found in one pass over the outbox.
export function readyHeads(outbox: Crossing[], time: bigint, allow?: (job: Crossing) => boolean): Crossing[] {
  const heads = new Map<bigint, Crossing>();
  for (const item of outbox) {
    const seen = heads.get(item.intent);
    if (!seen || item.ord < seen.ord) heads.set(item.intent, item);
  }
  const ready: Crossing[] = [];
  for (const job of heads.values()) if (job.at <= time && (!allow || allow(job))) ready.push(job);
  return ready.sort((a, b) => (a.intent < b.intent ? -1 : a.intent > b.intent ? 1 : a.ord - b.ord));
}

// Order is kept within an intent, not across the program. A message that cannot be delivered now holds back the
// later ones of its own intent and no other: the pass goes on with the other intents. The heads are found once for
// each round, and a round that delivered something is followed by another, for the messages that came next in their
// intention or were scheduled by what was delivered. A pass is so a few walks of the outbox, whatever its length.
export function deliverReady(
  busy: boolean,
  mark: (busy: boolean) => void,
  heads: (skip: Set<bigint>) => Crossing[],
  receive: (job: Crossing) => string,
): number {
  if (busy) return 0;
  mark(true);
  let count = 0;
  const skip = new Set<bigint>();
  try {
    for (;;) {
      let delivered = false;
      for (const job of heads(skip)) {
        if (skip.has(job.intent)) continue;
        if (receive(job) === "done") {
          count++;
          delivered = true;
        } else skip.add(job.intent);
      }
      if (!delivered) break;
    }
  } finally {
    mark(false);
  }
  return count;
}

export function crossingOrders(log: Event[]): Map<string, number> {
  const next = new Map<string, number>();
  for (const event of log) {
    if (!event.gateKey.startsWith(CROSS)) continue;
    const parts = event.gateKey.slice(CROSS.length).split("\0");
    if (parts.length < 3) continue;
    const intent = parts[1]!;
    const ord = Number(parts[2]);
    const seen = next.get(intent) ?? 0;
    if (ord + 1 > seen) next.set(intent, ord + 1);
  }
  return next;
}

import { CROSS, type Crossing, type Event } from "../../log/log.ts";

export function headCrossing(outbox: Crossing[], time: bigint, allow?: (job: Crossing) => boolean): Crossing | undefined {
  let best: Crossing | undefined;
  for (const job of outbox) {
    if (job.at > time) continue;
    if (allow && !allow(job)) continue;
    const head = outbox.reduce((min, item) => (item.intent === job.intent ? Math.min(min, item.ord) : min), job.ord);
    if (job.ord !== head) continue;
    if (!best || job.intent < best.intent || (job.intent === best.intent && job.ord < best.ord)) best = job;
  }
  return best;
}

// Order is kept within an intent, not across the program. A message that cannot be delivered now holds back the
// later ones of its own intent and no other: the pass goes on with the other intents.
export function deliverReady(
  busy: boolean,
  mark: (busy: boolean) => void,
  next: (skip: Set<bigint>) => Crossing | undefined,
  receive: (job: Crossing) => string,
): number {
  if (busy) return 0;
  mark(true);
  let count = 0;
  const skip = new Set<bigint>();
  try {
    for (;;) {
      const job = next(skip);
      if (!job) break;
      if (receive(job) === "done") count++;
      else skip.add(job.intent);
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

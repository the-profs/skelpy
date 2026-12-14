// A checkpoint: what the server derives from the history, at one event (docs/design/storage.md, "Checkpoints: the
// plan"). Opening a log reads the last one and the events after it. It is one value in the codec, kept as a frame
// with its sum, so a damaged checkpoint is found as a damaged frame is, and then the history is read whole.
import type { Crossing, Delivery, PendingJob } from "../../log/log.ts";
import { field, rec, vint, vtext, NONE, type Value } from "../../value/value.ts";

export type CheckpointData = {
  seq: bigint;
  time: bigint;
  nextId: number;
  // How many events come before it, and the version of each record its values are at.
  events: number;
  schema: Record<string, number>;
  shared: Map<string, Value>;
  accounts: Map<string, Value>;
  gateIds: Map<string, Value>;
  // The keys a checkpoint of a log of format 3 kept, which are brought to the keys of the log and not written again.
  legacyKeys?: Map<string, string>;
  forgetDone: string[];
  pending: PendingJob[];
  outbox: Crossing[];
  crossHash: Map<string, string>;
  gateKeys: string[];
  nextOrd: Map<string, number>;
  released: Map<string, string[][]>;
  deliveries: Delivery[];
  // The marks of personal values in the events before it, by subject: `log:<seq>` and the rows under it.
  marks: Map<string, string[]>;
  // The calls answered by the events before it, by the key of their memo, and the last run of each daily job.
  answered: Map<string, bigint>;
  everyLast: Map<string, bigint>;
};

const texts = (xs: string[]): Value => ({ t: "list", xs: xs.map(vtext) });
const textsOf = (v: Value | undefined): string[] => (v?.t === "list" ? v.xs.flatMap((x) => (x.t === "text" ? [x.s] : [])) : []);
const valuesOf = (v: Value | undefined): Value[] => (v?.t === "list" ? v.xs : []);
const intOf = (v: Value | undefined): bigint => (v?.t === "int" ? v.n : 0n);
const textOf = (v: Value | undefined): string => (v?.t === "text" ? v.s : "");

// A map as a list of pairs, so that any key, a token or a hash, is kept as it is.
function pairs<T>(map: Map<string, T>, value: (item: T) => Value): Value {
  return { t: "list", xs: [...map].map(([key, item]) => ({ t: "list", xs: [vtext(key), value(item)] })) };
}

function unpair<T>(v: Value | undefined, value: (item: Value) => T): Map<string, T> {
  const out = new Map<string, T>();
  for (const pair of valuesOf(v)) {
    const [key, item] = valuesOf(pair);
    if (key?.t === "text" && item) out.set(key.s, value(item));
  }
  return out;
}

function job(j: PendingJob): Value {
  return rec({ name: vtext(j.name), args: { t: "list", xs: j.args }, at: vint(j.at), owner: j.owner === undefined ? NONE : vtext(j.owner), ...(j.tenant ? { tenant: j.tenant } : {}) });
}

function jobOf(v: Value): PendingJob {
  const owner = field(v, "owner");
  const tenant = field(v, "tenant");
  return { name: textOf(field(v, "name")), args: valuesOf(field(v, "args")), at: intOf(field(v, "at")), ...(owner?.t === "text" ? { owner: owner.s } : {}), ...(tenant ? { tenant } : {}) };
}

// A message as a value: in a checkpoint, and from one node of a cluster to another.
export function crossingValue(c: Crossing): Value {
  return rec({
    intent: vint(c.intent),
    ord: vint(BigInt(c.ord)),
    source: vtext(c.source),
    callerKey: vtext(c.callerKey),
    from: vtext(c.from),
    name: vtext(c.name),
    args: { t: "list", xs: c.args },
    key: vtext(c.key),
    elseName: vtext(c.elseName),
    elseArgs: { t: "list", xs: c.elseArgs },
    at: vint(c.at),
    hash: vtext(c.hash),
    kind: vtext(c.kind),
    thenName: vtext(c.thenName),
    thenArgs: { t: "list", xs: c.thenArgs },
    ...(c.exec ? { db: vtext(c.exec.db), sql: vtext(c.exec.sql) } : {}),
    ...(c.tenant ? { tenant: c.tenant } : {}),
    ...(c.node ? { node: vtext(c.node) } : {}),
  });
}

export function crossingOfValue(v: Value): Crossing {
  const kind = textOf(field(v, "kind"));
  return {
    intent: intOf(field(v, "intent")),
    ord: Number(intOf(field(v, "ord"))),
    source: textOf(field(v, "source")),
    callerKey: textOf(field(v, "callerKey")),
    from: textOf(field(v, "from")),
    name: textOf(field(v, "name")),
    args: valuesOf(field(v, "args")),
    key: textOf(field(v, "key")),
    elseName: textOf(field(v, "elseName")),
    elseArgs: valuesOf(field(v, "elseArgs")),
    at: intOf(field(v, "at")),
    hash: textOf(field(v, "hash")),
    kind: kind === "forget" || kind === "exec" || kind === "then" ? kind : "",
    thenName: textOf(field(v, "thenName")),
    thenArgs: valuesOf(field(v, "thenArgs")),
    ...(kind === "exec" ? { exec: { db: textOf(field(v, "db")), sql: textOf(field(v, "sql")) } } : {}),
    ...(field(v, "tenant") ? { tenant: field(v, "tenant")! } : {}),
    ...(field(v, "node")?.t === "text" ? { node: textOf(field(v, "node")) } : {}),
  };
}

export function checkpointValue(d: CheckpointData): Value {
  return rec({
    k: vtext("checkpoint"),
    seq: vint(d.seq),
    time: vint(d.time),
    next: vint(BigInt(d.nextId)),
    events: vint(BigInt(d.events)),
    schema: pairs(new Map(Object.entries(d.schema)), (n) => vint(BigInt(n))),
    shared: pairs(d.shared, (v) => v),
    accounts: pairs(d.accounts, (v) => v),
    gates: pairs(d.gateIds, (v) => v),
    forgotten: texts(d.forgetDone),
    pending: { t: "list", xs: d.pending.map(job) },
    outbox: { t: "list", xs: d.outbox.map(crossingValue) },
    crossHash: pairs(d.crossHash, vtext),
    gateKeys: texts(d.gateKeys),
    nextOrd: pairs(d.nextOrd, (n) => vint(BigInt(n))),
    released: pairs(d.released, (sets) => ({ t: "list", xs: sets.map(texts) })),
    deliveries: { t: "list", xs: d.deliveries.map((x) => rec({ key: vtext(x.key), subjects: texts(x.subjects) })) },
    marks: pairs(d.marks, texts),
    answered: pairs(d.answered, vint),
    everyLast: pairs(d.everyLast, vint),
  });
}

export function checkpointOf(v: Value): CheckpointData {
  if (textOf(field(v, "k")) !== "checkpoint") throw new Error("not a checkpoint");
  return {
    seq: intOf(field(v, "seq")),
    time: intOf(field(v, "time")),
    nextId: Number(intOf(field(v, "next"))),
    events: Number(intOf(field(v, "events"))),
    schema: Object.fromEntries(unpair(field(v, "schema"), (x) => Number(intOf(x)))),
    shared: unpair(field(v, "shared"), (x) => x),
    accounts: unpair(field(v, "accounts"), (x) => x),
    gateIds: unpair(field(v, "gates"), (x) => x),
    legacyKeys: unpair(field(v, "keys"), textOf),
    forgetDone: textsOf(field(v, "forgotten")),
    pending: valuesOf(field(v, "pending")).map(jobOf),
    outbox: valuesOf(field(v, "outbox")).map(crossingOfValue),
    crossHash: unpair(field(v, "crossHash"), textOf),
    gateKeys: textsOf(field(v, "gateKeys")),
    nextOrd: unpair(field(v, "nextOrd"), (x) => Number(intOf(x))),
    released: unpair(field(v, "released"), (x) => valuesOf(x).map(textsOf)),
    deliveries: valuesOf(field(v, "deliveries")).map((x) => ({ key: textOf(field(x, "key")), subjects: textsOf(field(x, "subjects")) })),
    marks: unpair(field(v, "marks"), textsOf),
    answered: unpair(field(v, "answered"), intOf),
    everyLast: unpair(field(v, "everyLast"), intOf),
  };
}

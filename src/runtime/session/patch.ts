import { sharingEncode } from "../../value/codec.ts";
import { vint, vtext, rec, type Value } from "../../value/value.ts";
import type { FlowCache } from "./flow.ts";

export type FrameShell = {
  fields: Value;
  flows: Value;
  effects: Value;
  slow: Value;
  bytes: Value;
  seq: Value;
};

export type PatchCache = {
  frameSeq: bigint;
  frameShell: FrameShell | null;
  shared: Map<string, { changed: Value; windows: [string, Value][]; personal: boolean }>;
  envelopes: Map<string, Value>;
  // What a session's own window is told besides what changed, such as a layer that `back` closed, by session.
  extra: Record<string, Record<string, Value>>;
};

export function createPatchCache(): PatchCache {
  return {
    frameSeq: -1n,
    frameShell: null,
    shared: new Map(),
    envelopes: new Map(),
    extra: {},
  };
}

export function fanout(flow: FlowCache, patch: PatchCache, body: () => void) {
  const outer = flow.on;
  flow.on = true;
  if (!outer) {
    flow.windows.clear();
    patch.shared.clear();
    patch.envelopes.clear();
    // The shell says what the last change was, which a window's own change may have changed since the commit.
    patch.frameShell = null;
  }
  sharingEncode(() => {
    try {
      body();
    } finally {
      flow.on = outer;
    }
  });
}

export function scrollKey(scroll: Map<string, number>): string {
  return [...scroll.entries()]
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([name, at]) => `${name}=${at}`)
    .join(",");
}

// `key` says when the shell is the same: a commit, or a copy of another node, changes it; `seq` is the log's.
export function cachedShell(
  cache: PatchCache,
  fresh: boolean,
  key: bigint,
  seq: bigint,
  fields: string[],
  flows: string[],
  effect: string,
  slow: boolean,
  bytes: number,
): FrameShell {
  if (fresh && cache.frameShell && cache.frameSeq === key) return cache.frameShell;
  cache.frameSeq = key;
  cache.frameShell = {
    fields: { t: "list", xs: fields.map((name) => vtext(name)) },
    flows: { t: "list", xs: flows.map((name) => vtext(name)) },
    effects: { t: "list", xs: effect ? [vtext(effect)] : [] },
    slow: { t: "bool", v: slow },
    bytes: vint(bytes),
    seq: vint(seq),
  };
  return cache.frameShell;
}

export function cachedEnvelope(cache: PatchCache, fresh: boolean, key: string, body: Record<string, Value>): Value {
  if (fresh) {
    const hit = cache.envelopes.get(key);
    if (hit) return hit;
  }
  const value = rec(body);
  if (fresh) cache.envelopes.set(key, value);
  return value;
}

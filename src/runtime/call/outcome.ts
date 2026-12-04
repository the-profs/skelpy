import type { Value } from "../../value/value.ts";

export type Outcome =
  | { ok: true; result: Value; parked?: boolean }
  | { ok: false; failure?: string; reject?: string; waiting?: boolean };

export type LiveCall = { field: string; gen: bigint };

export type CallMode = { keep?: boolean; park?: boolean };

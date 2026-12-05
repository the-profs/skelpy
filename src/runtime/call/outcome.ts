import type { QueueNeed } from "../../check/program.ts";
import type { Value } from "../../value/value.ts";

export type Outcome =
  // `kept` is what a call made with `keep` still holds: the caller gives it back to `unlock`, and no other.
  | { ok: true; result: Value; parked?: boolean; kept?: QueueNeed[] }
  | { ok: false; failure?: string; reject?: string; waiting?: boolean };

export type LiveCall = { field: string; gen: bigint };

export type CallMode = { keep?: boolean; park?: boolean };

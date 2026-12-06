import type { QueueNeed } from "../../check/program.ts";
import type { Value } from "../../value/value.ts";
import type { Suspend } from "../../db/driver.ts";

export type Outcome =
  // `kept` is what a call made with `keep` still holds: the caller gives it back to `unlock`, and no other.
  | { ok: true; result: Value; parked?: boolean; kept?: QueueNeed[] }
  // `until` is the outcome of a call that waits for a database, which ends later; `suspend` is what it waits for.
  | { ok: false; failure?: string; reject?: string; waiting?: boolean; until?: Promise<Outcome>; suspend?: Suspend };

export type LiveCall = { field: string; gen: bigint };

export type CallMode = { keep?: boolean; park?: boolean };

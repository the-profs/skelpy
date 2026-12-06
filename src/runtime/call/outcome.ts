import type { QueueNeed } from "../../check/program.ts";
import type { Value } from "../../value/value.ts";
import type { Suspend } from "../../db/driver.ts";

// Each side names the fields of the other as absent, so a field may be read without first asking which side it is.
export type Outcome =
  // `kept` is what a call made with `keep` still holds: the caller gives it back to `unlock`, and no other.
  | { ok: true; result: Value; parked?: boolean; kept?: QueueNeed[]; failure?: undefined; reject?: undefined; waiting?: undefined; until?: undefined; suspend?: undefined }
  // `until` is the outcome of a call that waits for a database, which ends later; `suspend` is what it waits for.
  | { ok: false; failure?: string; reject?: string; waiting?: boolean; until?: Promise<Outcome>; suspend?: Suspend; result?: undefined; parked?: undefined; kept?: undefined };

// What signs a call of the operator from another machine.
export type Stamp = { key: string; nonce: string; time: bigint; signature: string };

export type LiveCall = { field: string; gen: bigint };

export type CallMode = { keep?: boolean; park?: boolean };

import type { Item } from "../syntax/parser.ts";
import type { Ty } from "./types.ts";

export type PureKind = "closed" | "view" | "server";

// A name that a screen keeps for its window, a `local` or a `presence`, and the kind the checker found for it.
// It is all a window may set, and all an effect may change with `=`.
export type WindowName = { ty: Ty; presence: boolean };

/** Server ceiling above any flow limit the program may declare. */
export const FLOW_CAP = 100;
// The most items a `for` in an effect walks: each may send a message, and a caller has at most 100 waiting.
export const FOR_CAP = 100;

export type QueueNeed = {
  level: number;
  key: string;
  name: string;
  mode: "exclusive" | "intent";
  param?: string;
};

export type Program = {
  items: Item[];
  shared: Map<string, Item & { k: "shared" }>;
  records: Map<string, Item & { k: "record" }>;
  views: Map<string, Item & { k: "view" }>;
  messages: Map<string, Item & { k: "message" }>;
  pures: Map<string, Item & { k: "pure" }>;
  effects: Map<string, Item & { k: "effect" }>;
  screens: Map<string, Item & { k: "screen" }>;
  flows: Map<string, Item & { k: "flow" }>;
  enums: Map<string, Item & { k: "enum" }>;
  tags: Map<string, string>;
  migrates: Array<Item & { k: "migrate" }>;
  everies: Array<Item & { k: "every" }>;
  gates: Array<Item & { k: "gate" }>;
  secrets: Array<Item & { k: "secret" }>;
  components: Map<string, Item & { k: "component" }>;
  version: Map<string, number>;
  tests: Array<Item & { k: "test" }>;
  // The rules of the state, checked by the tests after each line and by a simulation after each step.
  invariants: Array<Item & { k: "invariant" }>;
  pureKind: Map<string, PureKind>;
  // The names the log knew, each to the name of the declaration now: `was` on a shared, an effect, or a record.
  renames: Map<string, string>;
  windows: Map<string, Map<string, WindowName>>;
  // The shared names and flows a screen reads, and of a shared record the fields it reads, or null for all of
  // it. A window receives these and nothing else of the server's state.
  reads: Map<string, Map<string, Set<string> | null>>;
  // The kind the type checker found for each expression, which is how what is personal is known by its type.
  types: WeakMap<object, Ty>;
  // The style of each package the program uses, as it was when the package's hash was checked.
  styles: Map<string, string>;
};

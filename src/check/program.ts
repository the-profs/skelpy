import type { SExpr } from "../syntax/expr.ts";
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

// A sum, a count, or a mean of a flow on a screen: the server works it out over every row of the flow the window may
// see, and the window receives the one value, under `name`, and none of the rows.
export type Total = { name: string; screen: string; flow: string; expr: SExpr & { k: "map" } };

export type QueueNeed = {
  level: number;
  key: string;
  name: string;
  mode: "exclusive" | "intent";
  param?: string;
};

import type { Relation } from "./relation.ts";
import type { Tenant } from "./tenant.ts";

export type Send = { effect: string; system: string; purpose: string; fields: string[] };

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
  // What a person's data is kept for, by name (docs/design/personal.md).
  purposes: Map<string, Item & { k: "purpose" }>;
  // Each call that sends a person's data to another system, a model, a service, or a database a query asks: the
  // effect, the secret it goes through, what for, and the personal fields it was made from, `Record.field`.
  sends: Send[];
  // The organisations a program keeps apart, when it has a tenant (check/tenant.ts).
  tenant?: Tenant;
  // Who the rows of a collection tie to the rows of another, by name (check/relation.ts).
  relations: Map<string, Relation>;
  // The widgets the views import, by name: code that Skelpy does not write, run apart from the page (roadmap 3.10).
  widgets: Map<string, Item & { k: "widget" }>;
  components: Map<string, Item & { k: "component" }>;
  version: Map<string, number>;
  tests: Array<Item & { k: "test" }>;
  // The rules of the state, checked by the tests after each line and by a simulation after each step.
  invariants: Array<Item & { k: "invariant" }>;
  pureKind: Map<string, PureKind>;
  // The names the log knew, each to the name of the declaration now: `was` on a shared, an effect, or a record.
  renames: Map<string, string>;
  // The names the log knew that the program gave up on purpose, `retired orders`: what the log holds under them is
  // read by nothing, and its history stays.
  retired: Set<string>;
  windows: Map<string, Map<string, WindowName>>;
  // The shared names and flows a screen reads, and of a shared record the fields it reads, or null for all of
  // it. A window receives these and nothing else of the server's state.
  reads: Map<string, Map<string, Set<string> | null>>;
  // The totals of each screen's flows, by the name a window receives each under.
  totals: Map<string, Total>;
  // The kind the type checker found for each expression, which is how what is personal is known by its type.
  types: WeakMap<object, Ty>;
  // The style of each package the program uses, as it was when the package's hash was checked.
  styles: Map<string, string>;
  // The files the views import (docs/design/views.md): each address and the path of its file in the program's
  // folder, and the stylesheets and the fonts the page loads, by address, in the order of the views' paths.
  assets: Map<string, string>;
  sheets: string[];
  fonts: string[];
  // The texts views read, by the files that hold them: the languages in the order the files are given, and each
  // language's texts as their parts, a text or the place of an argument.
  texts: Map<string, { languages: string[]; table: Map<string, Map<string, (string | number)[]>> }>;
};

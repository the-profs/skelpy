import type { Span } from "../errors/errors.ts";

export type SExpr = {
  span: Span;
} & (
  | { k: "int"; n: bigint }
  | { k: "text"; s: string }
  // A text with holes, `"only {left} left"`: each hole is shown as a screen shows it.
  | { k: "interp"; parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }> }
  | { k: "bool"; v: boolean }
  | { k: "money"; cents: bigint; cur: string }
  | { k: "name"; n: string }
  | { k: "unop"; op: "not" | "neg"; a: SExpr }
  | { k: "binop"; op: string; a: SExpr; b: SExpr }
  | { k: "call"; name: string; args: SExpr[]; as?: string; in?: SExpr }
  // `rec` is the record whose field this is, written by the type checker; what is personal is a field of a record.
  // `blank` is what a personal field reads as once it is forgotten, the empty value of its kind, written by the type
  // checker: "", 0, 0 of its currency, false, none, or [].
  | { k: "field"; a: SExpr; name: string; at?: Span; rec?: string; blank?: SExpr }
  | { k: "index"; a: SExpr; i: SExpr }
  | { k: "preview"; name: string; args: SExpr[] }
  // `kind` is the record a query's rows are read as: `db.query[Product](...)`.
  // `as` follows a call of another module's effect in a test, `let id = orders.place(3) as operator`.
  // `purpose` is what a call to another system sends a person's data for: `helper.ask(prompt) for support`.
  | { k: "method"; recv: SExpr; name: string; args: SExpr[]; kind?: SType; as?: string; in?: SExpr; purpose?: { name: string; span: Span } }
  | { k: "list"; xs: SExpr[] }
  | { k: "none" }
  | { k: "some"; value: SExpr }
  | { k: "is"; a: SExpr; pattern: Pattern }
  | { k: "fold"; list: SExpr; init: SExpr; acc: string; item: string; body: SExpr }
  | { k: "if"; cond: SExpr; then: SExpr; else: SExpr }
  | { k: "declassify"; expr: SExpr }
  | { k: "pending"; name: string }
  // `refusal open_room`: why the window's last call of the effect was refused, or none; the window's own, as pending.
  | { k: "refusal"; name: string }
  // `t.tables_booked(booked)` in a view: the text of that key in the window's language, from the files `texts` names,
  // `set`; each argument fills a hole, in the order the first file writes them.
  | { k: "phrase"; set: string; key: string; args: SExpr[] }
  // `offline` in a view: the window has lost the server, and what it shows is the last it was sent; the window's own,
  // as `pending` is.
  | { k: "offline" }
  | { k: "forgotten"; subject: SExpr }
  // `who in row.members as (Owner, Editor)`. The compiler (check/relation.ts) writes `rows`, the name of the
  // collection of the relation's rows, which is what it reads, and `by`, the field of those rows that names the row.
  | { k: "related"; who: SExpr; row: SExpr; relation: string; roles?: string[]; rows?: SExpr; by?: string }
  // `sum` and `count` are a map that the language adds up: `sum(rows, 0 eur) { r in r.total }`, `count(rows) { r in r.open }`.
  // `first(rows) { r in cond } by field`: the row that holds, with the smallest field, or the first in order.
  // `where` keeps the rows an aggregate reads: `sum(orders) { o in o.total where o.paid }`.
  | { k: "map"; list: SExpr; item: string; body: SExpr; agg?: Aggregate; init?: SExpr; by?: string; where?: SExpr }
  | { k: "record"; name: string; fields: { name: string; value: SExpr; at?: Span }[] }
  | { k: "currency"; a: SExpr; cur: string }
);

export type Pattern = { k: "none" } | { k: "some"; name: string } | { k: "tag"; name: string };

export type Aggregate = "sum" | "count" | "mean" | "first" | "last";

export type SType = { name: string; arg?: SType; span: Span };

export type Param = { name: string; type: SType; span: Span; personal?: string; secret?: boolean };

export type Path = { root: string; steps: Array<{ k: "field"; name: string; at?: Span; rec?: string } | { k: "index"; i: SExpr }>; span: Span };

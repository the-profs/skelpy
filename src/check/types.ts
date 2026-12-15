// Types, checked before a program runs.
//
// A value has a kind (Int, Text, Money[eur], a record, a list of something, an Option of something),
// and most mistakes with kinds used to show up only when the line ran: a Text written into an Int
// shared, a record with a field missing, an `if` on a number, an argument of the wrong kind. The checker
// reads every expression and statement and says so before the program starts.
//
// It says so only when it knows. A name whose kind the program does not fix (a collection that nothing
// writes to or shows, a value from a secret or a query) is `any`, and `any` fits wherever it is put. So a
// program that is right is never refused for what the checker could not tell, and a program that is
// wrong in a way it can see is refused with the place and the two kinds.
import { isDatabase, secondStatement } from "./expr.ts";
import { knownZone } from "../runtime/calendar.ts";
import { CompileError, CompileErrors, type Replace, type Span } from "../errors/errors.ts";
import { didYouMean, slip, slipInFile } from "../errors/suggest.ts";
import type { Path, Pattern, SExpr, SType } from "../syntax/expr.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import type { Action, Ui } from "../syntax/ui.ts";
import { FOR_CAP, type Program } from "./program.ts";
import { replicaRecord } from "./effect/replica.ts";
import { anyStmt, childExprs, innerBlocks, innerUis, walkExpr, walkUi } from "./walk.ts";
import { pureReads } from "./pure.ts";
import { carriesPersonal, personalAccess } from "./personal.ts";
import { ADDRESS_KINDS } from "../runtime/session/address.ts";
import { showExpr, showType } from "../syntax/show.ts";

// Each form learns what its inputs are cleared to when its call commits: the value each one's local, or own value,
// starts with. A form is an element with `s-form`.
function formResets(ui: Ui[], locals: Stmt[], form: (Ui & { k: "el" }) | null = null, owns: ReadonlyMap<string, SExpr> = new Map()) {
  for (const node of ui) {
    if (node.k === "el" && node.form) {
      node.resets = [];
      if (node.model) reset(node, node.model.name, locals, owns);
      formResets(node.children, locals, node, owns);
      continue;
    }
    if (node.k === "el" && node.model && form) reset(form, node.model.name, locals, owns);
    const inside = node.k === "given" ? new Map([...owns, ...node.owns.map((own) => [own.name, own.expr] as const)]) : owns;
    for (const inner of innerUis(node)) formResets(inner, locals, form, inside);
  }
}

function reset(form: Ui & { k: "el" }, name: string, locals: Stmt[], owns: ReadonlyMap<string, SExpr>) {
  const local = locals.find((stmt) => stmt.k === "local" && stmt.name === name);
  const init = local?.k === "local" ? local.expr : owns.get(name);
  if (init && !form.resets!.some((one) => one.name === name)) form.resets!.push({ name, init });
}

// The library: every method of each kind, what it takes, and what it gives. A method not here does not compile.
type Method = { args: ("Int" | "Text" | "rounding")[]; result: (recv: Ty) => Ty };
const LIBRARY: Record<string, Record<string, Method>> = {
  text: {
    contains: { args: ["Text"], result: () => BOOL },
    length: { args: [], result: () => INT },
    trim: { args: [], result: () => TEXT },
    lower: { args: [], result: () => TEXT },
    upper: { args: [], result: () => TEXT },
    starts_with: { args: ["Text"], result: () => BOOL },
    ends_with: { args: ["Text"], result: () => BOOL },
  },
  list: {
    length: { args: [], result: () => INT },
    first: { args: [], result: (recv) => ({ k: "opt", of: recv.k === "list" ? recv.of : ANY }) },
    last: { args: [], result: (recv) => ({ k: "opt", of: recv.k === "list" ? recv.of : ANY }) },
  },
  money: {
    percent: { args: ["Int", "rounding"], result: (recv) => recv },
    split: { args: ["Int"], result: (recv) => ({ k: "list", of: recv }) },
  },
  id: {
    short: { args: [], result: () => TEXT },
  },
};

// What a value came from, beside its kind. `copies` are the values it holds a copy of, which may be old: the source
// of each replica it read, or `*` for a parameter `Replica[T]`, whose source is not known. `sources` are the values
// with a replica that it read as they are now. `personal` says it holds a person's value, `Personal[T]`: the
// caller's `own`, as a parameter `personal x of caller`, or an `other`'s, as a personal field of a row or a parameter
// of someone else. A value made from others came from all they came from, and is personal when one of them is.
export type Marks = { copies?: ReadonlySet<string>; sources?: ReadonlySet<string>; personal?: "own" | "other" };

// A copy whose source is not known: what an effect takes as `Replica[T]`.
export const ANY_SOURCE = "*";

export type Ty = Marks & (
  | { k: "any" }
  | { k: "int" }
  | { k: "text" }
  | { k: "bool" }
  | { k: "id" }
  | { k: "time" }
  | { k: "money"; cur: string | null }
  | { k: "tag"; of: string | null }
  | { k: "rec"; name: string }
  | { k: "list"; of: Ty }
  | { k: "opt"; of: Ty }
  // A secret is used and never seen: it is queried, or a text is verified against it, and nothing else.
  | { k: "secret" });

// `t` with what the values in `from` came from added to its own.
export function withMarks(t: Ty, from: (Marks | undefined)[]): Ty {
  let copies: Set<string> | undefined;
  let sources: Set<string> | undefined;
  let personal: "own" | "other" | undefined;
  for (const item of [t, ...from]) {
    if (item?.copies?.size) for (const name of item.copies) (copies ??= new Set()).add(name);
    if (item?.sources?.size) for (const name of item.sources) (sources ??= new Set()).add(name);
    if (item?.personal && personal !== "other") personal = item.personal;
  }
  if ((copies?.size ?? 0) === (t.copies?.size ?? 0) && (sources?.size ?? 0) === (t.sources?.size ?? 0) && personal === t.personal) return t;
  return { ...t, ...(copies ? { copies } : {}), ...(sources ? { sources } : {}), ...(personal ? { personal } : {}) };
}

// What a shared value's own name gives a value read from it: a copy of its source, or the source as it is now.
function marksOfShared(prog: Program, name: string): Marks {
  const of = prog.shared.get(name)?.replicaOf;
  if (of) return { copies: new Set([of]) };
  for (const shared of prog.shared.values()) if (shared.replicaOf === name) return { sources: new Set([name]) };
  return {};
}

const ANY: Ty = { k: "any" };

// The empty value of a kind, as an expression: what a forgotten value is read as. A kind with no empty value, an
// Id, a Time, a tag, or a record, has none, and a forgotten one stays forgotten.
function blankOf(ty: Ty, span: Span): SExpr | undefined {
  switch (ty.k) {
    case "text":
      return { k: "text", s: "", span };
    case "int":
      return { k: "int", n: 0n, span };
    case "money":
      return ty.cur ? { k: "money", cents: 0n, cur: ty.cur, span } : undefined;
    case "bool":
      return { k: "bool", v: false, span };
    case "opt":
      return { k: "none", span };
    case "list":
      return { k: "list", xs: [], span };
    default:
      return undefined;
  }
}
// The kinds a row is ordered by, in `first ... by` and `min` and `max`.
const ORDERED = new Set(["int", "money", "time", "text", "any"]);
// How a share of an amount is rounded to its smallest unit: to the nearer, and the even one when halfway; to the
// nearer, and up when halfway; toward zero; away from zero.
export const ROUNDINGS = ["half_even", "half_up", "down", "up"];
// The operators that order two values.
const ORDER = new Set(["<", ">", "<=", ">="]);
const INT: Ty = { k: "int" };
const TEXT: Ty = { k: "text" };
const BOOL: Ty = { k: "bool" };
const ID: Ty = { k: "id" };
const SECRET: Ty = { k: "secret" };
const TIME: Ty = { k: "time" };

// The two records that a test is given, which no program declares.
const BUILT_IN: Record<string, Record<string, Ty> | undefined> = {
  Presence: { count: INT },
  History: { empty: BOOL, last: { k: "rec", name: "HistoryLast" }, names: { k: "list", of: TEXT } },
  HistoryLast: { name: TEXT, who: ID },
};

export function show(t: Ty): string {
  switch (t.k) {
    case "any":
      return "a value";
    case "int":
      return "Int";
    case "text":
      return "Text";
    case "bool":
      return "Bool";
    case "id":
      return "Id";
    case "time":
      return "Time";
    case "money":
      return t.cur ? `Money[${t.cur.toLowerCase()}]` : "Money";
    case "tag":
      return t.of ?? "a tag";
    case "rec":
      return t.name;
    case "list":
      return t.of.k === "any" ? "List" : `List[${show(t.of)}]`;
    case "opt":
      return t.of.k === "any" ? "an Option" : `Option[${show(t.of)}]`;
    case "secret":
      return "a secret";
  }
}

// The source of a copy on one side that is the other side as it is now, or null.
function mixedSource(copy: Ty, current: Ty): { copy: string; source: string } | null {
  for (const source of current.sources ?? []) {
    if (copy.copies?.has(source)) return { copy: source, source };
    if (copy.copies?.has(ANY_SOURCE)) return { copy: ANY_SOURCE, source };
  }
  return null;
}

// A kind as it is written, with `Replica[...]` around a value that holds a copy that may be old.
export function showMarked(t: Ty): string {
  const inner = t.copies?.size ? `Replica[${show(t)}]` : show(t);
  return t.personal ? `Personal[${inner}]` : inner;
}

// `t` without the mark of a person: what `declassify` publishes of many.
export function unpersonal(t: Ty): Ty {
  const { personal: _, ...rest } = t;
  const out = rest as Ty;
  // Inside too: a mean is an Option of what it averaged.
  if (out.k === "opt" || out.k === "list") return { ...out, of: unpersonal(out.of) };
  return out;
}

// Whether a value of kind `got` may be put where `want` is asked for.
export function fits(got: Ty, want: Ty): boolean {
  // A secret goes only where a secret is asked for, which no value written, shown, or sent is.
  if (got.k === "secret" || want.k === "secret") return got.k === want.k;
  if (got.k === "any" || want.k === "any") return true;
  if (got.k === "opt") return want.k === "opt" && fits(got.of, want.of);
  if (want.k === "opt") return fits(got, want.of);
  switch (got.k) {
    case "money":
      return want.k === "money" && (got.cur === null || want.cur === null || got.cur === want.cur);
    case "tag":
      return want.k === "tag" && (got.of === null || want.of === null || got.of === want.of);
    case "rec":
      return want.k === "rec" && got.name === want.name;
    case "list":
      return want.k === "list" && fits(got.of, want.of);
    default:
      return got.k === want.k;
  }
}

// The one kind that two values share, or null when they cannot.
function join(a: Ty, b: Ty): Ty | null {
  if (a.k === "any") return b;
  if (b.k === "any") return a;
  if (a.k === "opt" && b.k === "opt") {
    const of = join(a.of, b.of);
    return of ? { k: "opt", of } : null;
  }
  if (fits(a, b)) return b.k === "money" && b.cur === null ? a : b.k === "tag" && b.of === null ? a : b;
  if (fits(b, a)) return a;
  return null;
}

export type TypeError = { span: Span; message: string; help?: string; replace?: Replace[]; in?: string };

type Scope = Map<string, Ty>;

// Where a statement runs: an effect, a test, or a screen's actions.
type Context = { effect: Item & { k: "effect" } | null; result: Ty | null; out: { result: Ty | null } };

export function typeErrors(prog: Program): TypeError[] {
  return new Checker(prog).run();
}

export function checkTypes(prog: Program, source = "") {
  // A mistake inside a component is found once for each place it is used, and said once.
  const seen = new Set<string>();
  const found = typeErrors(prog).filter((item) => {
    const key = `${item.span.file ?? ""}:${item.span.line}:${item.span.col}:${item.message}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  if (found.length === 0) return;
  if (process.env.SKELPY_TYPES === "report") {
    for (const item of found) console.error(`types ${item.span.line}:${item.span.col}: ${item.message} [${item.in}] | ${(source.split("\n")[item.span.line - 1] ?? "").trim()}`);
    return;
  }
  const errors = found.map((item) => new CompileError(item.message, item.span, item.help, item.replace));
  throw errors.length === 1 ? errors[0]! : new CompileErrors(errors);
}

class Checker {
  private errors: TypeError[] = [];
  private at = "";
  // Inside an `expect`, where a missing row fails the line and is not an error of the program.
  private asserting = false;
  // Where a name the program does not declare is a field of an older record, and is not an error.
  private open = false;
  // Whether the last step of a migration is checked, which may leave out the field the compiler adds.
  private migrating = false;
  private shared = new Map<string, Ty>();
  private rows = new Map<string, Ty>();
  private results = new Map<string, Ty>();
  private gateCalls = new Map<string, { name: string; params: { name: string; type: SType; span: Span }[] }>();

  constructor(private readonly prog: Program) {}

  run(): TypeError[] {
    for (const gate of this.prog.gates) for (const call of gate.calls) this.gateCalls.set(call.name, call);
    this.records();
    this.collections();
    for (const item of this.prog.items) if (item.k === "shared") this.declareShared(item);
    for (const flow of this.prog.flows.values()) this.flow(flow);
    for (const pure of this.prog.pures.values()) (this.at = `pure ${pure.name}`), this.pure(pure);
    for (const effect of this.prog.effects.values()) (this.at = `effect ${effect.name}`), this.effect(effect);
    for (const item of this.prog.items) {
      this.at = `${item.k} ${"name" in item ? item.name : ""}`;
      if (item.k === "test") this.test(item);
      if (item.k === "screen") this.screen(item);
      if ((item.k === "view" || item.k === "message") && item.allow) this.need(item.allow, this.rowScope(item.of), BOOL);
      if (item.k === "every") this.every(item);
      if (item.k === "migrate") this.migrate(item);
      if (item.k === "invariant") this.invariant(item);
    }
    this.windowAssigns();
    return this.errors;
  }

  private err(span: Span, message: string, help?: string, replace?: Replace[]) {
    this.errors.push({ span, message, ...(help ? { help } : {}), ...(replace ? { replace } : {}), in: this.at });
  }

  // A name that is not there: the help says the nearest, and the edit makes it when that one is sure.
  private errName(span: Span, message: string, word: string, names: Iterable<string>) {
    const found = slipInFile(span, word, names);
    this.err(span, message, found.help, found.replace);
  }

  // ---- what the program declares

  private records() {
    for (const record of this.prog.records.values()) {
      for (const field of record.fields) this.unmarked(field.type, `${field.name} of ${record.name}`);
    }
  }

  // A row and a shared value hold what was written into them, which is their own: `Replica[T]` is the kind of what an
  // effect or a pure takes, and a copy kept as state is declared `replica copy of value`.
  private unmarked(type: SType, what: string): Ty {
    const t = this.declared(type);
    const mentions = (item: SType, name: string): boolean => item.name === name || (!!item.arg && mentions(item.arg, name));
    if (mentions(type, "Replica")) this.err(type.span, `${what} holds what is written into it, and Replica[...] is the kind of a parameter`, "declare a copy kept as state as replica copy of value");
    if (mentions(type, "Personal")) this.err(type.span, `${what} is a person's only as a field that names whose it is`, `personal ${what.split(" ")[0]} of owner: ${showType(type.arg ?? type)}`);
    return t;
  }

  // The kind that a written type stands for.
  declared(type: SType): Ty {
    switch (type.name) {
      case "Int":
        return INT;
      case "Text":
        return TEXT;
      case "Bool":
        return BOOL;
      case "Id":
        return ID;
      case "Time":
        return { k: "time" };
      case "Money":
        // A sum of money is always in one currency, named where it is declared, so two currencies never meet.
        if (!type.arg) {
          this.err(type.span, "Money names its currency", "Money[eur]");
          return { k: "money", cur: null };
        }
        if (!/^[A-Za-z]{3}$/.test(type.arg.name)) this.err(type.span, `${type.arg.name} is not a currency, which is three letters`, "Money[eur]");
        return { k: "money", cur: type.arg.name.toUpperCase() };
      case "List":
        return { k: "list", of: type.arg ? this.declared(type.arg) : ANY };
      case "Option":
        return { k: "opt", of: type.arg ? this.declared(type.arg) : ANY };
      case "Personal": {
        // A person's value whose subject this parameter does not name.
        const of = type.arg ? this.declared(type.arg) : ANY;
        return withMarks(of, [{ personal: "other" }]);
      }
      case "Replica": {
        // A copy that may be old, of a value this parameter does not name.
        const of = type.arg ? this.declared(type.arg) : ANY;
        return withMarks(of, [{ copies: new Set([ANY_SOURCE]) }]);
      }
      case "secret":
        return SECRET;
    }
    if (this.prog.enums.has(type.name)) return { k: "tag", of: type.name };
    // A message is the row it was made from, with the fields it lists.
    if (this.prog.records.has(type.name) || this.prog.messages.has(type.name)) return { k: "rec", name: type.name };
    this.errName(type.span, `unknown type ${type.name}`, type.name, [...this.prog.records.keys(), ...this.prog.enums.keys(), ...this.prog.messages.keys(), "Int", "Text", "Bool", "Id", "Time", "Money", "List", "Option", "Replica", "Personal"]);
    return ANY;
  }

  // A row of a flow, as a screen reads it: the record of the view, a field it reads from a replica, which may be
  // missing there, and a field that reaches only its owner, which is empty for the others, each as an Option.
  private rowOf(view: Item & { k: "view" }): Ty {
    if (!view.lookups.length && !view.owned.length) return { k: "rec", name: view.of };
    if (!this.dynamic.has(view.name)) {
      const fields: Record<string, Ty> = {};
      for (const field of this.prog.records.get(view.of)!.fields) fields[field.name] = this.declared(field.type);
      for (const lookup of view.lookups) {
        const rows = replicaRecord(this.prog, lookup.replica);
        const found = rows ? this.fieldType(rows, lookup.field) : undefined;
        const copy = { copies: new Set([this.prog.shared.get(lookup.replica)?.replicaOf ?? ANY_SOURCE]) };
        fields[lookup.name] = withMarks(found ? (found.k === "opt" ? found : { k: "opt", of: found }) : ANY, [copy]);
      }
      // A person's value stays as it is: it is sealed for the windows it does not reach, as anywhere.
      for (const owned of view.owned) {
        const found = fields[owned.name];
        const personal = this.prog.records.get(view.of)!.fields.find((field) => field.name === owned.name)?.personal;
        if (found && !personal && found.k !== "any" && found.k !== "opt") fields[owned.name] = { k: "opt", of: found };
      }
      this.dynamic.set(view.name, fields);
    }
    return { k: "rec", name: view.name };
  }

  private fieldsOf(record: string): string[] {
    const built = BUILT_IN[record] ?? this.dynamic.get(record);
    if (built) return Object.keys(built);
    const message = this.prog.messages.get(record);
    return message ? message.fields : (this.prog.records.get(record)?.fields.map((field) => field.name) ?? []);
  }

  private namesIn(scope: Scope): string[] {
    return [...scope.keys(), ...this.shared.keys(), ...this.prog.flows.keys(), ...this.prog.effects.keys()];
  }

  private dynamic = new Map<string, Record<string, Ty>>();
  private letCall: SExpr | null = null;
  private screenName = "";
  // The own values of the screen being checked, which its actions set as they set a local, and the window never sends.
  private owns = new Map<string, Ty>();
  // What an effect gives to a window name with `=`, checked when every screen has said what it keeps.
  private assigns: { name: string; got: Ty; span: Span; at: string }[] = [];

  private windowAssigns() {
    for (const { name, got, span, at } of this.assigns) {
      for (const [screen, names] of this.prog.windows) {
        const want = names.get(name)?.ty;
        if (want && !fits(got, want)) this.errors.push({ span, message: `${name} is ${show(want)} on screen ${screen}, found ${show(got)}`, in: at });
      }
    }
  }

  private fieldType(record: string, name: string): Ty | undefined {
    const built = BUILT_IN[record] ?? this.dynamic.get(record);
    if (built) return built[name];
    const message = this.prog.messages.get(record);
    if (message && !message.fields.includes(name)) return undefined;
    const found = this.prog.records.get(message ? message.of : record)?.fields.find((field) => field.name === name);
    return found ? this.declared(found.type) : undefined;
  }

  // The rows a collection holds are what the program shows of it and writes into it. A collection whose
  // rows nothing says stays `any`, and two kinds of row written into one collection are a mistake.
  private collections() {
    const learn = (name: string, row: Ty, span: Span) => {
      const known = this.rows.get(name);
      if (!known) {
        this.rows.set(name, row);
        return;
      }
      if (!join(known, row)) this.err(span, `${name} holds ${show(known)} and ${show(row)}`);
    };
    // A collection that says what it holds is held to it, by the writes and by the flows.
    for (const shared of this.prog.shared.values()) {
      if (!shared.type) continue;
      const want = this.declared(shared.type);
      if (want.k === "list" && want.of.k !== "any") learn(shared.name, want.of, shared.span);
    }
    for (const flow of this.prog.flows.values()) {
      const view = this.prog.views.get(flow.view);
      if (view && this.prog.records.has(view.of)) learn(flow.collection, { k: "rec", name: view.of }, flow.span);
    }
    const walk = (stmts: Stmt[]) => {
      for (const stmt of stmts) {
        if (stmt.k === "write" && stmt.path.steps.length === 1 && stmt.path.steps[0]!.k === "index" && stmt.expr.k === "record" && this.prog.records.has(stmt.expr.name)) {
          learn(stmt.path.root, { k: "rec", name: stmt.expr.name }, stmt.span);
        }
        for (const block of innerBlocks(stmt)) walk(block);
      }
    };
    for (const effect of this.prog.effects.values()) walk(effect.body);
    for (const test of this.prog.tests) walk(test.body);
    for (const shared of this.prog.shared.values()) {
      if (!shared.replicaOf) continue;
      const row = this.rows.get(shared.replicaOf);
      if (row && !this.rows.has(shared.name)) this.rows.set(shared.name, row);
    }
  }

  private declareShared(item: Item & { k: "shared" }) {
    let t = this.expr(item.init, new Map());
    // A start is worked out when the program starts, before there is any state, so a pure it calls reads none.
    walkExpr(item.init, (e) => {
      if ((e.k !== "call" && e.k !== "preview") || !this.prog.pures.has(e.name)) return;
      const reads = [...pureReads(this.prog, e.name)].sort();
      if (reads.length > 0) {
        this.err(e.span, `${e.name} reads ${reads[0]}, and the start of ${item.name} is worked out before there is any state`, "a start calls only pures that read nothing but their arguments");
      }
    });
    if (item.type) {
      const want = this.unmarked(item.type, item.name);
      if (!fits(t, want)) this.err(item.init.span, `${item.name} is ${show(want)}, found ${show(t)}`);
      t = want;
    }
    if (item.replicaOf) t = this.shared.get(item.replicaOf) ?? t;
    if (t.k === "list" && t.of.k === "any") t = { k: "list", of: this.rows.get(item.name) ?? ANY };
    // What is read of a replica is a copy, row by row too, and what is read of its source is the source now.
    const marks = marksOfShared(this.prog, item.name);
    t = { ...t, copies: undefined, sources: undefined };
    if (t.k === "list") t = { ...t, of: withMarks({ ...t.of, copies: undefined, sources: undefined }, [marks]) };
    this.shared.set(item.name, withMarks(t, [marks]));
  }

  // What every body may read: the shared state, and the names the server gives.
  private globals(): Scope {
    const scope: Scope = new Map(this.shared);
    scope.set("caller", ID);
    // The organisation a call runs in, in a program with a tenant (check/tenant.ts).
    if (this.prog.tenant) scope.set("tenant", ID);
    scope.set("operator", ID);
    scope.set("clock", ID);
    scope.set("anyone", BOOL);
    // In a screen `presence.name` is what the windows put there, which the program does not fix. A test gets its own.
    scope.set("presence", ANY);
    scope.set("history", ANY);
    // A gate is a caller with an identity, and an effect's name is a value a test can compare to the history.
    for (const gate of this.prog.gates) scope.set(gate.name, ID);
    return scope;
  }

  // A row's own fields, which a view's or a message's `allow` names.
  private rowScope(record: string): Scope {
    const scope = this.globals();
    for (const field of this.prog.records.get(record)?.fields ?? []) scope.set(field.name, this.declared(field.type));
    return scope;
  }

  private paramScope(params: { name: string; type: SType; personal?: string }[], scope: Scope): Scope {
    const next = new Map(scope);
    for (const param of params) {
      const t = this.declared(param.type);
      // `personal x of caller` is the caller's own, and of any other parameter someone else's.
      next.set(param.name, param.personal ? withMarks(t, [{ personal: param.personal === "caller" ? "own" : "other" }]) : t);
    }
    return next;
  }

  // ---- the items

  private flow(flow: Item & { k: "flow" }) {
    const view = this.prog.views.get(flow.view);
    const record = view?.of ?? "";
    const rec = this.prog.records.get(record);
    if (!flow.where) return;
    const scope = this.paramScope(flow.params, this.globals());
    if (rec) {
      // A row's own fields are what the condition names. The caller and the parameters stay what they are.
      for (const field of rec.fields) if (field.name !== "caller" && !flow.params.some((p) => p.name === field.name)) scope.set(field.name, this.declared(field.type));
    }
    this.need(flow.where, scope, BOOL);
  }

  private pure(pure: Item & { k: "pure" }) {
    if (this.prog.types.has(pure.body)) return;
    this.typing.add(pure.name);
    // A pure reads its arguments and the shared state, wherever it is called: what a call or a window has besides,
    // the caller, the clock, a secret, is given to it as an argument.
    const scope = this.paramScope(pure.params, new Map(this.shared));
    const want = this.declared(pure.ret);
    const got = this.expr(pure.body, scope);
    this.typing.delete(pure.name);
    if (!fits(got, want)) this.err(pure.body.span, `${pure.name} returns ${show(want)}, found ${show(got)}`);
  }

  // The pures being typed, so that one that calls itself, which does not compile, does not type itself again.
  private typing = new Set<string>();

  // What a pure's body is made from, the pure typed first when it has not been.
  private pureMarks(name: string): Marks {
    const pure = this.prog.pures.get(name)!;
    if (!this.prog.types.has(pure.body) && !this.typing.has(name)) {
      const at = this.at;
      this.at = `pure ${name}`;
      this.pure(pure);
      this.at = at;
    }
    return this.prog.types.get(pure.body) ?? {};
  }

  private effect(effect: Item & { k: "effect" }) {
    for (const param of effect.params) {
      // An effect files a person's value under the person, whom its parameter names.
      if (param.type.name === "Personal") this.err(param.type.span, `${param.name} is a person's only as a parameter that names whose it is`, `personal ${param.name} of caller: ${showType(param.type.arg ?? param.type)}`);
    }
    const scope = this.paramScope(effect.params, this.globals());
    // `now` is the time of the event the effect makes, so a replay reads the same one.
    scope.set("now", TIME);
    const ctx: Context = { effect, result: null, out: { result: null } };
    const want = effect.ret ? this.declared(effect.ret) : null;
    this.results.set(effect.name, want ?? ANY);
    this.stmts(effect.body, scope, ctx);
    if (want) {
      if (ctx.out.result === null && !this.hasResult(effect.body)) this.err(effect.span, `${effect.name} returns ${show(want)} and gives no result`);
    } else this.results.set(effect.name, ctx.out.result ?? ANY);
  }

  private test(test: Item & { k: "test" }) {
    // What a test can ask of the run so far, which the runtime puts in scope for it and nowhere else.
    const scope = this.globals();
    scope.set("presence", { k: "rec", name: "Presence" });
    scope.set("history", { k: "rec", name: "History" });
    // A test compares the names in the history with the names of effects.
    for (const name of this.prog.effects.keys()) if (!scope.has(name)) scope.set(name, ANY);
    this.stmts(test.body, scope, { effect: null, result: null, out: { result: null } });
  }

  // A step of a migration reads the fields the record had, and the program says them only as the step before
  // made them. The first step has nothing before it, so a name it does not know is open. A later step reads
  // what the step before it wrote, and a name that was not written is a mistake. The last step makes the
  // record as it is now, and that is held to the record.
  private migrate(item: Item & { k: "migrate" }) {
    if (item.to === this.prog.version.get(item.record)) {
      const input = this.stepBefore(item);
      const was = this.open;
      this.open = input === null;
      this.migrating = true;
      try {
        const got = this.expr(item.body, new Map(input ?? []));
        if (!fits(got, { k: "rec", name: item.record })) this.err(item.body.span, `a migration of ${item.record} makes ${item.record}, found ${show(got)}`);
      } finally {
        this.open = was;
        this.migrating = false;
      }
      return;
    }
    this.made(item);
  }

  // What the migration into this step's version made, as the fields it has: null where the step does not say
  // (it is the first, or the one before it is not a single record, or the ones before it are not one).
  private stepBefore(item: Item & { k: "migrate" }): Map<string, Ty> | null {
    const before = this.prog.items.filter((other): other is Item & { k: "migrate" } => other.k === "migrate" && other.record === item.record && other.to === item.from);
    return before.length === 1 ? this.made(before[0]!) : null;
  }

  private shapes = new Map<Item, Map<string, Ty> | null>();

  // A step that is not the last makes the record as it was, which the program does not declare, so its
  // literal is read field by field and not held to the record. It is read once.
  private made(item: Item & { k: "migrate" }): Map<string, Ty> | null {
    if (this.shapes.has(item)) return this.shapes.get(item)!;
    this.shapes.set(item, null);
    if (item.body.k !== "record") return null;
    const input = this.stepBefore(item);
    const was = this.open;
    this.open = input === null;
    const out = new Map<string, Ty>();
    try {
      const scope: Scope = new Map(input ?? []);
      for (const field of item.body.fields) out.set(field.name, this.expr(field.value, scope));
    } finally {
      this.open = was;
    }
    this.shapes.set(item, out);
    return out;
  }

  // A rule of the state reads the state and nothing else: not who calls, nor when, so it holds or not of the state.
  private invariant(item: Item & { k: "invariant" }) {
    const got = this.expr(item.expr, new Map(this.shared));
    if (!fits(got, BOOL)) this.err(item.span, `an invariant is a Bool, found ${show(got)}`, "invariant stock >= 0");
  }

  private every(item: Item & { k: "every" }) {
    if (item.ms <= 0) this.err(item.span, "every needs a time that is more than nothing", "every 1.min { tick() }");
    if (item.daily) {
      if (item.ms !== 86_400_000) this.err(item.daily.span, "a time of day is for every 1.day", "every 1.day at \"03:00\" in \"Europe/Rome\"");
      if (!knownZone(item.daily.zone)) this.err(item.daily.span, `${item.daily.zone} is not a time zone this system knows`, "a name such as Europe/Rome, America/New_York, or UTC");
    }
    this.callEffect(item.name, item.args, this.globals(), item.span, "every");
  }

  // Every place that names an effect to run, a button, an input, `after`, `stop`, an `else`, `every`, says
  // one that the program has, with the arguments it takes. A name that is not one is a mistake, with the nearest.
  private callEffect(name: string, args: SExpr[], scope: Scope, span: Span, where: string) {
    const effect = this.prog.effects.get(name);
    if (effect) {
      this.callArgs(name, effect.params, args, scope, span);
      return;
    }
    for (const arg of args) this.expr(arg, scope);
    if (this.prog.pures.has(name)) this.err(span, `${name} is a pure, and ${where} runs an effect`);
    else this.errName(span, `unknown effect ${name}`, name, this.prog.effects.keys());
  }

  // ---- statements

  private stmts(body: Stmt[], scope: Scope, ctx: Context) {
    for (const stmt of body) this.stmt(stmt, scope, ctx);
  }

  private stmt(stmt: Stmt, scope: Scope, ctx: Context) {
    switch (stmt.k) {
      case "allow":
        this.need(stmt.expr, scope, BOOL);
        return;
      case "let":
        // `let x = effect(...)` is a call of an effect on a line of its own, which gives its result.
        if (stmt.expr.k === "call" && this.prog.effects.has(stmt.expr.name)) this.letCall = stmt.expr;
        scope.set(stmt.name, this.expr(stmt.expr, scope));
        this.letCall = null;
        return;
      case "local":
      case "presence":
      case "own":
      case "derived":
        scope.set(stmt.name, this.expr(stmt.expr, scope));
        return;
      case "assign": {
        const got = this.expr(stmt.expr, scope);
        const want = scope.get(stmt.name);
        if (want && !fits(got, want)) this.err(stmt.expr.span, `${stmt.name} is ${show(want)}, found ${show(got)}`);
        else if (!want && ctx.effect) this.assigns.push({ name: stmt.name, got, span: stmt.expr.span, at: this.at });
        return;
      }
      case "write":
        this.write(stmt, scope);
        return;
      case "drop":
        this.path(stmt.path, scope, stmt.span);
        return;
      case "if": {
        this.condition(stmt.cond, scope);
        const inner = new Map(scope);
        this.bindPattern(stmt.cond, inner);
        this.stmts(stmt.then, inner, ctx);
        this.stmts(stmt.else, new Map(scope), ctx);
        return;
      }
      case "for": {
        const list = this.expr(stmt.list, scope);
        if (list.k !== "list" && list.k !== "any") this.err(stmt.list.span, `a for walks a list, found ${show(list)}`);
        if (!Number.isInteger(stmt.limit) || stmt.limit < 1 || stmt.limit > FOR_CAP) this.err(stmt.span, `limit ${stmt.limit} of a for is from 1 to ${FOR_CAP}`, `for ${stmt.item} in ${showExpr(stmt.list)} limit ${Math.min(Math.max(1, stmt.limit), FOR_CAP)} { ... }`);
        const inner = new Map(scope);
        inner.set(stmt.item, list.k === "list" ? withMarks(list.of, [list]) : ANY);
        this.stmts(stmt.body, inner, ctx);
        return;
      }
      case "call":
        this.callStmt(stmt, scope);
        return;
      case "after":
        this.organisation(stmt.in, scope);
        this.after(stmt, scope);
        return;
      case "stop":
        this.callEffect(stmt.name, stmt.args, scope, stmt.span, "stop");
        return;
      case "reject":
        this.need(stmt.text, scope, TEXT);
        return;
      case "forget": {
        const subject = this.expr(stmt.subject, scope);
        if (!fits(subject, ID)) this.err(stmt.subject.span, `forget names a person by Id, found ${show(subject)}`);
        return;
      }
      case "at":
      case "queueFull":
        this.stmts(stmt.body, new Map(scope), ctx);
        return;
      case "gateCall":
        this.stmts(stmt.body, new Map(scope), ctx);
        return;
      case "result": {
        const got = this.expr(stmt.expr, scope);
        const want = ctx.effect?.ret ? this.declared(ctx.effect.ret) : null;
        if (want && !fits(got, want)) this.err(stmt.expr.span, `${ctx.effect!.name} returns ${show(want)}, found ${show(got)}`);
        if (ctx.out.result === null) ctx.out.result = got;
        return;
      }
      case "expect":
        this.asserting = true;
        try {
          this.need(stmt.expr, scope, BOOL);
        } finally {
          this.asserting = false;
        }
        return;
      case "session":
        scope.set(stmt.name, ID);
        return;
      case "database": {
        const secret = this.prog.secrets.find((item) => item.name === stmt.name);
        if (!secret) this.err(stmt.span, `${stmt.name} is not a connection of this program`);
        else if (secret.source !== "sqlite") this.err(stmt.span, `${stmt.name} is a database of ${secret.source}, and a test gives a database of SQLite`, "test with a connection of SQLite, or with connect(\"memory://...\")");
        return;
      }
      case "tell": {
        this.organisation(stmt.in, scope);
        const screen = stmt.op === "go" ? this.prog.screens.get(stmt.arg) : undefined;
        if (screen) this.callArgs(stmt.arg, screen.params, stmt.args, scope, stmt.span);
        else for (const arg of stmt.args) {
          const got = this.expr(arg, scope);
          if (stmt.op === "download" && !fits(got, TEXT)) this.err(arg.span, `a download is Text, found ${show(got)}`);
        }
        return;
      }
      default:
        return;
    }
  }

  private hasResult(body: Stmt[]): boolean {
    return anyStmt(body, (stmt) => stmt.k === "result");
  }

  // `x is some(found)` names what x holds, for the rest of an `and` and for the block the condition guards.
  private bindPattern(cond: SExpr, scope: Scope) {
    if (cond.k === "is" && cond.pattern.k === "some" && cond.pattern.name) {
      const subject = this.expr(cond.a, scope);
      scope.set(cond.pattern.name, subject.k === "opt" ? withMarks(subject.of, [subject]) : ANY);
    } else if (cond.k === "binop" && cond.op === "and") {
      this.bindPattern(cond.a, scope);
      this.bindPattern(cond.b, scope);
    }
  }

  private condition(cond: SExpr, scope: Scope) {
    const got = this.expr(cond, scope);
    if (got.k === "opt" || got.k === "any" || got.k === "bool") return;
    this.err(cond.span, `a condition is a Bool, found ${show(got)}`);
  }

  private need(expr: SExpr, scope: Scope, want: Ty) {
    const got = this.expr(expr, scope);
    // An Option tested as it stands is a test of whether it holds anything.
    if (want.k === "bool" && got.k === "opt") return;
    if (!fits(got, want)) this.err(expr.span, `expected ${show(want)}, found ${show(got)}`);
  }

  // A path that is written names a row that is there or is made by it: each row it reads by index is the row, and
  // not an Option, so a field that is an Option itself is written as one.
  private path(path: Path, scope: Scope, span: Span, writing = false): Ty {
    let t = scope.get(path.root) ?? this.shared.get(path.root);
    if (!t) {
      this.errName(path.span, `unknown name ${path.root}`, path.root, this.namesIn(scope));
      return ANY;
    }
    for (const step of path.steps) {
      if (step.k === "index") {
        const key = this.expr(step.i, scope);
        t = this.indexed(t, key, step.i.span, step === path.steps[0] && this.isShared(path.root, scope) ? path.root : null);
        if (writing && t.k === "opt") t = t.of;
      } else {
        step.rec = this.fieldRecord(t);
        t = this.fieldOf(t, step.name, step.at ?? span);
      }
    }
    return t;
  }

  private write(stmt: Stmt & { k: "write" }, scope: Scope) {
    const got = this.expr(stmt.expr, scope);
    const steps = stmt.path.steps;
    let want: Ty;
    if (steps.length === 0) {
      want = scope.get(stmt.path.root) ?? this.shared.get(stmt.path.root) ?? ANY;
      if (!scope.has(stmt.path.root) && !this.shared.has(stmt.path.root)) this.errName(stmt.path.span, `unknown name ${stmt.path.root}`, stmt.path.root, this.shared.keys());
    } else {
      want = this.path(stmt.path, scope, stmt.span, true);
    }
    // What is written into a value is its value now, and a copy of it may be old.
    const into = stmt.path.root;
    if (this.shared.get(into)?.sources?.has(into) && (got.copies?.has(into) || got.copies?.has(ANY_SOURCE))) {
      this.err(stmt.span, got.copies?.has(into) ? `a replica of ${into} is not written into ${into}` : `a copy that may be old is not written into ${into}`, "a replica may be old; the current value is written from what is current");
    }
    if (got.k === "secret") this.err(stmt.expr.span, "a secret cannot be stored");
    else if (!fits(got, want)) {
      // A value that may be missing, where what is inside it would do, is tested first.
      const help = got.k === "opt" && want.k !== "opt" && fits(got.of, want) ? "it may be missing: test it with is some(found) first, and write found" : undefined;
      this.err(stmt.expr.span, `${this.describe(stmt.path)} is ${show(want)}, found ${show(got)}`, help);
    }
  }

  private describe(path: { root: string; steps: Array<{ k: "field"; name: string; at?: Span } | { k: "index"; i: SExpr }> }): string {
    return path.root + path.steps.map((step) => (step.k === "field" ? `.${step.name}` : "[...]")).join("");
  }

  // `as anna in acme`, `go Projects() in id`: the organisation a call runs in, or a screen opens in, an Id of one, in
  // a program with a tenant.
  private organisation(place: SExpr | undefined, scope: Scope) {
    if (!place) return;
    if (!this.prog.tenant) this.err(place.span, "in names an organisation, and the program keeps none apart", "tenant Company members Member");
    this.need(place, scope, ID);
  }

  private callStmt(stmt: Stmt & { k: "call" }, scope: Scope) {
    this.organisation(stmt.in, scope);
    const effect = this.prog.effects.get(stmt.name);
    if (effect) {
      this.callArgs(stmt.name, effect.params, stmt.args, scope, stmt.span);
      return;
    }
    const gate = this.gateCalls.get(stmt.name);
    if (gate) {
      this.callArgs(stmt.name, gate.params, stmt.args, scope, stmt.span);
      return;
    }
    for (const arg of stmt.args) this.expr(arg, scope);
    this.errName(stmt.span, `unknown effect ${stmt.name}`, stmt.name, this.prog.effects.keys());
  }

  private after(stmt: Stmt & { k: "after" }, scope: Scope) {
    if (stmt.exec) this.exec(stmt, stmt.exec.conn, scope);
    else this.callEffect(stmt.name, stmt.args, scope, stmt.span, "after");
    if (stmt.key) {
      // A key is written in the log as text, and only these kinds are: a field of a for's item may be another.
      const key = this.expr(stmt.key, scope);
      if (key.k !== "any" && key.k !== "text" && key.k !== "int" && key.k !== "id") this.err(stmt.key.span, `a crossing key is a Text, an Int, or an Id, found ${show(key)}`);
    }
    if (stmt.then) this.callEffect(stmt.then.name, stmt.then.args, scope, stmt.span, "then");
    if (stmt.compensate) {
      this.callEffect(stmt.compensate.name, stmt.compensate.args, scope, stmt.span, "else");
    }
  }

  // A write to a database: a connection, a statement that is a literal, and parameters a database takes.
  private exec(stmt: Stmt & { k: "after" }, conn: string, scope: Scope) {
    const secret = this.prog.secrets.find((item) => item.name === conn);
    const [sql, ...params] = stmt.args;
    if (!secret || !isDatabase(secret.source)) {
      this.err(stmt.span, `${conn} is a secret, and only a connection to a database is written`, `secret ${conn} = postgres(env("..."))`);
    }
    if (!sql || sql.k !== "text") {
      this.err(stmt.span, "a write is a literal statement, and its parameters stay separate", `after 0.ms ${conn}.exec("insert into t (a) values ($1)", a) key a else failed(a)`);
      for (const arg of stmt.args) this.expr(arg, scope);
      return;
    }
    this.expr(sql, scope);
    if (secondStatement(sql.s) >= 0) this.err(sql.span, "a write is one statement, and a ; starts another", "send each statement as a write of its own, each with its key");
    if (/^\s*(select|with)\b/i.test(sql.s)) this.err(sql.span, "exec writes, and a select is a query", `${conn}.query[Row]("${sql.s.trim().slice(0, 30)}...")`);
    this.sqlParams(params, scope);
  }

  // What a statement of a database takes as a parameter: a number, a text, a truth, an amount, an Id, a Time, a tag,
  // or an Option of one, which is NULL when it is none.
  private sqlParams(params: SExpr[], scope: Scope) {
    const takes = (t: Ty): boolean => ["any", "int", "text", "bool", "money", "id", "time", "tag"].includes(t.k) || (t.k === "opt" && takes(t.of));
    for (const param of params) {
      const t = this.expr(param, scope);
      if (!takes(t)) this.err(param.span, `a ${show(t)} is not a parameter of a statement`, "a parameter is an Int, a Text, a Bool, an amount, an Id, a Time, a tag, or an Option of one");
    }
  }

  private callArgs(name: string, all: { name: string; type: SType; secret?: boolean }[], args: SExpr[], scope: Scope, span: Span) {
    // A secret parameter is given by the server, so a call does not pass it.
    const params = all.filter((param) => !param.secret);
    if (args.length !== params.length) {
      for (const arg of args) this.expr(arg, scope);
      this.err(span, `${name} takes ${params.length} ${params.length === 1 ? "argument" : "arguments"}, found ${args.length}`);
      return;
    }
    const effect = this.prog.effects.has(name);
    params.forEach((param, i) => {
      const got = this.expr(args[i]!, scope);
      const want = this.declared(param.type);
      if (!fits(got, want)) this.err(args[i]!.span, `${param.name} of ${name} is ${show(want)}, found ${show(got)}`);
      // An effect takes a copy that may be old only where its parameter says so, which is how it knows.
      else if (effect && got.copies?.size && !want.copies?.size) {
        this.err(args[i]!.span, `${param.name} of ${name} is ${show(want)}, and this is ${showMarked(got)}, a copy that may be old`, `take it as one: ${param.name}: Replica[${showType(param.type)}]`);
      }
    });
  }

  // ---- expressions

  expr(e: SExpr, scope: Scope): Ty {
    let t = this.kindOf(e, scope);
    // A value made from others came from what they came from, and a pure's from what it reads too.
    const from: Marks[] = childExprs(e).map((child) => this.prog.types.get(child) ?? {});
    if ((e.k === "call" || e.k === "preview") && this.prog.pures.has(e.name)) {
      for (const name of pureReads(this.prog, e.name)) from.push(marksOfShared(this.prog, name));
      // What a pure reads of a person itself, from a row it reads or one it is given.
      if (this.pureMarks(e.name).personal) from.push({ personal: "other" });
    }
    t = withMarks(t, from);
    // What `declassify` publishes is of many people, and no one's.
    if (e.k === "declassify") t = unpersonal(t);
    this.prog.types.set(e, t);
    return t;
  }

  // A hole of a text shows one value as words: a number, a text, a yes or no, an amount, a time, a tag, or an Id.
  // A value that may be missing is tested first, and a list or a record is shown field by field.
  private shown(e: SExpr, scope: Scope) {
    const t = this.expr(e, scope);
    if (t.k === "opt") this.err(e.span, `${show(t)} may be missing, and a text shows a value`, "test it with is some(name), and show the name");
    else if (t.k === "list" || t.k === "rec") this.err(e.span, `a text shows a value, and this is ${show(t)}`, "show one of its fields");
    else if (t.k === "secret") this.err(e.span, "a secret is never shown");
  }

  // The record that a field is read from, kept on the field so that whether it is personal is a fact of that record.
  private fieldRecord(t: Ty): string | undefined {
    const inner = t.k === "opt" ? t.of : t;
    return inner.k === "rec" ? inner.name : undefined;
  }

  private kindOf(e: SExpr, scope: Scope): Ty {
    switch (e.k) {
      case "int":
        return INT;
      case "text":
        return TEXT;
      case "interp":
        for (const part of e.parts) if (part.k === "expr") this.shown(part.e, scope);
        return TEXT;
      case "bool":
        return BOOL;
      case "money":
        return { k: "money", cur: e.cur };
      case "currency": {
        const a = this.expr(e.a, scope);
        if (!fits(a, INT)) this.err(e.a.span, `a money suffix follows an Int, found ${show(a)}`);
        return { k: "money", cur: e.cur };
      }
      case "none":
        return { k: "opt", of: ANY };
      case "some":
        return { k: "opt", of: this.expr(e.value, scope) };
      case "pending":
        return BOOL;
      case "refusal":
        if (!this.prog.effects.has(e.name)) this.errName(e.span, `unknown effect ${e.name}`, e.name, this.prog.effects.keys());
        return { k: "opt", of: TEXT };
      case "offline":
        return BOOL;
      case "phrase":
        // Each argument is shown in a hole, as a text shows it.
        for (const arg of e.args) this.shown(arg, scope);
        return TEXT;
      case "forgotten":
        this.expr(e.subject, scope);
        return BOOL;
      case "related":
        return this.related(e, scope);
      case "declassify":
        return this.expr(e.expr, scope);
      case "name":
        return this.name(e, scope);
      case "unop": {
        const a = this.expr(e.a, scope);
        if (e.op === "not") {
          if (!(a.k === "any" || a.k === "bool" || a.k === "opt")) this.err(e.a.span, `not wants a Bool, found ${show(a)}`);
          return BOOL;
        }
        // A refund is an amount below zero, as `-75 eur`.
        if (a.k === "money") return a;
        if (!fits(a, INT)) this.err(e.a.span, `a minus wants an Int or an amount, found ${show(a)}`);
        return INT;
      }
      case "binop":
        return this.binop(e, scope);
      case "field": {
        const base = this.expr(e.a, scope);
        e.rec = this.fieldRecord(base);
        const ty = this.fieldOf(base, e.name, e.at ?? e.span);
        // A personal field may be forgotten, and is then read as the empty value of its kind.
        const personal = e.rec ? this.prog.records.get(e.rec)?.fields.find((item) => item.name === e.name)?.personal : undefined;
        const blank = personal ? blankOf(ty, e.span) : undefined;
        if (blank) e.blank = blank;
        // A personal field of a row is its subject's, someone the effect does not know to be the caller.
        return personalAccess(this.prog, e.rec, e.name) ? withMarks(ty, [{ personal: "other" }]) : ty;
      }
      case "index":
        return this.indexed(this.expr(e.a, scope), this.expr(e.i, scope), e.i.span, e.a.k === "name" && this.isShared(e.a.n, scope) ? e.a.n : null);
      case "list": {
        let of: Ty = ANY;
        for (const x of e.xs) {
          const t = this.expr(x, scope);
          const joined = join(of, t);
          if (!joined) this.err(x.span, `a list holds ${show(of)}, found ${show(t)}`);
          else of = joined;
        }
        return { k: "list", of };
      }
      case "is":
        return this.isTest(e, scope);
      case "if": {
        this.condition(e.cond, scope);
        const inner = new Map(scope);
        this.bindPattern(e.cond, inner);
        const a = this.expr(e.then, inner);
        const b = this.expr(e.else, scope);
        const joined = join(a, b);
        if (!joined) this.err(e.else.span, `the branches of an if are ${show(a)} and ${show(b)}`);
        return joined ?? ANY;
      }
      case "fold": {
        const list = this.expr(e.list, scope);
        const init = this.expr(e.init, scope);
        const item = this.itemOf(list, e.list.span);
        const inner = new Map(scope);
        inner.set(e.acc, init);
        inner.set(e.item, item);
        const body = this.expr(e.body, inner);
        if (!fits(body, init) && !fits(init, body)) this.err(e.body.span, `a fold starts from ${show(init)} and goes on with ${show(body)}`);
        return init.k === "any" ? body : init;
      }
      case "map": {
        const list = this.expr(e.list, scope);
        const inner = new Map(scope);
        inner.set(e.item, this.itemOf(list, e.list.span));
        const body = this.expr(e.body, inner);
        if (e.where) this.need(e.where, inner, BOOL);
        if (e.agg === "count") {
          if (!fits(body, BOOL)) this.err(e.body.span, `count counts the rows for which its body is true, and it is ${show(body)}`);
          return INT;
        }
        if (e.agg === "first" || e.agg === "last") {
          const item = this.itemOf(list, e.list.span);
          if (!fits(body, BOOL)) this.err(e.body.span, `${e.agg} finds a row for which its body is true, and it is ${show(body)}`, `${e.agg}(rows) { r in r.state == Waiting } by turn`);
          if (e.by) {
            const by = this.fieldOf(item, e.by, e.span);
            const plain = by.k === "opt" ? by.of : by;
            if (!ORDERED.has(plain.k) || by.k === "opt") this.err(e.span, `${e.agg} orders by a field that is an Int, an amount, a Time, or a Text, and ${e.by} is ${show(by)}`);
          }
          return { k: "opt", of: item };
        }
        if (e.agg === "mean") {
          if (body.k !== "any" && body.k !== "int" && body.k !== "money") this.err(e.body.span, `mean is of Int or Money, and this is ${show(body)}`);
          // There is no mean of no rows.
          return { k: "opt", of: body };
        }
        if (e.agg === "sum") {
          const start = e.init ? this.expr(e.init, scope) : INT;
          if (body.k !== "any" && body.k !== "int" && body.k !== "money") this.err(e.body.span, `sum adds Int or Money, and this is ${show(body)}`);
          if (!fits(body, start)) this.err(e.body.span, `a sum starts from ${show(start)} and adds ${show(body)}`, body.k === "money" ? "give it a start: sum(rows, 0 eur) { r in r.total }" : undefined);
          return start;
        }
        return { k: "list", of: body };
      }
      case "record":
        return this.record(e, scope);
      case "call":
        return this.call(e, scope);
      case "preview":
        return this.pureCall(e.name, e.args, scope, e.span);
      case "method":
        return this.method(e, scope);
    }
  }

  private name(e: SExpr & { k: "name" }, scope: Scope): Ty {
    const found = scope.get(e.n);
    if (found) return found;
    // The body being typed is a pure's, which reads its arguments and the shared state only.
    if (this.at.startsWith("pure ")) {
      const outer = this.globals().get(e.n);
      if (outer) {
        this.err(e.span, `a pure reads its arguments and the shared state, and not ${e.n}`, "give it to the pure as an argument");
        return outer;
      }
      if (this.prog.secrets.some((secret) => secret.name === e.n)) {
        this.err(e.span, `a pure reads its arguments and the shared state, and not the secret ${e.n}`, "read the secret in an effect");
        return SECRET;
      }
    }
    const tag = this.prog.tags.get(e.n);
    if (tag) return { k: "tag", of: tag };
    if (e.n === "Id") return ANY;
    // `Int` names the kind only in `Int.parse(text)`, which method() reads.
    if (e.n === "Int") {
      this.err(e.span, "Int is a kind, and is not a value; Int.parse(text) reads one", "Int.parse(typed)");
      return ANY;
    }
    if (this.prog.secrets.some((secret) => secret.name === e.n)) return SECRET;
    if (this.prog.flows.has(e.n)) {
      this.err(e.span, `${e.n} is a flow, which a screen's template reads`, `read it in the template, first(${e.n}) { r in ... }; an effect or a pure of the program reads the collection ${this.prog.flows.get(e.n)!.collection}, and a pure of a view is given the rows it reads`);
      return { k: "list", of: ANY };
    }
    if (this.open) return ANY;
    this.errName(e.span, `unknown name ${e.n}`, e.n, this.namesIn(scope));
    return ANY;
  }

  private itemOf(list: Ty, span: Span): Ty {
    if (list.k === "list") return withMarks(list.of, [list]);
    if (list.k !== "any") this.err(span, `expected a List, found ${show(list)}`);
    return ANY;
  }

  private fieldOf(t: Ty, name: string, span: Span): Ty {
    if (t.k === "any") return ANY;
    // The field of a row that may be missing may be missing. In an `expect` it is read as the field of a
    // row that is there, because a row that is not there is a failed assertion, which is what the line says.
    if (t.k === "opt") {
      const inner = this.fieldOf(t.of, name, span);
      return this.asserting || inner.k === "opt" ? inner : { k: "opt", of: inner };
    }
    if (t.k === "rec") {
      const found = this.fieldType(t.name, name);
      if (!found) {
        this.errName(span, `${t.name} has no field ${name}`, name, this.fieldsOf(t.name));
        return ANY;
      }
      return found;
    }
    this.err(span, `${show(t)} has no field ${name}`);
    return ANY;
  }

  // A list of records is read by the id of a row, which is an Id. A list of anything else is read by position, and
  // only when it is not shared: the positions of a shared list move when someone else writes it.
  private indexed(t: Ty, key: Ty, span: Span, shared: string | null): Ty {
    if (t.k === "any") return { k: "opt", of: ANY };
    if (t.k !== "list") {
      this.err(span, `${show(t)} is not indexed`);
      return ANY;
    }
    if (t.of.k === "rec" || (t.of.k === "any" && shared)) {
      // An `Option[Id]`, as `ids[0]`, is an Id that may be missing: it is named first, and the row read by the name.
      const help = key.k === "opt" && (key.of.k === "id" || key.of.k === "any") ? "it may be missing: name it first, if ids[0] is some(id) { ... rows[id] ... }" : "positions move when a row is added or dropped; find the row by its id";
      if (!(key.k === "any" || key.k === "id")) this.err(span, `${shared ?? "a list of rows"} is read by the id of a row, an Id, and this is ${show(key)}`, help);
    } else if (shared) {
      this.err(span, `${shared} is shared, and a position in it moves when someone else writes it`, "keep the values as rows with an id, and find one by its id");
    } else if (t.of.k !== "any" && !(key.k === "any" || key.k === "int")) {
      this.err(span, `a list is read by a position, an Int, and this is ${show(key)}`);
    }
    return { k: "opt", of: t.of };
  }

  // Whether a name is the shared state, and not a local of the same name.
  private isShared(name: string, scope: Scope): boolean {
    const declared = this.shared.get(name);
    return declared !== undefined && scope.get(name) === declared;
  }

  private binop(e: SExpr & { k: "binop" }, scope: Scope): Ty {
    const a = this.expr(e.a, scope);
    let right = scope;
    if (e.op === "and") {
      right = new Map(scope);
      this.bindPattern(e.a, right);
    }
    const b = this.expr(e.b, right);
    const op = e.op;
    // A copy that may be old is never taken for the value it copies: no operator has one on one side and that value,
    // as it is now, on the other. A test may compare them, since it says what the program should have done.
    const mixed = op === "and" || op === "or" || this.at.startsWith("test ") ? null : mixedSource(a, b) ?? mixedSource(b, a);
    if (mixed) {
      const verb = op === "==" || op === "!=" || ORDER.has(op) ? "compared" : "combined";
      const copy = mixed.copy === ANY_SOURCE ? "a copy that may be old" : [...this.prog.shared.values()].find((item) => item.replicaOf === mixed.source)?.name ?? "a replica";
      this.err(e.span, mixed.copy === ANY_SOURCE ? `${copy} is not ${verb} with ${mixed.source}` : `${copy} is a replica of ${mixed.source}, and it is not ${verb} with it`, "a replica may be old; read the current value, or keep to the copy");
    }
    if (a.k === "secret" || b.k === "secret") {
      this.err(e.span, `a secret is not ${op === "==" || op === "!=" ? "compared" : "combined"}`, "compare a text with a secret by secret.verify(text)");
      return op === "==" || op === "!=" || ORDER.has(op) ? BOOL : ANY;
    }
    if (op === "and" || op === "or") {
      for (const [side, t] of [[e.a, a], [e.b, b]] as const) {
        if (!(t.k === "any" || t.k === "bool" || t.k === "opt")) this.err(side.span, `${op} wants a Bool, found ${show(t)}`);
      }
      return BOOL;
    }
    if (op === "==" || op === "!=") {
      if (a.k === "opt" || b.k === "opt") {
        this.err(e.span, "an Option is tested with `is some` or `is none`, or named with `is some(found)`");
        return BOOL;
      }
      if (!fits(a, b) && !fits(b, a)) this.err(e.span, `cannot compare ${show(a)} with ${show(b)}`);
      // Two values compared whole are compared in all they hold, a personal field too.
      return carriesPersonal(this.prog, a) || carriesPersonal(this.prog, b) ? withMarks(BOOL, [{ personal: "other" }]) : BOOL;
    }
    if (a.k === "any" || b.k === "any") {
      // The other side says what the result is, as far as it can.
      const known = a.k === "any" ? b : a;
      if (ORDER.has(op)) return BOOL;
      if (op === "%") return INT;
      if (known.k === "int" || known.k === "text" || known.k === "money") return known;
      return ANY;
    }
    if (a.k === "opt" || b.k === "opt") {
      this.err(e.span, `${show(a.k === "opt" ? a : b)} may be missing: test it with \`is some\` first`);
      return ORDER.has(op) ? BOOL : ANY;
    }
    if (ORDER.has(op)) {
      if (a.k === "int" && b.k === "int") return BOOL;
      if (a.k === "time" && b.k === "time") return BOOL;
      if (a.k === "money" && b.k === "money" && fits(a, b)) return BOOL;
      this.err(e.span, `cannot order ${show(a)} and ${show(b)}`);
      return BOOL;
    }
    if (a.k === "int" && b.k === "int" && (op === "+" || op === "-" || op === "*" || op === "/" || op === "%")) return INT;
    // A Time moves by an Int of milliseconds, and two Times are that many milliseconds apart.
    if (a.k === "time" && b.k === "int" && (op === "+" || op === "-")) return TIME;
    if (a.k === "int" && b.k === "time" && op === "+") return TIME;
    if (a.k === "time" && b.k === "time" && op === "-") return INT;
    if (a.k === "money" && b.k === "money" && (op === "+" || op === "-")) {
      if (!fits(a, b)) this.err(e.span, `cannot ${op === "+" ? "add" : "subtract"} ${show(a)} and ${show(b)}`);
      return a.cur ? a : b;
    }
    if (a.k === "money" && b.k === "int" && op === "*") return a;
    if (a.k === "text" && b.k === "text" && op === "+") return TEXT;
    // Two lists of one kind are one list, the first then the second: `cart.lines + [line]`.
    if (a.k === "list" && b.k === "list" && op === "+") {
      if (!fits(a, b) && !fits(b, a)) this.err(e.span, `cannot add ${show(a)} and ${show(b)}`);
      return a.of.k === "any" ? b : a;
    }
    if ((a.k === "money" || b.k === "money") && (op === "/" || op === "%")) {
      this.err(e.span, "money cannot be divided");
      return a;
    }
    this.err(e.span, `cannot ${op} ${show(a)} and ${show(b)}`);
    return ANY;
  }

  // `who in row.members as Owner`: a person, and a row of the relation's record or its Id; each role is a tag of the
  // enum of the rows' role. What it reads is the relation's collection, which check/relation.ts wrote on it.
  private related(e: SExpr & { k: "related" }, scope: Scope): Ty {
    const relation = this.prog.relations.get(e.relation);
    const who = this.expr(e.who, scope);
    if (!fits(who, ID)) this.err(e.who.span, `who is in a relation is a person, an Id, and this is ${show(who)}`);
    const row = this.expr(e.row, scope);
    if (!relation) return BOOL;
    const of = relation.record.slice(relation.record.lastIndexOf(".") + 1);
    if (!fits(row, ID) && !(row.k === "rec" && row.name === relation.record)) {
      this.err(e.row.span, `${of.slice(0, 1).toLowerCase()}${of.slice(1)}.${e.relation.slice(e.relation.lastIndexOf(".") + 1)} reads a ${of} or its Id, and this is ${show(row)}`);
    }
    if (!e.roles) return BOOL;
    const rows = this.prog.records.get(this.prog.shared.get(relation.collection)?.type?.arg?.name ?? "");
    const role = relation.role ? rows?.fields.find((field) => field.name === relation.role) : undefined;
    if (!role) {
      this.err(e.span, `the rows of ${relation.collection} have no role, so as asks for none`, `add role: Role to the record of ${relation.collection}, or remove as`);
      return BOOL;
    }
    for (const name of e.roles) {
      if (this.prog.tags.get(name) !== role.type.name) this.errName(e.span, `${name} is not a role of ${relation.collection}, which are the tags of ${role.type.name}`, name, this.prog.enums.get(role.type.name)?.tags ?? []);
    }
    return BOOL;
  }

  private isTest(e: SExpr & { k: "is" }, scope: Scope): Ty {
    const subject = this.expr(e.a, scope);
    const pattern: Pattern = e.pattern;
    if (pattern.k === "tag") {
      const enumName = this.prog.tags.get(pattern.name);
      const inner = subject.k === "opt" ? subject.of : subject;
      if (inner.k === "tag" && inner.of && enumName && inner.of !== enumName) this.err(e.span, `${pattern.name} is a tag of ${enumName}, and this is ${inner.of}`);
      else if (inner.k !== "any" && inner.k !== "tag") this.err(e.span, `${show(subject)} is not a tag`);
      return BOOL;
    }
    if (subject.k !== "any" && subject.k !== "opt") this.err(e.span, `\`is ${pattern.k}\` asks of an Option, found ${show(subject)}`);
    return BOOL;
  }

  private record(e: SExpr & { k: "record" }, scope: Scope): Ty {
    const record = this.prog.records.get(e.name);
    if (!record) {
      for (const field of e.fields) this.expr(field.value, scope);
      this.errName(e.span, `unknown record ${e.name}`, e.name, this.prog.records.keys());
      return ANY;
    }
    const seen = new Set<string>();
    for (const field of e.fields) {
      const got = this.expr(field.value, scope);
      const declared = record.fields.find((item) => item.name === field.name);
      if (!declared) {
        this.errName(field.at ?? field.value.span, `${e.name} has no field ${field.name}`, field.name, record.fields.map((item) => item.name));
        continue;
      }
      if (seen.has(field.name)) this.err(field.value.span, `${field.name} is given twice`);
      seen.add(field.name);
      const want = this.declared(declared.type);
      if (!fits(got, want)) this.err(field.value.span, `${field.name} of ${e.name} is ${show(want)}, found ${show(got)}`);
    }
    // A migration carries the field the compiler adds, the organisation of a row, from the row before (journal.ts).
    const missing = record.fields.filter((field) => !seen.has(field.name) && !(field.implicit && this.migrating)).map((field) => field.name);
    if (missing.length) this.err(e.span, `${e.name} needs ${missing.join(", ")}`);
    return { k: "rec", name: e.name };
  }

  private call(e: SExpr & { k: "call" }, scope: Scope): Ty {
    this.organisation(e.in, scope);
    const message = this.prog.messages.get(e.name);
    if (message) {
      const given = e.args.map((arg) => this.expr(arg, scope));
      if (e.args.length === 1) {
        // A row that may be missing is what an index gives, and the message is made of it when it is there.
        const row = given[0]!.k === "opt" ? given[0]!.of : given[0]!;
        if (!fits(row, { k: "rec", name: message.of })) this.err(e.args[0]!.span, `message ${e.name} is made from ${message.of}, found ${show(given[0]!)}`);
      }
      return { k: "rec", name: e.name };
    }
    if (e.name === "append") {
      if (e.args.length !== 2) {
        this.err(e.span, `append takes a list and a value, found ${e.args.length} ${e.args.length === 1 ? "argument" : "arguments"}`);
        return ANY;
      }
      const list = this.expr(e.args[0]!, scope);
      const item = this.expr(e.args[1]!, scope);
      const of = this.itemOf(list, e.args[0]!.span);
      if (!fits(item, of)) this.err(e.args[1]!.span, `a list of ${show(of)} cannot take ${show(item)}`);
      return list.k === "list" ? list : { k: "list", of: item };
    }
    // `min(a, b)` and `max(a, b)`: two numbers, amounts of one currency, times, or texts, of the same kind.
    // Neither a pure nor an effect can take these names.
    if (e.name === "min" || e.name === "max") {
      const args = e.args.map((arg) => this.expr(arg, scope));
      if (args.length !== 2) {
        this.err(e.span, `${e.name} takes two values, found ${args.length}`, `${e.name}(a, b)`);
        return ANY;
      }
      const [a, b] = args as [Ty, Ty];
      if (!ORDERED.has(a.k) || !fits(a, b) || !fits(b, a)) this.err(e.span, `${e.name} takes two Ints, two amounts of one currency, two Times, or two Texts, found ${show(a)} and ${show(b)}`);
      return a.k === "any" ? b : a;
    }
    const effect = this.prog.effects.get(e.name);
    if (effect) {
      // An effect runs as a line, which commits or not; inside an expression it would run in the middle of one.
      if (this.letCall !== e && !this.open) this.err(e.span, `${e.name} is an effect, and it is called on a line of its own`, `let x = ${e.name}(...), and use x`);
      this.callArgs(e.name, effect.params, e.args, scope, e.span);
      return this.results.get(e.name) ?? ANY;
    }
    return this.pureCall(e.name, e.args, scope, e.span);
  }

  private pureCall(name: string, args: SExpr[], scope: Scope, span: Span): Ty {
    const pure = this.prog.pures.get(name);
    if (!pure) {
      for (const arg of args) this.expr(arg, scope);
      this.errName(span, `unknown pure ${name}`, name, this.prog.pures.keys());
      return ANY;
    }
    this.callArgs(name, pure.params, args, scope, span);
    return this.declared(pure.ret);
  }

  // A call to a model, `helper.ask(prompt)`, or to a service over HTTP, `crm.get(path)` and `crm.post(path, value)`,
  // which the value is sent to as JSON. Each answers a Text, which is what the other system said, shown as text and
  // never run; it holds what it was given, so it is a person's when what was sent is (expr, by its marks).
  private outsideCall(e: SExpr & { k: "method" }, secret: { name: string; source: string }, args: Ty[]): Ty {
    const name = secret.name;
    // `crm.get[Order](path)` reads the answer as JSON as the kind it names: a record, a list, an Option, or a value,
    // with records and lists inside.
    const answer = (): Ty => {
      if (!e.kind) return TEXT;
      this.answerKind(e.kind, new Set());
      return this.declared(e.kind);
    };
    if (secret.source === "model") {
      if (e.name !== "ask") this.err(e.span, `${name} is a model, and a model is asked: ${name}.ask(prompt)`);
      else if (args.length !== 1 || !fits(args[0]!, TEXT)) this.err(e.span, "ask takes the Text the model is asked", `${name}.ask("Summarize: {text}")`);
      return answer();
    }
    if (e.name === "get") {
      if (args.length !== 1 || !fits(args[0]!, TEXT)) this.err(e.span, "get takes the path asked for, a Text", `${name}.get("/orders/{id}")`);
    } else if (e.name === "post") {
      if (args.length !== 2 || !fits(args[0]!, TEXT)) this.err(e.span, "post takes the path and the value it sends", `${name}.post("/tickets", ticket)`);
      else if (args[1]!.k === "secret") this.err(e.args[1]!.span, "a secret is never sent");
    } else this.err(e.span, `${name} is a service over HTTP, and is asked by get or post`, `${name}.get("/path") or ${name}.post("/path", value)`);
    return answer();
  }

  // A kind an answer of JSON is read as: what a value holds, a record of such kinds, or a list or an Option of one.
  private answerKind(kind: SType, seen: Set<string>): void {
    if ((kind.name === "Option" || kind.name === "List") && kind.arg) return this.answerKind(kind.arg, seen);
    if (["Int", "Text", "Bool", "Money", "Id", "Time"].includes(kind.name) || this.prog.enums.has(kind.name)) return;
    const record = this.prog.records.get(kind.name);
    if (!record) {
      this.err(kind.span, `an answer is read as a record, a list, an Option, or a value, and ${kind.name} is not one`);
      return;
    }
    if (seen.has(record.name)) return;
    seen.add(record.name);
    for (const field of record.fields) this.answerKind(field.type, seen);
  }

  // The kind of a query's rows: a record whose fields a column can hold, each an Int, a Text, a Bool, an amount, an
  // Id, a Time, a tag of an enum, or an Option of one. Each row is checked against it when it comes.
  private queryRow(kind: SType): Ty {
    const record = this.prog.records.get(kind.name);
    if (!record) {
      this.err(kind.span, `the rows of a query are read as a record, and ${kind.name} is not one`);
      return ANY;
    }
    const column = (type: SType): boolean => {
      if (type.name === "Option") return !!type.arg && type.arg.name !== "Option" && column(type.arg);
      return ["Int", "Text", "Bool", "Money", "Id", "Time"].includes(type.name) || this.prog.enums.has(type.name);
    };
    for (const field of record.fields) {
      if (!column(field.type)) this.err(kind.span, `${field.name} of ${record.name} cannot be a column of a row`, "a row holds an Int, a Text, a Bool, an amount, an Id, a Time, a tag, or an Option of one");
    }
    return this.declared(kind);
  }

  private method(e: SExpr & { k: "method" }, scope: Scope): Ty {
    if (e.recv.k === "name" && e.recv.n === "Id" && e.name === "new") {
      for (const arg of e.args) this.expr(arg, scope);
      return ID;
    }
    if (e.recv.k === "name" && e.recv.n === "Id" && !scope.has("Id") && e.name !== "parse") {
      this.err(e.span, `Id has new and parse, and not ${e.name}`, "Id.new(), or Id.parse(text)");
      for (const arg of e.args) this.expr(arg, scope);
      return ANY;
    }
    // `Id.parse(text)`: the identity a text writes in its 32 hex digits, as a person reads theirs, or none.
    if (e.recv.k === "name" && e.recv.n === "Id" && e.name === "parse") {
      const args = e.args.map((arg) => this.expr(arg, scope));
      if (args.length !== 1 || !fits(args[0]!, TEXT)) this.err(e.span, "Id.parse takes the Text to read", "Id.parse(typed)");
      return { k: "opt", of: ID };
    }
    // `Int.parse(text)`: the number a text writes, or none, since a person may type anything.
    if (e.recv.k === "name" && e.recv.n === "Int" && !scope.has("Int")) {
      if (e.name !== "parse") {
        this.err(e.span, `Int has parse, and not ${e.name}`, "Int.parse(text)");
        return ANY;
      }
      const args = e.args.map((arg) => this.expr(arg, scope));
      if (args.length !== 1 || !fits(args[0]!, TEXT)) this.err(e.span, "Int.parse takes the Text to read", "Int.parse(typed)");
      return { k: "opt", of: INT };
    }
    const recv = this.expr(e.recv, scope);
    if (recv.k === "secret" && (e.name === "query" || e.name === "one") && e.args.length > 0) {
      this.expr(e.args[0]!, scope);
      this.sqlParams(e.args.slice(1), scope);
    }
    const args = recv.k === "secret" && (e.name === "query" || e.name === "one") ? [] : e.args.map((arg) => this.expr(arg, scope));
    const outside = recv.k === "secret" && e.recv.k === "name" ? this.prog.secrets.find((item) => item.name === (e.recv as { n: string }).n && (item.source === "model" || item.source === "http")) : undefined;
    if (outside) return this.outsideCall(e, outside, args);
    if (recv.k === "secret") {
      if (e.name === "exec") {
        this.err(e.span, "a write to a database is a message, sent once the event is on disk, and not a value", `after 0.ms ${e.recv.k === "name" ? e.recv.n : "db"}.exec("insert ...", x) key x else failed(x)`);
        return ANY;
      }
      if ((e.name === "query" || e.name === "one") && e.kind) {
        const row = this.queryRow(e.kind);
        return e.name === "query" ? { k: "list", of: row } : { k: "opt", of: row };
      }
      if (e.name === "query") return ANY;
      if (e.name === "verify") {
        if (args.length !== 1 || !fits(args[0]!, TEXT)) this.err(e.span, "verify takes the Text to compare with the secret", "allow pin.verify(code)");
        return BOOL;
      }
      this.err(e.span, `a secret is queried or verified, and ${e.name} is neither`, "db.query(\"select ...\") or pin.verify(text)");
      return ANY;
    }
    if (e.name === "contains") {
      if (!fits(recv, TEXT)) this.err(e.recv.span, `contains is asked of a Text, found ${show(recv)}`);
      return BOOL;
    }
    if (e.name === "of") return INT;
    if (e.name === "short") {
      if (!fits(recv, ID) || args.length) this.err(e.span, `short is asked of an Id, with nothing, found ${show(recv)}`, "text \"{order.id.short()}\"");
      return TEXT;
    }
    const library = recv.k === "any" ? null : LIBRARY[recv.k === "opt" ? "" : recv.k];
    const found = library?.[e.name];
    if (found) {
      const wants = found.args;
      if (args.length !== wants.length) this.err(e.span, `${e.name} takes ${wants.length === 0 ? "nothing" : wants.join(" and ")}, found ${args.length} ${args.length === 1 ? "argument" : "arguments"}`);
      else {
        wants.forEach((want, i) => {
          const ok = want === "Int" ? fits(args[i]!, INT) : want === "Text" ? fits(args[i]!, TEXT) : want === "rounding" ? e.args[i]!.k === "text" && ROUNDINGS.includes((e.args[i] as { s: string }).s) : true;
          if (!ok) this.err(e.args[i]!.span, want === "rounding" ? `${e.name} says how it rounds, as one of ${ROUNDINGS.map((r) => `"${r}"`).join(", ")}` : `${e.name} takes ${wants.join(" and ")}, found ${show(args[i]!)}`, want === "rounding" ? `total.percent(22, "half_even")` : undefined);
        });
      }
      return found.result(recv);
    }
    if (recv.k === "any") return ANY;
    const names = library ? Object.keys(library) : [];
    const kind = show(recv);
    // A slip of the keys in a method has the edit; otherwise the help lists the methods of the kind.
    const near = names.length ? slip(e.span, e.name, names) : {};
    this.err(e.span, names.length ? `${kind} has no method ${e.name}` : `${kind} has no methods`, near.replace ? near.help : names.length ? `the methods of ${kind} are ${names.join(", ")}` : undefined, near.replace);
    return ANY;
  }

  // ---- screens

  private screen(screen: Item & { k: "screen" }) {
    this.screenName = screen.name;
    this.address(screen);
    const scope = this.paramScope(screen.params, this.globals());
    for (const flow of this.prog.flows.values()) {
      const view = this.prog.views.get(flow.view);
      const marks = marksOfShared(this.prog, flow.collection);
      scope.set(flow.name, withMarks({ k: "list", of: withMarks(view && this.prog.records.has(view.of) ? this.rowOf(view) : ANY, [marks]) }, [marks]));
    }
    for (const local of [...screen.locals, ...screen.presence]) this.stmt(local, scope, { effect: null, result: null, out: { result: null } });
    // A total of a flow is the value its expression has over the flow's rows.
    for (const total of this.prog.totals.values()) if (total.screen === screen.name) scope.set(total.name, this.expr(total.expr, scope));
    formResets(screen.ui, screen.locals);
    const keeps = new Map<string, { ty: Ty; presence: boolean }>();
    for (const s of [...screen.locals, ...screen.presence]) {
      if (s.k === "local" || s.k === "presence") keeps.set(s.name, { ty: scope.get(s.name) ?? ANY, presence: s.k === "presence" });
    }
    this.prog.windows.set(screen.name, keeps);
    this.owns = new Map();
    // `presence` is how many windows are there, and for each thing a window puts there, what the others put.
    const name = `presence of ${screen.name}`;
    const others: Record<string, Ty> = { count: INT };
    for (const item of screen.presence) if (item.k === "presence") others[item.name] = { k: "list", of: scope.get(item.name) ?? ANY };
    this.dynamic.set(name, others);
    scope.set("presence", { k: "rec", name });
    if (screen.allow) this.need(screen.allow, scope, BOOL);
    // A screen runs where the window is, and a secret never leaves the server.
    walkUi(screen.ui, (e) => {
      if (e.k === "name" && this.prog.secrets.some((secret) => secret.name === e.n)) this.err(e.span, `${e.n} is a secret, and a screen cannot read it`);
    });
    this.ui(screen.ui, scope);
  }

  // A screen has an address, which a browser shows and keeps: what it takes is written there, so it takes only what
  // an address holds and nothing that is a person's. The address is never one the server answers itself: a screen is
  // named by its file, with a capital letter, and every path of the server starts in lower case.
  private address(screen: Item & { k: "screen" }) {
    for (const param of screen.params) {
      if (param.personal !== undefined || param.secret) {
        this.err(param.span, `screen ${screen.name} takes ${param.name} as ${param.secret ? "a secret" : "personal"}, and a screen's address is kept in the browser's history`, "take the Id of the row it is in, and read it on the screen");
        continue;
      }
      const name = param.type.name;
      if (ADDRESS_KINDS.includes(name) || this.prog.enums.has(name)) continue;
      this.err(param.type.span, `screen ${screen.name} takes ${param.name}: ${showType(param.type)}, and a screen's address holds only an Id, an Int, a Text, a Bool, a Money, or a tag`, `take the Id of the row, and read the row on the screen: ${param.name}: Id`);
    }
  }

  private ui(nodes: Ui[], scope: Scope) {
    for (const node of nodes) {
      switch (node.k) {
        case "text":
          for (const part of node.parts) if (part.k === "expr") this.shown(part.e, scope);
          break;
        case "if": {
          this.condition(node.cond, scope);
          // `if rows[id] is some(row)` names the row for what the branch shows, as it does in an effect.
          const inner = new Map(scope);
          this.bindPattern(node.cond, inner);
          this.ui(node.then, inner);
          this.ui(node.else, scope);
          break;
        }
        case "for": {
          let item: Ty = ANY;
          if (node.source) item = this.itemOf(this.expr(node.source, scope), node.source.span);
          else if (node.flow) {
            const flow = this.prog.flows.get(node.flow);
            if (flow) this.callArgs(node.flow, flow.params, node.args, scope, node.span);
            else for (const arg of node.args) this.expr(arg, scope);
            const listed = scope.get(node.flow);
            item = listed?.k === "list" ? withMarks(listed.of, [listed]) : ANY;
          }
          const inner = new Map(scope);
          inner.set(node.item, item);
          if (node.key) this.expr(node.key, inner);
          this.ui(node.children, inner);
          break;
        }
        case "el": {
          // An attribute shows its holes as a text does.
          for (const attr of node.attrs) for (const part of attr.parts) if (part.k === "expr") this.shown(part.e, scope);
          for (const on of node.on) {
            this.action(on.action, scope);
            if (on.when) {
              const cond = this.expr(on.when, scope);
              if (!fits(cond, BOOL)) this.err(on.when.span, `when takes a Bool, found ${show(cond)}`);
            }
          }
          if (node.model) {
            const kept = this.prog.windows.get(this.screenName)?.get(node.model.name)?.ty ?? this.owns.get(node.model.name);
            if (!kept) this.err(node.model.span, `${node.model.name} is not a local or an own value of screen ${this.screenName}`, "s-model binds an input to one of them");
            else if (fits(kept, INT) && !fits(kept, TEXT)) node.model.kind = "Int";
            else if (!fits(kept, TEXT)) this.err(node.model.span, `${node.model.name} is ${show(kept)}, and an input holds Text or an Int`);
          }
          if (node.scroll && !this.prog.flows.has(node.scroll)) this.errName(node.span, `unknown flow ${node.scroll}`, node.scroll, this.prog.flows.keys());
          this.ui(node.children, scope);
          break;
        }
        case "slot":
          this.ui(node.children, scope);
          break;
        case "given": {
          // What a component is given is of the kind its prop is, where it is given.
          for (const prop of node.props) {
            const got = this.expr(prop.expr, scope);
            const want = this.declared(prop.type);
            if (!fits(got, want)) this.err(prop.expr.span, `${prop.name} of ${node.component} is ${show(want)}, found ${show(got)}`);
          }
          // Its own values are its own: what is inside it reads them, and its actions set them.
          const inner = new Map(scope);
          const outer = this.owns;
          this.owns = new Map(outer);
          for (const own of node.owns) {
            const t = this.expr(own.expr, inner);
            inner.set(own.name, t);
            this.owns.set(own.name, t);
          }
          this.ui(node.children, inner);
          this.owns = outer;
          break;
        }
        case "widget": {
          // A widget is given values the window holds, of the kind its prop is, and gives an event's action only
          // what a window sends, which the server checks as it checks a click's.
          for (const prop of node.props) {
            const got = this.expr(prop.expr, scope);
            const want = this.declared(prop.type);
            if (!fits(got, want)) this.err(prop.expr.span, `${prop.name} of ${node.name} is ${show(want)}, found ${show(got)}`);
          }
          for (const on of node.on) {
            const inner = new Map(scope);
            for (const param of on.params) {
              if (!["Int", "Text", "Bool", "Id"].includes(param.type.name)) this.err(param.span, `${param.name} of the event ${on.event} is ${showType(param.type)}, and a widget gives an Int, a Text, a Bool, or an Id`);
              inner.set(param.name, this.declared(param.type));
            }
            this.action(on.action, inner);
          }
          for (const attr of node.attrs) for (const part of attr.parts) if (part.k === "expr") this.expr(part.e, scope);
          break;
        }
        case "component":
          break;
      }
    }
  }

  private action(action: Action, scope: Scope) {
    if (action.k === "call") {
      this.callEffect(action.name, action.args, scope, action.span, "a button");
    } else if (action.k === "assign") {
      const got = this.expr(action.expr, scope);
      // A button changes what its window keeps, as `=` does in an effect, and nothing else.
      const kept = this.prog.windows.get(this.screenName)?.get(action.name) ?? (this.owns.has(action.name) ? { ty: this.owns.get(action.name)! } : undefined);
      if (!kept) {
        const near = didYouMean(action.name, [...(this.prog.windows.get(this.screenName)?.keys() ?? [])]);
        this.err(action.span, this.prog.shared.has(action.name) ? `${action.name} is shared, and a button does not write shared state` : `${action.name} is not a local or a presence of screen ${this.screenName}`, near ?? "call an effect to change shared state");
      } else if (!fits(got, kept.ty)) this.err(action.expr.span, `${action.name} is ${show(kept.ty)}, found ${show(got)}`);
    } else if (action.k === "go") {
      this.organisation(action.in, scope);
      const screen = this.prog.screens.get(action.name);
      if (screen) this.callArgs(action.name, screen.params, action.args, scope, action.span);
      else {
        for (const arg of action.args) this.expr(arg, scope);
        this.errName(action.span, `unknown screen ${action.name}`, action.name, this.prog.screens.keys());
      }
    }
  }
}

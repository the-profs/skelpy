import { showExpr, showType } from "./show.ts";
import { PREC } from "./prec.ts";
import { readSource } from "./source.ts";
export { PREC } from "./prec.ts";
import { CompileError, CompileErrors, fail, type Span } from "../errors/errors.ts";
import type { Param, Path, Pattern, SExpr, SType } from "./expr.ts";
import { lex, UI_WORDS, type Tok } from "./lexer.ts";
import type { Action, Look, OldUi, Ui } from "./ui.ts";

// A replica an effect reads, and the row when it reads one: `reads catalog[product]`.
export type Read = { name: string; key?: SExpr; span: Span };

export type Stmt =
  | { k: "allow"; expr: SExpr; span: Span }
  | { k: "let"; name: string; expr: SExpr; span: Span }
  | { k: "if"; cond: SExpr; then: Stmt[]; else: Stmt[]; span: Span }
  // `for line in cart.lines limit 20 { ... }`: each of a list the effect holds, at most `limit` of them.
  | { k: "for"; item: string; list: SExpr; limit: number; body: Stmt[]; span: Span }
  | { k: "assign"; name: string; expr: SExpr; span: Span }
  // `files` are the parameters whose values the write puts in a personal field, written by the checker: the log
  // keeps them as the person's whose field it is, so `forget` clears them there too.
  | { k: "write"; path: Path; expr: SExpr; files?: string[]; span: Span }
  | { k: "call"; name: string; args: SExpr[]; as?: string; in?: SExpr; span: Span }
  | { k: "session"; name: string; span: Span }
  | { k: "close"; name: string; span: Span }
  // `database shop "create table ..."` or `database shop from "shop.sql"` in a test: the connection is a new database
  // of SQLite for this test, made by those statements. A file is read beside the test's file when the program loads.
  | { k: "database"; name: string; sql?: string; file?: string; span: Span }
  | { k: "expect"; expr: SExpr; span: Span }
  | { k: "expectFailure"; name: string; span: Span }
  | { k: "expectReject"; text: string; span: Span }
  | { k: "local"; name: string; expr: SExpr; span: Span }
  // `across` shares it with the windows on the screen whatever its arguments, and not only those at the same place.
  | { k: "presence"; name: string; expr: SExpr; span: Span; across?: boolean }
  // A value of one screen or component on the device, which the server never receives (docs/design/views.md).
  | { k: "own"; name: string; expr: SExpr; span: Span }
  // A value a screen or a component works out from what it reads, read only, and worked out again where it is read.
  | { k: "derived"; name: string; expr: SExpr; span: Span }
  | { k: "tell"; op: string; arg: string; args: SExpr[]; in?: SExpr; span: Span }
  | { k: "reject"; text: SExpr; span: Span }
  | { k: "forget"; subject: SExpr; span: Span }
  // `after 0.ms shop.exec("insert ...", a) key k then done(k) else failed(k)` is a write to a database, sent after the
  // commit: `exec` names the connection, a secret parameter of the effect, and the first argument is the statement.
  | { k: "after"; ms: number; name: string; args: SExpr[]; in?: SExpr; key?: SExpr; exec?: { conn: string }; then?: { name: string; args: SExpr[] }; compensate?: { name: string; args: SExpr[] }; span: Span }
  | { k: "stop"; name: string; args: SExpr[]; span: Span }
  | { k: "drop"; path: Path; span: Span }
  | { k: "at"; ms: number; body: Stmt[]; span: Span }
  | { k: "gateCall"; name: string; key: string; body: Stmt[]; span: Span }
  | { k: "result"; expr: SExpr; span: Span }
  | { k: "queueFull"; name: string; body: Stmt[]; span: Span };

// The names the log knew for a declaration, each where it is written.
// `implied` is one the compiler adds itself, for what a package gave a program under the name it used before 0.4.
export type Was = { name: string; span: Span; implied?: boolean }[];

// A field of a view read from a row of a replica, a copy that may be old: `title = catalog[course].title`. `key` is
// a field of the view's row, `field` a field of the replica's.
export type Lookup = { name: string; replica: string; key: string; field: string; span: Span };

// A field of a view that reaches only the window of a person the row names: `note to author`.
// `note to author`: the field reaches the window of the person `author` names. `name to course.teachers`: the people
// the relation `teachers` ties to the row `course` names (check/relation.ts), and the person whose it is.
export type Owned = { name: string; to: string; relation?: string; span: Span };

// A field of a record: whose it is, when it is a person's, what it is kept for, and how long, in ms.
// `implicit`: a field the compiler adds, the organisation a row belongs to (check/tenant.ts), which the program reads
// and does not write.
export type Field = { name: string; type: SType; personal?: string; purposes?: string[]; keep?: number; implicit?: true; span?: Span };

export type Item =
  | { k: "shared"; name: string; type?: SType; init: SExpr; replicaOf?: string; was?: Was; span: Span }
  | { k: "record"; name: string; fields: Field[]; was?: Was; span: Span }
  // What a person's data is kept for, with the sentence the record of processing says (docs/design/personal.md).
  | { k: "purpose"; name: string; text: string; span: Span }
  // Names the log knows and the program gives up on purpose: a stored name, or a record, as the log names it.
  | { k: "retired"; names: { name: string; span: Span }[]; span: Span }
  | { k: "migrate"; record: string; from: number; to: number; body: SExpr; span: Span }
  | { k: "view"; name: string; of: string; fields: string[]; lookups: Lookup[]; owned: Owned[]; allow: SExpr | null; purposes?: string[]; span: Span }
  | { k: "message"; name: string; of: string; fields: string[]; allow: SExpr | null; purposes?: string[]; span: Span }
  | { k: "pure"; name: string; params: Param[]; ret: SType; body: SExpr; purposes?: string[]; span: Span }
  // `reads catalog[product]` says that the effect reads a row of a replica, which may be old, and which row.
  // `place`, in a program with a tenant: `outside` runs in no organisation, and may make one; `across` reads and
  // writes the rows of every one (docs/design/tenants.md). Without it, an effect runs inside the caller's.
  | { k: "effect"; name: string; params: Param[]; ret?: SType; locks: string[]; reads: Read[]; body: Stmt[]; was?: Was; purposes?: string[]; place?: "outside" | "across"; span: Span }
  // `tenant Company members Member`: the organisations a program keeps apart, and who belongs to one.
  | { k: "tenant"; record: string; members: string; span: Span }
  // `relation members of Project in memberships by project`: a row of `memberships` ties its `person` to the Project
  // its `project` names (check/relation.ts). `across` lets it tie a person of another organisation, a guest.
  | { k: "relation"; name: string; record: string; collection: string; by: string; across?: true; span: Span }
  // `own` are a view's own values, on the device (docs/design/views.md); `home` is the view of a screen that opens at `/`.
  // `markup` is a screen of a `.skyview`, which does not write `sees`: it sees the views of the flows it reads.
  | { k: "screen"; name: string; params: Param[]; sees: string[]; allow: SExpr | null; locals: Stmt[]; presence: Stmt[]; own?: Stmt[]; ui: Ui[]; home?: true; was?: Was; outside?: true; span: Span }
  // `sort field desc` orders from the largest; `limit 50 from end` shows the last rows of that order, as a chat does.
  | { k: "flow"; name: string; collection: string; params: Param[]; view: string; limit: number; fromEnd?: boolean; where: SExpr | null; sort: string | null; desc?: boolean; span: Span }
  | { k: "enum"; name: string; tags: string[]; was?: Was; span: Span }
  | { k: "test"; name: string; body: Stmt[]; span: Span }
  | { k: "component"; name: string; params: Param[]; own?: Stmt[]; ui: Ui[]; exported?: boolean; span: Span }
  // A screen or a component of a `.sky` file, written with the nodes of Skelpy before 3.9: read so that
  // `skelpy check --fix` moves it to a view, and refused by the compiler.
  | { k: "old-screen"; name: string; params: Param[]; sees: string[]; allow: SExpr | null; locals: Stmt[]; presence: Stmt[]; ui: OldUi[]; was?: Was; exported?: boolean; span: Span }
  | { k: "old-component"; name: string; params: Param[]; ui: OldUi[]; exported?: boolean; span: Span }
  // What a view imports of the files of a page (docs/design/views.md): `asset logo = "img/logo.svg"`, a file whose
  // address `logo` is, and `style "home.css"` and `font "fonts/Inter.woff2"`, which the page loads. `address` is
  // written when the file is read, with a hash of its bytes in it.
  | { k: "asset"; name: string; path: string; address?: string; span: Span }
  // `import widget Chart from "widgets/chart.js" { points: List[Point]  on pick(day: Int) }`: code that Skelpy does
  // not write, run apart from the page, given only its props and answering only by its events (roadmap 3.10).
  // `address` is where the window fetches the file, as an asset's.
  | { k: "widget"; name: string; path: string; props: Param[]; events: { name: string; params: Param[]; span: Span }[]; address?: string; span: Span }
  | { k: "sheet"; role: "style" | "font"; path: string; address?: string; span: Span }
  // `texts "i18n/it.json", "i18n/en.json"`: the texts of each language, which the view reads as `t.key(...)`. When
  // the files are read, `set` names them, `holes` says the holes of each key in the order the first file writes them,
  // and `table` holds each language's texts as their parts: a text, or the place of an argument.
  | { k: "texts"; paths: string[]; set?: string; holes?: Map<string, string[]>; table?: Map<string, Map<string, (string | number)[]>>; span: Span }
  // `use shop { base as unit }`, `use shop`, `use shop as s`, `use shop.rounding`: a package, or a module of one.
  | { k: "use"; package: string; names?: { name: string; as: string }[]; as?: string; span: Span }
  // `import orders` reads `orders.sky` of the program, `import admin.reports` reads `admin/reports.sky`.
  // `import orders as o` names it; `import orders { Order, place as order }` brings names; `export import` gives them again.
  | { k: "import"; module: string; as?: string; names?: { name: string; as: string }[]; exported?: boolean; use?: boolean; span: Span }
  // `daily` is a time of day: the minute after midnight, in a time zone, for `every 1.day at "03:00" in "Europe/Rome"`.
  | { k: "every"; ms: number; name: string; args: SExpr[]; span: Span; daily?: { minute: number; zone: string; span: Span } }
  // `postgres` is a connection whose address is in the environment variable `env`.
  // `env` is the variable that holds the secret, or the address of `connect`. `file` is the path of an SQLite
  // database written in the program, which holds no password.
  // A model or a service over HTTP has its address in the program, which the record of processing names as who
  // receives what it is sent, and its key, `env`, in the environment; `model` is the model the address is asked for.
  // `keepsNothing` is the program's word that the system keeps nothing of what it is sent; `forgetPath`, of a service,
  // the path where it deletes a person, `/people/{id}`, which `forget` asks. Without one of them it is sent nothing of
  // a person's, since forget could not clear it there.
  | { k: "secret"; name: string; env: string; source: "env" | "connect" | "postgres" | "mysql" | "sqlite" | "model" | "http"; file?: string; address?: string; model?: string; keepsNothing?: boolean; forgetPath?: string; was?: Was; span: Span }
  | { k: "gate"; name: string; secret: string; key: string; calls: { name: string; params: Param[] }[]; was?: Was; span: Span }
  // `invariant stock >= 0`: a rule of the state that holds after every commit, checked by the tests and by
  // `skelpy test --simulate`. `text` is how it is written, to say which one broke.
  | { k: "invariant"; expr: SExpr; text: string; span: Span };

export const UNITS: ReadonlySet<string> = new Set(["ms", "min", "day", "s", "days", "year", "years"]);

// The calls whose block, `count(rows) { r in r.paid }`, says what they do with each row.
export const AGGREGATES: ReadonlySet<string> = new Set(["fold", "map", "sum", "count", "mean", "first", "last"]);

// Three letters after an amount are its currency, `5 eur`, except the words that may follow a value in a form:
// `shared n = 0 was old_n`, and `after 0.ms remind() in org key k`.
export const NOT_CURRENCIES: ReadonlySet<string> = new Set(["was", "key"]);

// What a package gives a program: kinds that are named and stand on their own. State, screens, secrets, and what
// runs on a schedule belong to the program, and a flow reads a collection that only a program has.
// A screen and a component of nodes are read with `export` so that `skelpy check --fix` can move them to views.
export const EXPORTABLE: ReadonlySet<Item["k"]> = new Set(["record", "enum", "view", "message", "pure", "effect", "component"]);

// What a file of a program may give the other files: every declaration with a name. A test, a migration, a
// schedule, and an import are not reached by name.
export const MODULE_EXPORTABLE: ReadonlySet<Item["k"]> = new Set([...EXPORTABLE, "shared", "flow", "secret", "gate", "purpose", "old-screen", "old-component"]);

export function parse(source: string, file?: string): Item[] {
  const parser = new Parser(lex(readSource(source), file));
  return parser.finish(() => parser.program());
}

// The pieces of a view (syntax/view.ts), each read from its place in the file, `at`, so what is said of it names that
// place: the setup, an expression, a condition, an action, and the head of an `s-for`.
export function parseSetup(source: string, file: string, at: Span, view: { name: string; screen: boolean; span: Span }): Item[] {
  return whole(source, file, at, (p) => p.setup(view));
}

export function parseExprAt(source: string, file: string, at: Span): SExpr {
  return whole(source, file, at, (p) => p.expr());
}

export function parseConditionAt(source: string, file: string, at: Span): SExpr {
  return whole(source, file, at, (p) => p.condition());
}

export function parseActionAt(source: string, file: string, at: Span): Action {
  return whole(source, file, at, (p) => p.action());
}

// An action of an event of a view, with the condition after `when` that it waits on, when it has one.
export function parseOnAt(source: string, file: string, at: Span): { action: Action; when?: SExpr } {
  return whole(source, file, at, (p) => {
    const action = p.action();
    if (!p.isWord("when")) return { action };
    p.eatWord("when");
    return { action, when: p.condition() };
  });
}

export function parseForAt(source: string, file: string, at: Span): ForHead {
  return whole(source, file, at, (p) => p.forHead(at));
}

// A piece read whole: what follows it in its text is a mistake.
function whole<T>(source: string, file: string, at: Span, read: (p: Parser) => T): T {
  const parser = new Parser(lex(source, file, at));
  return parser.finish(() => {
    const out = read(parser);
    parser.done();
    return out;
  });
}

// What `for item in source key k` says: a flow, with its arguments, or a list read in place.
export type ForHead = { item: string; flow: string; source: SExpr | null; args: SExpr[]; key: SExpr | null };

// How deep a program may nest: an expression in another, a block in another. Past it the compiler says where,
// instead of running out of stack.
const MAX_DEPTH = 200;
// The depth of each expression, counted as it is built, so a long chain such as `a + a + a ...` is bounded as
// a nest of parentheses is.
const levels = new WeakMap<SExpr, number>();

function deeper<E extends SExpr>(e: E, ...kids: SExpr[]): E {
  const level = 1 + Math.max(0, ...kids.map((kid) => levels.get(kid) ?? 1));
  if (level > MAX_DEPTH) fail(e.span, `this expression is nested deeper than ${MAX_DEPTH} levels`, "name a part of it with let, or split it into pures");
  levels.set(e, level);
  return e;
}

class Parser {
  private i = 0;
  // How many expressions and blocks are being parsed inside one another.
  private nest = 0;
  // The secret parameters of the effect being read: `shop.exec` is a write to a database only when `shop` is one.
  private secretParams = new Set<string>();
  // Whether a `Name {` here is the block that follows a condition, and not a record.
  private noRecord = false;
  // Mistakes the parser reads past, as it knows what was meant: each is said with the others, and the text is still
  // refused. `List<Order>` is read as `List[Order]`, so every one of them is said at once, each with its fix.
  private slips: CompileError[] = [];
  constructor(private readonly toks: Tok[]) {}

  private inOrder(): CompileError[] {
    return [...this.slips].sort((a, b) => a.span.line - b.span.line || a.span.col - b.span.col);
  }

  // What `read` gives, or every mistake it met: those read past, and the one that stopped it.
  finish<T>(read: () => T): T {
    let out: T;
    try {
      out = read();
    } catch (err) {
      if (!this.slips.length || !(err instanceof CompileError)) throw err;
      throw new CompileErrors([...this.inOrder(), ...(err instanceof CompileErrors ? err.all : [err])]);
    }
    if (this.slips.length === 1) throw this.slips[0]!;
    if (this.slips.length) throw new CompileErrors(this.inOrder());
    return out;
  }

  private enter<T>(parse: () => T): T {
    if (++this.nest > MAX_DEPTH) fail(this.peek().span, `this is nested deeper than ${MAX_DEPTH} levels`, "name a part of it with let, or split it into pures");
    try {
      return parse();
    } finally {
      this.nest--;
    }
  }

  program(): Item[] {
    const items: Item[] = [];
    while (!this.eof()) items.push(this.item());
    return items;
  }

  done() {
    if (!this.eof()) fail(this.peek().span, `unexpected ${this.desc(this.peek())}`);
  }

  // The setup of a view: what its template reads besides its markup. A screen's says what its window receives and
  // holds, as a screen's head does; a component's says its props. Both may have imports, `own` values, and pures.
  setup(view: { name: string; screen: boolean; span: Span }): Item[] {
    const items: Item[] = [];
    let params: Param[] | null = null;
    const sees: string[] = [];
    let allow: SExpr | null = null;
    const locals: Stmt[] = [];
    const presence: Stmt[] = [];
    const own: Stmt[] = [];
    let was: Was | undefined;
    let outside = false;
    const where = view.screen ? "a screen's setup" : "a component's setup";
    while (!this.eof()) {
      const t = this.peek();
      if (t.k === "id" && t.s === "import" && this.peekAt(1).k === "id" && (this.peekAt(1) as { s: string }).s === "widget") items.push(this.widget());
      else if (t.k === "id" && t.s === "import") items.push(this.importItem(true));
      else if (t.k === "kw" && t.s === "use") items.push(this.useItem());
      else if (t.k === "kw" && t.s === "pure") items.push(this.pure());
      else if (t.k === "id" && (t.s === "props" || t.s === "params") && this.symAt(1, "(")) {
        const word = t.s === "props" ? (view.screen ? "params" : "props") : view.screen ? "params" : "props";
        if (t.s !== word) fail(t.span, `${where} says ${word}(...), and not ${t.s}`, `${word}(...)`);
        if (params) fail(t.span, `${where} says ${word} once`);
        this.i++;
        params = this.params();
      } else if (t.k === "id" && t.s === "own") {
        this.i++;
        const name = this.eatId();
        this.eatSym("=");
        own.push({ k: "own", name, expr: this.expr(), span: t.span });
      } else if (t.k === "id" && t.s === "derived") {
        // `derived total = sum(lines) { l in l.price }`, kept with the own values, which its setup holds too.
        this.i++;
        const name = this.eatId();
        this.eatSym("=");
        own.push({ k: "derived", name, expr: this.expr(), span: t.span });
      } else if (view.screen && t.k === "kw" && t.s === "sees") {
        fail(t.span, `screen ${view.name} does not write sees: what it reads is worked out from its template, and a view's allow says who may read it`, "remove the line");
      } else if (view.screen && t.k === "id" && t.s === "outside" && this.isIdAt(1, "tenant")) {
        // `outside tenant`: a screen of no organisation, as the page that lists a person's or makes one.
        if (outside) fail(t.span, `screen ${view.name} says outside tenant once`);
        this.i += 2;
        outside = true;
      } else if (view.screen && t.k === "kw" && t.s === "allow") {
        if (allow) fail(t.span, `screen ${view.name} says allow once`);
        this.eatKw("allow");
        allow = this.expr();
      } else if (view.screen && t.k === "id" && t.s === "was") {
        // `was Home`: the names a screen had before its file was renamed, so a window open on one stays on it.
        if (was) fail(t.span, `screen ${view.name} says was once, with every name it had`);
        was = this.was();
      } else if (view.screen && t.k === "kw" && t.s === "local") {
        this.eatKw("local");
        const name = this.eatId();
        this.eatSym("=");
        locals.push({ k: "local", name, expr: this.expr(), span: t.span });
      } else if (t.k === "id" && t.s === "asset" && this.peekAt(1).k === "id") {
        this.i++;
        const name = this.eatId();
        this.eatSym("=");
        items.push({ k: "asset", name, path: this.eatStr(), span: t.span });
      } else if (t.k === "id" && (t.s === "style" || t.s === "font") && this.peekAt(1).k === "str") {
        this.i++;
        items.push({ k: "sheet", role: t.s === "style" ? "style" : "font", path: this.eatStr(), span: t.span });
      } else if (t.k === "id" && t.s === "texts" && this.peekAt(1).k === "str") {
        this.i++;
        const paths = [this.eatStr()];
        while (this.isSym(",")) {
          this.eatSym(",");
          paths.push(this.eatStr());
        }
        if (items.some((item) => item.k === "texts")) fail(t.span, `${where} says texts once, with every language`);
        items.push({ k: "texts", paths, span: t.span });
      } else if (view.screen && t.k === "kw" && t.s === "presence") {
        this.eatKw("presence");
        const name = this.eatId();
        this.eatSym("=");
        const expr = this.expr();
        const across = this.isId("across");
        if (across) this.i++;
        presence.push({ k: "presence", name, expr, span: t.span, ...(across ? { across: true } : {}) });
      } else {
        const word = t.k === "kw" || t.k === "id" ? t.s : this.desc(t);
        const model = ["effect", "shared", "record", "view", "flow", "enum", "message", "secret", "gate", "replica", "every", "test", "migrate", "screen", "component"].includes(word);
        fail(
          t.span,
          model ? `${where} does not hold ${/^[aeiou]/.test(word) ? "an" : "a"} ${word}: it belongs to a .sky module` : `${where} holds imports, ${view.screen ? "params(...), allow, outside tenant, local, presence, derived, was" : "props(...), derived"}, own values, pures, assets, styles, fonts, and texts, and not ${word}`,
          model ? `declare it in a .sky module, and import that module here` : this.setupHelp(word, view.screen),
        );
      }
    }
    const ui: Ui[] = [];
    if (view.screen) items.push({ k: "screen", name: view.name, params: params ?? [], sees, allow, locals, presence, own, ui, ...(was ? { was } : {}), ...(outside ? { outside: true as const } : {}), span: view.span });
    else items.push({ k: "component", name: view.name, params: params ?? [], own, ui, span: view.span });
    return items;
  }

  // What a setup that does not read probably meant, by the word and what follows it: a prop outside `props(...)`, a
  // value held without `own` or `local`, or a list of them on one line.
  private setupHelp(word: string, screen: boolean): string | undefined {
    const list = screen ? "params" : "props";
    const holds = screen ? `local ${word} = ...` : `own ${word} = ...`;
    const next = this.peekAt(1);
    if (word === "local" || word === "let" || word === "var") return screen ? `local name = ...` : "a component keeps a value of its own, on each instance, with own name = ...";
    if (next.k === "sym" && next.s === ":") return `a ${screen ? "parameter" : "prop"} is written inside ${list}(...), with the others: ${list}(${word}: Text, ...), which may run over several lines`;
    if (next.k === "sym" && next.s === "=") return holds;
    if (word === ",") return `a setup says one thing on each line, each ${screen ? "local" : "own value"} and import on a line of its own, and what ${list}(...) takes is inside its parentheses`;
    return undefined;
  }

  forHead(at: Span): ForHead {
    const item = this.eatId();
    this.eatKw("in");
    return { item, ...this.forSource(at) };
  }

  // What a `for` walks, after `in`, and its key: shared by a screen's `for` and a view's `s-for`.
  private forSource(span: Span): Omit<ForHead, "item"> {
    const head = this.isKw("presence") ? this.eatKw("presence").s : this.eatId();
    let flow = head;
    let source: SExpr | null = null;
    // A flow of a module is named with its module, `orders.all`; only `presence.name` is a value read in place.
    if (head !== "presence") {
      while (this.isSym(".")) {
        this.eatSym(".");
        flow = `${flow}.${this.eatId()}`;
      }
    }
    if (this.isSym(".")) {
      let expr: SExpr = { k: "name", n: head, span };
      while (this.isSym(".")) {
        this.eatSym(".");
        const at = this.peek().span;
        expr = { k: "field", a: expr, name: this.eatId(), at, span };
      }
      source = expr;
      flow = "";
    }
    const args = !source && this.isSym("(") ? this.args() : [];
    let key: SExpr | null = null;
    if (this.isWord("key")) {
      this.i++;
      key = this.expr();
    }
    return { flow, source, args, key };
  }

  private item(): Item {
    if (this.isKw("export")) {
      const span = this.eatKw("export").span;
      if (this.isId("import")) return { ...(this.importItem() as Item & { k: "import" }), exported: true };
      const item = this.one();
      if (!MODULE_EXPORTABLE.has(item.k)) fail(span, `${item.k} cannot be exported`, `a file exports a declaration with a name: ${[...MODULE_EXPORTABLE].filter((kind) => !kind.startsWith("old-")).join(", ")}`);
      return { ...item, exported: true } as Item;
    }
    return this.one();
  }

  private one(): Item {
    const t = this.peek();
    if (t.k === "kw" && t.s === "shared") return this.shared();
    if (t.k === "kw" && t.s === "replica") return this.replica();
    if (t.k === "kw" && t.s === "record") return this.record();
    if (t.k === "kw" && t.s === "view") return this.view();
    if (t.k === "kw" && t.s === "message") return this.message();
    if (t.k === "kw" && t.s === "pure") return this.pure();
    if (t.k === "kw" && t.s === "effect") return this.effect();
    if (t.k === "kw" && t.s === "screen") return this.screen();
    if (t.k === "kw" && t.s === "flow") return this.flow();
    if (t.k === "kw" && t.s === "enum") return this.enumItem();
    if (t.k === "kw" && t.s === "migrate") return this.migrate();
    if (t.k === "kw" && t.s === "every") return this.every();
    if (t.k === "kw" && t.s === "secret") return this.secretItem();
    if (t.k === "kw" && t.s === "gate") return this.gateItem();
    if (t.k === "kw" && t.s === "component") return this.component();
    if (t.k === "kw" && t.s === "use") return this.useItem();
    if (t.k === "kw" && t.s === "test") return this.test();
    // `tenant Company members Member`: a word only where an item starts.
    if (t.k === "id" && t.s === "tenant" && this.peekAt(1).k === "id" && this.onLine(1) && /^[A-Z]/.test((this.peekAt(1) as { s: string }).s)) {
      this.i++;
      const record = this.qname();
      if (!this.isId("members")) fail(this.peek().span, "a tenant names the record of who belongs to one", `tenant ${record} members Member`);
      this.i++;
      return { k: "tenant", record, members: this.qname(), span: t.span };
    }
    // `relation members of Project in memberships by project`: a word only where an item starts.
    if (t.k === "id" && t.s === "relation" && this.peekAt(1).k === "id" && this.onLine(1) && this.isIdAt(2, "of")) {
      this.i++;
      const name = this.eatId();
      this.i++;
      const record = this.qname();
      if (!this.isKw("in")) fail(this.peek().span, "a relation says the collection of its rows", `relation ${name} of ${record} in memberships by ${record.toLowerCase()}`);
      this.eatKw("in");
      const collection = this.qname();
      if (!this.isId("by")) fail(this.peek().span, "a relation says the field of its rows that names the row it ties to", `relation ${name} of ${record} in ${collection} by ${record.toLowerCase()}`);
      this.i++;
      const by = this.eatId();
      const across = this.isId("across") && this.isIdAt(1, "tenants");
      if (across) this.i += 2;
      return { k: "relation", name, record, collection, by, ...(across ? { across: true as const } : {}), span: t.span };
    }
    // `retired orders, Order`: what the log holds under these names is given up, its history kept.
    if (t.k === "id" && t.s === "retired" && this.onLine(1)) {
      this.i++;
      const names: { name: string; span: Span }[] = [];
      do {
        const at = this.peek().span;
        names.push({ name: this.qname(), span: at });
      } while (this.isSym(",") && (this.eatSym(","), true));
      return { k: "retired", names, span: t.span };
    }
    if (t.k === "id" && t.s === "purpose" && this.onLine(1)) {
      this.i++;
      const name = this.eatId();
      const text = this.peek();
      if (text.k !== "str" || text.parts.some((part) => part.k === "hole")) fail(text.span, `purpose ${name} says what it is in a text, as the record of processing says it`, `purpose ${name} "Answering a person's questions"`);
      this.i++;
      return { k: "purpose", name, text: text.parts.map((part) => (part.k === "lit" ? part.s : "")).join(""), span: t.span };
    }
    // `import` and `invariant` are words only where an item starts, so a field or a parameter may still take the name.
    if (t.k === "id" && t.s === "import") return this.importItem();
    if (t.k === "id" && t.s === "invariant" && this.onLine(1)) {
      this.i++;
      const expr = this.expr();
      return { k: "invariant", expr, text: showExpr(expr), span: t.span };
    }
    fail(t.span, `unexpected ${this.desc(t)}`);
  }

  private component(): Item {
    this.eatKw("component");
    // An item is placed at its name, so a mistake in it marks the word and not the keyword.
    const span = this.peek().span;
    const name = this.eatId();
    const params = this.params();
    this.eatSym("{");
    const ui: OldUi[] = [];
    while (!this.isSym("}")) ui.push(this.ui());
    this.eatSym("}");
    return { k: "old-component", name, params, ui, span };
  }

  private useItem(): Item {
    const span = this.eatKw("use").span;
    const pkg = this.qname();
    if (this.isKw("as")) {
      this.eatKw("as");
      return { k: "use", package: pkg, as: this.eatId(), span };
    }
    if (!this.isSym("{")) return { k: "use", package: pkg, span };
    this.eatSym("{");
    const names: { name: string; as: string }[] = [];
    while (!this.isSym("}")) {
      if (names.length) this.eatSym(",");
      const name = this.eatId();
      let alias = name;
      if (this.isKw("as")) {
        this.eatKw("as");
        alias = this.eatId();
      }
      names.push({ name, as: alias });
    }
    this.eatSym("}");
    return { k: "use", package: pkg, names, span };
  }

  // A view imports views too, whose file is named as its tag is: `import ui.BookingCard`.
  private importItem(view = false): Item {
    const span = this.peek().span;
    this.i++;
    const at = this.peek().span;
    const module = this.qname();
    const viewName = view && /^([a-z][a-z0-9_]*\.)*[A-Z][A-Za-z0-9]*$/.test(module);
    if (!view && /^([a-z][a-z0-9_]*\.)*[A-Z][A-Za-z0-9]*$/.test(module)) {
      fail(at, `${module} is a view, and a module does not import one: the data does not depend on how it is shown`, "import the module from the view");
    }
    if (!viewName && !/^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*$/.test(module)) {
      fail(at, `${module} is not a module name`, "a module is named by its path from the program's folder, in lower case: import orders, import admin.reports");
    }
    if (this.isKw("as")) {
      this.eatKw("as");
      return { k: "import", module, as: this.eatId(), span };
    }
    if (!this.isSym("{")) return { k: "import", module, span };
    this.eatSym("{");
    const names: { name: string; as: string }[] = [];
    while (!this.isSym("}")) {
      if (names.length) this.eatSym(",");
      const name = this.eatId();
      let alias = name;
      if (this.isKw("as")) {
        this.eatKw("as");
        alias = this.eatId();
      }
      names.push({ name, as: alias });
    }
    this.eatSym("}");
    if (names.length === 0) fail(span, `an import with braces names what it brings`, `import ${module}, or import ${module} { name }`);
    return { k: "import", module, names, span };
  }

  // `was shop.orders, orders_v1`: the names the log knows for a declaration that moved or was renamed. They are the
  // names as the log holds them, a module's path and the name, and not names of this file.
  private was(): { name: string; span: Span }[] | undefined {
    if (!this.isId("was")) return undefined;
    this.i++;
    const names: { name: string; span: Span }[] = [];
    do {
      if (names.length) this.eatSym(",");
      const span = this.peek().span;
      names.push({ name: this.qname(), span });
    } while (this.isSym(","));
    return names;
  }

  // `was` as a field of an item, when it is written.
  private wasOf(): { was?: Was } {
    const was = this.was();
    return was ? { was } : {};
  }

  // The kind in `query[Product]`, when what follows the bracket is a kind and then the call: otherwise the bracket is an
  // index, and is read as one.
  private queryKind(): SType | undefined {
    const start = this.i;
    if (this.peekAt(1).k !== "id") return undefined;
    this.eatSym("[");
    const kind = this.typeIn();
    const named = /^[A-Z]/.test(kind.name.slice(kind.name.lastIndexOf(".") + 1));
    if (!named || !this.isSym("]") || this.peekAt(1).k !== "sym" || (this.peekAt(1) as { s: string }).s !== "(") {
      this.i = start;
      return undefined;
    }
    this.eatSym("]");
    return kind;
  }

  // How many tokens a dotted name takes from here: 1 for `place`, 3 for `orders.place`.
  private dottedAhead(): number {
    let n = 1;
    while (this.peekAt(n).k === "sym" && (this.peekAt(n) as { s: string }).s === "." && this.peekAt(n + 1).k === "id") n += 2;
    return n;
  }

  // A name that may be reached through a module or a package, `orders.place` or `billing.invoices.Invoice`.
  private qname(): string {
    let name = this.eatId();
    while (this.isSym(".")) {
      this.eatSym(".");
      name += "." + this.eatId();
    }
    return name;
  }

  private shared(): Item {
    this.eatKw("shared");
    const span = this.peek().span;
    const name = this.eatId();
    let type: SType | undefined;
    if (this.isSym(":")) {
      this.eatSym(":");
      type = this.type();
    }
    this.eatSym("=");
    const init = this.expr();
    const was = this.was();
    return { k: "shared", name, ...(type ? { type } : {}), init, ...(was ? { was } : {}), span };
  }

  private replica(): Item {
    this.eatKw("replica");
    const span = this.peek().span;
    const name = this.eatId();
    if (this.eatId() !== "of") fail(this.peek().span, "expected of");
    const replicaOf = this.qname();
    this.eatSym("=");
    const init = this.expr();
    // A replica's rows are in the log, so a replica that moved or was renamed says the names it had, as a shared
    // value does.
    const was = this.was();
    return { k: "shared", name, init, replicaOf, ...(was ? { was } : {}), span };
  }

  private personalMark(): { name: string; subject?: string } {
    if (!this.isKw("personal")) return { name: this.eatId() };
    this.eatKw("personal");
    const name = this.eatId();
    if (this.eatId() !== "of") fail(this.peek().span, "expected of");
    return { name, subject: this.eatBinder() };
  }

  // `for support, billing`: the purposes a declaration uses a person's data for. A comma that a field of a record
  // follows, `for support, note: Text`, or that ends the record, is the record's.
  private purposes(): string[] {
    this.eatKw("for");
    const out = [this.qname()];
    while (this.isSym(",") && this.peekAt(1).k === "id" && !this.symAt(2, ":")) {
      this.eatSym(",");
      out.push(this.qname());
    }
    return out;
  }

  private migrate(): Item {
    const span = this.eatKw("migrate").span;
    const record = this.qname();
    const from = Number(this.eatNum());
    this.eatSym("->");
    const to = Number(this.eatNum());
    this.eatSym("{");
    const body = this.expr();
    this.eatSym("}");
    return { k: "migrate", record, from, to, body, span };
  }

  private enumItem(): Item {
    this.eatKw("enum");
    const span = this.peek().span;
    const name = this.eatId();
    const was = this.was();
    this.eatSym("{");
    const tags: string[] = [];
    while (!this.isSym("}")) {
      if (this.isSym(",")) {
        this.i++;
        continue;
      }
      tags.push(this.eatId());
    }
    this.eatSym("}");
    return { k: "enum", name, tags, ...(was ? { was } : {}), span };
  }

  private record(): Item {
    this.eatKw("record");
    const span = this.peek().span;
    const name = this.eatId();
    const was = this.was();
    this.eatSym("{");
    const fields: Field[] = [];
    while (!this.isSym("}")) {
      if (this.isSym(",")) {
        this.i++;
        continue;
      }
      const at = this.peek().span;
      const mark = this.personalMark();
      this.eatSym(":");
      const field: Field = { name: mark.name, type: this.type(), personal: mark.subject, span: at };
      // `keep 2.years` and `for support`, on the line of what comes before each, in either order.
      while ((this.isId("keep") || this.isKw("for")) && this.onLine()) {
        if (this.isKw("for")) {
          if (field.purposes) fail(this.peek().span, `${field.name} says for once, with every purpose it is kept for`);
          field.purposes = this.purposes();
          continue;
        }
        const keep = this.peek().span;
        this.i++;
        if (field.keep !== undefined) fail(keep, `${field.name} says keep once`);
        field.keep = this.duration();
      }
      fields.push(field);
    }
    this.eatSym("}");
    return { k: "record", name, fields, ...(was ? { was } : {}), span };
  }

  private message(): Item {
    this.eatKw("message");
    const span = this.peek().span;
    const name = this.eatId();
    this.eatSym("(");
    const of = this.qname();
    this.eatSym(")");
    const purposes = this.isKw("for") ? this.purposes() : undefined;
    this.eatSym("{");
    let allow: SExpr | null = null;
    if (this.isKw("allow")) {
      this.eatKw("allow");
      allow = this.expr();
    }
    const fields: string[] = [];
    while (!this.isSym("}")) {
      if (this.isSym(",")) {
        this.i++;
        continue;
      }
      fields.push(this.eatId());
    }
    this.eatSym("}");
    return { k: "message", name, of, fields, allow, ...(purposes ? { purposes } : {}), span };
  }

  private view(): Item {
    this.eatKw("view");
    const span = this.peek().span;
    const name = this.eatId();
    this.eatSym("(");
    const of = this.qname();
    this.eatSym(")");
    const purposes = this.isKw("for") ? this.purposes() : undefined;
    this.eatSym("{");
    let allow: SExpr | null = null;
    if (this.isKw("allow")) {
      this.eatKw("allow");
      allow = this.expr();
    }
    const fields: string[] = [];
    const lookups: Lookup[] = [];
    const owned: Owned[] = [];
    while (!this.isSym("}")) {
      if (this.isSym(",")) {
        this.i++;
        continue;
      }
      const at = this.peek().span;
      const field = this.eatId();
      if (this.isId("to") && this.onLine()) {
        this.i++;
        fields.push(field);
        const to = this.eatId();
        if (this.isSym(".")) {
          this.eatSym(".");
          owned.push({ name: field, to, relation: this.eatId(), span: at });
        } else owned.push({ name: field, to, span: at });
        continue;
      }
      if (!this.isSym("=")) {
        fields.push(field);
        continue;
      }
      this.eatSym("=");
      const replica = this.qname();
      this.eatSym("[");
      const key = this.eatId();
      this.eatSym("]");
      this.eatSym(".");
      lookups.push({ name: field, replica, key, field: this.eatId(), span: at });
    }
    this.eatSym("}");
    return { k: "view", name, of, fields, lookups, owned, allow, ...(purposes ? { purposes } : {}), span };
  }

  private pure(): Item {
    this.eatKw("pure");
    const span = this.peek().span;
    const name = this.eatId();
    const params = this.params();
    this.eatSym("->");
    const ret = this.type();
    const purposes = this.isKw("for") ? this.purposes() : undefined;
    this.eatSym("{");
    const body = this.expr();
    this.eatSym("}");
    return { k: "pure", name, params, ret, body, ...(purposes ? { purposes } : {}), span };
  }

  private effect(): Item {
    this.eatKw("effect");
    const span = this.peek().span;
    const name = this.eatId();
    const params = this.params();
    let ret: SType | undefined;
    if (this.isSym("->")) {
      this.eatSym("->");
      ret = this.type();
    }
    const locks: string[] = [];
    const reads: Read[] = [];
    let purposes: string[] | undefined;
    let place: "outside" | "across" | undefined;
    // What the effect holds, what it reads that may be old, what it uses a person's data for, and where it runs among
    // the organisations, in any order.
    while (this.isId("locks") || this.isId("reads") || this.isKw("for") || this.isId("outside") || this.isId("across")) {
      if (this.isId("outside") || this.isId("across")) {
        if (place) fail(this.peek().span, "an effect says once where it runs among the organisations");
        place = this.tenantPlace();
        continue;
      }
      if (this.isKw("for")) {
        if (purposes) fail(this.peek().span, "an effect says for once, with every purpose it uses a person's data for");
        purposes = this.purposes();
        continue;
      }
      const word = this.eatId();
      if (word === "locks") {
        locks.push(this.qname());
        continue;
      }
      const span = this.peek().span;
      const name = this.qname();
      let key: SExpr | undefined;
      if (this.isSym("[")) {
        this.eatSym("[");
        key = this.expr();
        this.eatSym("]");
      }
      reads.push({ name, ...(key ? { key } : {}), span });
    }
    const was = this.was();
    const outer = this.secretParams;
    this.secretParams = new Set(params.filter((param) => param.secret).map((param) => param.name));
    let body: Stmt[];
    try {
      body = this.stmts();
    } finally {
      this.secretParams = outer;
    }
    return { k: "effect", name, params, ...(ret ? { ret } : {}), locks, reads, body, ...(was ? { was } : {}), ...(purposes ? { purposes } : {}), ...(place ? { place } : {}), span };
  }

  // `outside tenant` or `across tenants`.
  private tenantPlace(): "outside" | "across" {
    const at = this.peek().span;
    const word = this.eatId();
    const next = this.isId("tenant") || this.isId("tenants") ? this.eatId() : "";
    if (word === "outside" && next === "tenant") return "outside";
    if (word === "across" && next === "tenants") return "across";
    fail(at, `${word} ${next} is not where an effect runs`, "outside tenant, or across tenants");
  }

  private screen(): Item {
    this.eatKw("screen");
    const span = this.peek().span;
    const name = this.eatId();
    let params: Param[] = [];
    if (this.isSym("(")) params = this.params();
    const sees: string[] = [];
    if (this.isKw("sees")) {
      this.eatKw("sees");
      sees.push(this.qname());
      while (this.isSym(",")) {
        this.eatSym(",");
        sees.push(this.qname());
      }
    }
    const was = this.was();
    this.eatSym("{");
    const locals: Stmt[] = [];
    const presence: Stmt[] = [];
    let allow: SExpr | null = null;
    // What a screen keeps and who may open it come first, in any order, before what it shows.
    while (this.isKw("local") || this.isKw("presence") || this.isKw("allow")) {
      if (this.isKw("allow")) {
        if (allow) fail(this.peek().span, `screen ${name} says allow once`);
        this.eatKw("allow");
        allow = this.expr();
      } else if (this.isKw("local")) {
        const s = this.eatKw("local").span;
        const n = this.eatId();
        this.eatSym("=");
        locals.push({ k: "local", name: n, expr: this.expr(), span: s });
      } else {
        const s = this.eatKw("presence").span;
        const n = this.eatId();
        this.eatSym("=");
        const expr = this.expr();
        // `across` is a word only here, after the start value of a presence.
        const across = this.isId("across");
        if (across) this.i++;
        presence.push({ k: "presence", name: n, expr, span: s, ...(across ? { across: true } : {}) });
      }
    }
    const ui: OldUi[] = [];
    while (!this.isSym("}")) {
      const t = this.peek();
      if (t.k === "kw" && (t.s === "local" || t.s === "presence" || t.s === "allow")) {
        fail(t.span, `${t.s} goes at the top of screen ${name}, before what it shows`, `move the ${t.s} line above the first thing the screen shows`);
      }
      ui.push(this.ui());
    }
    this.eatSym("}");
    return { k: "old-screen", name, params, sees, allow, locals, presence, ui, ...(was ? { was } : {}), span };
  }

  private flow(): Item {
    this.eatKw("flow");
    const span = this.peek().span;
    const name = this.eatId();
    this.eatSym("(");
    const collection = this.qname();
    const params: Param[] = [];
    while (this.isSym(",")) {
      this.eatSym(",");
      const pspan = this.peek().span;
      const pname = this.eatId();
      this.eatSym(":");
      params.push({ name: pname, type: this.type(), span: pspan });
    }
    this.eatSym(")");
    // A flow says the view it sends, so a row never reaches a window as it is kept.
    if (!this.isKw("as")) fail(this.peek().span, `flow ${name} names the view it sends`, `flow ${name}(${collection}) as View limit 10`);
    this.eatKw("as");
    const view = this.qname();
    this.eatWord("limit");
    const limit = Number(this.eatNum());
    let fromEnd = false;
    if (this.isId("from")) {
      this.i++;
      if (!this.isId("end")) fail(this.peek().span, `limit ${limit} from end shows the last rows`, `flow ${name}(${collection}) as ${view} limit ${limit} from end`);
      this.i++;
      fromEnd = true;
    }
    // `where` and `sort` may come in either order, each once.
    let where: SExpr | null = null;
    let sort: string | null = null;
    let desc = false;
    for (;;) {
      if (this.isId("where")) {
        if (where) fail(this.peek().span, `flow ${name} says where once`);
        this.i++;
        where = this.expr();
      } else if (this.isId("sort")) {
        if (sort) fail(this.peek().span, `flow ${name} says sort once`);
        this.i++;
        sort = this.eatId();
        if (this.isId("desc")) {
          this.i++;
          desc = true;
        } else if (this.isId("asc")) this.i++;
      } else break;
    }
    return { k: "flow", name, collection, params, view, limit, where, sort, ...(desc ? { desc } : {}), ...(fromEnd ? { fromEnd } : {}), span };
  }

  private test(): Item {
    const span = this.eatKw("test").span;
    const name = this.eatStr();
    const body = this.stmts();
    return { k: "test", name, body, span };
  }

  private stmts(): Stmt[] {
    return this.enter(() => this.stmtsIn());
  }

  private stmtsIn(): Stmt[] {
    this.eatSym("{");
    const body: Stmt[] = [];
    while (!this.isSym("}")) body.push(this.stmt());
    this.eatSym("}");
    return body;
  }

  private stmt(): Stmt {
    const t = this.peek();
    if (t.k === "kw" && t.s === "allow") {
      const span = this.eatKw("allow").span;
      return { k: "allow", expr: this.expr(), span };
    }
    if (t.k === "kw" && t.s === "reject") {
      const span = this.eatKw("reject").span;
      // What a refusal says is a text, and may show values: `reject "only {left} left"`.
      return { k: "reject", text: this.textExpr(), span };
    }
    if (t.k === "kw" && t.s === "forget") {
      const span = this.eatKw("forget").span;
      return { k: "forget", subject: this.expr(), span };
    }
    if (t.k === "kw" && t.s === "after") {
      const span = this.eatKw("after").span;
      const ms = this.duration();
      const name = this.qname();
      const args = this.args();
      // `in org`: the organisation the message runs in, said by an effect across them.
      const place = this.organisation();
      const dot = name.indexOf(".");
      const exec = dot > 0 && name.slice(dot + 1) === "exec" && this.secretParams.has(name.slice(0, dot)) ? { conn: name.slice(0, dot) } : undefined;
      const key = this.isWord("key") ? (this.i++, this.expr()) : undefined;
      const then = this.isWord("then") ? (this.i++, { name: this.qname(), args: this.args() }) : undefined;
      const compensate = this.isKw("else")
        ? (this.eatKw("else"), { name: this.qname(), args: this.args() })
        : undefined;
      return { k: "after", ms, name, args, ...(place ? { in: place } : {}), ...(key ? { key } : {}), ...(exec ? { exec } : {}), ...(then ? { then } : {}), ...(compensate ? { compensate } : {}), span };
    }
    if (t.k === "kw" && t.s === "stop") {
      const span = this.eatKw("stop").span;
      const name = this.qname();
      return { k: "stop", name, args: this.args(), span };
    }
    if (t.k === "kw" && t.s === "drop") {
      const span = this.eatKw("drop").span;
      return { k: "drop", path: this.path(), span };
    }
    // `at 5.min { }` is a step at a time; `at` followed by anything else is a name.
    if (t.k === "id" && t.s === "at" && this.peekAt(1).k === "num") {
      const span = t.span;
      this.i++;
      const ms = this.duration();
      return { k: "at", ms, body: this.stmts(), span };
    }
    if (t.k === "kw" && t.s === "gate") {
      const span = this.eatKw("gate").span;
      const name = this.eatId();
      this.eatWord("key");
      const key = this.eatStr();
      return { k: "gateCall", name, key, body: this.stmts(), span };
    }
    if (t.k === "id" && t.s === "queue" && this.peekAt(1).k === "id" && this.peekAt(2).k === "id" && (this.peekAt(2) as { s: string }).s === "full") {
      const span = t.span;
      this.i++;
      const name = this.eatId();
      if (this.eatId() !== "full") fail(span, "expected full");
      return { k: "queueFull", name, body: this.stmts(), span };
    }
    if (t.k === "kw" && t.s === "let") {
      const span = this.eatKw("let").span;
      const name = this.eatId();
      this.eatSym("=");
      return { k: "let", name, expr: this.expr(), span };
    }
    if (t.k === "kw" && t.s === "if") {
      const span = this.eatKw("if").span;
      const cond = this.condition();
      const then = this.stmts();
      let els: Stmt[] = [];
      if (this.isKw("else")) {
        this.eatKw("else");
        // `else if` is an `else` that holds one `if`.
        els = this.isKw("if") ? [this.enter(() => this.stmt())] : this.stmts();
      }
      return { k: "if", cond, then, else: els, span };
    }
    if (t.k === "kw" && t.s === "for") {
      const span = this.eatKw("for").span;
      const item = this.eatId();
      this.eatKw("in");
      const list = this.condition();
      if (!this.isId("limit")) fail(this.peek().span, "a for in an effect says how many it walks at most", `for ${item} in ${showExpr(list)} limit 20 { ... }`);
      this.i++;
      const limit = Number(this.eatNum());
      return { k: "for", item, list, limit, body: this.stmts(), span };
    }
    if (t.k === "kw" && t.s === "session") {
      const span = this.eatKw("session").span;
      return { k: "session", name: this.eatId(), span };
    }
    const after = this.peekAt(1);
    if (t.k === "id" && t.s === "database" && after.k === "id" && this.onLine(1)) {
      this.i++;
      const name = this.qname();
      if (this.isId("from")) {
        this.i++;
        return { k: "database", name, file: this.eatStr(), span: t.span };
      }
      return { k: "database", name, sql: this.eatStr(), span: t.span };
    }
    if (t.k === "kw" && t.s === "close") {
      const span = this.eatKw("close").span;
      this.eatKw("session");
      return { k: "close", name: this.eatId(), span };
    }
    if (t.k === "kw" && t.s === "tell") {
      const span = this.eatKw("tell").span;
      if (this.isKw("go")) {
        this.eatKw("go");
        const name = this.qname();
        const args = this.isSym("(") ? this.args() : [];
        const place = this.organisation();
        return { k: "tell", op: "go", arg: name, args, ...(place ? { in: place } : {}), span };
      }
      // The gestures are words: `back` is one of the language, and `focus`, `scroll`, and `download` are names.
      const op = this.isKw("back") ? (this.i++, "back") : this.eatId();
      // What the gesture is given is on its line: a text or a call on the next line is a statement of its own.
      const arg = this.peek().k === "str" && this.onLine() ? this.eatStr() : "";
      const args = this.isSym("(") && this.onLine() ? this.args() : [];
      return { k: "tell", op, arg, args, span };
    }
    if (t.k === "kw" && t.s === "expect") {
      const span = this.eatKw("expect").span;
      // Both say what happened to the call on the line before; a block after one, as a test of another language
      // wraps the call, said only that an expression was expected.
      const noBlock = (what: string) => {
        if (this.isSym("{") && this.onLine()) fail(this.peek().span, `${what} says how the call on the line before it ended, and takes no block`, `call it on its own line, then ${what} on the next`);
      };
      if (this.isKw("failure")) {
        this.eatKw("failure");
        const name = this.qname();
        noBlock(`expect failure ${name}`);
        return { k: "expectFailure", name, span };
      }
      if (this.isKw("reject")) {
        this.eatKw("reject");
        const text = this.eatStr();
        noBlock(`expect reject ${JSON.stringify(text)}`);
        return { k: "expectReject", text, span };
      }
      return { k: "expect", expr: this.expr(), span };
    }
    // A line that does not start with a keyword is a write `path <- value`, a change `name = value`, a call on a
    // line of its own, or else a value: the result of an effect, whatever expression it is.
    const start = this.i;
    // `locks` belongs to the effect's header, since it says what the whole effect may write.
    const next = this.peekAt(1);
    if (t.k === "id" && t.s === "locks" && next.k === "id" && this.onLine(1)) {
      fail(t.span, "locks is written in the effect's header, before its body", `effect name(...) locks ${next.s} {`);
    }
    if (t.k === "id") {
      const path = this.path();
      if (this.isSym("<-")) {
        const span = this.eatSym("<-").span;
        return { k: "write", path, expr: this.expr(), span };
      }
      if (this.isSym("=") && path.steps.length === 0) {
        const span = this.eatSym("=").span;
        return { k: "assign", name: path.root, expr: this.expr(), span };
      }
      // `orders.place(x)` on a line of its own calls the effect of another file. It is a call only if every step is
      // a field; the names resolved later say whether `orders` is a module.
      const qualified = path.steps.length > 0 && path.steps.every((step) => step.k === "field");
      if (this.isSym("(") && (path.steps.length === 0 || qualified)) {
        const args = this.args();
        let as: string | undefined;
        let place: SExpr | undefined;
        if (this.isKw("as")) {
          this.eatKw("as");
          as = this.eatId();
          place = this.organisation();
        }
        // `count(rows) { r in ... }` is a form of an expression, and the line is a result, not a call.
        const form = AGGREGATES.has(path.root) && this.isSym("{");
        const name = [path.root, ...path.steps.map((step) => (step.k === "field" ? step.name : ""))].join(".");
        // `helper.ask(prompt) for support` sends to another system, and is an expression.
        const purpose = this.isKw("for") && this.onLine();
        if (!form && !purpose && (as !== undefined || !this.continuesExpr())) return { k: "call", name, args, as, ...(place ? { in: place } : {}), span: path.span };
      }
      this.i = start;
    }
    return { k: "result", expr: this.expr(), span: t.span };
  }

  // A node of a screen starts with its word, which is a name anywhere else; followed by `(`, it is a component.
  private uiWord(): string | null {
    const t = this.peek();
    const next = this.peekAt(1);
    return t.k === "id" && UI_WORDS.has(t.s) && !(next.k === "sym" && next.s === "(") ? t.s : null;
  }

  private ui(): OldUi {
    const t = this.peek();
    const word = this.uiWord();
    if (word) this.i++;
    if (word === "column" || word === "row") {
      const span = t.span;
      let gap = 0;
      const look: Look = {};
      let faced = false;
      for (;;) {
        if (this.isId("gap")) {
          this.eatId();
          gap = Number(this.eatNum());
          continue;
        }
        if (!this.isFace()) break;
        faced = true;
        this.readFace(look);
      }
      return { k: word, gap, children: this.uiBlock(), ...(faced ? { look } : {}), span };
    }
    if (word === "scroll" || word === "table" || word === "cell" || word === "layer" || word === "form") {
      const span = t.span;
      const look = this.face();
      return { k: word, children: this.uiBlock(), ...(look ? { look } : {}), span };
    }
    if (word === "text") {
      const span = t.span;
      const parts = this.eatText().parts;
      const look = this.face();
      return { k: "text", parts, ...(look ? { look } : {}), span };
    }
    if (word === "button") {
      const span = t.span;
      // A label is a text like any other, so `button "Pay {total}"` says the total.
      const { label, parts } = this.eatText();
      const look = this.face();
      this.eatSym("->");
      return { k: "button", label, parts, action: this.action(), ...(look ? { look } : {}), span };
    }
    if (word === "input") {
      const span = t.span;
      const name = this.eatId();
      let kind: "Int" | undefined;
      if (this.isSym(":")) {
        this.eatSym(":");
        const typed = this.peek();
        const given = this.eatId();
        if (given !== "Int" && given !== "Text") fail(typed.span, `an input reads a Text, or an Int with input ${name}: Int, and not ${given}`, `input ${name}: Int`);
        if (given === "Int") kind = "Int";
      }
      let check: string | null = null;
      let hint: string | null = null;
      let placeholder: string | null = null;
      let label: string | null = null;
      // `label`, `check`, `hint`, and `placeholder` come in any order, and each once. `label` is not reserved:
      // a record may have a field of that name.
      for (;;) {
        if (this.isWord("label") && label === null) {
          this.i++;
          label = this.eatStr();
        } else if (this.isWord("check") && check === null) {
          this.i++;
          check = this.qname();
        } else if (this.isWord("hint") && hint === null) {
          this.i++;
          hint = this.eatStr();
        } else if (this.isWord("placeholder") && placeholder === null) {
          this.i++;
          placeholder = this.eatStr();
        } else break;
      }
      let liveMs = 0;
      if (this.isKw("live")) {
        this.eatKw("live");
        liveMs = this.duration();
      }
      let call: { name: string; args: SExpr[] } | null = null;
      if (this.isSym("->")) {
        this.eatSym("->");
        const c = this.action();
        if (c.k !== "call") fail(span, "input action must be a call");
        call = { name: c.name, args: c.args };
      }
      let els: { name: string; args: SExpr[] } | null = null;
      if (this.isKw("else")) {
        this.eatKw("else");
        const c = this.action();
        if (c.k !== "call") fail(span, "input else must be a call");
        els = { name: c.name, args: c.args };
      }
      const look = this.face();
      return { k: "input", name, liveMs, check, hint, placeholder, label, call, else: els, ...(kind ? { kind } : {}), ...(look ? { look } : {}), span };
    }
    if (t.k === "kw" && t.s === "if") {
      const span = this.eatKw("if").span;
      const cond = this.condition();
      this.eatSym("{");
      const then: OldUi[] = [];
      while (!this.isSym("}")) then.push(this.ui());
      this.eatSym("}");
      let els: OldUi[] = [];
      if (this.isKw("else")) {
        this.eatKw("else");
        if (this.isKw("if")) els = [this.enter(() => this.ui())];
        else {
          this.eatSym("{");
          while (!this.isSym("}")) els.push(this.ui());
          this.eatSym("}");
        }
      }
      return { k: "if", cond, then, else: els, span };
    }
    if (t.k === "kw" && t.s === "for") {
      const span = this.eatKw("for").span;
      const item = this.eatId();
      this.eatKw("in");
      const { flow, source, args, key } = this.forSource(span);
      this.eatSym("{");
      const children: OldUi[] = [];
      while (!this.isSym("}")) children.push(this.ui());
      this.eatSym("}");
      return { k: "for", item, flow, source, args, key, children, span };
    }
    const dotted = this.dottedAhead();
    if (t.k === "id" && this.symAt(dotted, "(")) {
      const span = t.span;
      const name = this.qname();
      return { k: "component", name, args: this.componentArgs(), span };
    }
    fail(t.span, `expected something a screen shows, found ${this.desc(t)}`, `a screen shows ${[...UI_WORDS, "if", "for"].join(", ")}, or a component`);
  }

  private componentArgs(): { name: string; expr?: SExpr; action?: Action }[] {
    this.eatSym("(");
    const args: { name: string; expr?: SExpr; action?: Action }[] = [];
    if (!this.isSym(")")) {
      do {
        if (args.length) this.eatSym(",");
        const named = this.symAt(1, ":");
        const name = named ? this.eatId() : "";
        if (named) this.eatSym(":");
        if (this.isSym("{")) {
          this.eatSym("{");
          const action = this.action();
          this.eatSym("}");
          args.push({ name, action });
        } else args.push({ name, expr: this.expr() });
      } while (this.isSym(","));
    }
    this.eatSym(")");
    return args;
  }

  private face(): Look | undefined {
    const look: Look = {};
    let any = false;
    while (this.isFace()) {
      any = true;
      this.readFace(look);
    }
    return any ? look : undefined;
  }

  private isFace(): boolean {
    const t = this.peek();
    return t.k === "id" && (t.s === "ink" || t.s === "paper" || t.s === "pad" || t.s === "radius" || t.s === "size" || t.s === "cap" || t.s === "grow" || t.s === "face");
  }

  private readFace(look: Look) {
    const name = this.eatId() as "ink" | "paper" | "pad" | "radius" | "size" | "cap" | "grow" | "face";
    if (look[name] !== undefined) fail(this.peek().span, `${name} is already set`);
    if (name === "face") {
      const span = this.peek().span;
      const face = this.eatStr();
      if (!/^[a-z][a-z0-9-]*$/.test(face)) fail(span, "a face is a name");
      look.face = face;
      return;
    }
    if (name === "ink" || name === "paper") {
      const span = this.peek().span;
      const color = this.eatStr();
      if (!/^#[0-9A-Fa-f]{6}$/.test(color)) fail(span, "ink and paper are a color #RRGGBB");
      look[name] = color.toUpperCase();
      return;
    }
    const span = this.peek().span;
    const n = Number(this.eatNum());
    const cap = name === "radius" ? 999 : name === "cap" ? 960 : name === "size" ? 96 : name === "grow" ? 8 : 64;
    if (n > cap) fail(span, `${name} stays within ${cap}`);
    look[name] = n;
  }

  private uiBlock(): OldUi[] {
    return this.enter(() => this.uiBlockIn());
  }

  private uiBlockIn(): OldUi[] {
    this.eatSym("{");
    const children: OldUi[] = [];
    while (!this.isSym("}")) children.push(this.ui());
    this.eatSym("}");
    return children;
  }

  action(): Action {
    if (this.isKw("back")) {
      const span = this.eatKw("back").span;
      this.eatSym("(");
      this.eatSym(")");
      return { k: "back", span };
    }
    if (this.isKw("go")) {
      const span = this.eatKw("go").span;
      const name = this.qname();
      const args = this.isSym("(") ? this.args() : [];
      const place = this.organisation();
      return { k: "go", name, args, ...(place ? { in: place } : {}), span };
    }
    const path = this.path();
    if (this.isSym("=") && path.steps.length === 0) {
      const span = this.eatSym("=").span;
      return { k: "assign", name: path.root, expr: this.expr(), span };
    }
    if (this.isSym("(") && path.steps.every((step) => step.k === "field")) {
      const name = [path.root, ...path.steps.map((step) => (step.k === "field" ? step.name : ""))].join(".");
      return { k: "call", name, args: this.args(), span: path.span };
    }
    fail(path.span, "expected an action");
  }

  // A text in an expression: plain, or with holes that are shown when it is made.
  private textExpr(): SExpr {
    const t = this.peek();
    if (t.k !== "str") fail(t.span, "expected a string");
    if (!t.parts.some((part) => part.k === "hole")) {
      this.i++;
      return { k: "text", s: t.s, span: t.span };
    }
    const { parts } = this.eatText();
    return deeper({ k: "interp", parts, span: t.span }, ...parts.flatMap((part) => (part.k === "expr" ? [part.e] : [])));
  }

  // A text that a screen shows: what is written, and each hole parsed where it stands in the file.
  private eatText(): { label: string; parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }> } {
    const t = this.peek();
    if (t.k !== "str") fail(t.span, "expected a string");
    this.i++;
    const parts = t.parts.map((part) => (part.k === "lit" ? part : { k: "expr" as const, e: parseExprOnly(part.src, part.span) }));
    return { label: t.s, parts };
  }

  private path(): Path {
    const id = this.peek();
    const root = this.eatId();
    const steps: Path["steps"] = [];
    while (this.isSym(".") || this.isSym("[")) {
      if (this.isSym(".")) {
        this.eatSym(".");
        const at = this.peek().span;
        steps.push({ k: "field", name: this.eatId(), at });
      } else {
        this.eatSym("[");
        const i = this.bracketed(() => this.expr());
        this.eatSym("]");
        steps.push({ k: "index", i });
      }
    }
    return { root, steps, span: id.span };
  }

  private params(): Param[] {
    this.eatSym("(");
    const params: Param[] = [];
    if (!this.isSym(")")) {
      do {
        if (params.length) this.eatSym(",");
        const span = this.peek().span;
        const mark = this.personalMark();
        this.eatSym(":");
        const secret = this.isKw("secret");
        const type = secret ? { name: "secret", span: this.eatKw("secret").span } : this.type();
        params.push({ name: mark.name, type, span, personal: mark.subject, secret });
      } while (this.isSym(","));
    }
    this.eatSym(")");
    return params;
  }

  // The condition of an `if` is followed by its block, so `if state == Paid {` opens the block and is not a record
  // `Paid { }`. A record in a condition is written in parentheses, `if found == (Point { x: 1 }) {`.
  condition(): SExpr {
    const was = this.noRecord;
    this.noRecord = true;
    try {
      return this.expr();
    } finally {
      this.noRecord = was;
    }
  }

  // Inside brackets a record is a record again.
  private bracketed<T>(parse: () => T): T {
    const was = this.noRecord;
    this.noRecord = false;
    try {
      return parse();
    } finally {
      this.noRecord = was;
    }
  }

  // `add(x) as anna in acme`: in a test, the organisation a call runs in; `go Projects() in id`, the one a screen
  // opens in; `after 0.ms remind() in org`, the one a message runs in.
  private organisation(): SExpr | undefined {
    if (!this.isKw("in")) return undefined;
    this.eatKw("in");
    return this.postfix();
  }

  private args(): SExpr[] {
    return this.bracketed(() => this.argsIn());
  }

  private argsIn(): SExpr[] {
    this.eatSym("(");
    const args: SExpr[] = [];
    if (!this.isSym(")")) {
      args.push(this.expr());
      while (this.isSym(",")) {
        this.eatSym(",");
        args.push(this.expr());
      }
    }
    this.eatSym(")");
    return args;
  }

  private type(): SType {
    return this.enter(() => this.typeIn());
  }

  private typeIn(): SType {
    const span = this.peek().span;
    const name = this.qname();
    let arg: SType | undefined;
    // `List<Order>`, as TypeScript writes it: read as `List[Order]`, and said with its fix.
    if (this.isSym("<")) {
      const open = this.eatSym("<").span;
      arg = this.type();
      if (!this.isSym(">")) fail(this.peek().span, `a kind takes what it holds in brackets, not in < >`, `${name}[${showType(arg)}]`);
      const close = this.eatSym(">").span;
      this.slips.push(new CompileError("a kind takes what it holds in brackets, not in < >", open, `${name}[${showType(arg)}]`, [{ span: open, old: "<", text: "[" }, { span: close, old: ">", text: "]" }]));
      return { name, arg, span };
    }
    if (this.isSym("[")) {
      this.eatSym("[");
      arg = this.type();
      this.eatSym("]");
    }
    return { name, arg, span };
  }



  private ifExpr(): SExpr {
    const span = this.eatKw("if").span;
    const cond = this.condition();
    this.eatSym("{");
    const then = this.isKw("if") ? this.ifExpr() : this.expr();
    this.eatSym("}");
    if (!this.isKw("else")) fail(span, "if expression needs else");
    this.eatKw("else");
    if (this.isKw("if")) return { k: "if", cond, then, else: this.enter(() => this.ifExpr()), span };
    this.eatSym("{");
    const els = this.isKw("if") ? this.ifExpr() : this.expr();
    this.eatSym("}");
    return { k: "if", cond, then, else: els, span };
  }

  expr(): SExpr {
    return this.enter(() => this.bin(0));
  }

  private bin(min: number): SExpr {
    let left = this.unary();
    for (;;) {
      const op = this.peek();
      if (op.k === "kw" && op.s === "is" && 3 >= min) {
        this.i++;
        left = deeper({ k: "is", a: left, pattern: this.isPattern(), span: op.span }, left);
        continue;
      }
      // `caller in project.members as owner`: whether a row of a relation ties the person to the row.
      if (op.k === "kw" && op.s === "in" && 3 >= min) {
        this.i++;
        const right = this.bin(4);
        if (right.k !== "field") fail(right.span, "in is read of a relation of a row", "caller in project.members");
        let roles: string[] | undefined;
        if (this.isKw("as")) {
          this.eatKw("as");
          roles = [];
          if (this.isSym("(")) {
            this.eatSym("(");
            do roles.push(this.eatId());
            while (this.isSym(",") && this.eatSym(","));
            this.eatSym(")");
          } else roles.push(this.eatId());
        }
        left = deeper({ k: "related", who: left, row: right.a, relation: right.name, ...(roles ? { roles } : {}), span: op.span }, left, right.a);
        continue;
      }
      const text = op.k === "sym" || op.k === "kw" ? op.s : "";
      const prec = text ? PREC[text] ?? -1 : -1;
      if (prec < min) break;
      this.i++;
      const right = this.bin(prec + 1);
      left = deeper({ k: "binop", op: text, a: left, b: right, span: op.span }, left, right);
    }
    return left;
  }

  private unary(): SExpr {
    if (this.isKw("not")) {
      const span = this.eatKw("not").span;
      const a = this.enter(() => this.unary());
      return deeper({ k: "unop", op: "not", a, span }, a);
    }
    if (this.isSym("-")) {
      const span = this.eatSym("-").span;
      const a = this.enter(() => this.unary());
      return deeper({ k: "unop", op: "neg", a, span }, a);
    }
    if (this.isKw("preview")) {
      const span = this.eatKw("preview").span;
      const name = this.qname();
      const args = this.isSym("(") ? this.args() : [];
      return { k: "preview", name, args, span };
    }
    // `refusal name` is why the window's last call of an effect was refused. `refusal` is a word only before a name.
    if (this.isId("refusal") && this.peekAt(1).k === "id" && this.onLine(1)) {
      const span = this.peek().span;
      this.i++;
      return { k: "refusal", name: this.qname(), span };
    }
    // `pending name` asks whether a call of an effect is on its way.
    if (this.isKw("pending")) {
      const span = this.eatKw("pending").span;
      return { k: "pending", name: this.qname(), span };
    }
    if (this.isKw("forgotten")) {
      const span = this.eatKw("forgotten").span;
      return { k: "forgotten", subject: this.unary(), span };
    }
    if (this.isKw("declassify")) {
      const span = this.eatKw("declassify").span;
      this.eatSym("(");
      const expr = this.expr();
      this.eatSym(")");
      return { k: "declassify", expr, span };
    }
    if (this.isKw("if")) return this.ifExpr();
    return this.postfix();
  }

  private postfix(): SExpr {
    let e = this.primary();
    for (;;) {
      if (this.isSym("(")) {
        if (e.k !== "name") fail(e.span, "only a name can be called");
        const args = this.args();
        if (AGGREGATES.has(e.n) && this.isSym("{")) {
          e = this.collectionBlock(e.n, args, e.span);
          continue;
        }
        let as: string | undefined;
        let place: SExpr | undefined;
        if (this.isKw("as")) {
          this.eatKw("as");
          as = this.eatId();
          place = this.organisation();
        }
        e = deeper({ k: "call", name: e.n, args, as, ...(place ? { in: place } : {}), span: e.span }, ...args, ...(place ? [place] : []));
        continue;
      }
      if (this.isSym(".")) {
        this.eatSym(".");
        const at = this.peek().span;
        const name = this.eatId();
        // `db.query[Product](...)` and `db.one[Product](...)` name the kind of the rows a query gives, and
        // `crm.get[Order](...)` the kind a service's answer is read as.
        const kind = ["query", "one", "get", "post", "ask"].includes(name) && this.isSym("[") ? this.queryKind() : undefined;
        if (this.isSym("(")) {
          const args = this.args();
          let as: string | undefined;
          let place: SExpr | undefined;
          if (this.isKw("as")) {
            this.eatKw("as");
            as = this.eatId();
            place = this.organisation();
          }
          // `helper.ask(prompt) for support`: what the call sends a person's data for, on the line of the call.
          let purpose: { name: string; span: Span } | undefined;
          if (this.isKw("for") && this.onLine() && this.peekAt(1).k === "id") {
            this.eatKw("for");
            const span = this.peek().span;
            purpose = { name: this.eatId(), span };
          }
          e = deeper({ k: "method", recv: e, name, args, ...(kind ? { kind } : {}), ...(as !== undefined ? { as } : {}), ...(place ? { in: place } : {}), ...(purpose ? { purpose } : {}), span: e.span }, e, ...args, ...(place ? [place] : []));
        } else if (kind) fail(at, `${name}[${kind.name}] is a query, and is called with its SQL`, `${name}[${kind.name}]("select ...")`);
        else e = deeper({ k: "field", a: e, name, at, span: e.span }, e);
        continue;
      }
      if (this.isSym("[")) {
        this.eatSym("[");
        const i = this.expr();
        this.eatSym("]");
        e = deeper({ k: "index", a: e, i, span: e.span }, e, i);
        continue;
      }
      const word = this.peek();
      // On the line of the value's last token, as `5 eur` is on its amount's: a value written over lines has its
      // currency after its end.
      if (word.k === "id" && /^[a-z]{3}$/.test(word.s) && !NOT_CURRENCIES.has(word.s) && this.onLine()) {
        this.i++;
        e = { k: "currency", a: e, cur: word.s.toUpperCase(), span: word.span };
        continue;
      }
      break;
    }
    return e;
  }

  private primary(): SExpr {
    const t = this.peek();
    if (t.k === "num") {
      this.i++;
      const word = this.peek();
      const after = this.peekAt(1);
      const stops = new Set(["(", "=", "<-", ".", "{"]);
      // The currency is on the amount's line: a word on the next starts what follows, `own a = 1` then `own b = 2`.
      if (word.k === "id" && /^[a-z]{3}$/.test(word.s) && !NOT_CURRENCIES.has(word.s) && this.onLine() && !(after.k === "sym" && stops.has(after.s))) {
        this.i++;
        return { k: "money", cents: t.n, cur: word.s.toUpperCase(), span: t.span };
      }
      // `10.min` in an expression is that many milliseconds, an Int, which a Time is moved by.
      if (word.k === "sym" && word.s === "." && after.k === "id" && UNITS.has(after.s)) {
        this.i -= 1;
        return { k: "int", n: BigInt(this.duration()), span: t.span };
      }
      return { k: "int", n: t.n, span: t.span };
    }
    if (t.k === "str") return this.textExpr();
    if (t.k === "kw" && (t.s === "true" || t.s === "false")) {
      this.i++;
      return { k: "bool", v: t.s === "true", span: t.span };
    }
    if (t.k === "kw" && t.s === "anyone") {
      this.i++;
      return { k: "name", n: "anyone", span: t.span };
    }
    if (t.k === "kw" && t.s === "none") {
      this.i++;
      return { k: "none", span: t.span };
    }
    if (t.k === "kw" && t.s === "some") {
      const span = this.eatKw("some").span;
      this.eatSym("(");
      const value = this.expr();
      this.eatSym(")");
      return { k: "some", value, span };
    }
    const dots = t.k === "id" ? this.dottedAhead() : 1;
    const last = this.peekAt(dots - 1);
    if (t.k === "id" && last.k === "id" && /^[A-Z]/.test(last.s) && this.symAt(dots, "{") && !this.noRecord && this.startsRecord(dots - 1)) {
      const span = t.span;
      const name = this.qname();
      this.eatSym("{");
      const fields: { name: string; value: SExpr; at?: Span }[] = [];
      while (!this.isSym("}")) {
        if (this.isSym(",")) {
          this.i++;
          continue;
        }
        const at = this.peek().span;
        const fname = this.eatId();
        this.eatSym(":");
        fields.push({ name: fname, value: this.expr(), at });
      }
      this.eatSym("}");
      return { k: "record", name, fields, span };
    }
    if (t.k === "id" || (t.k === "kw" && (t.s === "history" || t.s === "presence"))) {
      const name = t.s;
      this.i++;
      return { k: "name", n: name, span: t.span };
    }
    if (t.k === "sym" && t.s === "[") {
      return this.bracketed(() => {
        this.eatSym("[");
        const xs: SExpr[] = [];
        if (!this.isSym("]")) {
          xs.push(this.expr());
          while (this.isSym(",")) {
            this.eatSym(",");
            xs.push(this.expr());
          }
        }
        this.eatSym("]");
        return { k: "list" as const, xs, span: t.span };
      });
    }
    if (t.k === "sym" && t.s === "(") {
      this.eatSym("(");
      const e = this.bracketed(() => this.expr());
      this.eatSym(")");
      return e;
    }
    // A pure, and a hole of a view, is one expression, where a line of an effect may name a value first.
    if (t.k === "kw" && t.s === "let") fail(t.span, "a let is a line of an effect or a test, and a pure or a hole of a view is one expression", "write it as one expression, as if first(rows) { r in r.id == wanted } is some(found) { found.label } else { \"\" }, or name the part with another pure");
    fail(t.span, `expected an expression, found ${this.desc(t)}`);
  }

  private every(): Item {
    const span = this.eatKw("every").span;
    const ms = this.duration();
    let daily: { minute: number; zone: string; span: Span } | undefined;
    if (this.isId("at")) {
      this.i++;
      const at = this.peek().span;
      const time = this.eatStr();
      const parsed = /^([01]\d|2[0-3]):([0-5]\d)$/.exec(time);
      if (!parsed) fail(at, `${JSON.stringify(time)} is not a time of day`, "write it as HH:MM, from 00:00 to 23:59");
      let zone = "UTC";
      if (this.isKw("in")) {
        this.eatKw("in");
        zone = this.eatStr();
      }
      daily = { minute: Number(parsed[1]) * 60 + Number(parsed[2]), zone, span: at };
    }
    this.eatSym("{");
    const name = this.qname();
    const args = this.isSym("(") ? this.args() : [];
    this.eatSym("}");
    return { k: "every", ms, name, args, span, ...(daily ? { daily } : {}) };
  }

  private secretItem(): Item {
    this.eatKw("secret");
    const span = this.peek().span;
    const name = this.eatId();
    this.eatSym("=");
    const source = this.eatId();
    if (source !== "env" && source !== "connect" && source !== "postgres" && source !== "mysql" && source !== "sqlite" && source !== "model" && source !== "http") fail(span, "expected env, connect, postgres, mysql, sqlite, model, or http");
    this.eatSym("(");
    if (source === "model" || source === "http") return this.outsideSecret(name, source, span);
    // A file of SQLite has no password, so its path may be written in the program, beside the program, or be read
    // from the environment.
    if (source === "sqlite" && !this.isId("env")) {
      const file = this.eatStr();
      this.eatSym(")");
      if (file === "" || file.includes("\0")) fail(span, "an SQLite database is a path", `secret ${name} = sqlite("data/${name}.db")`);
      return { k: "secret", name, env: "", source, file, ...this.wasOf(), span };
    }
    if (source === "sqlite") {
      this.i++;
      this.eatSym("(");
      const variable = this.eatStr();
      this.eatSym(")");
      this.eatSym(")");
      return { k: "secret", name, env: variable, source, ...this.wasOf(), span };
    }
    // The address of a database holds its password, so it comes from the environment and never from the program.
    if (source === "postgres" || source === "mysql") {
      if (!this.isId("env")) fail(this.peek().span, "a database's address is read from the environment", `secret ${name} = ${source}(env("DATABASE_URL"))`);
      this.i++;
      this.eatSym("(");
      const variable = this.eatStr();
      this.eatSym(")");
      this.eatSym(")");
      return { k: "secret", name, env: variable, source, ...this.wasOf(), span };
    }
    const env = this.eatStr();
    this.eatSym(")");
    // The one connection there is keeps its rows in memory, as a stand-in for tests. A database that the address
    // seems to name would not be reached, and its rows would be gone at the next start, so no other is taken.
    if (source === "connect" && !env.startsWith("memory://")) {
      fail(span, `${env} is not reached: the only connection is memory://, which keeps its rows in memory until the server stops`, `secret ${name} = connect("memory://${name}")`);
    }
    return { k: "secret", name, env, source, ...this.wasOf(), span };
  }

  // `model("https://api.anthropic.com/v1/messages", "claude-haiku-5-5", env("HELPER_KEY"))` and
  // `http("https://crm.example.com", env("CRM_TOKEN"))`, or `model("memory://helper")` and `http("memory://crm")`, the
  // stand-ins of tests, which answer at once with what they were sent. The address is a literal, so the record of
  // processing names who receives what is sent; the key comes from the environment, as a database's password does.
  private outsideSecret(name: string, source: "model" | "http", span: Span): Item {
    const at = this.peek().span;
    const address = this.eatStr();
    const memory = address === `memory://${name}`;
    const example = source === "model" ? `secret ${name} = model("https://api.anthropic.com/v1/messages", "<model>", env("${name.toUpperCase()}_KEY"))` : `secret ${name} = http("https://...", env("${name.toUpperCase()}_TOKEN"))`;
    if (!memory) {
      let url: URL | undefined;
      try {
        url = new URL(address);
      } catch {
        // Said below.
      }
      const local = url?.hostname === "localhost" || url?.hostname === "127.0.0.1" || url?.hostname === "[::1]";
      if (!url || !(url.protocol === "https:" || (url.protocol === "http:" && local))) fail(at, `${address} is not an address of ${source === "model" ? "a model" : "a service"}: it is https, or http on this machine, or memory://${name} in tests`, example);
      if (url.username || url.password) fail(at, "an address holds no password: the key is read from the environment", example);
      if (url.search || url.hash) fail(at, "the address of a service is where its paths start, without ? or #", example);
    }
    let model: string | undefined;
    if (source === "model" && !memory) {
      this.eatSym(",");
      model = this.eatStr();
      if (model === "") fail(at, "a model is named, as its address knows it", example);
    }
    let env = "";
    if (!memory || this.isSym(",")) {
      this.eatSym(",");
      if (!this.isId("env")) fail(this.peek().span, "a key is read from the environment", example);
      this.i++;
      this.eatSym("(");
      env = this.eatStr();
      this.eatSym(")");
    }
    this.eatSym(")");
    let keepsNothing = false;
    let forgetPath: string | undefined;
    if (this.isId("keeps") && this.onLine()) {
      this.i++;
      if (!this.isId("nothing")) fail(this.peek().span, "a model or a service keeps nothing of what it is sent, or the program does not say it", `secret ${name} = ${source}(...) keeps nothing`);
      this.i++;
      keepsNothing = true;
    } else if (this.isKw("forget") && this.onLine()) {
      // `forget "/people/{id}"`: the path of the service where a person is deleted, the person's Id in it.
      const at = this.eatKw("forget").span;
      if (source !== "http") fail(at, "a model forgets nothing on request: it is sent a person's data only if it keeps nothing", `secret ${name} = model(...) keeps nothing`);
      // A text whose one hole is the person's Id, which forget fills.
      const t = this.peek();
      if (t.k !== "str") fail(t.span, "expected a string");
      this.i++;
      const holes = t.parts.filter((part) => part.k === "hole");
      const path = t.parts.map((part) => (part.k === "hole" ? `{${part.src.trim()}}` : part.s)).join("");
      if (!path.startsWith("/") || holes.length !== 1 || path.split("{id}").length !== 2 || /[?#]/.test(path)) fail(at, "the path where a service deletes a person starts with / and holds {id} once, where the person's Id goes", `secret ${name} = http(...) forget "/people/{id}"`);
      forgetPath = path;
    }
    return { k: "secret", name, env, source, address, ...(model !== undefined ? { model } : {}), ...(keepsNothing ? { keepsNothing } : {}), ...(forgetPath !== undefined ? { forgetPath } : {}), ...this.wasOf(), span };
  }

  // `import widget Chart from "widgets/chart.js" { ... }`: each line of the block a prop, `points: List[Point]`, or an
  // event, `on pick(day: Int)`, whose parameters are what the widget gives the action.
  private widget(): Item {
    const span = this.peek().span;
    this.i += 2;
    const name = this.eatId();
    if (!/^[A-Z]/.test(name)) fail(span, `a widget is used as a tag, and its name starts with a capital letter: ${name[0]!.toUpperCase()}${name.slice(1)}`);
    if (!this.isId("from")) fail(this.peek().span, "a widget names its file", `import widget ${name} from "widgets/${name.toLowerCase()}.js"`);
    this.i++;
    const at = this.peek().span;
    const path = this.eatStr();
    if (!path.endsWith(".js")) fail(at, "a widget is a file of JavaScript, .js", `import widget ${name} from "widgets/${name.toLowerCase()}.js"`);
    const props: Param[] = [];
    const events: { name: string; params: Param[]; span: Span }[] = [];
    if (this.isSym("{")) {
      this.eatSym("{");
      while (!this.isSym("}")) {
        if (this.isKw("on") || this.isId("on")) {
          const on = this.peek().span;
          this.i++;
          const event = this.eatId();
          events.push({ name: event, params: this.isSym("(") ? this.params() : [], span: on });
        } else {
          const prop = this.peek().span;
          const field = this.eatId();
          this.eatSym(":");
          props.push({ name: field, type: this.type(), span: prop });
        }
        if (this.isSym(",")) this.eatSym(",");
      }
      this.eatSym("}");
    }
    return { k: "widget", name, path, props, events, span };
  }

  private gateItem(): Item {
    this.eatKw("gate");
    const span = this.peek().span;
    const name = this.eatId();
    this.eatKw("secret");
    const secret = this.eatId();
    this.eatWord("key");
    const key = this.eatId();
    this.eatSym(":");
    this.type();
    const was = this.was();
    this.eatSym("{");
    const calls: { name: string; params: Param[] }[] = [];
    while (!this.isSym("}")) {
      const call = this.eatId();
      calls.push({ name: call, params: this.params() });
    }
    this.eatSym("}");
    return { k: "gate", name, secret, key, calls, ...(was ? { was } : {}), span };
  }

  // Whether what was just read goes on as an expression: an operator, a field, an index, or a method follows.
  private continuesExpr(): boolean {
    const t = this.peek();
    if (t.k === "sym") return ["+", "-", "*", "/", "%", "==", "!=", "<", ">", "<=", ">=", ".", "["].includes(t.s);
    return t.k === "kw" && (t.s === "and" || t.s === "or" || t.s === "is");
  }

  private isPattern(): Pattern {
    if (this.isKw("none")) {
      this.eatKw("none");
      return { k: "none" };
    }
    if (this.isKw("some")) {
      this.eatKw("some");
      // `is some` asks whether it is there. `is some(found)` asks, and names what is in it.
      if (!this.isSym("(")) return { k: "some", name: "" };
      this.eatSym("(");
      const name = this.eatBinder();
      this.eatSym(")");
      return { k: "some", name };
    }
    // A tag of another module is named with it: `is orders.Paid`.
    return { k: "tag", name: this.qname() };
  }

  private collectionBlock(name: string, args: SExpr[], span: Span): SExpr {
    this.eatSym("{");
    if (name === "fold") {
      if (args.length !== 2) fail(span, "fold takes a list and a start value");
      const acc = this.eatId();
      this.eatSym(",");
      const item = this.eatId();
      this.eatKw("in");
      const body = this.expr();
      this.eatSym("}");
      return { k: "fold", list: args[0]!, init: args[1]!, acc, item, body, span };
    }
    if (name === "sum") {
      if (args.length < 1 || args.length > 2) fail(span, "sum takes a list, and a start when it adds Money", "sum(rows, 0 eur) { r in r.total }");
    } else if (args.length !== 1) fail(span, `${name} takes a list`);
    const item = this.eatId();
    this.eatKw("in");
    const body = this.expr();
    // A map, a sum, a count, or a mean reads the rows its `where` keeps.
    let where: SExpr | undefined;
    if (this.isId("where")) {
      const at = this.peek().span;
      this.i++;
      if (name === "first" || name === "last") fail(at, `${name} has no where`, `its body says which rows it finds: ${name}(rows) { r in r.paid }`);
      where = this.expr();
    }
    this.eatSym("}");
    if (name === "sum" || name === "count" || name === "mean") return { k: "map", list: args[0]!, item, body, span, agg: name, ...(args[1] ? { init: args[1] } : {}), ...(where ? { where } : {}) };
    if (name === "first" || name === "last") {
      // `by turn` orders the rows that hold by a field of theirs; without it, they are in the collection's order.
      let by: string | undefined;
      if (this.isId("by") && this.onLine()) {
        this.i++;
        by = this.eatId();
      }
      return { k: "map", list: args[0]!, item, body, span, agg: name, ...(by ? { by } : {}) };
    }
    return { k: "map", list: args[0]!, item, body, span, ...(where ? { where } : {}) };
  }

  private duration(): number {
    const n = this.eatNum();
    this.eatSym(".");
    const unit = this.eatId();
    if (!UNITS.has(unit)) fail(this.peek().span, `unknown duration ${unit}`);
    const v = Number(n);
    if (unit === "ms") return v;
    if (unit === "s") return v * 1000;
    if (unit === "min") return v * 60_000;
    if (unit === "year" || unit === "years") return v * 365 * 86_400_000;
    return v * 86_400_000;
  }

  private eatNum(): bigint {
    const t = this.peek();
    if (t.k !== "num") fail(t.span, "expected a number");
    this.i++;
    return t.n;
  }

  // A name that something is bound to is read back as a name, so a keyword, which is not, cannot be one.
  private eatBinder(): string {
    const t = this.peek();
    if (t.k === "kw") fail(t.span, `${t.s} is a word of the language, and a name is needed here`, `choose another name than ${t.s}`);
    return this.eatId();
  }

  // A word of a form, where the form may take it: not when it starts a write, an assignment, a call, or a field read,
  // as `key <- 2` on the next line, or a component `hint(...)`, which are a statement and a node of their own.
  isWord(word: string): boolean {
    if (!this.isId(word)) return false;
    const next = this.peekAt(1);
    return !(next.k === "sym" && ["<-", "=", "(", "."].includes(next.s));
  }

  // A word of a form that is a name elsewhere, where the form needs it.
  eatWord(word: string) {
    if (!this.isId(word)) fail(this.peek().span, `expected ${word}, found ${this.desc(this.peek())}`);
    this.i++;
  }

  private eatId(): string {
    const t = this.peek();
    // A word of the language is not a name, and the help says where they are listed.
    if (t.k === "kw") fail(t.span, `${t.s} is a word of the language, and not a name`, "choose another name: the words of the language are listed in the reference, under Keywords");
    if (t.k !== "id") fail(t.span, `expected a name, found ${this.desc(t)}`);
    this.i++;
    return t.s;
  }

  private eatStr(): string {
    const t = this.peek();
    if (t.k !== "str") fail(t.span, "expected a string");
    this.i++;
    noHoles(t);
    return t.s;
  }

  // Whether the token n ahead starts on the line where the token before it ends: a text may run over lines, and
  // what follows it on its last line is on its line.
  private onLine(n = 0): boolean {
    const before = this.peekAt(n - 1);
    return this.peekAt(n).span.line === (before.k === "str" ? before.end : before.span.line);
  }

  // Whether the token n ahead is the symbol s.
  private symAt(n: number, s: string): boolean {
    const t = this.peekAt(n);
    return t.k === "sym" && t.s === s;
  }

  // Whether the token n ahead is the name s.
  private isIdAt(n: number, s: string): boolean {
    const t = this.peekAt(n);
    return t.k === "id" && t.s === s;
  }

  private eatKw(s: string): Tok & { k: "kw" } {
    const t = this.peek();
    if (t.k !== "kw" || t.s !== s) fail(t.span, `expected ${s}`);
    this.i++;
    return t;
  }

  private eatSym(s: string): Tok {
    const t = this.peek();
    if (t.k !== "sym" || t.s !== s) fail(t.span, `expected ${s}`);
    this.i++;
    return t;
  }

  private peek(): Tok {
    return this.peekAt(0);
  }

  // `Name {` opens a record only when a field follows, `Name { field:`, or when it is empty.
  // Otherwise the name is a tag and the brace opens a block: `if state == Paid {`.
  private startsRecord(skip = 0): boolean {
    const next = this.peekAt(2 + skip);
    if (next.k === "sym" && next.s === "}") return true;
    const after = this.peekAt(3 + skip);
    return next.k === "id" && after.k === "sym" && after.s === ":";
  }

  private peekAt(n: number): Tok {
    return this.toks[this.i + n] ?? this.toks[this.toks.length - 1]!;
  }

  private eof(): boolean {
    return this.peek().k === "eof";
  }

  private isKw(s: string): boolean {
    const t = this.peek();
    return t.k === "kw" && t.s === s;
  }

  private isId(s: string): boolean {
    const t = this.peek();
    return t.k === "id" && t.s === s;
  }

  private isSym(s: string): boolean {
    const t = this.peek();
    return t.k === "sym" && t.s === s;
  }

  private desc(t: Tok): string {
    if (t.k === "eof") return "end of file";
    if (t.k === "id" || t.k === "kw" || t.k === "sym") return t.s;
    if (t.k === "num") return t.n.toString();
    if (t.k === "str") return `"${t.s}"`;
    return "token";
  }
}


// A text that is a name, such as a test's, a hint, or a file, is not a value, so a hole in it would not be filled.
function noHoles(t: Tok & { k: "str" }) {
  const hole = t.parts.find((part) => part.k === "hole");
  if (hole?.k === "hole") fail(hole.span, `{${hole.src}} is a hole, and this text is a name and not a value, so nothing would fill it`, "write \\{ and \\} for braces");
}

// A hole of a text, lexed where it stands, so a mistake in it is placed in the file.
function parseExprOnly(source: string, at: Span): SExpr {
  const p = new Parser(lex(source, at.file, at));
  const e = p["expr"]();
  if (!p["eof"]()) {
    const t = p["peek"]();
    throw new CompileError("extra tokens in interpolation", t.span);
  }
  return e;
}

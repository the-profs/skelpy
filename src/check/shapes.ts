import { fail } from "../errors/errors.ts";
import type { SExpr } from "../syntax/expr.ts";
import type { Stmt } from "../syntax/parser.ts";
import type { Ui } from "../syntax/ui.ts";
import type { Program } from "./program.ts";
import { didYouMean } from "../errors/suggest.ts";
import { eachStmt, freeNames, innerBlocks, walkExpr, walkItem } from "./walk.ts";
import { rejectIdNew } from "./expr.ts";

// A statement the program cannot carry out is refused where it is written. The runtime has a closed list of
// things that it does, and a line outside it used to be skipped without a word: a write to a field of a
// shared record, a `drop` of something that is not a row, a `local` inside an effect. This is that list.

const NOT_IN_EFFECT: Record<string, string> = {
  session: "a session is made in a test",
  close: "a session is closed in a test",
  database: "a test gives a connection a database of its own",
  expectFailure: "`expect failure` follows a call in a test",
  expectReject: "`expect reject` follows a call in a test",
  local: "a `local` belongs to a screen",
  presence: "`presence` belongs to a screen",
};

const NOT_IN_TEST: Record<string, string> = {
  for: "a `for` walks a list in an effect; a test calls the effect",
  local: "a `local` belongs to a screen",
  presence: "`presence` belongs to a screen",
  allow: "`allow` begins an effect, a view, a message, or a screen",
};

export function checkShapes(prog: Program) {
  // The names a screen keeps for its own window: what an effect may change with `=`.
  const windowNames = new Set<string>();
  for (const item of prog.items) {
    if (item.k !== "screen") continue;
    for (const stmt of [...item.locals, ...item.presence]) if (stmt.k === "local" || stmt.k === "presence") windowNames.add(stmt.name);
  }
  for (const item of prog.items) {
    if (item.k === "effect") {
      const made = new Set(item.params.map((p) => p.name));
      eachStmt(item.body, (stmt) => {
        if (stmt.k === "let") made.add(stmt.name);
        if (stmt.k === "assign") assignment(prog, stmt, windowNames, made);
        const why = NOT_IN_EFFECT[stmt.k];
        if (why) fail(stmt.span, `${stmt.k === "expectFailure" ? "expect failure" : stmt.k === "expectReject" ? "expect reject" : stmt.k} cannot be in an effect`, why);
        statement(prog, stmt);
        if (stmt.k === "allow") noEffectCall(prog, stmt.expr);
        if (stmt.k === "for") forBody(stmt);
      });
    }
    if (item.k === "effect") results(item.body, true);
    if (item.k === "test") {
      // `stock = 5` says what the state starts from, before anything happens to it; afterwards only effects change it.
      let acted: string | null = null;
      eachStmt(item.body, (stmt) => {
        if (stmt.k === "result") fail(stmt.span, "a value on a line of its own does nothing in a test", `check it: expect ...`);
        const why = NOT_IN_TEST[stmt.k];
        if (why) fail(stmt.span, `${stmt.k} cannot be in a test`, why);
        if (stmt.k === "write") fail(stmt.span, `a test does not write ${stmt.path.root}: an effect does`, `say what the test starts from on its first lines, ${stmt.path.root} = value, or call an effect that writes it`);
        if (stmt.k === "assign" && prog.shared.has(stmt.name) && acted) {
          fail(stmt.span, `${stmt.name} = sets what the test starts from, and line ${acted} has already called an effect`, `move it above line ${acted}`);
        }
        const effectCall = (e: SExpr) => e.k === "call" && prog.effects.has(e.name);
        if (!acted && (stmt.k === "call" || stmt.k === "gateCall" || stmt.k === "at" || stmt.k === "queueFull" || (stmt.k === "let" && effectCall(stmt.expr)))) acted = String(stmt.span.line);
        statement(prog, stmt);
      });
    }
    if ((item.k === "view" || item.k === "message" || item.k === "screen") && item.allow) noEffectCall(prog, item.allow);
    if (item.k === "invariant") noEffectCall(prog, item.expr, "an invariant reads the state and does not change it");
    // A new identity is made by an effect, which the log keeps; what is read again at each start cannot make one.
    if (item.k === "shared" || item.k === "view" || item.k === "message" || item.k === "flow" || item.k === "migrate" || item.k === "invariant") {
      walkItem(item, (root) => walkExpr(root, rejectIdNew));
    }
    // Why a call was refused is the window's: a screen reads it, as it reads what is pending.
    if (item.k !== "screen" && item.k !== "component") {
      walkItem(item, (e) => {
        if (e.k === "refusal") fail(e.span, `refusal ${e.name} is what a window was told, and a screen reads it`, `if refusal ${e.name} is some(why) { text "{why}" }`);
      });
    }
  }
  checkCycles(prog);
  pureCycles(prog);
}

// A pure that calls itself, through others or not, may never end, and a window could ask for one that takes
// hours. `fold`, `map`, `sum`, and `count` are the loops, and they end with the list they walk.
function pureCycles(prog: Program) {
  const calls = new Map<string, { name: string; span: { line: number; col: number } }[]>();
  for (const pure of prog.pures.values()) {
    const found: { name: string; span: { line: number; col: number } }[] = [];
    walkExpr(pure.body, (e) => {
      if ((e.k === "call" || e.k === "preview") && prog.pures.has(e.name)) found.push({ name: e.name, span: e.span });
    });
    calls.set(pure.name, found);
  }
  const state = new Map<string, "open" | "done">();
  const path: string[] = [];
  const visit = (name: string) => {
    state.set(name, "open");
    path.push(name);
    for (const call of calls.get(name) ?? []) {
      if (state.get(call.name) === "open") {
        const loop = [...path.slice(path.indexOf(call.name)), call.name];
        fail(call.span, `pure ${name} calls ${call.name}, which calls back: ${loop.join(" -> ")}`, "a pure does not call itself; walk a list with fold, map, sum, or count");
      }
      if (!state.has(call.name)) visit(call.name);
    }
    path.pop();
    state.set(name, "done");
  };
  for (const name of calls.keys()) if (!state.has(name)) visit(name);
}

// What a `for` in an effect may do with each item: send a message, refuse, make a name, ask, and write the row the
// effect writes anyway. A row of each item is another row, written by a message to the effect that holds it, with a
// key made from the item, so each of them is one intention. The statements of the body are walked once each.
const IN_FOR = new Set(["after", "let", "if", "reject", "write"]);

function forBody(loop: Stmt & { k: "for" }) {
  // The item, and each name made from it in the body.
  const row = new Set([loop.item]);
  const fromRow = (e: SExpr) => freeNames(e).some((name) => row.has(name));
  eachStmt(loop.body, (stmt) => {
    if (stmt.k === "for") fail(stmt.span, "a for inside a for", "send a message for each item, and walk the inner list in the effect it calls");
    if (!IN_FOR.has(stmt.k)) fail(stmt.span, `${stmt.k === "call" ? "a call of an effect" : stmt.k} cannot be in a for`, "a for sends a message for each item, after 0.ms ... key item.id, and writes only the row the effect writes anyway");
    if (stmt.k === "let" && fromRow(stmt.expr)) row.add(stmt.name);
    if (stmt.k === "write") {
      const index = stmt.path.steps.find((step) => step.k === "index");
      if (index?.k === "index" && fromRow(index.i)) {
        fail(stmt.path.span, `a for writes the same row each time, and ${stmt.path.root} at each ${loop.item} is another row`, `send a message for each: after 0.ms ... key ${loop.item}.id`);
      }
    }
    if (stmt.k === "after" && stmt.key && !fromRow(stmt.key)) {
      fail(stmt.key.span, `a message sent in a for has a key made from ${loop.item}, so each is its own intention`, `key ${loop.item}.id`);
    }
  });
}

// `=` changes what a screen keeps for its window, a `local` or a `presence`. `<-` is the only write of shared state, and
// a name that the effect made is not changed. A name that is nothing at all is a mistake and was kept as a local.
function assignment(prog: Program, stmt: Stmt & { k: "assign" }, windowNames: Set<string>, made: Set<string>) {
  if (prog.shared.has(stmt.name)) fail(stmt.span, `${stmt.name} is shared, and \`=\` does not write shared state`, `write it with \`${stmt.name} <- value\``);
  if (made.has(stmt.name)) fail(stmt.span, `${stmt.name} is made in this effect, and a name that is made is not changed`, `make another with \`let\``);
  if (!windowNames.has(stmt.name)) {
    const near = didYouMean(stmt.name, [...windowNames]);
    fail(stmt.span, `${stmt.name} is not a local or a presence of any screen`, near ?? "`=` changes a `local` or a `presence` of the screen");
  }
}

// A value on a line of its own is what an effect gives back, so it is its last line, or the last line of the
// branches of its last `if`. Anywhere else it would be computed and dropped.
function results(body: Stmt[], tail: boolean) {
  body.forEach((stmt, i) => {
    const last = tail && i === body.length - 1;
    if (stmt.k === "result" && !last) fail(stmt.span, "a value on a line of its own does nothing here", "write it with <-, or make it the last line of the effect, which gives it back");
    // The last line of each branch of the last `if` is the last line too; a line of another block is not.
    for (const block of innerBlocks(stmt)) results(block, stmt.k === "if" && last);
  });
}

function statement(prog: Program, stmt: Stmt) {
  if (stmt.k === "write") writePath(prog, stmt);
  if (stmt.k === "drop") dropPath(prog, stmt);
  if (stmt.k === "tell") gesture(prog, stmt);
}

// What an effect can ask of the window is a closed list, and each has the arguments it needs.
function gesture(prog: Program, stmt: Stmt & { k: "tell" }) {
  const known = "the gestures are go, back, scroll, focus, and download";
  if (stmt.op === "go") {
    if (!prog.screens.has(stmt.arg)) fail(stmt.span, `tell go names a screen, and ${stmt.arg} is not one`, "tell go Detail(id)");
    return;
  }
  if (stmt.args.length > (stmt.op === "download" ? 1 : 0)) fail(stmt.span, `tell ${stmt.op} takes ${stmt.op === "download" ? "one text" : "no arguments"}`, stmt.op === "download" ? 'tell download "report.csv"(text)' : undefined);
  if (stmt.op === "back") {
    if (stmt.arg !== "") fail(stmt.span, "tell back takes nothing", "tell back");
  } else if (stmt.op === "scroll") {
    if (stmt.arg !== "top" && stmt.arg !== "bottom") fail(stmt.span, `tell scroll goes to "top" or "bottom"`, 'tell scroll "bottom"');
  } else if (stmt.op === "focus") {
    if (stmt.arg === "") fail(stmt.span, "tell focus names an input", 'tell focus "name"');
    const inputs = inputNames(prog);
    if (!inputs.has(stmt.arg)) fail(stmt.span, `no screen has an input named ${stmt.arg}`, didYouMean(stmt.arg, [...inputs]) ?? undefined);
  } else if (stmt.op === "download") {
    if (stmt.arg === "") fail(stmt.span, "tell download names the file", 'tell download "report.csv"(text)');
    if (stmt.args.length !== 1) fail(stmt.span, "tell download gives the text of the file", `tell download "${stmt.arg}"(text)`);
  } else {
    fail(stmt.span, `${stmt.op} is not something to tell a window`, known);
  }
}

function inputNames(prog: Program): Set<string> {
  const names = new Set<string>();
  const walk = (ui: Ui[]) => {
    for (const node of ui) {
      if (node.k === "input") names.add(node.name);
      if (node.k === "el" && node.model) names.add(node.model.name);
      if ("children" in node) walk(node.children as Ui[]);
      if (node.k === "if") {
        walk(node.then);
        walk(node.else);
      }
    }
  };
  for (const screen of prog.screens.values()) walk(screen.ui);
  return names;
}

function writePath(prog: Program, stmt: Stmt & { k: "write" }) {
  const { root, steps } = stmt.path;
  const shared = prog.shared.get(root);
  if (steps.length === 0) return;
  if (!shared) fail(stmt.path.span, `${root} is not shared state`, "a path is written only on a `shared` name: a row `rows[id]`, a field of a row `rows[id].field`, or a field of a shared record `record.field`");
  const collection = shared.init.k === "list";
  const first = steps[0]!;
  if (first.k === "field") {
    if (collection) fail(stmt.path.span, `${root} is a collection and has no fields of its own`, `write a row, ${root}[id].${first.name}`);
    if (steps.length > 1) fail(stmt.path.span, "a write goes one field deep", `write ${root}.${first.name} as a whole, or its own field one line at a time`);
    return;
  }
  if (!collection) fail(stmt.path.span, `${root} is not a collection and has no rows`, `write ${root} or a field of it, ${root}.field`);
  if (steps.length > 2 || (steps[1] && steps[1].k !== "field")) {
    fail(stmt.path.span, "a write names a row, or one field of a row", `${root}[id] <- row or ${root}[id].field <- value`);
  }
  if (steps.length === 1 && stmt.expr.k === "record") keyedRow(prog, root, first.i, stmt.expr);
}

// A row is found by its `id`, so the record that a collection holds says one, and the row written at a key has that key.
function keyedRow(prog: Program, root: string, key: SExpr, row: SExpr & { k: "record" }) {
  const record = prog.records.get(row.name);
  if (!record) return;
  const declared = record.fields.find((f) => f.name === "id");
  if (!declared) {
    fail(row.span, `${row.name} is kept in ${root} and has no id`, `a row is found by its id: add \`id: Id\` to record ${row.name}`);
  }
  if (declared.type.name !== "Id") fail(row.span, `the id of ${row.name} is ${declared.type.name}, and a row's id is an Id`, "write `id: Id`");
  const given = row.fields.find((f) => f.name === "id");
  if (given && key.k === "name" && given.value.k === "name" && key.n !== given.value.n) {
    fail((given.at ?? row.span), `the row written at ${root}[${key.n}] has the id ${given.value.n}`, `a row's id is the key it is written at: use \`id: ${key.n}\``);
  }
}

function dropPath(prog: Program, stmt: Stmt & { k: "drop" }) {
  const { root, steps } = stmt.path;
  const shared = prog.shared.get(root);
  if (!shared || shared.init.k !== "list" || steps.length !== 1 || steps[0]!.k !== "index") {
    fail(stmt.path.span, "a drop names a row of a collection", "drop rows[id]");
  }
}

// `allow` says who may, and it reads. An effect that is called from it would run in the middle of the question.
function noEffectCall(prog: Program, expr: SExpr, why?: string) {
  walkExpr(expr, (e) => {
    if (e.k === "call" && prog.effects.has(e.name)) fail(e.span, why ? `${e.name} is an effect, and ${why}` : `${e.name} is an effect, and an allow reads and does not call one`, why ? undefined : "call it in the body, after allow");
  });
}

// An effect that calls an effect runs it in the same commit. A loop of such calls has no end, so it is refused.
// Running one later with `after` is not a call and is not a loop.
function checkCycles(prog: Program) {
  const calls = new Map<string, { name: string; span: { line: number; col: number } }[]>();
  for (const effect of prog.effects.values()) {
    const made: { name: string; span: { line: number; col: number } }[] = [];
    eachStmt(effect.body, (stmt) => {
      if (stmt.k === "call" && prog.effects.has(stmt.name)) made.push({ name: stmt.name, span: stmt.span });
      const inExpr = (e: SExpr) => walkExpr(e, (node) => {
        if (node.k === "call" && prog.effects.has(node.name)) made.push({ name: node.name, span: node.span });
      });
      if (stmt.k === "let" || stmt.k === "assign" || stmt.k === "result" || stmt.k === "write") inExpr(stmt.expr);
      if (stmt.k === "if") inExpr(stmt.cond);
    });
    calls.set(effect.name, made);
  }
  const state = new Map<string, "open" | "done">();
  const path: string[] = [];
  const visit = (name: string) => {
    state.set(name, "open");
    path.push(name);
    for (const call of calls.get(name) ?? []) {
      const seen = state.get(call.name);
      if (seen === "open") {
        const loop = [...path.slice(path.indexOf(call.name)), call.name];
        fail(call.span, `effect ${name} calls ${call.name}, which calls back: ${loop.join(" -> ")}`, "an effect that calls itself never finishes; run the later one with `after`");
      }
      if (!seen) visit(call.name);
    }
    path.pop();
    state.set(name, "done");
  };
  for (const name of calls.keys()) if (!state.has(name)) visit(name);
}

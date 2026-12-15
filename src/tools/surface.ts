// `skelpy surface Home`: the contract of a screen, which no one writes and the compiler knows (docs/design/views.md,
// "The surface of a screen"). Each name the screen reads and where it lives, what of it is a person's, what is a
// copy that may be old; each pure the window runs; each effect it may call, who may, and what that changes; and the
// screens it opens. A person, an auditor, or an agent reads what a window receives here, and not in the code.
import { keptText, membersText, oneOf } from "./organisations.ts";
import { showExpr, showType } from "../syntax/show.ts";
import type { Program } from "../check/program.ts";
import type { SExpr } from "../syntax/expr.ts";
import type { Item } from "../syntax/parser.ts";
import { eachUi, uiActions, walkExpr, walkUi } from "../check/walk.ts";
import { showMarked } from "../check/types.ts";
import { readsGuests } from "../check/relation.ts";
import { fieldOwner, programMap, tiedReaders, type EffectMap, type ProgramMap } from "./map.ts";

// Where a value a screen reads lives, and so how it reaches the window.
export type Lives = "server" | "flow" | "total" | "address" | "window" | "presence" | "device" | "text" | "window state";

export type Reached = { name: string; lives: Lives; says: string };
export type Surface = {
  screen: string;
  address: string;
  allow: string;
  reads: Reached[];
  // The pures the window runs, and what of the server's state each reads.
  runs: string[];
  calls: EffectMap[];
  opens: string[];
};

// The surface of one screen of a program, or undefined when it has no screen of that name.
export function screenSurface(prog: Program, name: string, map: ProgramMap = programMap(prog)): Surface | undefined {
  const screen = prog.screens.get(name);
  if (!screen) return undefined;
  const reads: Reached[] = [];
  const reached = (one: Reached) => {
    if (!reads.some((other) => other.name === one.name && other.lives === one.lives)) reads.push(one);
  };
  for (const param of screen.params) reached({ name: param.name, lives: "address", says: `from the address, of kind ${showType(param.type)}, which the screen's allow checks again` });
  for (const [server, fields] of prog.reads.get(name) ?? []) {
    const flow = prog.flows.get(server);
    // On a screen a guest may open, a flow whose view lets in members alone sends a guest's window nothing.
    const shut = flow && prog.tenant && readsGuests(prog, screen.allow) && !readsGuests(prog, prog.views.get(flow.view)?.allow);
    if (flow) reached({ name: server, lives: "flow", says: `${flowText(prog, flow)}${shut ? "; a guest's window is sent none of them" : ""}` });
    else if (prog.shared.has(server)) reached({ name: server, lives: "server", says: sharedText(map, server, fields) });
  }
  for (const total of prog.totals.values()) {
    if (total.screen === name) reached({ name: showExpr(total.expr), lives: "total", says: `the ${total.expr.agg} of flow ${total.flow}, worked out on the server over every row the window may see, and sent as the one value, kept current` });
  }
  for (const [local, window] of prog.windows.get(name) ?? []) {
    const presence = screen.presence.find((stmt) => stmt.k === "presence" && stmt.name === local);
    if (window.presence) reached({ name: local, lives: "presence", says: `presence, of kind ${showMarked(window.ty)}, which the other windows ${presence && presence.k === "presence" && presence.across ? "of the person, on every screen," : "on this screen"} see` });
    else reached({ name: local, lives: "window", says: `in the window, of kind ${showMarked(window.ty)}, which the server receives only as what a call is given` });
  }
  for (const stmt of screen.own ?? []) {
    if (stmt.k === "derived") reached({ name: stmt.name, lives: "window", says: `derived, ${showExpr(stmt.expr)}, worked out again where it is read, and read only` });
  }
  eachUi(screen.ui, (node) => {
    if (node.k !== "given") return;
    for (const own of node.owns) reached({ name: own.name.replace(/'\d+$/, ""), lives: "device", says: `on the device only, for each ${node.component === name ? "window of the screen" : `${node.component} it shows`}; the server never receives it` });
  });
  const runs = new Set<string>();
  const opens = new Set<string>();
  const calls = new Set<string>();
  walkUi(screen.ui, (e: SExpr) => {
    if (e.k === "phrase") {
      const set = prog.texts.get(e.set);
      reached({ name: `t.${e.key}`, lives: "text", says: `a text of the language of the window${set ? `: ${set.languages.join(", ")}` : ""}` });
    }
    if (e.k === "pending") reached({ name: `pending ${e.name}`, lives: "window state", says: `whether a call of ${e.name} waits for the server` });
    if (e.k === "refusal") reached({ name: `refusal ${e.name}`, lives: "window state", says: `why the server refused the last call of ${e.name}` });
    if (e.k === "offline") reached({ name: "offline", lives: "window state", says: "whether the window has lost the server" });
    if (e.k === "forgotten") reached({ name: `forgotten ${showExpr(e.subject)}`, lives: "window state", says: "whether that person was forgotten" });
    if (e.k === "call" && prog.pures.has(e.name)) runs.add(e.name);
  });
  eachUi(screen.ui, (node) => {
    for (const action of uiActions(node)) {
      if (action.k === "call") calls.add(action.name);
      if (action.k === "go") opens.add(action.name);
    }
  });
  return {
    screen: name,
    address: addressText(prog, screen),
    allow: membersText(prog, screen) ? `to ${membersText(prog, screen)}${screen.allow ? `, ${openTo(screen.allow)}` : ""}` : openTo(screen.allow),
    reads,
    runs: [...runs].sort().map((pure) => pureText(prog, pure)),
    calls: [...calls].sort().flatMap((call) => map.effects.filter((effect) => effect.name === call)),
    opens: [...opens].sort(),
  };
}

// The surface of each screen, or of the one named; a name that is no screen says which there are.
export function surfacesOf(prog: Program, name?: string): Surface[] {
  const map = programMap(prog);
  if (name === undefined) return [...prog.screens.keys()].map((screen) => screenSurface(prog, screen, map)!);
  const one = screenSurface(prog, name, map);
  if (!one) throw new Error(`no screen is named ${name}; the screens are ${[...prog.screens.keys()].join(", ")}`);
  return [one];
}

// Who a condition lets in: `to anyone`, or `when` it holds.
export function openTo(allow: SExpr | null | undefined): string {
  return !allow || (allow.k === "name" && allow.n === "anyone") ? "to anyone" : `when ${showExpr(allow)}`;
}

// `/Seats/<room>`, or `/` for the home screen when it takes nothing.
function addressText(prog: Program, screen: Item & { k: "screen" }): string {
  if (screen.params.length === 0 && [...prog.screens.values()][0] === screen) return "/";
  const organisation = membersText(prog, screen) ? [`<${oneOf(prog)}>`] : [];
  return `/${[...organisation, screen.name, ...screen.params.map((param) => `<${param.name}>`)].join("/")}`;
}

function sharedText(map: ProgramMap, name: string, fields: Set<string> | null): string {
  const state = map.state.find((item) => item.name === name);
  const what = fields ? `the fields ${[...fields].sort().join(", ")} of it` : "it whole";
  const changed = state?.changedBy.length ? `, changed by ${state.changedBy.join(", ")}` : ", which nothing changes";
  return `on the server, of kind ${state?.type ?? "a value"}; the window receives ${what}, kept current${changed}`;
}

// The rows of a flow as a window receives them: the view and its fields, whose of them is a person's, what is a copy
// that may be old, to whom, which rows, and how many.
function flowText(prog: Program, flow: Item & { k: "flow" }): string {
  const view = prog.views.get(flow.view)!;
  const record = prog.records.get(view.of);
  const fields = view.fields.map((field) => {
    const found = record?.fields.find((item) => item.name === field);
    const owner = found ? fieldOwner(view, found) : undefined;
    const tied = found ? tiedReaders(prog, view, found) : undefined;
    if (owner) return `${field} (personal data of ${owner}, to that person${tied ? ` and ${tied}` : ""} only)`;
    return tied ? `${field} (to ${tied} only)` : field;
  });
  const copies = view.lookups.map((lookup) => `${lookup.name} (a copy read from ${lookup.replica}, which may be old)`);
  const kept = keptText(prog, flow.collection);
  const own = flow.where ? showExpr(flow.where) : null;
  const rows = kept ? (own ? `${kept}, where ${own}` : kept) : own ? `rows where ${own}` : "every row";
  const ties = relationsIn(view.allow);
  const again = ties.length ? `, and found again when the rows of ${ties.join(", ")} that tie the window's person change` : "";
  return `rows of ${flow.collection} through view ${view.name}: ${[...fields, ...copies].join(", ")}; open ${openTo(view.allow)}; ${rows}, at most ${flow.limit}, kept current${again}`;
}

// The collections of the relations a condition reads (check/relation.ts).
function relationsIn(expr: SExpr | null | undefined): string[] {
  const found = new Set<string>();
  if (expr) walkExpr(expr, (e) => {
    if (e.k === "related" && e.rows?.k === "name") found.add(e.rows.n);
  });
  return [...found].sort();
}

function pureText(prog: Program, name: string): string {
  const reads = pureReads(prog, name);
  return `${name}, run in the window${reads.length ? `, reading ${reads.join(", ")}` : ""}`;
}

// The shared names a pure reads, through the pures it calls.
function pureReads(prog: Program, name: string, seen = new Set<string>()): string[] {
  const pure = prog.pures.get(name);
  if (!pure || seen.has(name)) return [];
  seen.add(name);
  const out = new Set<string>();
  const visit = (e: SExpr) => {
    if (e.k === "name" && prog.shared.has(e.n) && !pure.params.some((param) => param.name === e.n)) out.add(e.n);
    if (e.k === "call" && prog.pures.has(e.name)) for (const read of pureReads(prog, e.name, seen)) out.add(read);
  };
  walkExpr(pure.body, visit);
  return [...out].sort();
}

// The surface as a person reads it.
// The surfaces of a program as `skelpy surface` and the agent's tool say them; a program with no screen says so.
export function surfacesText(surfaces: Surface[]): string {
  return surfaces.length ? surfaces.map(surfaceText).join("\n\n") : "the program has no screen, so no window reaches it";
}

export function surfaceText(surface: Surface): string {
  const out = [`Screen ${surface.screen}, at ${surface.address}, open ${surface.allow}`, "", "Reads"];
  const order: Lives[] = ["address", "server", "flow", "total", "window", "presence", "device", "text", "window state"];
  for (const lives of order) for (const one of surface.reads.filter((item) => item.lives === lives)) out.push(`- ${one.name}: ${one.says}`);
  if (surface.runs.length) out.push("", "Runs", ...surface.runs.map((line) => `- ${line}`));
  out.push("", "Calls");
  if (!surface.calls.length) out.push("- nothing");
  for (const effect of surface.calls) {
    out.push(`- ${effect.name}(${effect.params.join(", ")}), allowed ${effect.allow === "anyone" ? "to anyone" : `when ${effect.allow}`}`);
    const does = [
      ...(effect.changes.length ? [`changes ${effect.changes.join(", ")}`] : []),
      ...(effect.forgets ? ["forgets a person"] : []),
      ...(effect.calls.length ? [`calls ${effect.calls.join(", ")}`] : []),
      ...effect.schedules.map((line) => `schedules ${line}`),
      ...effect.writes.map((line) => `writes to ${line}`),
    ];
    out.push(`  ${does.length ? does.join("; ") : "changes nothing"}`);
  }
  if (surface.opens.length) out.push("", "Opens", ...surface.opens.map((line) => `- ${line}`));
  return out.join("\n");
}

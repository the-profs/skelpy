// Where each domain of a program runs (docs/design/domains.md): what the program keeps in one transaction stays
// together, and the rows of a collection nothing joins are spread over the nodes by their `Id`.
//
// An effect touches one domain: one row, one row with a scalar, or what it reads whole. The names an effect touches
// whole, its scalars and the collections it locks, and the collections of its rows, are joined into one group when
// they are more than one; a group is one domain, placed by its name. A collection locked anywhere is one domain too.
// In a program that keeps organisations apart, an organisation is one domain with every row of it. This file says
// where each name is, and how the domain of a call follows from its arguments; runtime/cluster.ts hashes a domain to
// a node.

import type { Program } from "./program.ts";
import { analyzeEffect } from "./effect/effects.ts";

// Where a name is: in a group, one domain; spread by row, each row placed by its `Id`; or with its organisation. A
// replica is placed as any name, and read on every node from the copy each node keeps of the others.
export type Placement = { k: "group"; name: string } | { k: "row" } | { k: "org" };

// How the domain of a call follows from its arguments: a group's; the row an argument names, by its place among the
// arguments a call gives, which secrets are not, or the caller; the
// organisation of the call; or none, as a call that touches only rows it makes, which runs where it is called.
export type Route = { k: "group"; name: string } | { k: "row"; param: number } | { k: "caller" } | { k: "org" } | { k: "here" };

export type Plan = {
  names: Map<string, Placement>;
  // Each group's names, sorted; a group is named by the first.
  groups: Map<string, string[]>;
  // Why each name is where it is, for `skelpy place`.
  why: Map<string, string>;
  routes: Map<string, Route>;
  // What cannot be placed: an effect that keeps an organisation's rows with a value of the whole program.
  problems: string[];
};

const plans = new WeakMap<Program, Plan>();

export function placeOf(prog: Program): Plan {
  let plan = plans.get(prog);
  if (!plan) {
    plan = makePlan(prog);
    plans.set(prog, plan);
  }
  return plan;
}

function makePlan(prog: Program): Plan {
  const tenant = prog.tenant;
  const byOrg = (name: string) => !!tenant && (tenant.organisations.has(name) || tenant.scoped.has(name));
  const parent = new Map<string, string>();
  const find = (name: string): string => {
    let root = name;
    while (parent.has(root) && parent.get(root) !== root) root = parent.get(root)!;
    parent.set(name, root);
    return root;
  };
  const join = (a: string, b: string) => {
    const [x, y] = [find(a), find(b)].sort();
    if (x !== y) parent.set(y!, x!);
  };
  const why = new Map<string, string>();
  const problems: string[] = [];
  const whole = new Set<string>();
  const touched = new Map<string, { names: string[]; rows: string[]; identities: Set<string> }>();

  for (const effect of prog.effects.values()) {
    const found = analyzeEffect(prog, effect);
    const rows = [...new Set([...found.identities].map((key) => key.slice(0, key.indexOf("\0"))))];
    const names = [...new Set([...found.whole, ...rows])].filter((name) => prog.shared.has(name));
    touched.set(effect.name, { names, rows, identities: found.identities });
    for (const name of effect.locks) {
      if (byOrg(name)) continue;
      whole.add(name);
      if (!why.has(name)) why.set(name, `effect ${effect.name} locks it`);
    }
    const orgs = names.filter(byOrg);
    const others = names.filter((name) => !byOrg(name));
    if (orgs.length && others.length) {
      problems.push(`effect ${effect.name} keeps ${orgs.join(", ")}, an organisation's, with ${others.join(", ")}, the whole program's, in one transaction`);
      continue;
    }
    // An effect outside the organisations, or across them, reads their rows where they are: an organisation's rows
    // are on the node of its Id, so it reads none whole, and finds a row only by the Id of its organisation.
    if (effect.place && tenant) {
      for (const name of [...found.whole].filter(byOrg)) {
        problems.push(`effect ${effect.name} locks ${name} ${effect.place === "across" ? "across" : "outside"} the organisations, whose rows are each on the node of its organisation, so no node holds it whole; a replica of it is read whole on every node`);
      }
      for (const key of [...found.identities].sort()) {
        const name = key.slice(0, key.indexOf("\0"));
        const token = key.slice(key.indexOf("\0") + 1);
        if (byOrg(name) && !tenant.organisations.has(name) && (token === "caller" || token.startsWith("param:"))) {
          problems.push(`effect ${effect.name} finds a row of ${name} by its own Id ${effect.place === "across" ? "across" : "outside"} the organisations, and the node of its organisation does not follow from it`);
        }
      }
    }
    if (others.length < 2) continue;
    for (const name of others.slice(1)) join(others[0]!, name);
    for (const name of others) {
      if (prog.shared.get(name)!.init.k !== "list") continue;
      whole.add(name);
      if (!why.has(name)) why.set(name, `effect ${effect.name} keeps it with ${others.filter((one) => one !== name).join(", ")}`);
    }
  }

  const names = new Map<string, Placement>();
  const groups = new Map<string, string[]>();
  for (const shared of prog.shared.values()) {
    const name = shared.name;
    if (byOrg(name)) {
      names.set(name, { k: "org" });
      why.set(name, "each row is its organisation's, and stays with it");
      continue;
    }
    const collection = shared.init.k === "list";
    // A collection joined to another name is whole, so one that is not is alone.
    if (collection && !whole.has(name)) {
      names.set(name, { k: "row" });
      why.set(name, "nothing keeps it whole, so each row is placed by its Id");
      continue;
    }
    const group = find(name);
    names.set(name, { k: "group", name: group });
    groups.set(group, [...(groups.get(group) ?? []), name].sort());
    if (!why.has(name)) why.set(name, collection ? "kept whole" : "a value of the whole program, one domain");
  }

  const routes = new Map<string, Route>();
  for (const effect of prog.effects.values()) {
    const { names: touches, rows, identities } = touched.get(effect.name)!;
    const group = touches.map((name) => names.get(name)).find((place) => place?.k === "group");
    if (group?.k === "group") {
      routes.set(effect.name, { k: "group", name: group.name });
      continue;
    }
    // Outside the organisations, or across them, a call runs on the node of the organisation an argument names, or
    // where it is called when it makes the organisation it touches.
    const inside = !effect.place && touches.some(byOrg);
    if (inside) {
      routes.set(effect.name, { k: "org" });
      continue;
    }
    const row = [...identities].find((key) => rows.includes(key.slice(0, key.indexOf("\0"))));
    const token = row?.slice(row.indexOf("\0") + 1) ?? "";
    // The place of the parameter among the arguments a call gives, which a secret is not one of.
    const param = token.startsWith("param:") ? effect.params.filter((one) => !one.secret).findIndex((one) => one.name === token.slice("param:".length)) : -1;
    routes.set(effect.name, param >= 0 ? { k: "row", param } : token === "caller" ? { k: "caller" } : { k: "here" });
  }
  return { names, groups, why, routes, problems };
}

// The plan as `skelpy place` prints it, with the node of each group when the nodes are given.
export function placeText(prog: Program, nodeOfGroup?: (group: string) => string): string {
  const plan = placeOf(prog);
  const lines: string[] = [];
  for (const [name, place] of [...plan.names].sort(([a], [b]) => (a < b ? -1 : 1))) {
    const where = place.k === "group" ? `group ${place.name}${nodeOfGroup ? `, on ${nodeOfGroup(place.name)}` : ""}` : place.k === "row" ? "spread by row" : "with its organisation";
    const copy = prog.shared.get(name)?.replicaOf ? `; a copy of ${prog.shared.get(name)!.replicaOf}, read on every node` : "";
    lines.push(`${name}: ${where}; ${plan.why.get(name)}${copy}`);
  }
  for (const problem of plan.problems) lines.push(`cannot be placed: ${problem}`);
  return lines.join("\n");
}

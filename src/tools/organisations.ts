// How the tools say where things are among the organisations of a program with a tenant (check/tenant.ts): the map,
// the surface of a screen, and the guarantees each read them from here.
import type { Program } from "../check/program.ts";
import type { Item } from "../syntax/parser.ts";

// The organisation in a sentence: `company`, after the record of the organisations.
export function oneOf(prog: Program): string {
  const record = prog.tenant!.record;
  const last = record.slice(record.lastIndexOf(".") + 1);
  return last[0]!.toLowerCase() + last.slice(1);
}

// Where an effect runs among the organisations.
export function placeText(prog: Program, place: "outside" | "across" | undefined): string {
  const one = oneOf(prog);
  if (place === "outside") return `outside any ${one}, where it may make one`;
  if (place === "across") return `across every ${one}`;
  return `inside the ${one} of the call`;
}

// Which rows of a collection a window's flow reads, before its own where; null for a collection of the whole program.
export function keptText(prog: Program, collection: string): string | null {
  const tenant = prog.tenant;
  if (!tenant || (!tenant.organisations.has(collection) && !tenant.scoped.has(collection))) return null;
  const one = oneOf(prog);
  const own = tenant.organisations.has(collection) ? `the ${one} the window is in` : `rows of the ${one} the window is in`;
  return collection === tenant.membersCollection ? `${own}, or, outside any, rows that name the caller` : own;
}

// Who opens a screen of an organisation, before its own allow; null for a screen outside any, or of a program
// without a tenant.
export function membersText(prog: Program, screen: Item & { k: "screen" }): string | null {
  return prog.tenant && !screen.outside ? `a member of the ${oneOf(prog)} the window is in` : null;
}

// What keeps the organisations apart, as sentences a reviewer reads and `--diff` compares.
export function tenantGuarantees(prog: Program): string[] {
  const tenant = prog.tenant;
  if (!tenant) return [];
  const one = oneOf(prog);
  const effects = [...prog.effects.values()];
  const named = (place: "outside" | "across") => effects.filter((effect) => effect.place === place).map((effect) => effect.name);
  const across = named("across");
  const outside = named("outside");
  return [
    `each row of ${[...tenant.scoped.keys()].sort().join(", ")} is one ${one}'s, by ${tenant.field}, which the server fills; an effect reads and writes the rows of the ${one} of its call, whose members alone call it`,
    `a window sees the rows of the ${one} it is in, which its address names and its person belongs to`,
    `across every ${one}: ${across.length ? across.join(", ") : "nothing"}; outside any: ${outside.length ? outside.join(", ") : "nothing"}`,
  ];
}

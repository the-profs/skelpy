// The address of a screen: the path a browser shows and keeps in its history, so a link opens the screen, a reload
// stays on it, and the browser's back goes where the window was. `go Chat(id)` is at `/Chat/<id>`, by the name of the
// screen's file wherever its folder is, and the home screen, when it takes nothing, at `/`. Each argument is one part of
// the path, written by its kind: an Id as its 32 hex digits, as `skelpy call` prints it; an Int in digits; a Money
// in its minor units; a Bool as true or false; a tag by its name; a Text as it is, with what a path cannot hold
// escaped. The compiler lets a screen take only these kinds. An address is read back with the program's types, and
// one that does not read as a screen of the program, with its arguments of their kinds, opens nothing. In a program
// with a tenant, a screen of an organisation is at the organisation's Id first, `/<id>/Projects`, and one that says
// `outside tenant` has none.
import type { Program } from "../../check/program.ts";
import type { SType } from "../../syntax/expr.ts";
import { fitsInt, idKey, idOfHex, reveal, show, vint, vtext, type Value } from "../../value/value.ts";
import { ADDRESS_MAX } from "../../wire/wire.ts";
import type { ScreenItem } from "./presence.ts";

// The kinds a screen's address holds, and so the kinds a screen may take.
export const ADDRESS_KINDS = ["Id", "Int", "Text", "Bool", "Money"];

// The home screen, which a window opens on: the one that says home, which the compiler puts first.
export function homeOf(prog: Program): ScreenItem | undefined {
  return prog.screens.values().next().value;
}

// The address of a window at a screen of the program, by its name, and `/` for one the program does not have.
export function pathAt(prog: Program, name: string, args: Value[], tenant?: Value): string {
  const screen = prog.screens.get(name);
  return screen ? screenPath(prog, screen, args, tenant) : "/";
}

export function screenPath(prog: Program, screen: ScreenItem, args: Value[], tenant?: Value): string {
  if (!screen.params.length && homeOf(prog) === screen) return "/";
  const parts = screen.name.split(".").map(encodeURIComponent);
  screen.params.forEach((_, i) => parts.push(encodeURIComponent(argPart(reveal(args[i])))));
  if (prog.tenant && !screen.outside && tenant?.t === "id") parts.unshift(idKey(tenant));
  return `/${parts.join("/")}`;
}

function argPart(value: Value | undefined): string {
  if (!value) return "";
  switch (value.t) {
    case "id":
      return idKey(value);
    case "int":
      return String(value.n);
    case "money":
      return String(value.cents);
    default:
      return show(value);
  }
}

// `tenant`: the organisation the address names, for a screen of one.
export type Place = { screen: ScreenItem; args: Value[]; tenant?: Value };

// The screen and arguments an address names, or null for one that names none of this program.
export function placeOfPath(prog: Program, path: string): Place | null {
  if (path.length > ADDRESS_MAX || !path.startsWith("/")) return null;
  if (path === "/") {
    const home = homeOf(prog);
    return home && !home.params.length ? { screen: home, args: [] } : null;
  }
  const parts: string[] = [];
  for (const raw of path.slice(1).split("/")) {
    try {
      parts.push(decodeURIComponent(raw));
    } catch {
      return null;
    }
  }
  // The organisation first, for a screen of one; a screen outside any has none.
  const tenant = prog.tenant && parts.length > 1 ? idOfHex(parts[0]!) : null;
  if (tenant) parts.shift();
  // A module's name has dots where its path has slashes; the screen is the one whose name the first parts make and
  // whose arguments are the rest.
  for (let cut = 1; cut <= parts.length; cut++) {
    const screen = prog.screens.get(parts.slice(0, cut).join("."));
    if (!screen || screen.params.length !== parts.length - cut) continue;
    if (prog.tenant && !screen.outside !== !!tenant) return null;
    const args: Value[] = [];
    for (let i = 0; i < screen.params.length; i++) {
      const value = readPart(prog, screen.params[i]!.type, parts[cut + i]!);
      if (!value) return null;
      args.push(value);
    }
    return { screen, args, ...(tenant ? { tenant } : {}) };
  }
  return null;
}

function readPart(prog: Program, type: SType, part: string): Value | null {
  switch (type.name) {
    case "Text":
      return vtext(part);
    case "Int": {
      if (!/^-?\d{1,19}$/.test(part)) return null;
      const n = BigInt(part);
      return fitsInt(n) ? vint(n) : null;
    }
    case "Money": {
      if (!/^-?\d{1,19}$/.test(part)) return null;
      const cents = BigInt(part);
      return fitsInt(cents) ? { t: "money", cents, cur: (type.arg?.name ?? "eur").toUpperCase() } : null;
    }
    case "Bool":
      return part === "true" ? { t: "bool", v: true } : part === "false" ? { t: "bool", v: false } : null;
    case "Id":
      return idOfHex(part);
    default: {
      // A tag of the enum, by the name it is shown with.
      const tag = prog.enums.get(type.name)?.tags.find((name) => name.slice(name.lastIndexOf(".") + 1) === part);
      return tag ? { t: "tag", name: tag } : null;
    }
  }
}

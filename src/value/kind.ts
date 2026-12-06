import type { Program } from "../check/program.ts";
import type { Ty } from "../check/types.ts";
import type { SType } from "../syntax/expr.ts";
import { fitsInt, type Value } from "./value.ts";

// What a value is, said the way a program says it: `Int`, `Money[eur]`, `List[Id]`, `Slot`. It is the
// runtime side of what the checker holds at compile time, for what comes from outside the program.
// A window sends whatever it likes, so an effect checks every argument against its parameters before
// it runs, and a value of the wrong kind never reaches `allow`, a write, or the log.
export function kindName(value: Value): string {
  switch (value.t) {
    case "int":
      return "Int";
    case "text":
      return "Text";
    case "bool":
      return "Bool";
    case "id":
      return "Id";
    case "money":
      return `Money[${value.cur.toLowerCase()}]`;
    case "list":
      return "List";
    case "rec":
      return value.type ?? "a record";
    case "tag":
      return value.name;
    case "none":
      return "none";
    case "some":
      return "some";
    case "personal":
      return `personal ${kindName(value.v)}`;
    case "forgotten":
      return "forgotten";
    case "sealed":
      return "sealed";
  }
}

// `null` when the value is of the kind, and what is wrong with it otherwise.
export function kindError(prog: Program, value: Value, type: SType): string | null {
  // A personal value is of the kind of what it holds. The server decides whose it is.
  if (value.t === "personal") return kindError(prog, value.v, type);
  if (value.t === "forgotten") return null;
  switch (type.name) {
    case "Int":
    case "Time":
      if (value.t === "int" && !fitsInt(value.n)) return `${value.n}, which is outside 64 bits`;
      return value.t === "int" ? null : mismatch(type, value);
    case "Text":
      return value.t === "text" ? null : mismatch(type, value);
    case "Bool":
      return value.t === "bool" ? null : mismatch(type, value);
    case "Id":
      return value.t === "id" && value.b.length === 16 ? null : mismatch(type, value);
    case "Money": {
      if (value.t !== "money") return mismatch(type, value);
      if (!fitsInt(value.cents)) return `${value.cents} cents, which is outside 64 bits`;
      // A currency is written in capitals, as `1000 eur` is read, so another spelling is not one of ours.
      const want = type.arg?.name.toUpperCase();
      return !want || want === value.cur ? null : mismatch(type, value);
    }
    case "List": {
      if (value.t !== "list") return mismatch(type, value);
      if (!type.arg) return null;
      for (const item of value.xs) {
        const wrong = kindError(prog, item, type.arg);
        if (wrong) return wrong;
      }
      return null;
    }
    case "Option": {
      if (value.t === "none") return null;
      if (!type.arg) return null;
      return kindError(prog, value.t === "some" ? value.v : value, type.arg);
    }
    case "secret":
      return null;
  }
  const tags = prog.enums.get(type.name);
  if (tags) return value.t === "tag" && tags.tags.includes(value.name) ? null : mismatch(type, value);
  const record = prog.records.get(type.name);
  const message = prog.messages.get(type.name);
  if (record || message) {
    if (value.t !== "rec") return mismatch(type, value);
    const source = record ?? prog.records.get(message!.of);
    // A record names its record when it says one, and it has every field it is made of: one that a window left
    // out would be a row that the program reads and finds without it.
    if (value.type !== undefined && value.type !== (record ? type.name : message!.of)) return `${value.type} where ${type.name} is asked for`;
    const wanted = record ? record.fields.map((f) => f.name) : message!.fields;
    for (const name of wanted) if (!value.f.some(([key]) => key === name)) return `${type.name} has no ${name}`;
    for (const [key, item] of value.f) {
      if (!wanted.includes(key)) return `${key} is not a field of ${type.name}`;
      const declared = source?.fields.find((f) => f.name === key);
      if (!declared) return `${key} is not a field of ${type.name}`;
      const wrong = kindError(prog, item, declared.type);
      if (wrong) return `${key} of ${type.name}: ${wrong}`;
    }
    return null;
  }
  return null;
}

function mismatch(type: SType, value: Value): string {
  const want = type.arg ? `${type.name}[${type.arg.name}]` : type.name;
  return `${kindName(value)} where ${want} is asked for`;
}

// The arguments of a call against the parameters of the effect: how many, and each one's kind.
// A secret parameter is not among them: the server gives the secret, and a caller never sends it.
// What the clock delivers was made by this server, a message with its marks; anything else came from outside.
export function argumentError(prog: Program, effect: string, all: { name: string; type: SType; secret?: boolean }[], args: Value[], outside = true): string | null {
  const params = all.filter((param) => !param.secret);
  if (args.length !== params.length) return `${effect} takes ${params.length} arguments, ${args.length} given`;
  for (let i = 0; i < params.length; i++) {
    const param = params[i]!;
    if (outside && madeByServer(args[i]!)) return `${param.name} of ${effect} holds a value that only the server makes`;
    const wrong = kindError(prog, args[i]!, param.type);
    if (wrong) return `${param.name} of ${effect} is ${wrong}`;
  }
  return null;
}

// A `personal` mark and `forgotten` are made by the server, so a value from outside never holds one.
export function madeByServer(value: Value): boolean {
  switch (value.t) {
    case "personal":
    case "forgotten":
    case "sealed":
      return true;
    case "list":
      return value.xs.some(madeByServer);
    case "some":
      return madeByServer(value.v);
    case "rec":
      return value.f.some(([, item]) => madeByServer(item));
    default:
      return false;
  }
}

// The kind the checker found for a name, said the way a program says a type, so one check serves both.
function typeOf(ty: Ty): SType | null {
  const at = { line: 0, col: 0 };
  switch (ty.k) {
    case "any":
      return null;
    case "int":
      return { name: "Int", span: at };
    case "text":
      return { name: "Text", span: at };
    case "bool":
      return { name: "Bool", span: at };
    case "id":
      return { name: "Id", span: at };
    case "time":
      return { name: "Time", span: at };
    case "money":
      return { name: "Money", ...(ty.cur ? { arg: { name: ty.cur, span: at } } : {}), span: at };
    case "tag":
      return ty.of ? { name: ty.of, span: at } : { name: "a tag", span: at };
    case "rec":
      return { name: ty.name, span: at };
    case "list":
    case "opt": {
      const of = typeOf(ty.of);
      return { name: ty.k === "list" ? "List" : "Option", ...(of ? { arg: of } : {}), span: at };
    }
    // A secret is never a value a window or a log holds, so it has no kind to check against.
    case "secret":
      return null;
  }
}

// What a window sets, against the kind of the name on its screen.
export function windowValueError(prog: Program, value: Value, ty: Ty): string | null {
  if (madeByServer(value)) return "a value that only the server makes";
  const type = typeOf(ty);
  if (!type) return null;
  if (type.name === "a tag") return value.t === "tag" ? null : `${kindName(value)} where a tag is asked for`;
  return kindError(prog, value, type);
}

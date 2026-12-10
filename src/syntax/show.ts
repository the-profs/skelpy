// An expression written back as a program writes it, so it reads back as the same expression: for a failed
// `expect`, for `skelpy map`, which shows a person the rules of a program in its own words, and for the move of a
// screen to a view. Parentheses are put where an operand is itself an operation, so
// what is shown reads as it is evaluated.
import type { Param, Path, SExpr, SType } from "./expr.ts";
import { PREC } from "./prec.ts";

// An operand of an operator, in parentheses when it binds less tightly: on the right, when it binds as tightly too,
// since the operators group to the left. An operand of a field, an index, or a method is an operation in parentheses.
function operand(expr: SExpr, around = Infinity, right = false): string {
  const shown = showExpr(expr);
  if (expr.k !== "binop") return shown;
  const mine = PREC[expr.op] ?? 0;
  return mine < around || (right && mine === around) ? `(${shown})` : shown;
}

export function showExpr(expr: SExpr): string {
  switch (expr.k) {
    case "name":
      return expr.n;
    case "int":
      return String(expr.n);
    case "text":
      return JSON.stringify(expr.s);
    case "interp":
      return `"${expr.parts.map((part) => (part.k === "lit" ? part.s.replace(/["\\{}]/g, (c) => `\\${c}`) : `{${showExpr(part.e)}}`)).join("")}"`;
    case "bool":
      return String(expr.v);
    case "money":
      return `${expr.cents} ${expr.cur.toLowerCase()}`;
    case "unop":
      return `${expr.op === "not" ? "not " : "-"}${operand(expr.a)}`;
    case "binop": {
      const mine = PREC[expr.op] ?? 0;
      return `${operand(expr.a, mine)} ${expr.op} ${operand(expr.b, mine, true)}`;
    }
    case "field":
      return `${operand(expr.a)}.${expr.name}`;
    case "index":
      return `${operand(expr.a)}[${showExpr(expr.i)}]`;
    case "call":
    case "preview":
      return `${expr.k === "preview" ? "preview " : ""}${expr.name}(${expr.args.map(showExpr).join(", ")})${expr.k === "call" && expr.as !== undefined ? ` as ${expr.as}${expr.in ? ` in ${showExpr(expr.in)}` : ""}` : ""}`;
    case "method":
      return `${operand(expr.recv)}.${expr.name}${expr.kind ? `[${expr.kind.name}]` : ""}(${expr.args.map(showExpr).join(", ")})${expr.purpose ? ` for ${expr.purpose.name}` : ""}`;
    case "is":
      return `${operand(expr.a)} is ${expr.pattern.k === "some" ? (expr.pattern.name ? `some(${expr.pattern.name})` : "some") : expr.pattern.k === "tag" ? expr.pattern.name : "none"}`;
    case "list":
      return `[${expr.xs.map(showExpr).join(", ")}]`;
    case "none":
      return "none";
    case "some":
      return `some(${showExpr(expr.value)})`;
    case "record":
      return `${expr.name} { ${expr.fields.map((field) => `${field.name}: ${showExpr(field.value)}`).join(", ")} }`;
    case "if":
      return `if ${showExpr(expr.cond)} { ${showExpr(expr.then)} } else { ${showExpr(expr.else)} }`;
    case "declassify":
      return `declassify ${operand(expr.expr)}`;
    case "forgotten":
      return `forgotten ${showExpr(expr.subject)}`;
    case "related": {
      const roles = expr.roles ? ` as ${expr.roles.length === 1 ? expr.roles[0] : `(${expr.roles.join(", ")})`}` : "";
      return `${operand(expr.who)} in ${operand(expr.row)}.${expr.relation.slice(expr.relation.lastIndexOf(".") + 1)}${roles}`;
    }
    case "currency":
      return `${operand(expr.a)} ${expr.cur.toLowerCase()}`;
    case "fold":
      return `fold(${showExpr(expr.list)}, ${showExpr(expr.init)}) { ${expr.acc}, ${expr.item} in ${showExpr(expr.body)} }`;
    case "map": {
      const args = [showExpr(expr.list), ...(expr.init ? [showExpr(expr.init)] : [])].join(", ");
      return `${expr.agg ?? "map"}(${args}) { ${expr.item} in ${showExpr(expr.body)}${expr.where ? ` where ${showExpr(expr.where)}` : ""} }${expr.by ? ` by ${expr.by}` : ""}`;
    }
    case "pending":
      return `pending ${expr.name}`;
    case "refusal":
      return `refusal ${expr.name}`;
    case "offline":
      return "offline";
    case "phrase":
      return `t.${expr.key}${expr.args.length ? `(${expr.args.map(showExpr).join(", ")})` : ""}`;
    default: {
      // Every form is shown above; a new one is a mistake the type checker finds here.
      const unknown: never = expr;
      return String((unknown as { k: string }).k);
    }
  }
}

// A type as it is written: `Option[Id]`.
// A path as it is written: `notes[id].text`.
export function showPath(path: Path): string {
  return path.root + path.steps.map((step) => (step.k === "field" ? `.${step.name}` : `[${showExpr(step.i)}]`)).join("");
}

export function showType(type: SType): string {
  return type.arg ? `${type.name}[${showType(type.arg)}]` : type.name;
}

// A parameter as it is written: `secret db: Secret`, `personal name of who: Text`.
export function showParam(param: Param): string {
  const name = param.personal ? `personal ${param.name} of ${param.personal}` : param.name;
  return `${param.secret ? "secret " : ""}${name}: ${showType(param.type)}`;
}

// A duration as a person says it: `2 years`, `30 days`, or in ms when it is no whole number of either.
export function showDuration(ms: number): string {
  const day = 86_400_000;
  const say = (n: number, unit: string) => `${n} ${unit}${n === 1 ? "" : "s"}`;
  if (ms % (365 * day) === 0) return say(ms / (365 * day), "year");
  if (ms % day === 0) return say(ms / day, "day");
  return `${ms} ms`;
}

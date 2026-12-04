import type { SExpr } from "./expr.ts";
import type { Ui } from "./ui.ts";
import { rec, vint, vtext, NONE, type Value } from "./value.ts";

export function uiValue(ui: Ui[]): Value {
  return { t: "list", xs: ui.map(oneUi) };
}

export function oneUi(node: Ui): Value {
  return faced(node, nodeBody(node));
}

export function faced(node: Ui, fields: Record<string, Value>): Value {
  const look = node.look;
  if (!look) return rec(fields);
  const face: Record<string, Value> = {};
  if (look.ink) face.ink = vtext(look.ink);
  if (look.paper) face.paper = vtext(look.paper);
  if (look.pad !== undefined) face.pad = vint(look.pad);
  if (look.radius !== undefined) face.radius = vint(look.radius);
  if (look.size !== undefined) face.size = vint(look.size);
  if (look.cap !== undefined) face.cap = vint(look.cap);
  if (look.grow !== undefined) face.grow = vint(look.grow);
  if (look.face) face.face = vtext(look.face);
  if (!Object.keys(face).length) return rec(fields);
  return rec({ ...fields, look: rec(face) });
}

export function nodeBody(node: Ui): Record<string, Value> {
  if (node.k === "column" || node.k === "row") {
    return { k: vtext(node.k), gap: vint(node.gap), children: uiValue(node.children) };
  }
  if (node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") {
    return { k: vtext(node.k), children: uiValue(node.children) };
  }
  if (node.k === "text") {
    return {
      k: vtext("text"),
      parts: {
        t: "list",
        xs: node.parts.map((p) =>
          p.k === "lit" ? rec({ k: vtext("lit"), s: vtext(p.s) }) : rec({ k: vtext("expr"), e: exprValue(p.e) }),
        ),
      },
    };
  }
  if (node.k === "button") return { k: vtext("button"), label: vtext(node.label), action: actionValue(node.action) };
  if (node.k === "if") {
    return { k: vtext("if"), cond: exprValue(node.cond), then: uiValue(node.then), else: uiValue(node.else) };
  }
  if (node.k === "for") {
    return {
      k: vtext("for"),
      item: vtext(node.item),
      flow: vtext(node.flow),
      args: { t: "list", xs: node.args.map(exprValue) },
      key: node.key ? exprValue(node.key) : NONE,
      source: node.source ? exprValue(node.source) : NONE,
      children: uiValue(node.children),
    };
  }
  if (node.k !== "input") return { k: vtext(node.k) };
  const callOf = (call: { name: string; args: SExpr[] } | null) =>
    call ? rec({ k: vtext("call"), name: vtext(call.name), args: { t: "list", xs: call.args.map(exprValue) } }) : NONE;
  return {
    k: vtext("input"),
    name: vtext(node.name),
    live: vint(node.liveMs),
    check: vtext(node.check ?? ""),
    hint: vtext(node.hint ?? ""),
    call: callOf(node.call),
    else: callOf(node.else),
  };
}

export function actionValue(a: { k: string; name?: string; args?: SExpr[]; expr?: SExpr }): Value {
  if (a.k === "back") return rec({ k: vtext("back") });
  if (a.k === "assign" && a.name && a.expr) return rec({ k: vtext("assign"), name: vtext(a.name), expr: exprValue(a.expr) });
  return rec({
    k: vtext(a.k),
    name: vtext(a.name ?? ""),
    args: { t: "list", xs: (a.args ?? []).map(exprValue) },
  });
}

export function exprValue(e: SExpr): Value {
  switch (e.k) {
    case "int":
      return rec({ k: vtext("int"), n: vint(e.n) });
    case "text":
      return rec({ k: vtext("text"), s: vtext(e.s) });
    case "bool":
      return rec({ k: vtext("bool"), v: { t: "bool", v: e.v } });
    case "money":
      return rec({ k: vtext("money"), cents: vint(e.cents), cur: vtext(e.cur) });
    case "name":
      return rec({ k: vtext("name"), n: vtext(e.n) });
    case "pending":
      return rec({ k: vtext("pending"), name: vtext(e.name) });
    case "forgotten":
      return rec({ k: vtext("forgotten"), subject: exprValue(e.subject) });
    case "list":
      return rec({ k: vtext("list"), xs: { t: "list", xs: e.xs.map(exprValue) } });
    case "unop":
      return rec({ k: vtext("unop"), op: vtext(e.op), a: exprValue(e.a) });
    case "binop":
      return rec({ k: vtext("binop"), op: vtext(e.op), a: exprValue(e.a), b: exprValue(e.b) });
    case "preview":
      return rec({ k: vtext("preview"), name: vtext(e.name), args: { t: "list", xs: e.args.map(exprValue) } });
    case "field":
      return rec({ k: vtext("field"), a: exprValue(e.a), name: vtext(e.name) });
    case "index":
      return rec({ k: vtext("index"), a: exprValue(e.a), i: exprValue(e.i) });
    case "none":
      return rec({ k: vtext("none") });
    case "some":
      return rec({ k: vtext("some"), value: exprValue(e.value) });
    case "is":
      return rec({
        k: vtext("is"),
        a: exprValue(e.a),
        pat: vtext(e.pattern.k),
        name: vtext(e.pattern.k === "none" ? "" : e.pattern.name),
      });
    case "fold":
      return rec({
        k: vtext("fold"),
        list: exprValue(e.list),
        init: exprValue(e.init),
        acc: vtext(e.acc),
        item: vtext(e.item),
        body: exprValue(e.body),
      });
    case "map":
      return rec({
        k: vtext("map"),
        list: exprValue(e.list),
        item: vtext(e.item),
        body: exprValue(e.body),
      });
    case "call":
      return rec({ k: vtext("call"), name: vtext(e.name), args: { t: "list", xs: e.args.map(exprValue) } });
    default:
      return rec({ k: vtext(e.k) });
  }
}

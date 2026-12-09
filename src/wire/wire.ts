import type { Aggregate, SExpr } from "../syntax/expr.ts";
import type { Ui } from "../syntax/ui.ts";
import { field, rec, vint, vtext, NONE, type Value } from "../value/value.ts";

// The paths the server answers itself. A screen's address starts with none of them, and the compiler says so.
export const ROUTES = {
  live: "/live",
  operator: "/operator",
  account: "/account",
  screens: "/screens",
  styles: "/styles",
  runtime: "/runtime.js",
  sheet: "/app.css",
  assets: "/assets",
} as const;

// So long an address at most, and so many addresses before it, as a window says them: a browser keeps longer ones,
// and a window of this program never makes them.
export const ADDRESS_MAX = 2048;
export const TRAIL_MAX = 64;

// A component put in its place is sent as its nodes, which are all the window draws of it, and with its own values
// when it has some, which the window keeps for it.
export function uiValue(ui: Ui[]): Value {
  return { t: "list", xs: placed(ui).map(oneUi) };
}

function placed(ui: Ui[]): Ui[] {
  return ui.flatMap((node) => (node.k === "given" && node.owns.length === 0 ? placed(node.children) : [node]));
}

function partsValue(parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }>): Value {
  return { t: "list", xs: parts.map((p) => (p.k === "lit" ? rec({ k: vtext("lit"), s: vtext(p.s) }) : rec({ k: vtext("expr"), e: exprValue(p.e) }))) };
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
  if (node.k === "form") {
    // What each input is cleared to when a call of the form commits.
    const resets = (node.resets ?? []).map((reset) => rec({ name: vtext(reset.name), init: exprValue(reset.init) }));
    return { k: vtext("form"), children: uiValue(node.children), resets: { t: "list", xs: resets } };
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
  if (node.k === "button") {
    return {
      k: vtext("button"),
      label: vtext(node.label),
      parts: { t: "list", xs: node.parts.map((p) => (p.k === "lit" ? rec({ k: vtext("lit"), s: vtext(p.s) }) : rec({ k: vtext("expr"), e: exprValue(p.e) }))) },
      action: actionValue(node.action),
    };
  }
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
  if (node.k === "el") {
    return {
      k: vtext("el"),
      tag: vtext(node.tag),
      attrs: { t: "list", xs: node.attrs.map((attr) => rec({ name: vtext(attr.name), parts: partsValue(attr.parts), bound: { t: "bool", v: attr.bound === true } })) },
      on: { t: "list", xs: node.on.map((on) => rec({ event: vtext(on.event), action: actionValue(on.action), ...(on.when ? { when: exprValue(on.when) } : {}) })) },
      model: node.model ? rec({ name: vtext(node.model.name), kind: vtext(node.model.kind ?? "Text") }) : NONE,
      scroll: vtext(node.scroll ?? ""),
      form: { t: "bool", v: node.form === true },
      live: vint(node.liveMs ?? 0),
      resets: { t: "list", xs: (node.resets ?? []).map((reset) => rec({ name: vtext(reset.name), init: exprValue(reset.init) })) },
      children: uiValue(node.children),
    };
  }
  if (node.k === "given") {
    return {
      k: vtext("given"),
      owns: { t: "list", xs: node.owns.map((own) => rec({ name: vtext(own.name), init: exprValue(own.expr) })) },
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
    placeholder: vtext(node.placeholder ?? ""),
    label: vtext(node.label ?? ""),
    call: callOf(node.call),
    else: callOf(node.else),
    kind: vtext(node.kind ?? "Text"),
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
    case "interp":
      return rec({ k: vtext("interp"), parts: { t: "list", xs: e.parts.map((part) => (part.k === "lit" ? rec({ k: vtext("lit"), s: vtext(part.s) }) : rec({ k: vtext("expr"), e: exprValue(part.e) }))) } });
    case "bool":
      return rec({ k: vtext("bool"), v: { t: "bool", v: e.v } });
    case "money":
      return rec({ k: vtext("money"), cents: vint(e.cents), cur: vtext(e.cur) });
    case "name":
      return rec({ k: vtext("name"), n: vtext(e.n) });
    case "pending":
      return rec({ k: vtext("pending"), name: vtext(e.name) });
    case "refusal":
      return rec({ k: vtext("refusal"), name: vtext(e.name) });
    case "offline":
      return rec({ k: vtext("offline") });
    case "phrase":
      return rec({ k: vtext("phrase"), set: vtext(e.set), key: vtext(e.key), args: { t: "list", xs: e.args.map(exprValue) } });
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
        agg: vtext(e.agg ?? ""),
        ...(e.init ? { init: exprValue(e.init) } : {}),
        ...(e.by ? { by: vtext(e.by) } : {}),
        ...(e.where ? { where: exprValue(e.where) } : {}),
      });
    case "call":
      return rec({ k: vtext("call"), name: vtext(e.name), args: { t: "list", xs: e.args.map(exprValue) } });
    case "method":
      return rec({ k: vtext("method"), recv: exprValue(e.recv), name: vtext(e.name), args: { t: "list", xs: e.args.map(exprValue) } });
    case "if":
      return rec({ k: vtext("if"), cond: exprValue(e.cond), then: exprValue(e.then), else: exprValue(e.else) });
    case "currency":
      return rec({ k: vtext("currency"), a: exprValue(e.a), cur: vtext(e.cur) });
    default:
      return rec({ k: vtext(e.k) });
  }
}

export function valueToExpr(v: Value): SExpr {
  const span = { line: 1, col: 1 };
  if (v.t !== "rec") return { k: "int", n: 0n, span };
  const k = field(v, "k");
  const kind = k?.t === "text" ? k.s : "";
  const get = (name: string) => field(v, name);
  const textAt = (name: string, or: string) => {
    const got = get(name);
    return got?.t === "text" ? got.s : or;
  };
  const intAt = (name: string, or: bigint) => {
    const got = get(name);
    return got?.t === "int" ? got.n : or;
  };
  const boolAt = (name: string, or: boolean) => {
    const got = get(name);
    return got?.t === "bool" ? got.v : or;
  };
  if (kind === "int") return { k: "int", n: (intAt("n", 0n)), span };
  if (kind === "text") return { k: "text", s: textAt("s", ""), span };
  if (kind === "interp") {
    const parts = get("parts");
    return {
      k: "interp",
      parts: parts?.t === "list"
        ? parts.xs.map((part) => {
            const s = field(part, "s");
            return field(part, "k")?.t === "text" && (field(part, "k") as { s: string }).s === "lit" ? { k: "lit" as const, s: s?.t === "text" ? s.s : "" } : { k: "expr" as const, e: valueToExpr(field(part, "e") ?? NONE) };
          })
        : [],
      span,
    };
  }
  if (kind === "bool") return { k: "bool", v: boolAt("v", false), span };
  if (kind === "money") {
    return {
      k: "money",
      cents: intAt("cents", 0n),
      cur: textAt("cur", "EUR"),
      span,
    };
  }
  if (kind === "name") return { k: "name", n: textAt("n", ""), span };
  if (kind === "pending") return { k: "pending", name: textAt("name", ""), span };
  if (kind === "refusal") return { k: "refusal", name: textAt("name", ""), span };
  if (kind === "offline") return { k: "offline", span };
  if (kind === "phrase") {
    const args = get("args");
    return { k: "phrase", set: textAt("set", ""), key: textAt("key", ""), args: args?.t === "list" ? args.xs.map(valueToExpr) : [], span };
  }
  if (kind === "forgotten") return { k: "forgotten", subject: valueToExpr(get("subject") ?? { t: "none" }), span };
  if (kind === "unop") {
    return { k: "unop", op: textAt("op", "") === "neg" ? "neg" : "not", a: valueToExpr(get("a") ?? NONE), span };
  }
  if (kind === "binop") {
    return {
      k: "binop",
      op: textAt("op", "+"),
      a: valueToExpr(get("a") ?? NONE),
      b: valueToExpr(get("b") ?? NONE),
      span,
    };
  }
  if (kind === "preview") {
    const args = get("args");
    return {
      k: "preview",
      name: textAt("name", ""),
      args: args?.t === "list" ? args.xs.map(valueToExpr) : [],
      span,
    };
  }
  if (kind === "field") {
    return { k: "field", a: valueToExpr(get("a") ?? NONE), name: textAt("name", ""), span };
  }
  if (kind === "index") {
    return { k: "index", a: valueToExpr(get("a") ?? NONE), i: valueToExpr(get("i") ?? NONE), span };
  }
  if (kind === "currency") {
    return { k: "currency", a: valueToExpr(get("a") ?? NONE), cur: textAt("cur", "EUR"), span };
  }
  if (kind === "none") return { k: "none", span };
  if (kind === "some") return { k: "some", value: valueToExpr(get("value") ?? NONE), span };
  if (kind === "is") {
    const pat = textAt("pat", "none");
    const name = textAt("name", "");
    const pattern = pat === "some" ? { k: "some" as const, name } : pat === "tag" ? { k: "tag" as const, name } : { k: "none" as const };
    return { k: "is", a: valueToExpr(get("a") ?? NONE), pattern, span };
  }
  if (kind === "fold") {
    return {
      k: "fold",
      list: valueToExpr(get("list") ?? NONE),
      init: valueToExpr(get("init") ?? NONE),
      acc: textAt("acc", "acc"),
      item: textAt("item", "item"),
      body: valueToExpr(get("body") ?? NONE),
      span,
    };
  }
  if (kind === "map") {
    return {
      k: "map",
      list: valueToExpr(get("list") ?? NONE),
      item: textAt("item", "item"),
      body: valueToExpr(get("body") ?? NONE),
      span,
      ...(get("agg")?.t === "text" && (get("agg") as { s: string }).s ? { agg: (get("agg") as { s: string }).s as Aggregate } : {}),
      ...(get("where") ? { where: valueToExpr(get("where")!) } : {}),
      ...(get("init") ? { init: valueToExpr(get("init")!) } : {}),
      ...(get("by")?.t === "text" ? { by: (get("by") as { s: string }).s } : {}),
    };
  }
  if (kind === "call") {
    const args = get("args");
    return { k: "call", name: textAt("name", ""), args: args?.t === "list" ? args.xs.map(valueToExpr) : [], span };
  }
  if (kind === "method") {
    const args = get("args");
    return {
      k: "method",
      recv: valueToExpr(get("recv") ?? NONE),
      name: textAt("name", ""),
      args: args?.t === "list" ? args.xs.map(valueToExpr) : [],
      span,
    };
  }
  if (kind === "if") return { k: "if", cond: valueToExpr(get("cond") ?? NONE), then: valueToExpr(get("then") ?? NONE), else: valueToExpr(get("else") ?? NONE), span };
  if (kind === "list") {
    const xs = get("xs");
    return { k: "list", xs: xs?.t === "list" ? xs.xs.map(valueToExpr) : [], span };
  }
  return { k: "name", n: "", span };
}

import type { Span } from "../errors/errors.ts";
import type { Param, SExpr, SType } from "./expr.ts";

export type Action =
  | { k: "call"; name: string; args: SExpr[]; span: Span }
  | { k: "assign"; name: string; expr: SExpr; span: Span }
  // `in`: the organisation a screen of one opens in, `go Projects() in m.company`, in a program with a tenant.
  | { k: "go"; name: string; args: SExpr[]; in?: SExpr; span: Span }
  | { k: "back"; span: Span };

export type CallRef = { name: string; args: SExpr[] };

export type Look = {
  ink?: string;
  paper?: string;
  pad?: number;
  radius?: number;
  size?: number;
  cap?: number;
  grow?: number;
  face?: string;
};

// A text with holes: what an attribute or a text node of a view holds.
export type Parts = Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }>;

// An attribute of an element of a view. `bound` is `:name="expr"`: the attribute is the value, and a `Bool` sets it
// or takes it away; otherwise it is a text with holes.
export type Attr = { name: string; parts: Parts; bound?: true; span: Span };

// What an element of a view does when the user acts on it: `@click="book(n)"`, and `when`, a condition without which
// it does nothing: `@enter="join(address) when has_at(address)"`.
export type On = { event: string; action: Action; when?: SExpr; span: Span };

// What a screen draws (docs/design/views.md): the elements of a view's template and its texts, a condition, the rows
// of a flow or a list, a component used and the slots it fills, and a component put in its place.
export type Ui = { span: Span } & (
  | { k: "text"; parts: Parts }
  | { k: "if"; cond: SExpr; then: Ui[]; else: Ui[] }
  | { k: "for"; item: string; flow: string; source: SExpr | null; args: SExpr[]; key: SExpr | null; children: Ui[] }
  // A component used: its props and events by name, the attributes that fall through to its root, and what it is
  // given for each slot, by name, "" for the one without a name.
  | { k: "component"; name: string; args: { name: string; expr?: SExpr; action?: Action }[]; attrs?: Attr[]; slots?: { name: string; children: Ui[] }[] }
  // An element: an HTML tag, its attributes, what it does when acted on, and what Skelpy keeps of it: `model`, the
  // `local` or `own` an input is bound to; `scroll`, the flow whose window it is; `form`, whether its inputs clear
  // when a call of its buttons commits; `liveMs`, how long `@input` waits. `model.kind` is `Int` for an input bound to
  // an `Int`, which the compiler says; `resets`, of an element with `s-form`, is each input inside it and the value it
  // starts with.
  | { k: "el"; tag: string; attrs: Attr[]; on: On[]; model?: { name: string; span: Span; kind?: "Int" }; scroll?: string; form?: true; liveMs?: number; resets?: { name: string; init: SExpr }[]; children: Ui[] }
  // Where a component puts what it was given: the slot of that name, or what it holds when it was given nothing.
  | { k: "slot"; name: string; children: Ui[] }
  // A component put in its place, which the compiler makes: what it was given for each prop, of the kind the prop
  // is, checked where it was given, the own values of this instance, renamed for it, and its nodes. It shows nothing
  // of its own. A screen with own values of its own is one too, around its nodes.
  | { k: "given"; component: string; props: { name: string; expr: SExpr; type: SType }[]; owns: { name: string; expr: SExpr }[]; children: Ui[] }
  // A widget put in its place (roadmap 3.10): the file the window fetches, what it is given for each prop, the action
  // of each event with the names the widget gives it, and the attributes of the frame it runs in.
  | { k: "widget"; name: string; address: string; props: { name: string; expr: SExpr; type: SType }[]; on: { event: string; params: Param[]; action: Action; span: Span }[]; attrs: Attr[] }
);

// The nodes a screen of a `.sky` file was written with before 3.9: read only so that `skelpy check --fix` moves it
// to a view (tools/views.ts), and refused by the compiler.
export type OldUi = { span: Span; look?: Look } & (
  | { k: "column" | "row"; gap: number; children: OldUi[] }
  | { k: "scroll" | "table" | "cell" | "layer" | "form"; children: OldUi[] }
  | { k: "text"; parts: Parts }
  | { k: "button"; label: string; parts: Parts; action: Action }
  | { k: "if"; cond: SExpr; then: OldUi[]; else: OldUi[] }
  | { k: "for"; item: string; flow: string; source: SExpr | null; args: SExpr[]; key: SExpr | null; children: OldUi[] }
  | { k: "component"; name: string; args: { name: string; expr?: SExpr; action?: Action }[] }
  | { k: "input"; name: string; liveMs: number; check: string | null; hint: string | null; placeholder: string | null; label: string | null; call: CallRef | null; else: CallRef | null; kind?: "Int" }
);

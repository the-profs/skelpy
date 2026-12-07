import type { Span } from "../errors/errors.ts";
import type { SExpr } from "./expr.ts";

export type Action =
  | { k: "call"; name: string; args: SExpr[]; span: Span }
  | { k: "assign"; name: string; expr: SExpr; span: Span }
  | { k: "go"; name: string; args: SExpr[]; span: Span }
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

export type Ui = {
  span: Span;
  look?: Look;
} & (
  | { k: "column" | "row"; gap: number; children: Ui[] }
  | { k: "scroll" | "table" | "cell" | "layer"; children: Ui[] }
  // A form gathers inputs and the buttons that send them: a button sends once a gesture, Enter in an input presses the
  // first button that calls, and the inputs are cleared to what their locals start with when the call commits.
  // `resets` is filled by the compiler: each input of the form and the value its local starts with.
  | { k: "form"; children: Ui[]; resets?: { name: string; init: SExpr }[] }
  | { k: "text"; parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }> }
  | { k: "button"; label: string; parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }>; action: Action }
  | { k: "if"; cond: SExpr; then: Ui[]; else: Ui[] }
  | { k: "for"; item: string; flow: string; source: SExpr | null; args: SExpr[]; key: SExpr | null; children: Ui[] }
  | { k: "component"; name: string; args: { name: string; expr?: SExpr; action?: Action }[] }
  // `input seats: Int` reads what is typed as a whole number, on the device before it is sent and on the server after.
  | { k: "input"; name: string; liveMs: number; check: string | null; hint: string | null; placeholder: string | null; label: string | null; call: CallRef | null; else: CallRef | null; kind?: "Int" }
);

// A node that holds others and shows them, with nothing of its own to compute.
export type Box = Ui & { k: "column" | "row" | "scroll" | "table" | "cell" | "layer" | "form" };
const BOXES = new Set(["column", "row", "scroll", "table", "cell", "layer", "form"]);
export function isBox(node: Ui): node is Box {
  return BOXES.has(node.k);
}

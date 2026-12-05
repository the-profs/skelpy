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
  | { k: "text"; parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }> }
  | { k: "button"; label: string; parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }>; action: Action }
  | { k: "if"; cond: SExpr; then: Ui[]; else: Ui[] }
  | { k: "for"; item: string; flow: string; source: SExpr | null; args: SExpr[]; key: SExpr | null; children: Ui[] }
  | { k: "component"; name: string; args: { name: string; expr?: SExpr; action?: Action }[] }
  | { k: "input"; name: string; liveMs: number; check: string | null; hint: string | null; placeholder: string | null; label: string | null; call: CallRef | null; else: CallRef | null }
);

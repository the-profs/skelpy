// A `.skyview` file: a screen or a component, as Vue writes one (docs/design/views.md). `<skelpy setup>` holds the
// Skelpy of it, read by the parser of every program, and `<template>` its markup, read here into the tree a screen
// already has: elements, texts with holes, and `if` and `for` for `s-if` and `s-for`. Every expression is read from
// its place in the file, so a mistake in it names that place.
import { fail, type Span } from "../errors/errors.ts";
import * as parser from "./parser.ts";
import type { Item } from "./parser.ts";
import { readSource } from "./source.ts";
import type { SExpr } from "./expr.ts";
import type { Action, Attr, On, Parts, Ui } from "./ui.ts";

// The elements that have no end tag.
export const VOID: ReadonlySet<string> = new Set(["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"]);
// What runs code or puts markup into the page, which a view never holds.
export const FORBIDDEN: ReadonlySet<string> = new Set(["script", "style", "iframe", "object", "embed", "base", "meta", "link", "frame", "frameset", "applet", "portal"]);
// What an element does when the user acts on it, by the name written after `@`.
export const EVENTS: ReadonlySet<string> = new Set(["click", "submit", "input", "change", "enter", "cancel"]);
// The attributes whose value is an address, which is a page's own, or of the web, and never code.
const ADDRESSES = new Set(["href", "xlink:href", "src", "action", "formaction", "poster", "cite", "srcset"]);

// The code of a view as it is read, each piece with its place in the file, while `viewCode` asks for it: `skelpy move`
// renames what a view names with them, as it does in a module.
let pieces: { src: string; at: Span }[] | null = null;

function recorded<T>(read: (source: string, file: string, at: Span) => T): (source: string, file: string, at: Span) => T {
  return (source, file, at) => {
    pieces?.push({ src: source, at });
    return read(source, file, at);
  };
}

const parseExprAt = recorded(parser.parseExprAt);
const parseConditionAt = recorded(parser.parseConditionAt);
const parseActionAt = recorded(parser.parseActionAt);
const parseOnAt = recorded(parser.parseOnAt);
const parseForAt = recorded(parser.parseForAt);

// Every piece of code a view holds, its setup and what its template binds, each with its place in the file.
export function viewCode(text: string, file: string): { src: string; at: Span }[] {
  pieces = [];
  try {
    parseView(text, file);
    return pieces;
  } finally {
    pieces = null;
  }
}

type Raw = { tag: string; attrs: RawAttr[]; children: RawNode[]; span: Span };
type RawAttr = { name: string; value: string | null; span: Span; valueAt: Span };
type RawNode = { k: "el"; el: Raw } | { k: "text"; s: string; span: Span };

// A view's file read whole: its setup's items, with the screen or the component last, its template in it.
export function parseView(text: string, file: string): Item[] {
  const source = readSource(text);
  const name = file.replace(/^.*\//, "").replace(/\.skyview$/, "");
  const reader = new Reader(source, file);
  const blocks = reader.blocks();
  const setup = blocks.find((block) => block.tag === "skelpy");
  const template = blocks.find((block) => block.tag === "template");
  if (!setup) fail({ line: 1, col: 1, file }, `${file} has no <skelpy setup>`, "<skelpy setup> ... </skelpy>");
  if (!template) fail({ line: 1, col: 1, file }, `${file} has no <template>`, "<template> ... </template>");
  const words = setup.attrs.map((attr) => attr.name);
  if (!words.includes("setup")) fail(setup.span, "the block of Skelpy in a view is <skelpy setup>");
  for (const word of words) if (!["setup", "screen", "home"].includes(word)) fail(setup.span, `<skelpy setup> takes screen and home, and not ${word}`);
  const screen = words.includes("screen");
  if (words.includes("home") && !screen) fail(setup.span, "home is said of a screen: <skelpy setup screen home>");
  if (!/^[A-Z][A-Za-z0-9]*$/.test(name)) fail({ line: 1, col: 1, file }, `${name} is not the name of a screen or a component: it starts with a capital letter, as a tag that uses it does`);
  pieces?.push({ src: setup.body, at: setup.bodyAt });
  const items = parser.parseSetup(setup.body, file, setup.bodyAt, { name, screen, span: { line: 1, col: 1, file } });
  const view = items.at(-1) as Item & { k: "screen" | "component" };
  const roots = template.children.filter((node) => node.k === "el");
  if (roots.length !== 1 || template.children.some((node) => node.k === "text" && node.s.trim())) {
    fail(template.span, "a <template> holds one element, the root", "put what it shows inside one element");
  }
  view.ui = new Template(file, screen).nodes(template.children);
  if (words.includes("home")) (view as Item & { k: "screen" }).home = true;
  return items;
}

// An icon, `icons/Trash.svg`: a component with no props, named by its file, whose root is its `<svg>`. It is read
// as a template is, so one that runs code does not compile.
export function parseIcon(text: string, file: string): Item & { k: "component" } {
  const source = readSource(text);
  const name = file.replace(/^.*\//, "").replace(/\.svg$/, "");
  const root = new Reader(source, file).svg();
  const ui = new Template(file, false).nodes([root]);
  return { k: "component", name, params: [], own: [], ui, span: { line: 1, col: 1, file } };
}

// The markup of a template, as the tree a screen has.
class Template {
  constructor(private readonly file: string, private readonly screen: boolean) {}

  nodes(raw: RawNode[]): Ui[] {
    const out: Ui[] = [];
    // `s-if`, `s-else-if`, and `s-else` are one `if`, read from the elements that stand side by side.
    let chain: (Ui & { k: "if" }) | null = null;
    for (const node of raw) {
      if (node.k === "text") {
        if (!node.s.trim()) continue;
        chain = null;
        // Blank space is one space, as a browser shows it; each hole is read where it is written.
        const parts = this.parts(node.s, node.span).map((part) => (part.k === "lit" ? { k: "lit" as const, s: entities(part.s.replace(/\s+/g, " "), node.span) } : part));
        out.push({ k: "text", parts, span: node.span });
        continue;
      }
      const el = node.el;
      const cond = el.attrs.find((attr) => attr.name === "s-if" || attr.name === "s-else-if" || attr.name === "s-else");
      if (cond?.name === "s-if") {
        chain = { k: "if", cond: parseConditionAt(this.code(cond), this.file, cond.valueAt), then: [this.element(el)], else: [], span: cond.span };
        out.push(chain);
        continue;
      }
      if (cond) {
        if (!chain) fail(cond.span, `${cond.name} follows an element with s-if or s-else-if`);
        // `chain` is the last `if` of the chain, whose `else` this element is.
        const last = chain;
        if (cond.name === "s-else") {
          if (cond.value !== null) fail(cond.span, "s-else takes no condition", "s-else-if=\"...\"");
          last.else = [this.element(el)];
          chain = null;
        } else {
          const next: Ui & { k: "if" } = { k: "if", cond: parseConditionAt(this.code(cond), this.file, cond.valueAt), then: [this.element(el)], else: [], span: cond.span };
          last.else = [next];
          chain = next;
        }
        continue;
      }
      chain = null;
      out.push(this.element(el));
    }
    return out;
  }

  // An element, with `s-for` around it when it has one.
  private element(el: Raw): Ui {
    const each = el.attrs.find((attr) => attr.name === "s-for");
    const node = this.plain(el);
    if (!each) return node;
    const head = parseForAt(this.code(each), this.file, each.valueAt);
    return { k: "for", ...head, children: [node], span: each.span };
  }

  private plain(el: Raw): Ui {
    if (el.tag === "slot") {
      if (this.screen) fail(el.span, "a screen is given nothing to show, and has no <slot>", "a component has slots");
      const name = el.attrs.find((attr) => attr.name === "name");
      for (const attr of el.attrs) if (attr.name !== "name") fail(attr.span, `a <slot> takes a name, and not ${attr.name}`);
      return { k: "slot", name: name?.value ?? "", children: this.nodes(el.children), span: el.span };
    }
    if (/^[A-Z]/.test(el.tag)) return this.component(el);
    if (FORBIDDEN.has(el.tag)) fail(el.span, `a view does not hold <${el.tag}>`, el.tag === "style" || el.tag === "link" ? 'style "file.css" in the setup brings a stylesheet' : "a view runs no code of its own and loads nothing but its files");
    const attrs: Attr[] = [];
    const on: On[] = [];
    let model: { name: string; span: Span } | undefined;
    let scroll: string | undefined;
    let form = false;
    let liveMs: number | undefined;
    for (const attr of el.attrs) {
      if (attr.name === "s-if" || attr.name === "s-else-if" || attr.name === "s-else" || attr.name === "s-for") continue;
      if (attr.name.startsWith("@")) {
        const event = attr.name.slice(1);
        if (!EVENTS.has(event)) fail(attr.span, `@${event} is not an event of a view`, `${[...EVENTS].map((name) => `@${name}`).join(", ")}`);
        on.push({ event, ...this.on(attr), span: attr.span });
      } else if (attr.name === "s-model") {
        const value = this.value(attr).trim();
        if (!/^[a-z_][A-Za-z0-9_]*$/.test(value)) fail(attr.valueAt, "s-model names a local or an own value of the view", 's-model="name"');
        model = { name: value, span: attr.valueAt };
      } else if (attr.name === "s-scroll") {
        scroll = this.value(attr).trim();
      } else if (attr.name === "s-form") {
        if (attr.value !== null) fail(attr.span, "s-form takes no value");
        form = true;
      } else if (attr.name === "s-live") {
        liveMs = this.duration(attr);
      } else if (attr.name.startsWith("s-")) {
        fail(attr.span, `${attr.name} is not an attribute of a view`, "s-if, s-else-if, s-else, s-for, s-model, s-scroll, s-form, s-live");
      } else attrs.push(this.attr(attr));
    }
    // `class` and `:class` are one class, the static one first, as `style` and `:style` are; any other attribute is
    // written once.
    for (let i = 0; i < attrs.length; i++) {
      const first = attrs.findIndex((other) => other.name === attrs[i]!.name);
      if (first === i) continue;
      const [a, b] = [attrs[first]!, attrs[i]!];
      if (a.name !== "class" && a.name !== "style") fail(b.span, `${a.name} is written twice on <${el.tag}>`);
      attrs[first] = { name: a.name, parts: [...(a.bound ? b.parts : a.parts), { k: "lit", s: a.name === "class" ? " " : "; " }, ...(a.bound ? a.parts : b.parts)], bound: true, span: a.span };
      attrs.splice(i--, 1);
    }
    if (liveMs !== undefined && !on.some((item) => item.event === "input")) fail(el.span, "s-live says how long @input waits, and the element has no @input");
    if (model && !["input", "textarea", "select"].includes(el.tag)) fail(model.span, `s-model is of an input, a textarea, or a select, and not of a <${el.tag}>`);
    return {
      k: "el",
      tag: el.tag,
      attrs,
      on,
      ...(model ? { model } : {}),
      ...(scroll ? { scroll } : {}),
      ...(form ? { form: true as const } : {}),
      ...(liveMs !== undefined ? { liveMs } : {}),
      children: this.nodes(el.children),
      span: el.span,
    };
  }

  // A component used: its props by `:name`, its actions by `@name`, the attributes that fall through to its root, and
  // what is given to its slots, by `<template #name>` or between its tags.
  private component(el: Raw): Ui {
    const args: { name: string; expr?: SExpr; action?: Action }[] = [];
    const attrs: Attr[] = [];
    for (const attr of el.attrs) {
      if (attr.name === "s-if" || attr.name === "s-else-if" || attr.name === "s-else" || attr.name === "s-for") continue;
      if (attr.name.startsWith(":")) args.push({ name: attr.name.slice(1), expr: parseExprAt(this.code(attr), this.file, attr.valueAt) });
      else if (attr.name.startsWith("@")) args.push({ name: `on_${attr.name.slice(1)}`, action: this.action(attr) });
      else if (attr.name.startsWith("s-")) fail(attr.span, `${attr.name} is not given to a component`, "put it on an element around it");
      else attrs.push(this.attr(attr));
    }
    const slots: { name: string; children: Ui[] }[] = [];
    const loose: RawNode[] = [];
    for (const child of el.children) {
      const named = child.k === "el" && child.el.tag === "template" ? child.el.attrs.find((attr) => attr.name.startsWith("#")) : undefined;
      if (child.k === "el" && child.el.tag === "template") {
        if (!named || child.el.attrs.length !== 1) fail(child.el.span, "a <template> in a component's tags names its slot, and nothing else", '<template #actions> ... </template>');
        const name = named.name.slice(1);
        if (slots.some((slot) => slot.name === name)) fail(child.el.span, `the slot ${name} is given twice`);
        slots.push({ name, children: this.nodes(child.el.children) });
      } else loose.push(child);
    }
    const rest = this.nodes(loose);
    if (rest.length) slots.push({ name: "", children: rest });
    return { k: "component", name: el.tag, args, ...(attrs.length ? { attrs } : {}), ...(slots.length ? { slots } : {}), span: el.span };
  }

  // A plain attribute: a text with holes, or `:name`, a value. An address is never code, and an `on...` is code.
  private attr(attr: RawAttr): Attr {
    const bound = attr.name.startsWith(":");
    const name = bound ? attr.name.slice(1) : attr.name;
    // `@click="buy()" when not sold_out`, as an agent of the measure wrote it: the condition is inside the quotes.
    if (name === "when" && !attr.value && !bound) fail(attr.span, "when is part of an event's value, inside its quotes", `@click="buy() when not sold_out"`);
    // An attribute of HTML is in lower case; one of SVG may not be, `viewBox`, or have its space, `xlink:href`.
    if (!/^[A-Za-z][A-Za-z0-9-]*(:[A-Za-z][A-Za-z0-9-]*)?$/.test(name)) fail(attr.span, `${attr.name} is not an attribute a view writes`);
    if (name.startsWith("v-")) fail(attr.span, `${name} is not an attribute a view writes`, "a view's own attributes start with s-, and none of them puts markup into the page");
    // An animation of SVG that sets an address sets it to what it says, code included.
    if (name.toLowerCase() === "attributename" && /href$/i.test(attr.value ?? "")) fail(attr.span, "an animation does not set an address", "show the element with s-if, or bind the address with :href");
    if (name.toLowerCase().startsWith("on")) fail(attr.span, `${name} runs code, and a view acts by @${name.slice(2)} or another event of its own`, `@click="..."`);
    if (name === "srcdoc") fail(attr.span, "srcdoc puts markup into the page, which a view does not do");
    if (bound) return { name, parts: [{ k: "expr", e: parseExprAt(this.code(attr), this.file, attr.valueAt) }], bound: true, span: attr.span };
    const value = attr.value ?? "";
    // An address is of the web, `mailto:`, or a path of the program; any other scheme may run code.
    const scheme = /^\s*([A-Za-z][A-Za-z0-9+.-]*):/.exec(value);
    if (ADDRESSES.has(name.toLowerCase()) && scheme && !["http", "https", "mailto"].includes(scheme[1]!.toLowerCase())) {
      fail(attr.valueAt, `${name} is an address of the web, mailto:, or a path, and not ${scheme[1]}:`);
    }
    const parts = attr.value === null ? [] : this.parts(value, attr.valueAt).map((part) => (part.k === "lit" ? { k: "lit" as const, s: entities(part.s, attr.valueAt) } : part));
    return { name, parts, span: attr.span };
  }

  // An event's action, and the condition after `when` it waits on.
  private on(attr: RawAttr): { action: Action; when?: SExpr } {
    const text = this.code(attr);
    if (!/\bwhen\b/.test(text)) return { action: this.action(attr) };
    // A bare name is an event a component was given, called as it is: `on_close when open`.
    const bare = /^(\s*)([a-z_][A-Za-z0-9_]*)\s+when\b/.exec(text);
    if (bare) {
      const rest = bare[0].length;
      const action: Action = bare[2] === "back" ? { k: "back", span: attr.valueAt } : { k: "call", name: bare[2]!, args: [], span: attr.valueAt };
      return { action, when: parseConditionAt(text.slice(rest), this.file, advance(attr.valueAt, text.slice(0, rest))) };
    }
    return parseOnAt(text, this.file, attr.valueAt);
  }

  // An action: an effect called, `go`, `back`, an assignment, or the name of an action a component was given, which
  // is called as `on_cancel()` is.
  private action(attr: RawAttr): Action {
    const text = this.code(attr);
    const bare = /^\s*([a-z_][A-Za-z0-9_]*)\s*$/.exec(text);
    // A bare name is called as it is: `back`, or an event a component was given, `on_close`.
    if (bare) return bare[1] === "back" ? { k: "back", span: attr.valueAt } : { k: "call", name: bare[1]!, args: [], span: attr.valueAt };
    return parseActionAt(text, this.file, attr.valueAt);
  }

  // The value of an attribute that is Skelpy: a text in it may be written between single quotes, `name = 'Ada'`, as
  // the attribute's own are double, and is read as Skelpy's `"Ada"`.
  private code(attr: RawAttr): string {
    return singleQuoted(this.value(attr), attr.valueAt);
  }

  private value(attr: RawAttr): string {
    if (attr.value === null || !attr.value.trim()) fail(attr.span, `${attr.name} needs a value`, `${attr.name}="..."`);
    return attr.value;
  }

  private duration(attr: RawAttr): number {
    const found = /^\s*(\d+)\.(ms|s)\s*$/.exec(this.value(attr));
    if (!found) fail(attr.valueAt, "s-live is a duration", 's-live="300.ms"');
    return Number(found[1]) * (found[2] === "s" ? 1000 : 1);
  }

  // A text with holes, `{seats} seats`: each hole read as an expression at its place.
  private parts(text: string, at: Span): Parts {
    const parts: Parts = [];
    let lit = "";
    let i = 0;
    const where = (index: number): Span => advance(at, text.slice(0, index));
    while (i < text.length) {
      const ch = text[i]!;
      if (ch !== "{") {
        if (ch === "}") fail(where(i), "a } without its {", "a text writes } as &rbrace;, and { as &lbrace;");
        lit += ch;
        i++;
        continue;
      }
      const end = closing(text, i);
      if (end < 0) fail(where(i), "a hole that is not closed", "{expression}");
      if (lit) parts.push({ k: "lit", s: lit });
      lit = "";
      const inner = text.slice(i + 1, end);
      if (!inner.trim()) fail(where(i), "an empty hole");
      parts.push({ k: "expr", e: parseExprAt(singleQuoted(inner, where(i + 1)), this.file, where(i + 1)) });
      i = end + 1;
    }
    if (lit) parts.push({ k: "lit", s: lit });
    return parts;
  }
}

// The characters HTML writes by name, `&amp;`, and by number, `&#39;`. A view's texts are put in the page as text, so
// `&lt;b&gt;` shows `<b>`; any other name is not one a view writes, so it is a mistake and not a text.
export const NAMED: Readonly<Record<string, string>> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: "\u00a0", lbrace: "{", rbrace: "}" };
function entities(text: string, at: Span): string {
  return text.replace(/&(#x[0-9a-fA-F]+|#[0-9]+|[A-Za-z]+);/g, (whole, name: string) => {
    if (name.startsWith("#")) {
      const code = name[1] === "x" ? parseInt(name.slice(2), 16) : Number(name.slice(1));
      if (code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff) || code === 0) fail(at, `${whole} is not a character`);
      return String.fromCodePoint(code);
    }
    const found = NAMED[name];
    if (found === undefined) fail(at, `${whole} is not a character a view names`, "&amp; &lt; &gt; &quot; &apos; &nbsp; &lbrace; &rbrace;, or the character itself");
    return found;
  });
}

// A Skelpy text written between single quotes, `'Ada'`, as `"Ada"`, so an attribute between double quotes can hold
// one. Each quote is put in the place of the other, so every place in the value stays where it was.
function singleQuoted(text: string, at: Span): string {
  let out = "";
  for (let i = 0; i < text.length; i++) {
    const ch = text[i]!;
    if (ch !== "'" && ch !== '"') {
      out += ch;
      continue;
    }
    let end = i + 1;
    while (end < text.length && text[end] !== ch) end += text[end] === "\\" ? 2 : 1;
    if (end >= text.length) fail(advance(at, text.slice(0, i)), "a text that is not closed", `${ch}...${ch}`);
    const inner = text.slice(i + 1, end);
    if (ch === "'" && inner.includes('"')) fail(advance(at, text.slice(0, i)), "a text between single quotes holds no double quote", `write the attribute between single quotes, @click='name = "Ada"'`);
    out += `"${inner}"`;
    i = end;
  }
  return out;
}

// The place after `text`, read from `at`.
function advance(at: Span, text: string): Span {
  let line = at.line;
  let col = at.col;
  for (const ch of text) {
    if (ch === "\n") {
      line++;
      col = 1;
    } else col++;
  }
  return { ...at, line, col };
}

// The index of the `}` that closes the hole at `start`, over the strings and the braces inside it, or -1.
function closing(text: string, start: number): number {
  let depth = 0;
  for (let i = start; i < text.length; i++) {
    const ch = text[i]!;
    if (ch === "'") {
      // A text between single quotes is read whole: a brace inside it is the text's.
      i++;
      while (i < text.length && text[i] !== "'") i += text[i] === "\\" ? 2 : 1;
      continue;
    }
    if (ch === '"') {
      // A text inside a hole has its own holes, which have their own braces.
      i++;
      while (i < text.length && text[i] !== '"') {
        if (text[i] === "\\") i++;
        else if (text[i] === "{") {
          const end = closing(text, i);
          if (end < 0) return -1;
          i = end;
        }
        i++;
      }
      continue;
    }
    if (ch === "{") depth++;
    else if (ch === "}") {
      depth--;
      if (depth === 0) return i;
    }
  }
  return -1;
}

// The markup of a view file, as elements and texts, each at its place.
class Reader {
  private i = 0;
  private line = 1;
  private col = 1;
  constructor(private readonly src: string, private readonly file: string) {}

  private span(): Span {
    return { line: this.line, col: this.col, file: this.file };
  }

  private step(n = 1) {
    for (let k = 0; k < n && this.i < this.src.length; k++) {
      if (this.src[this.i] === "\n") {
        this.line++;
        this.col = 1;
      } else this.col++;
      this.i++;
    }
  }

  private at(text: string): boolean {
    return this.src.startsWith(text, this.i);
  }

  // The two blocks of the file, and nothing else but blank lines and comments around them. The setup's body is kept
  // as text, with its place, for the parser of programs.
  blocks(): { tag: string; attrs: RawAttr[]; span: Span; body: string; bodyAt: Span; children: RawNode[] }[] {
    const out: { tag: string; attrs: RawAttr[]; span: Span; body: string; bodyAt: Span; children: RawNode[] }[] = [];
    for (;;) {
      this.space();
      if (this.i >= this.src.length) break;
      const span = this.span();
      if (!this.at("<")) fail(span, "a view holds <skelpy setup> and <template>, and nothing else outside them");
      const open = this.openTag();
      if (open.tag !== "skelpy" && open.tag !== "template") fail(span, `a view holds <skelpy setup> and <template>, and not <${open.tag}> outside them`);
      if (out.some((block) => block.tag === open.tag)) fail(span, `a view holds one <${open.tag === "skelpy" ? "skelpy setup" : "template"}>`);
      if (open.tag === "skelpy") {
        const bodyAt = this.span();
        const end = this.src.indexOf("</skelpy>", this.i);
        if (end < 0) fail(span, "<skelpy setup> is not closed", "</skelpy>");
        const body = this.src.slice(this.i, end);
        this.step(end - this.i + "</skelpy>".length);
        out.push({ tag: "skelpy", attrs: open.attrs, span, body, bodyAt, children: [] });
      } else {
        if (open.attrs.length) fail(span, "<template> takes no attribute");
        const children = this.children("template");
        out.push({ tag: "template", attrs: [], span, body: "", bodyAt: span, children });
      }
    }
    return out;
  }

  // The one `<svg>` of an icon's file, after what a file of SVG may start with: `<?xml ...?>`, a doctype, and
  // comments.
  svg(): RawNode {
    for (;;) {
      this.space();
      if (this.at("<?") || this.at("<!DOCTYPE") || this.at("<!doctype")) {
        const end = this.src.indexOf(">", this.i);
        if (end < 0) fail(this.span(), "a declaration that is not closed", ">");
        this.step(end + 1 - this.i);
      } else break;
    }
    const span = this.span();
    if (!this.at("<svg")) fail(span, "an icon is one <svg> element", "<svg viewBox=\"0 0 24 24\"> ... </svg>");
    const open = this.openTag();
    const children = open.selfClosing ? [] : this.children("svg");
    this.space();
    if (this.i < this.src.length) fail(this.span(), "an icon is one <svg> element, and nothing after it");
    return { k: "el", el: { tag: "svg", attrs: open.attrs, children, span } };
  }

  // Blank space and comments.
  private space() {
    for (;;) {
      if (this.i < this.src.length && /\s/.test(this.src[this.i]!)) this.step();
      else if (this.at("<!--")) {
        const end = this.src.indexOf("-->", this.i);
        if (end < 0) fail(this.span(), "a comment that is not closed", "-->");
        this.step(end + 3 - this.i);
      } else return;
    }
  }

  private openTag(): { tag: string; attrs: RawAttr[]; selfClosing: boolean } {
    this.step();
    const tag = this.name();
    if (!tag) fail(this.span(), "a tag without a name");
    const attrs: RawAttr[] = [];
    for (;;) {
      while (this.i < this.src.length && /\s/.test(this.src[this.i]!)) this.step();
      if (this.at("/>")) {
        this.step(2);
        return { tag, attrs, selfClosing: true };
      }
      if (this.at(">")) {
        this.step();
        return { tag, attrs, selfClosing: false };
      }
      if (this.i >= this.src.length) fail(this.span(), `<${tag}> is not closed with >`);
      const span = this.span();
      const name = this.name();
      if (!name) fail(span, `unexpected ${JSON.stringify(this.src[this.i])} in <${tag}>`);
      if (attrs.some((attr) => attr.name === name)) fail(span, `${name} is written twice in <${tag}>`);
      let value: string | null = null;
      let valueAt = span;
      if (this.at("=")) {
        this.step();
        const quote = this.src[this.i];
        if (quote !== '"' && quote !== "'") fail(this.span(), `the value of ${name} is written between quotes`, `${name}="..."`);
        this.step();
        valueAt = this.span();
        const end = this.src.indexOf(quote, this.i);
        if (end < 0) fail(valueAt, `the value of ${name} is not closed`);
        value = this.src.slice(this.i, end);
        this.step(end - this.i + 1);
      }
      attrs.push({ name, value, span, valueAt });
    }
  }

  private name(): string {
    const found = /^[A-Za-z_:@#][A-Za-z0-9_:.@#-]*/.exec(this.src.slice(this.i, this.i + 200));
    if (!found) return "";
    this.step(found[0].length);
    return found[0];
  }

  // What is inside an element, up to its end tag.
  private children(parent: string): RawNode[] {
    const out: RawNode[] = [];
    let text = "";
    let textAt = this.span();
    const flush = () => {
      if (text) out.push({ k: "text", s: text, span: textAt });
      text = "";
    };
    for (;;) {
      if (this.i >= this.src.length) fail(this.span(), `<${parent}> is not closed`, `</${parent}>`);
      if (this.at("<!--")) {
        flush();
        this.space();
        textAt = this.span();
        continue;
      }
      if (this.at("</")) {
        flush();
        const span = this.span();
        this.step(2);
        const name = this.name();
        while (/\s/.test(this.src[this.i] ?? "")) this.step();
        if (!this.at(">")) fail(this.span(), `</${name}> is not closed with >`);
        this.step();
        if (name !== parent) fail(span, `</${name}> closes <${parent}>`, `</${parent}>`);
        return out;
      }
      if (this.at("<")) {
        flush();
        const span = this.span();
        const open = this.openTag();
        const children = open.selfClosing || VOID.has(open.tag) ? [] : this.children(open.tag);
        out.push({ k: "el", el: { tag: open.tag, attrs: open.attrs, children, span } });
        textAt = this.span();
        continue;
      }
      if (!text) textAt = this.span();
      // A hole is read whole, so a < inside it, `{a < b}`, is not taken for a tag.
      if (this.src[this.i] === "{") {
        const end = closing(this.src, this.i);
        if (end < 0) fail(this.span(), "a hole that is not closed", "{expression}");
        text += this.src.slice(this.i, end + 1);
        this.step(end + 1 - this.i);
        continue;
      }
      text += this.src[this.i];
      this.step();
    }
  }
}

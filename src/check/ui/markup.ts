// What a screen's elements say to a person who uses a screen reader, which the compiler can see: an input bound by
// `s-model` has a label, a button has a name, and a picture says what it shows. And what a person who uses the
// keyboard reaches: a click is on an element Tab goes to and Enter presses, and the order Tab goes in is the page's.
// Contrast and the rest of how a page looks are its stylesheet's, which the window checks under `skelpy dev`. It reads
// the screen with its components in place, so a label around a component's input counts.
import { fail } from "../../errors/errors.ts";
import type { Item } from "../../syntax/parser.ts";
import type { Ui } from "../../syntax/ui.ts";
import { innerUis } from "../walk.ts";

type El = Ui & { k: "el" };

export function checkMarkup(screen: Item & { k: "screen" }) {
  // The ids a `<label for>` names anywhere in the screen.
  const labelled = new Set<string>();
  visit(screen.ui, (el) => {
    const target = el.tag === "label" ? staticAttr(el, "for") : null;
    if (target) labelled.add(target);
  });
  const walk = (nodes: Ui[], inLabel: boolean) => {
    for (const node of nodes) {
      if (node.k === "el") {
        check(node, inLabel, labelled);
        walk(node.children, inLabel || node.tag === "label");
      } else for (const inner of innerUis(node)) walk(inner, inLabel);
    }
  };
  walk(screen.ui, false);
}

function check(el: El, inLabel: boolean, labelled: Set<string>) {
  const named = has(el, "aria-label") || has(el, "aria-labelledby");
  if (el.model && !inLabel && !named) {
    const id = staticAttr(el, "id");
    if (!id || !labelled.has(id)) {
      fail(el.span, `the <${el.tag}> of ${el.model.name} has no label, which a screen reader says`, `<label>Name <${el.tag} s-model="${el.model.name}" /></label>, or aria-label="..."`);
    }
  }
  if (el.tag === "button" && !named && !has(el, "title") && !speaks(el.children)) {
    fail(el.span, "this button says nothing to a screen reader: it has no text", 'aria-label="what it does"');
  }
  if (el.tag === "img" && !has(el, "alt")) fail(el.span, "this <img> has no alt, which a screen reader says in its place", 'alt="what it shows", or alt="" when it only decorates');
  // A click on an element the keyboard does not reach, or does not press with Enter, is a pointer's only.
  if (el.on.some((on) => on.event === "click") && !pressed(el)) {
    fail(el.span, el.tag === "a" ? "an <a> with @click and no href is not reached by the keyboard" : `a <${el.tag}> with @click is not reached by the keyboard, and Enter does not press it`, `<button type="button" @click="...">, which Tab reaches and Enter and Space press`);
  }
  const tab = staticAttr(el, "tabindex");
  if (tab !== null && /^\d+$/.test(tab.trim()) && Number(tab) > 0) fail(el.span, `a tabindex of ${tab.trim()} changes the order the keyboard goes in, which is the page's`, 'tabindex="0", and the element where it comes in the page');
}

// The elements Tab reaches and Enter presses, which a click is on.
const PRESSED = new Set(["button", "input", "select", "textarea", "summary"]);
function pressed(el: El): boolean {
  return PRESSED.has(el.tag) || (el.tag === "a" && has(el, "href"));
}

// Whether what an element holds is read aloud: a text, or a picture that says what it shows.
function speaks(nodes: Ui[]): boolean {
  return nodes.some((node) => {
    if (node.k === "text") return node.parts.some((part) => part.k === "expr" || part.s.trim() !== "");
    if (node.k === "el" && node.tag === "img") return has(node, "alt") && staticAttr(node, "alt")?.trim() !== "";
    if (node.k === "el" && (has(node, "aria-label") || has(node, "aria-hidden"))) return has(node, "aria-label");
    return innerUis(node).some(speaks);
  });
}

function has(el: El, name: string): boolean {
  return el.attrs.some((attr) => attr.name === name);
}

function staticAttr(el: El, name: string): string | null {
  const attr = el.attrs.find((one) => one.name === name);
  if (!attr || attr.bound || attr.parts.some((part) => part.k === "expr")) return null;
  return attr.parts.map((part) => (part.k === "lit" ? part.s : "")).join("");
}

function visit(nodes: Ui[], fn: (el: El) => void) {
  for (const node of nodes) {
    if (node.k === "el") fn(node);
    for (const inner of innerUis(node)) visit(inner, fn);
  }
}

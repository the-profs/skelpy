// Under `skelpy dev`, what the window checks on its page that the compiler cannot (roadmap 4.6): that each text can be
// read against what is behind it, by the contrast WCAG AA asks, 4.5 to 1, or 3 to 1 for large text; and that an
// element that has the focus from the keyboard shows it. They depend on the stylesheet as the browser applies it, so
// they are read from the page as it is drawn. What is found names the element and where it is, and never what the
// page shows, which may be a person's.

type Rgba = [number, number, number, number];

// The contrast WCAG AA asks of a text, and of a large one: at least 24 px, or 18.66 px and bold.
const NORMAL = 4.5;
const LARGE = 3;

export function contrastProblems(root: HTMLElement): string[] {
  const found = new Map<Element, string>();
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const el = node.parentElement;
    if (!el || found.has(el) || !node.textContent?.trim()) continue;
    if (!shown(el) || inactive(el)) continue;
    const style = getComputedStyle(el);
    const back = background(el);
    // A picture or a gradient behind the text: what is behind each letter is not known here.
    if (!back) continue;
    const front = over(withAlpha(parse(style.color), opacity(el)), back);
    const ratio = contrast(front, back);
    const size = Number.parseFloat(style.fontSize);
    const large = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700);
    const need = large ? LARGE : NORMAL;
    if (ratio + 1e-9 < need) found.set(el, `${describe(el, root)}: its text has a contrast of ${ratio.toFixed(2)} to 1 with what is behind it, and WCAG AA asks ${need} to 1${large ? " of a large text" : ""}`);
  }
  return [...found.values()];
}

// The focus a keyboard gives must be seen. How each element that takes it looks without it is kept after each paint,
// and compared when the keyboard gives it the focus: one that looks the same says so.
const unfocused = new WeakMap<Element, string>();
const FOCUSABLE = "a[href], button, input, select, textarea, summary, [tabindex]";

export function rememberUnfocused(root: HTMLElement) {
  for (const el of root.querySelectorAll(FOCUSABLE)) if (el !== document.activeElement) unfocused.set(el, look(el));
}

export function focusProblem(el: Element, root: HTMLElement): string | null {
  if (!el.matches(FOCUSABLE) || !el.matches(":focus-visible") || el.getAttribute("tabindex") === "-1") return null;
  const before = unfocused.get(el);
  if (before === undefined || before !== look(el)) return null;
  return `${describe(el, root)}: it looks the same when the keyboard gives it the focus, so a person who uses the keyboard does not see where they are`;
}

// What a focus may change of how an element looks.
function look(el: Element): string {
  const s = getComputedStyle(el);
  return [s.outlineStyle, s.outlineWidth, s.outlineColor, s.boxShadow, s.borderColor, s.backgroundColor, s.color, s.textDecorationLine].join("|");
}

function shown(el: Element): boolean {
  if (!el.getClientRects().length) return false;
  const style = getComputedStyle(el);
  return style.visibility !== "hidden" && style.display !== "none";
}

// A control that cannot be used now, which WCAG does not hold to the contrast.
function inactive(el: Element): boolean {
  return !!el.closest(":disabled, [aria-disabled='true']");
}

function opacity(el: Element): number {
  let total = 1;
  for (let at: Element | null = el; at; at = at.parentElement) total *= Number.parseFloat(getComputedStyle(at).opacity) || 0;
  return total;
}

// What is behind an element: its background and those of what holds it, put over each other down to the page, which
// is white where nothing says otherwise. Null when a picture or a gradient is in the way.
function background(el: Element): Rgba | null {
  const layers: Rgba[] = [];
  for (let at: Element | null = el; at; at = at.parentElement) {
    const style = getComputedStyle(at);
    if (style.backgroundImage && style.backgroundImage !== "none") return null;
    const color = parse(style.backgroundColor);
    if (color[3] > 0) layers.push(color);
    if (color[3] >= 1) break;
  }
  let below: Rgba = [255, 255, 255, 1];
  for (const layer of layers.reverse()) below = over(layer, below);
  return below;
}

function parse(css: string): Rgba {
  const m = /rgba?\(\s*([\d.]+)[ ,]+([\d.]+)[ ,]+([\d.]+)(?:\s*[,/]\s*([\d.]+%?))?\s*\)/.exec(css);
  if (!m) return [0, 0, 0, css === "transparent" ? 0 : 1];
  const alpha = m[4] === undefined ? 1 : m[4].endsWith("%") ? Number.parseFloat(m[4]) / 100 : Number(m[4]);
  return [Number(m[1]), Number(m[2]), Number(m[3]), alpha];
}

function withAlpha(color: Rgba, alpha: number): Rgba {
  return [color[0], color[1], color[2], color[3] * alpha];
}

// A color over another, as the browser blends them.
function over(top: Rgba, below: Rgba): Rgba {
  const a = top[3];
  return [top[0] * a + below[0] * (1 - a), top[1] * a + below[1] * (1 - a), top[2] * a + below[2] * (1 - a), 1];
}

// The contrast of two colors, as WCAG works it out from their relative luminance.
export function contrast(a: Rgba, b: Rgba): number {
  const [l1, l2] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (l1! + 0.05) / (l2! + 0.05);
}

function luminance([r, g, b]: Rgba): number {
  const channel = (c: number) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

// An element as a person finds it in the view: its tag, its first class, and the tags that hold it inside the screen.
function describe(el: Element, root: HTMLElement): string {
  const name = (one: Element) => `${one.tagName.toLowerCase()}${one.classList[0] ? `.${one.classList[0]}` : ""}`;
  const path: string[] = [];
  for (let at = el.parentElement; at && at !== root && path.length < 3; at = at.parentElement) path.unshift(name(at));
  return `<${name(el)}>${path.length ? ` in ${path.join(" > ")}` : ""}`;
}

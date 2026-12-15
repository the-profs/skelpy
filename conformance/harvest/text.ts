// The text of a value (docs/spec/values.md, "Its text"), written and read, so a flow says in words what a window sends
// and what it is sent. The runner of the suite has the same, in Rust, from the same specification.
import type { Value } from "../../src/value/value.ts";

const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString("hex");

export function textOf(value: Value): string {
  switch (value.t) {
    case "none":
      return "none";
    case "bool":
      return value.v ? "true" : "false";
    case "int":
      return String(value.n);
    case "text":
      return JSON.stringify(value.s);
    case "id":
      return `#${hex(value.b)}`;
    case "money":
      return `money(${value.cents}, ${JSON.stringify(value.cur)})`;
    case "list":
      return `[${value.xs.map(textOf).join(", ")}]`;
    case "rec":
      return `${value.type ? `${value.type}@${value.ver ?? 1}` : ""}{${value.f.map(([name, inner]) => `${name}: ${textOf(inner)}`).join(", ")}}`;
    case "tag":
      return `.${value.name}`;
    case "some":
      return `some(${textOf(value.v)})`;
    case "personal":
      return `personal(${textOf(value.subject)}, ${textOf(value.v)}${value.until !== undefined ? `, until ${value.until}` : ""})`;
    case "forgotten":
      return "forgotten";
    case "sealed":
      return "sealed";
    case "locked":
      return `locked(${textOf(value.subject)}, ${value.box.length} bytes${value.until !== undefined ? `, until ${value.until}` : ""})`;
  }
}

// The value a text writes. A `locked` value is not written by its text, which does not hold its bytes.
export function valueOf(text: string): Value {
  let at = 0;
  const space = () => {
    while (/\s/.test(text[at] ?? "")) at++;
  };
  const eat = (word: string) => {
    space();
    if (!text.startsWith(word, at)) throw new Error(`expected ${word} at ${at} of ${text}`);
    at += word.length;
  };
  const name = () => {
    space();
    const found = /^[A-Za-z_][A-Za-z0-9_]*/.exec(text.slice(at));
    if (!found) throw new Error(`expected a name at ${at} of ${text}`);
    at += found[0].length;
    return found[0];
  };
  const quoted = () => {
    space();
    const found = /^"(?:[^"\\]|\\.)*"/.exec(text.slice(at));
    if (!found) throw new Error(`expected a text at ${at} of ${text}`);
    at += found[0].length;
    return JSON.parse(found[0]) as string;
  };
  const integer = () => {
    space();
    const found = /^-?\d+/.exec(text.slice(at));
    if (!found) throw new Error(`expected a number at ${at} of ${text}`);
    at += found[0].length;
    return BigInt(found[0]);
  };
  const fields = (): [string, Value][] => {
    eat("{");
    const out: [string, Value][] = [];
    space();
    if (text[at] === "}") {
      at++;
      return out;
    }
    for (;;) {
      const key = name();
      eat(":");
      out.push([key, one()]);
      space();
      if (text[at] === ",") {
        at++;
        continue;
      }
      eat("}");
      return out;
    }
  };
  const one = (): Value => {
    space();
    const rest = text.slice(at);
    if (rest.startsWith('"')) return { t: "text", s: quoted() };
    if (rest.startsWith("#")) {
      const found = /^#([0-9a-f]{32})/.exec(rest);
      if (!found) throw new Error(`an id is # and 32 hex digits, at ${at} of ${text}`);
      at += found[0].length;
      return { t: "id", b: Uint8Array.from(Buffer.from(found[1]!, "hex")) };
    }
    if (/^-?\d/.test(rest)) return { t: "int", n: integer() };
    if (rest.startsWith("[")) {
      at++;
      const xs: Value[] = [];
      space();
      if (text[at] === "]") {
        at++;
        return { t: "list", xs };
      }
      for (;;) {
        xs.push(one());
        space();
        if (text[at] === ",") {
          at++;
          continue;
        }
        eat("]");
        return { t: "list", xs };
      }
    }
    if (rest.startsWith("{")) return { t: "rec", f: fields() };
    if (rest.startsWith(".")) {
      at++;
      return { t: "tag", name: name() };
    }
    const word = name();
    switch (word) {
      case "none":
        return { t: "none" };
      case "true":
      case "false":
        return { t: "bool", v: word === "true" };
      case "forgotten":
        return { t: "forgotten" };
      case "sealed":
        return { t: "sealed" };
      case "some": {
        eat("(");
        const inner = one();
        eat(")");
        return { t: "some", v: inner };
      }
      case "money": {
        eat("(");
        const cents = integer();
        eat(",");
        const cur = quoted();
        eat(")");
        return { t: "money", cents, cur };
      }
      case "personal": {
        eat("(");
        const subject = one();
        eat(",");
        const inner = one();
        space();
        let until: bigint | undefined;
        if (text[at] === ",") {
          at++;
          eat("until");
          until = integer();
        }
        eat(")");
        return { t: "personal", subject, v: inner, ...(until !== undefined ? { until } : {}) };
      }
    }
    // A record with a type: `Order@2{...}`.
    eat("@");
    const ver = Number(integer());
    return { t: "rec", type: word, ver, f: fields() };
  };
  const value = one();
  space();
  if (at !== text.length) throw new Error(`more after the value at ${at} of ${text}`);
  return value;
}

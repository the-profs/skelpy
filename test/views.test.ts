// Screens and components as `.skyview` files: docs/design/views.md.
import { describe, expect, test } from "bun:test";
import type { Program } from "../src/check/program.ts";
import type { Ui } from "../src/syntax/ui.ts";
import { parseView } from "../src/syntax/view.ts";
import type { CompileError } from "../src/errors/errors.ts";
import { innerUis } from "../src/check/walk.ts";
import { textField } from "../src/client/fields.ts";
import { uiValue } from "../src/wire/wire.ts";
import { field, type Value } from "../src/value/value.ts";
import { showExpr } from "../src/syntax/show.ts";
import { join } from "path";
import { collectProgram } from "../src/serve/bundle.ts";
import { pageHtml, serveProgram } from "../src/serve/http.ts";
import { World } from "../src/runtime/world.ts";
import { carriedBy, payload } from "../src/serve/bundle.ts";
import { mapTree, resolveProgram } from "../src/package/package.ts";
import { writeFileSync } from "fs";
import { folders, mistakesOf, programOf } from "./helpers.ts";

const folder = folders("views");

const manifest = '{ "name": "shop", "version": "0.1.0", "main": "app.sky" }';

const app = `record Booking {
  id: Id
  name: Text
  seats: Int
}

export view Row(Booking) {
  allow anyone
  id
  name
  seats
}

shared bookings: List[Booking] = []

export flow all(bookings) as Row limit 20

export effect book(name: Text, seats: Int) {
  allow anyone
  bookings[caller] <- Booking { id: caller, name: name, seats: seats }
}
`;

const card = `<skelpy setup>
  props(title: Text, on_close: Action)
  own open = false
</skelpy>

<template>
  <article class="card">
    <h3>{title}</h3>
    <button @click="open = not open" :aria-expanded="open">Details</button>
    <div s-if="open"><slot>nothing more</slot></div>
    <footer><slot name="actions" /></footer>
    <button @click="on_close">Close</button>
  </article>
</template>
`;

const withCard = "  import ui.Card\n  local name = \"\"\n";
const withAppAndCard = "  import app\n  import ui.Card\n  local name = \"\"\n";
const withApp = "  import app\n  local name = \"\"\n";
const plain = "  local name = \"\"\n";

function home(template: string, setup = plain): string {
  return `<skelpy setup screen>\n${setup}</skelpy>\n\n<template>\n${template}\n</template>\n`;
}

function program(files: Record<string, string>): Program {
  return programOf({ "sky.json": manifest, "app.sky": app, "ui/Card.skyview": card, ...files });
}

function mistakes(files: Record<string, string>): string[] {
  return mistakesOf(() => program(files)).map((one) => `${one.span.file ?? "app.sky"}:${one.span.line}: ${one.reason}`);
}

function parsed(text: string, file = "Card.skyview"): Ui[] {
  const items = parseView(text, file);
  const view = items.at(-1)!;
  return (view as { ui: Ui[] }).ui;
}

function refused(text: string, file = "Card.skyview"): string {
  try {
    parseView(text, file);
  } catch (err) {
    return (err as Error).message;
  }
  throw new Error("the view was read");
}

const view = (template: string, setup = "  props(n: Int)\n") => `<skelpy setup>\n${setup}</skelpy>\n<template>\n${template}\n</template>\n`;

// The own values of every instance in a screen.
const owns = (nodes: Ui[]): string[] => nodes.flatMap((node) => [...(node.k === "given" ? node.owns.map((own) => own.name) : []), ...innerUis(node).flatMap(owns)]);

const els = (nodes: Ui[]): (Ui & { k: "el" })[] => nodes.flatMap((node) => [...(node.k === "el" ? [node] : []), ...innerUis(node).flatMap(els)]);

describe("a view is read as its setup and its template", () => {
  test("a component is named by its file, with its props, its own values, and its markup", () => {
    const items = parseView(card, "ui/Card.skyview");
    const component = items.at(-1)!;
    expect(component.k).toBe("component");
    if (component.k !== "component") return;
    expect(component.name).toBe("Card");
    expect(component.params.map((param) => param.name)).toEqual(["title", "on_close"]);
    expect(component.own?.map((own) => own.k === "own" && own.name)).toEqual(["open"]);
    const root = component.ui[0]!;
    expect(root.k === "el" && root.tag).toBe("article");
  });

  test("a setup that does not read says what it probably meant", () => {
    const help = (line: string, screen = false) => {
      try {
        parseView(`<skelpy setup${screen ? " screen" : ""}>\n${line}\n</skelpy>\n\n<template>\n  <p>x</p>\n</template>\n`, "Card.skyview");
      } catch (err) {
        return (err as CompileError).help;
      }
      return "it read";
    };
    // What agents wrote in the measure: a prop outside props(...), a value held without own, two on one line.
    expect(help("  name: Text")).toBe("a prop is written inside props(...), with the others: props(name: Text, ...), which may run over several lines");
    expect(help("  name = \"\"")).toBe("own name = ...");
    expect(help("  name = \"\"", true)).toBe("local name = ...");
    expect(help("  local name = \"\"")).toBe("a component keeps a value of its own, on each instance, with own name = ...");
    expect(help("  own a = 1, b = 2")).toBe("a setup says one thing on each line, each own value and import on a line of its own, and what props(...) takes is inside its parentheses");
    expect(help("  props(\n    slot: Id,\n    name: Text\n  )")).toBe("it read");
    // Two own values, each on its line: the second was read as the currency of the first's amount.
    expect(help("  own a = 1\n  own m = 2")).toBe("it read");
  });

  test("s-if, s-else-if, and s-else side by side are one if", () => {
    const [root] = parsed(view('<div>\n<p s-if="n > 2">many</p>\n<p s-else-if="n > 0">some</p>\n<p s-else>none</p>\n</div>'));
    if (root?.k !== "el") throw new Error("no root");
    expect(root.children.length).toBe(1);
    const chain = root.children[0]!;
    expect(chain.k).toBe("if");
    if (chain.k !== "if") return;
    expect(chain.else[0]?.k).toBe("if");
    const inner = chain.else[0] as Ui & { k: "if" };
    expect(inner.else[0]?.k).toBe("el");
  });

  test("a hole is read where it is written, so a mistake in it names its line", () => {
    const message = refused(view("<div>\n  <p>\n    {n +}\n  </p>\n</div>"));
    expect(message).toContain("Card.skyview:7:");
  });

  test("class and :class are one class, the static part first", () => {
    const [root] = parsed(view('<p class="a" :class="n > 1">x</p>'));
    if (root?.k !== "el") throw new Error("no root");
    expect(root.attrs.length).toBe(1);
    expect(root.attrs[0]!.parts[0]).toEqual({ k: "lit", s: "a" });
    expect(root.attrs[0]!.bound).toBe(true);
  });

  test("s-for walks rows, and a component tag gives props, events, and slots", () => {
    const [root] = parsed(view('<ul>\n<li s-for="x in xs">{x}</li>\n<Card :title="t" @close="go Home" class="mt-2">body<template #actions><b>ok</b></template></Card>\n</ul>', "  props(xs: List[Text], t: Text)\n"));
    if (root?.k !== "el") throw new Error("no root");
    expect(root.children[0]!.k).toBe("for");
    const used = root.children[1]!;
    if (used.k !== "component") throw new Error("no component");
    expect(used.args.map((arg) => arg.name)).toEqual(["title", "on_close"]);
    expect(used.attrs?.map((attr) => attr.name)).toEqual(["class"]);
    expect(used.slots?.map((slot) => slot.name)).toEqual(["actions", ""]);
  });

  test("what runs code or puts markup in the page does not compile", () => {
    expect(refused(view("<div><script>alert(1)</script></div>"))).toContain("does not hold <script>");
    expect(refused(view('<div onclick="x()">a</div>'))).toContain("onclick runs code");
    expect(refused(view('<a href="javascript:alert(1)">a</a>'))).toContain("not javascript:");
    expect(refused(view('<img src="data:image/png;base64,AA" alt="" />'))).toContain("not data:");
    expect(refused(view('<div v-html="n">a</div>'))).toContain("v-html is not an attribute");
  });

  test("a text in an attribute is written between single quotes, and a character by its HTML name", () => {
    const [root] = parsed(view(`<p title="a &amp; b" @click="n = 'x'.length">&lt;b&gt; &#123;</p>`));
    if (root?.k !== "el") throw new Error("no root");
    expect(root.attrs[0]!.parts).toEqual([{ k: "lit", s: "a & b" }]);
    expect(root.children[0]).toMatchObject({ k: "text", parts: [{ k: "lit", s: "<b> {" }] });
    const action = root.on[0]!.action;
    expect(action.k === "assign" && action.expr.k).toBe("field");
    expect(refused(view('<p title="&bogus;">a</p>'))).toContain("&bogus; is not a character");
  });

  test("markup that is not well made does not compile", () => {
    expect(refused(view("<div><p>a</div>"))).toContain("</div> closes <p>");
    expect(refused(view("<div>a"))).toContain("</template> closes <div>");
    expect(refused(view("<p>a</p><p>b</p>"))).toContain("one element, the root");
    expect(refused(view('<div><p s-else>a</p></div>'))).toContain("s-else follows");
    expect(refused(view('<div @hover="n = 1">a</div>'))).toContain("@hover is not an event");
    expect(refused(view('<input s-live="300.ms" />'))).toContain("has no @input");
    expect(refused(view('<div s-model="n">a</div>'))).toContain("not of a <div>");
    expect(refused(view("<div>a</div>", "  props(n: Int)\n  shared x = 1\n"))).toContain("Card");
    expect(refused('<skelpy setup screen>\n</skelpy>\n<template>\n<div><slot /></div>\n</template>\n', "Home.skyview")).toContain("has no <slot>");
    expect(refused('<skelpy setup>\n</skelpy>\n<template>\n<div>a</div>\n</template>\n', "card.skyview")).toContain("capital letter");
  });
});

describe("the views of a program", () => {
  test("a screen imports a module and a component, and its component is put in its place", () => {
    const prog = program({ "Home.skyview": home('<main>\n  <Card s-for="b in app.all key b.id" :title="b.name" @close="name = \'\'" class="mb-2">{b.seats} seats</Card>\n</main>', withAppAndCard) });
    const screen = prog.screens.get("Home")!;
    expect(owns(screen.ui).length).toBe(1);
    const article = els(screen.ui).find((el) => el.tag === "article")!;
    expect(article.attrs.find((attr) => attr.name === "class")!.parts).toEqual([{ k: "lit", s: "card" }, { k: "lit", s: " " }, { k: "lit", s: "mb-2" }]);
    // The default slot is given the screen's text, and the named one its fallback, which is nothing.
    const text = JSON.stringify(screen.ui);
    expect(text).toContain('"seats"');
    expect(text).not.toContain("nothing more");
  });

  test("each instance of a component has its own values", () => {
    const prog = program({ "Home.skyview": home('<main>\n  <Card title="one" @close="back" />\n  <Card title="two" @close="back" />\n</main>', withCard) });
    const names = owns(prog.screens.get("Home")!.ui);
    expect(names.length).toBe(2);
    expect(new Set(names).size).toBe(2);
    expect(JSON.stringify(prog.screens.get("Home")!.ui)).toContain("nothing more");
  });

  test("a component in the slot of the same component is two, and one that holds itself does not compile", () => {
    const prog = program({ "Home.skyview": home('<main>\n  <Card title="a" @close="back"><Card title="b" @close="back" /></Card>\n</main>', withCard) });
    expect(owns(prog.screens.get("Home")!.ui).length).toBe(2);
    const loop = '<skelpy setup>\n  props(n: Int)\n</skelpy>\n<template>\n  <div><Loop :n="n" /></div>\n</template>\n';
    expect(mistakes({ "ui/Loop.skyview": loop, "Home.skyview": home('<main><Loop :n="1" /></main>', "  import ui.Loop\n") }).join("\n")).toContain("component Loop holds itself: Loop -> Loop");
  });

  test("the rows an aggregate of a component reads are its own, and read what it is given", () => {
    const total = '<skelpy setup>\n  props(xs: List[Int])\n</skelpy>\n<template>\n  <p>{sum(xs) { x in x where x > 0 }}</p>\n</template>\n';
    expect(mistakes({ "ui/Total.skyview": total, "Home.skyview": home('<main><Total :xs="[1, 2]" /></main>', "  import ui.Total\n") })).toEqual([]);
    const stray = total.replace("x > 0", "x > limit");
    expect(mistakes({ "ui/Total.skyview": stray, "Home.skyview": home('<main><Total :xs="[1, 2]" /></main>', "  import ui.Total\n  local limit = 0\n") }).join("\n")).toContain("component Total reads limit, which it is not given");
  });

  test("views of one folder see each other without an import", () => {
    const prog = program({
      "ui/Panel.skyview": '<skelpy setup>\n  props(label: Text)\n</skelpy>\n<template>\n  <section><Card :title="label" @close="back" /></section>\n</template>\n',
      "Home.skyview": home('<main><Panel label="x" /></main>', "  import ui.Panel\n"),
    });
    expect(prog.components.has("Panel")).toBe(true);
  });

  test("a view's screen sees the views of the flows it reads, and does not write sees", () => {
    const prog = program({ "Home.skyview": home('<main><p s-for="b in app.all key b.id">{b.name}</p></main>', withApp) });
    expect(prog.screens.get("Home")!.sees).toEqual(["Row"]);
    expect(mistakes({ "Home.skyview": home("<main>a</main>", "  sees app.Row\n") }).join("\n")).toContain("does not write sees");
  });

  test("an event waits on its condition after when, which is a Bool", () => {
    const prog = program({ "Home.skyview": home('<main><label>N <input s-model="name" @enter="app.book(name, 2) when name != \'\'" /></label><dialog @cancel="back">x</dialog></main>', withApp) });
    const input = els(prog.screens.get("Home")!.ui).find((el) => el.tag === "input")!;
    expect(input.on[0]!.when?.k).toBe("binop");
    expect(mistakes({ "Home.skyview": home('<main><button @click="back when 1">x</button></main>') }).join("\n")).toContain("when takes a Bool, found Int");
  });

  test("the states of a window are names a template reads anywhere, and a view does not hide offline with a name of its own", () => {
    const prog = program({ "Home.skyview": home('<main><button @click="app.book(name, 2)" :aria-busy="pending app.book">Book</button><p s-if="offline">offline</p><p s-if="refusal app.book is some(why)">{why}</p></main>', withApp) });
    expect(JSON.stringify(prog.screens.get("Home")!.ui, (_key, value) => (typeof value === "bigint" ? String(value) : value))).toContain('"k":"offline"');
    expect(mistakes({ "Home.skyview": home('<main><p s-if="offline">x</p></main>', "  local offline = false\n") }).join("\n")).toContain("offline is already a state of the window");
  });

  test("a tag that names no view the file imports or its folder holds does not compile", () => {
    expect(mistakes({ "Home.skyview": home("<main><Card title=\"x\" @close=\"back\" /></main>", "") }).join("\n")).toMatch(/Card/);
  });

  test("the home of the program is the screen at /", () => {
    const prog = program({
      "About.skyview": home("<main>about</main>", ""),
      "Start.skyview": '<skelpy setup screen home>\n</skelpy>\n<template>\n<main>start</main>\n</template>\n',
    });
    expect(prog.items.find((item) => item.k === "screen")!.name).toBe("Start");
  });

  test("a module does not import a view, and two views have two names", () => {
    expect(mistakes({ "app.sky": `import ui.Card\n${app}` }).join("\n")).toContain("a module does not import one");
    expect(mistakes({ "Home.skyview": home("<main>a</main>", ""), "admin/Home.skyview": home("<main>b</main>", "") }).join("\n")).toContain("has one name in the program");
  });

  test("a view of no program, and the views of another program, are not read", () => {
    const files = { "app.sky": app, "Home.skyview": home("<main>a</main>", "") };
    expect(mistakesOf(() => programOf(files)).map((one) => one.reason).join("\n")).toContain("a program with views is a folder with a sky.json");
    const prog = program({ "other/sky.json": manifest, "other/Broken.skyview": "<template>" });
    expect(prog.components.has("Card")).toBe(true);
  });

  test("a component's props are given, as an attribute or bound, and nothing else", () => {
    expect(mistakes({ "Home.skyview": home('<main><Card :title="1" @close="back" /></main>', withCard) }).join("\n")).toMatch(/title/);
    expect(mistakes({ "Home.skyview": home('<main><Card title="x" @close="back" href="/x" /></main>', withCard) }).join("\n")).toContain("Card takes no href");
    expect(mistakes({ "Home.skyview": home('<main><Card title="x" /></main>', withCard) }).join("\n")).toContain("missing on_close");
    expect(mistakes({ "Home.skyview": home('<main><Card title="x" @close="back"><template #footer>x</template></Card></main>', withCard) }).join("\n")).toContain("Card has no slot footer");
  });

  test("what a component is given is of the kind of its prop, in a view and in a module", () => {
    expect(mistakes({ "Home.skyview": home('<main><Card :title="1" @close="back" /></main>', withCard) }).join("\n")).toContain("title of Card is Text, found Int");
    const module = "component Tag(label: Text) {\n  text \"{label}\"\n}\n\nscreen Page {\n  Tag(label: 1)\n}\n";
    expect(mistakesOf(() => programOf({ "app.sky": module })).map((one) => one.reason)).toEqual(["label of Tag is Text, found Int"]);
  });

  test("an action sets a local or an own value, and s-model binds one", () => {
    expect(mistakes({ "Home.skyview": home('<main><button @click="nmae = \'x\'">x</button></main>') }).join("\n")).toContain("nmae is not a local");
    expect(mistakes({ "Home.skyview": home('<main><label>Name <input s-model="nobody" /></label></main>') }).join("\n")).toContain("nobody is not a local or an own value");
    expect(mistakes({ "Home.skyview": home('<main><label>Name <input s-model="name" /></label><button @click="app.book(name, 2)">Book</button></main>', withApp) })).toEqual([]);
  });

  test("an input has a label, a button a name, and a picture an alt", () => {
    expect(mistakes({ "Home.skyview": home('<main><input s-model="name" /></main>') }).join("\n")).toContain("has no label");
    expect(mistakes({ "Home.skyview": home('<main><label for="n">Name</label><input id="n" s-model="name" /></main>') })).toEqual([]);
    expect(mistakes({ "Home.skyview": home('<main><input aria-label="Name" s-model="name" /></main>') })).toEqual([]);
    expect(mistakes({ "Home.skyview": home('<main><button @click="back"><img src="x.svg" alt="" /></button></main>') }).join("\n")).toContain("says nothing");
    expect(mistakes({ "Home.skyview": home('<main><img src="x.svg" /></main>') }).join("\n")).toContain("has no alt");
  });

  test("a component reads its props, its own values, and the program's names, and nothing of the screen", () => {
    const panel = '<skelpy setup>\n  props(label: Text)\n</skelpy>\n<template>\n  <section>{name}</section>\n</template>\n';
    expect(mistakes({ "ui/Panel.skyview": panel, "Home.skyview": home('<main><Panel label="x" /></main>', '  import ui.Panel\n  local name = ""\n') }).join("\n")).toContain("reads name, which it is not given");
  });

  test("a build carries the views, and they still find the entry by the name sky.json gives it", () => {
    const dir = folder({ "sky.json": manifest, "app.sky": app, "ui/Card.skyview": card, "Home.skyview": home('<main><Card :title="app.label()" @close="back" /></main>', "  import app\n  import ui.Card\n") });
    const files = collectProgram(join(dir, "app.sky"), `${app}\nexport pure label() -> Text { "x" }\n`);
    expect([...files.keys()].sort()).toEqual(["Home.skyview", "_program.sky", "sky.json", "ui/Card.skyview"]);
  });

});

describe("what a window is sent of a view", () => {
  const sent = (files: Record<string, string>): Value[] => {
    const value = uiValue(program(files).screens.get("Home")!.ui);
    return value.t === "list" ? value.xs : [];
  };
  const kinds = (nodes: Value[]): string[] => nodes.flatMap((node) => {
    const children = field(node, "children");
    return [textField(node, "k"), ...(children?.t === "list" ? kinds(children.xs) : [])];
  });

  test("an element with its tag, its attributes, and its events; an instance only with its own values", () => {
    const nodes = sent({ "Home.skyview": home('<main><Card title="a" @close="back" /></main>', withCard) });
    expect(kinds(nodes).filter((kind) => kind !== "text")).toEqual(["el", "given", "el", "el", "el", "if", "el", "el"]);
    const panel = '<skelpy setup>\n  props(label: Text)\n</skelpy>\n<template>\n  <section>{label}</section>\n</template>\n';
    // A component without own values is sent as its nodes.
    expect(kinds(sent({ "ui/Panel.skyview": panel, "Home.skyview": home('<main><Panel label="x" /></main>', "  import ui.Panel\n") }))).toEqual(["el", "el", "text"]);
  });

  test("an input bound to an Int says so, and s-form says what each input starts with", () => {
    const [main] = sent({ "Home.skyview": home('<main><form s-form @submit="back"><label>N <input s-model="n" /></label><label>T <input s-model="t" /></label></form></main>', '  local n = 1\n  local t = "x"\n') });
    const form = (field(main!, "children") as { xs: Value[] }).xs[0]!;
    expect(field(form, "form")).toEqual({ t: "bool", v: true });
    expect((field(form, "resets") as { xs: Value[] }).xs.map((reset) => textField(reset, "name"))).toEqual(["n", "t"]);
    const label = (field(form, "children") as { xs: Value[] }).xs[0]!;
    const input = (field(label, "children") as { xs: Value[] }).xs.find((node) => textField(node, "k") === "el")!;
    expect(textField(field(input, "model"), "kind")).toBe("Int");
  });


});

describe("a program served with its views", () => {
  test("dev reads a view written into the folder after it started", async () => {
    const dir = folder({ "sky.json": manifest, "app.sky": app, "Home.skyview": home("<main>home</main>", "") });
    const server = serveProgram(app, { file: join(dir, "app.sky"), port: 0, hostname: "127.0.0.1" });
    try {
      const at = (name: string) => fetch(`http://127.0.0.1:${server.port}/screens/${name}`).then((res) => res.status);
      expect(await at("About")).toBe(404);
      writeFileSync(join(dir, "About.skyview"), home("<main>about</main>", ""));
      let status = 404;
      for (let i = 0; i < 60 && status !== 200; i++) {
        await new Promise((done) => setTimeout(done, 50));
        status = await at("About");
      }
      expect(status).toBe(200);
    } finally {
      server.stop(true);
    }
  });

  test("dev reloads when a file of the program changes, and not when one is written as it was", async () => {
    const dir = folder({ "sky.json": manifest, "app.sky": app, "Home.skyview": home("<main>home</main>", "") });
    const said: string[] = [];
    const log = console.log;
    console.log = (...args: unknown[]) => void said.push(args.join(" "));
    const server = serveProgram(app, { file: join(dir, "app.sky"), port: 0, hostname: "127.0.0.1" });
    try {
      const settle = () => new Promise((done) => setTimeout(done, 400));
      writeFileSync(join(dir, "app.sky"), app);
      writeFileSync(join(dir, "Home.skyview"), home("<main>home</main>", ""));
      await settle();
      expect(said.filter((line) => line.startsWith("reloaded"))).toEqual([]);
      writeFileSync(join(dir, "Home.skyview"), home("<main>home, again</main>", ""));
      for (let i = 0; i < 60 && !said.some((line) => line.startsWith("reloaded")); i++) await new Promise((done) => setTimeout(done, 50));
      expect(said.filter((line) => line.startsWith("reloaded"))).toHaveLength(1);
    } finally {
      console.log = log;
      server.stop(true);
    }
  });
});

describe("the files a view imports", () => {
  const logo = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="4"/></svg>';
  const header = (setup: string) => home('<main><img :src="logo" alt="Logo" /></main>', setup);
  const files = { "img/logo.svg": logo, "home.css": "main { color: red }", "fonts/Inter.woff2": "font" };

  test("a file's name is its address, with a hash of its bytes in it", () => {
    const prog = program({ ...files, "Home.skyview": header('  asset logo = "img/logo.svg"\n  style "home.css"\n  font "fonts/Inter.woff2"\n') });
    const [address] = [...prog.assets.keys()].filter((key) => key.endsWith(".svg"));
    expect(address).toMatch(/^\/assets\/logo\.[0-9a-f]{12}\.svg$/);
    expect(JSON.stringify(prog.screens.get("Home")!.ui)).toContain(address!);
    const page = pageHtml([], prog);
    expect(page).toContain(`<link rel="stylesheet" href="${prog.sheets[0]}">`);
    expect(page).toContain(`<link rel="preload" href="${prog.fonts[0]}" as="font" type="font/woff2" crossorigin>`);
    expect(page).toContain('name="viewport"');
  });

  test("a path that is not the program's, a file that is not there, and a file of the wrong kind do not compile", () => {
    const wrong = (setup: string) => mistakes({ ...files, "Home.skyview": header(setup) }).join("\n");
    expect(wrong('  asset logo = "../logo.svg"\n')).toContain("is not a path in the program's folder");
    expect(wrong('  asset logo = "https://example.com/logo.svg"\n')).toContain("is not a path in the program's folder");
    expect(wrong('  asset logo = "img/none.svg"\n')).toContain("img/none.svg is not in the program's folder");
    expect(wrong('  asset logo = "img/logo.svg"\n  style "img/logo.svg"\n')).toContain("style takes a .css file");
    expect(wrong('  asset logo = "img/logo.svg"\n  font "home.css"\n')).toContain("font takes a .woff2");
    expect(wrong('  asset logo = "img/logo.svg"\n  own logo = 1\n')).toMatch(/logo/);
  });

  test("the server gives a file at its address while it has those bytes, and a built server carries it", async () => {
    const dir = folder({ "sky.json": manifest, "app.sky": app, ...files, "Home.skyview": header('  asset logo = "img/logo.svg"\n') });
    const server = serveProgram(app, { file: join(dir, "app.sky"), port: 0, hostname: "127.0.0.1" });
    try {
      const page = await (await fetch(`http://127.0.0.1:${server.port}/`)).text();
      expect(page).not.toContain("/assets/");
      const prog = resolveProgram(app, dir, "app.sky");
      const address = [...prog.assets.keys()][0]!;
      const res = await fetch(`http://127.0.0.1:${server.port}${address}`);
      expect(res.status).toBe(200);
      expect(await res.text()).toBe(logo);
      expect(res.headers.get("content-type")).toBe("image/svg+xml");
      expect(res.headers.get("cache-control")).toContain("immutable");
      expect(res.headers.get("content-security-policy")).toContain("sandbox");
      writeFileSync(join(dir, "img/logo.svg"), "<svg/>");
      expect((await fetch(`http://127.0.0.1:${server.port}${address}`)).status).toBe(404);
      expect((await fetch(`http://127.0.0.1:${server.port}/assets/none.svg`)).status).toBe(404);
    } finally {
      server.stop(true);
    }
    writeFileSync(join(dir, "img/logo.svg"), logo);
    const blobs = new Map<string, Uint8Array>();
    const carried = collectProgram(join(dir, "app.sky"), app, blobs);
    expect([...blobs.keys()]).toEqual(["img/logo.svg"]);
    const out = join(dir, "server.bin");
    writeFileSync(out, payload({ name: "app", version: "0.1.0", runtime: "", files: carried, blobs }));
    const back = carriedBy(out)!;
    expect(new TextDecoder().decode(back.blobs!.get("img/logo.svg"))).toBe(logo);
    expect(resolveProgram(back.files.get("_program.sky")!, mapTree(back.files, back.blobs), "_program.sky").assets.size).toBe(1);
  });

});

describe("an icon, and SVG in a template", () => {
  const trash = '<?xml version="1.0"?>\n<!-- a bin -->\n<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M3 6h18"/></svg>\n';

  test("an .svg is a component with no props, imported by its file, whose class falls through to its svg", () => {
    const prog = program({ "icons/Trash.svg": trash, "Home.skyview": home('<main><button @click="back" aria-label="Back"><Trash class="h-4 w-4" /></button></main>', "  import icons.Trash\n") });
    const svg = els(prog.screens.get("Home")!.ui).find((el) => el.tag === "svg")!;
    expect(svg.attrs.map((attr) => attr.name)).toEqual(["xmlns", "viewBox", "class"]);
    expect(mistakes({ "icons/Trash.svg": trash, "Home.skyview": home("<main><Trash /></main>", "") }).join("\n")).toContain("unknown component Trash");
  });

  test("an icon or a template that runs code does not compile", () => {
    const icon = (svg: string) => mistakes({ "icons/Bad.svg": svg, "Home.skyview": home("<main><Bad /></main>", "  import icons.Bad\n") }).join("\n");
    expect(icon('<svg><script>alert(1)</script></svg>')).toContain("does not hold <script>");
    expect(icon('<svg onload="alert(1)"><path d="M0 0"/></svg>')).toContain("runs code");
    expect(icon('<svg><a href="javascript:alert(1)"><path d="M0 0"/></a></svg>')).toContain("not javascript:");
    expect(icon('<svg><animate attributeName="href" to="javascript:alert(1)"/></svg>')).toContain("an animation does not set an address");
    expect(icon("<svg><style>path { fill: red }</style></svg>")).toContain("does not hold <style>");
    expect(icon("<div>not an icon</div>")).toContain("an icon is one <svg> element");
    expect(refused(view('<svg viewBox="0 0 2 2" ONCLICK="x"><circle r="1"/></svg>'))).toContain("runs code");
    expect(parsed(view('<svg viewBox="0 0 2 2"><circle :r="n"/></svg>'))[0]!.k).toBe("el");
  });

});

describe("the texts of each language", () => {
  const it = '{ "title": "Prenotazioni", "booked": "{count} tavoli prenotati da {who}" }';
  const en = '{ "title": "Bookings", "booked": "{who} booked {count} tables" }';
  const page = (template: string, setup = '  texts "i18n/it.json", "i18n/en.json"\n  local n = 2\n  local language = ""\n') => home(template, setup);
  const good = '<main><h1>{t.title}</h1><p :title="t.title">{t.booked(n, \'Ada\')}</p></main>';
  const wrong = (files: Record<string, string>, template = good) => mistakes({ "i18n/it.json": it, "i18n/en.json": en, ...files, "Home.skyview": page(template) }).join("\n");

  test("a key of every file is read as t.key, with an argument for each hole in the order the first file writes them", () => {
    const prog = program({ "i18n/it.json": it, "i18n/en.json": en, "Home.skyview": page(good) });
    const [set] = [...prog.texts.keys()];
    expect(set).toBe("i18n/it.json+i18n/en.json");
    expect(prog.texts.get(set!)!.languages).toEqual(["it", "en"]);
    expect(prog.texts.get(set!)!.table.get("en")!.get("booked")).toEqual([1, " booked ", 0, " tables"]);
    expect(JSON.stringify(prog.screens.get("Home")!.ui)).toContain('"k":"phrase"');
  });

  test("a key missing in a language, a hole missing in one, and a key or a hole that is not one do not compile", () => {
    expect(wrong({ "i18n/en.json": '{ "title": "Bookings" }' })).toContain("booked is in i18n/it.json and not in i18n/en.json");
    expect(wrong({ "i18n/en.json": '{ "title": "Bookings", "booked": "{count} tables" }' })).toContain("booked has the hole {who} in i18n/it.json and not in i18n/en.json");
    expect(wrong({ "i18n/en.json": '{ "title": "Bookings", "booked": "{count} tables {who} {x}" }' })).toContain("booked has the hole {x} in i18n/en.json and not in i18n/it.json");
    expect(wrong({ "i18n/en.json": '{ "Title": "x" }' })).toContain("Title in i18n/en.json is not a key");
    expect(wrong({ "i18n/en.json": '{ "title": "{ x", "booked": "" }' })).toContain("has a brace that is not a hole");
    expect(wrong({ "i18n/en.json": "[1]" })).toContain("is not a map of keys to texts");
    expect(wrong({ "i18n/en.json": "{" })).toContain("i18n/en.json is not JSON");
  });

  test("a key that is not there, and a hole not given, do not compile", () => {
    expect(wrong({}, "<main>{t.titel}</main>")).toContain("i18n/it.json has no text titel");
    expect(wrong({}, "<main>{t.booked(n)}</main>")).toContain("t.booked has the holes {count}, {who}, and is given 1");
    expect(wrong({}, "<main>{t.booked(n, [1])}</main>")).toMatch(/booked|List/);
  });

  test("a window is sent the texts of its language: its local, then its browser's, then the first file's", () => {
    const prog = program({ "i18n/it.json": it, "i18n/en.json": en, "Home.skyview": page(good) });
    const world = new World(prog);
    const texts = (name: string, full = true) => {
      const sent = field(world.snapshot(name, full), "texts");
      return sent?.t === "rec" ? Object.fromEntries(sent.f.map(([key, value]) => [key.split(":").at(-1)!, value])) : undefined;
    };
    world.speaks("a", ["en-GB", "it"]);
    expect(texts("a")!.title).toEqual({ t: "list", xs: [{ t: "text", s: "Bookings" }] });
    world.speaks("b", ["fr"]);
    expect(texts("b")!.title).toEqual({ t: "list", xs: [{ t: "text", s: "Prenotazioni" }] });
    // Not sent again while the language stays, and sent when the screen's local changes it.
    expect(texts("a", false)).toBeUndefined();
    world.setLocal("a", "language", { t: "text", s: "it" });
    expect(texts("a", false)!.title).toEqual({ t: "list", xs: [{ t: "text", s: "Prenotazioni" }] });
  });
});

describe("a derived value", () => {
  // The texts a screen shows, each hole written back as its expression.
  const holes = (prog: Program, screen: string) => {
    const out: string[] = [];
    const visit = (nodes: Ui[]) => {
      for (const node of nodes) {
        if (node.k === "text") for (const part of node.parts) if (part.k === "expr") out.push(showExpr(part.e));
        innerUis(node).forEach(visit);
      }
    };
    visit(prog.screens.get(screen)!.ui);
    return out;
  };

  test("is worked out where it is read, from what it reads, and may read another", () => {
    const prog = program({
      "Home.skyview": home(`  <main>\n    <p>{label}</p>\n    <Tag :n="3" />\n  </main>`, `${withApp}  derived left = 20 - count(app.all) { b in true }\n  derived label = "{left} seats left for {name}"\n`),
      "Tag.skyview": view(`  <b>{twice}</b>`, "  props(n: Int)\n  derived twice = n * 2\n"),
    });
    // A count of a flow is a total, worked out on the server over every row the window may see, as if it were written
    // where the value is read.
    expect(holes(prog, "Home")).toEqual(['"{20 - all#Home.1} seats left for {name}"', "3 * 2"]);
    expect([...prog.totals.values()].map((total) => [total.screen, total.flow])).toEqual([["Home", "all"]]);
  });

  test("is read only, and its name is its own", () => {
    const derived = `${plain}  derived shown = name.trim()\n`;
    expect(mistakes({ "Home.skyview": home(`  <button @click="shown = 'x'">x</button>`, derived) })).toEqual(["Home.skyview:7: shown is derived: it is worked out from what it reads, and nothing sets it"]);
    expect(mistakes({ "Home.skyview": home(`  <input s-model="shown" aria-label="x" />`, derived) })).toEqual(["Home.skyview:7: shown is derived: it is worked out from what it reads, and an input does not hold it"]);
    expect(mistakes({ "Home.skyview": home(`  <ul><li s-for="shown in app.all key shown.id">x</li></ul>`, `  import app\n${derived}`) })).toEqual(["Home.skyview:8: shown is already made here, and a loop variable of that name would hide it"]);
    expect(mistakes({ "Home.skyview": home(`  <p>{name}</p>`, `${plain}  derived name = "x"\n`) })[0]).toBe("Home.skyview:3: name is already made here, and a derived value of that name would hide it");
  });
});

describe("what agents of the measure wrote in a view", () => {
  test("a when outside an event's quotes is said to go inside them", () => {
    expect(mistakes({ "Home.skyview": home(`  <main><button @click="book()" when not ready>Save</button></main>`, withApp) }).join("\n")).toContain("when is part of an event's value, inside its quotes");
  });
});

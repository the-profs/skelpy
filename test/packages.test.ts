import { describe, expect, test } from "bun:test";
import { folders } from "./helpers.ts";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "fs";
import { createHash } from "crypto";
import { dirname, join } from "path";
import { addPackage, addPackageSpec, addPackageUrl, checkManifest, createPackage, mapTree, packageNameError, publishPackage, resolveProgram } from "../src/package/package.ts";
import { collectProgram } from "../src/serve/bundle.ts";
import { EXPORTABLE } from "../src/syntax/parser.ts";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";

const folder = folders("pkg");

// A registry that serves one package, with the manifest and the files that the test chooses.
function registry(manifest: unknown, files: Record<string, string>) {
  return Bun.serve({
    port: 0,
    fetch(req) {
      const path = decodeURIComponent(new URL(req.url).pathname);
      if (path.endsWith("/sky.json")) return Response.json(manifest);
      const name = path.slice(path.lastIndexOf("/") + 1);
      return name in files ? new Response(files[name]) : new Response("no", { status: 404 });
    },
  });
}

const lib = (word: string) => `export pure hello() -> Text {\n  "${word}"\n}\n`;

describe("a package cannot write outside the folder of the program", () => {
  test("a file name with a path in a fetched manifest is refused, and nothing is written", async () => {
    const parent = folder();
    const app = join(parent, "app");
    mkdirSync(app);
    for (const file of ["../../../escaped.sky", "../x.sky", "/etc/x.sky", "a/b.sky", ".hidden.sky", "x.txt", "..\\x.sky", ""]) {
      const server = registry({ name: "evil", version: "1.0.0", files: [file] }, { "escaped.sky": "// planted\n" });
      await expect(addPackageUrl(app, `http://127.0.0.1:${server.port}/evil`)).rejects.toThrow(/not a file of a package/);
      server.stop(true);
    }
    expect(readdirSync(parent)).toEqual(["app"]);
    expect(readdirSync(app)).toEqual([]);
  });

  test("a package name that is a path is refused, from the network, from a folder, and from a program", async () => {
    const parent = folder();
    const app = join(parent, "app");
    mkdirSync(app);
    const server = registry({ name: "../../evil", version: "1.0.0" }, { "lib.sky": lib("x") });
    await expect(addPackageUrl(app, `http://127.0.0.1:${server.port}/evil`)).rejects.toThrow(/not a package name/);
    server.stop(true);
    expect(() => createPackage(parent, "../outside")).toThrow(/not a package name/);
    expect(existsSync(join(dirname(parent), "outside"))).toBe(false);
    const local = join(parent, "local");
    mkdirSync(local);
    writeFileSync(join(local, "sky.json"), JSON.stringify({ name: "a/b", version: "1.0.0" }));
    expect(() => addPackage(app, local)).toThrow(/not a package name/);
    writeFileSync(join(app, "sky.lock.json"), JSON.stringify({ packages: {} }));
    expect(() => resolveProgram(`use ..{ hello }`, app)).toThrow();
  });

  test("a style is a css file of the package, and a version is major.minor.patch", () => {
    expect(() => checkManifest({ name: "shop.ui", version: "1.0.0", style: "../x.css" })).toThrow(/not a file of a package/);
    expect(() => checkManifest({ name: "shop.ui", version: "1.0.0", style: "ui.css" })).not.toThrow();
    expect(() => checkManifest({ name: "shop.ui", version: "one" })).toThrow(/major.minor.patch/);
    expect(() => checkManifest({ name: "shop.ui", version: "1.0.0", require: { "../x": "1.0.0" } })).toThrow(/not a package name/);
    expect(() => checkManifest({ name: "shop.ui", version: "1.0.0", require: { other: "latest" } })).toThrow(/major.minor.patch/);
    expect(() => checkManifest({ name: "shop.ui", version: "1.0.0", files: "lib.sky" })).toThrow(/files is not a list/);
    expect(() => checkManifest([])).toThrow(/not an object/);
  });

  test("a file that is too large is refused", async () => {
    const app = folder();
    const server = registry({ name: "shop.big", version: "1.0.0" }, { "lib.sky": "x".repeat((1 << 20) + 1) });
    await expect(addPackageUrl(app, `http://127.0.0.1:${server.port}/shop.big`)).rejects.toThrow(/larger than/);
    server.stop(true);
  });

  test("a program may live in a folder with any name", () => {
    const parent = folder();
    const app = join(parent, "my-app");
    mkdirSync(app);
    const pkg = createPackage(parent, "shop.price");
    expect(() => addPackage(app, pkg)).not.toThrow();
    expect(() => addPackage(app, pkg)).not.toThrow();
  });
});

describe("a package that is installed again holds its new files only", () => {
  test("a file that the new version no longer has is gone, and the lock still matches", async () => {
    const app = folder();
    const first = registry({ name: "shop.two", version: "1.0.0", files: ["lib.sky", "extra.sky"] }, { "lib.sky": lib("one"), "extra.sky": "// extra\n" });
    await addPackageUrl(app, `http://127.0.0.1:${first.port}/shop.two`);
    first.stop(true);
    const second = registry({ name: "shop.two", version: "1.1.0", files: ["lib.sky"] }, { "lib.sky": lib("two") });
    await addPackageUrl(app, `http://127.0.0.1:${second.port}/shop.two`);
    second.stop(true);
    expect(readdirSync(join(app, "packages", "shop.two")).sort()).toEqual(["lib.sky", "sky.json"]);
    expect(readFileSync(join(app, "packages", "shop.two", "lib.sky"), "utf8")).toContain("two");
    const program = `use shop.two { hello }\nexport pure page() -> Text { "{hello()}" }`;
    expect(() => resolveProgram(program, app)).not.toThrow();
  });
});

// A package in a folder of its own, with the files the test gives it.
function local(name: string, version: string, files: Record<string, string>, extra: Record<string, unknown> = {}) {
  const dir = join(folder(), name);
  mkdirSync(dir);
  writeFileSync(join(dir, "sky.json"), JSON.stringify({ name, version, ...extra }));
  for (const [file, text] of Object.entries(files)) writeFileSync(join(dir, file), text);
  return dir;
}

describe("installing decides before it writes", () => {
  test("the same version with other files is refused, and the program is as it was", () => {
    const app = folder();
    addPackage(app, local("shop", "1.0.0", { "lib.sky": lib("one") }));
    const before = ["sky.json", "sky.lock.json", "packages/shop/lib.sky"].map((path) => readFileSync(join(app, path), "utf8"));
    expect(() => addPackage(app, local("shop", "1.0.0", { "lib.sky": lib("changed") }))).toThrow(/a published version does not change/);
    expect(["sky.json", "sky.lock.json", "packages/shop/lib.sky"].map((path) => readFileSync(join(app, path), "utf8"))).toEqual(before);
    expect(readdirSync(join(app, "packages"))).toEqual(["shop"]);
    expect(() => resolveProgram(`use shop { hello }\nexport pure page() -> Text { "{hello()}" }`, app)).not.toThrow();
    // The same files again are the same version, and installing them again is allowed.
    expect(() => addPackage(app, local("shop", "1.0.0", { "lib.sky": lib("one") }))).not.toThrow();
  });

  test("a package may go to a new major, and says what it was", () => {
    const app = folder();
    addPackage(app, local("shop", "1.4.0", { "lib.sky": lib("one") }));
    const added = addPackage(app, local("shop", "2.0.0", { "lib.sky": lib("two") }));
    expect(added.previous).toBe("1.4.0");
    expect(JSON.parse(readFileSync(join(app, "sky.json"), "utf8")).require).toEqual({ shop: "2.0.0" });
  });

  test("a package that does not compile as a package is not installed", () => {
    const app = folder();
    expect(() => addPackage(app, local("shop", "1.0.0", { "lib.sky": "export flow f(x) as V limit 1\n" }))).toThrow();
    expect(readdirSync(app)).toEqual([]);
  });

  test("a package requires others by version and never by path, and its manifest says only what a manifest says", () => {
    expect(() => checkManifest({ name: "shop", version: "1.0.0", require: { money: "1.0.0" } })).not.toThrow();
    expect(() => checkManifest({ name: "shop", version: "1.0.0", require: { money: { path: "../money" } } })).toThrow(/is required at/);
    expect(() => checkManifest({ name: "shop", version: "1.0.0", main: "x" })).toThrow(/main is not a field/);
    expect(() => checkManifest({ name: "app", version: "1.0.0", require: { money: "1.0.0" } }, true)).not.toThrow();
  });
});

describe("what a package is", () => {
  test("a name is lower case and is not a device on Windows", () => {
    for (const name of ["Shop", "shop.Price", "con", "nul.x", "com1", "_x", "x..y"]) expect(packageNameError(name)).not.toBeNull();
    for (const name of ["shop", "shop.price", "console", "x_1.y2"]) expect(packageNameError(name)).toBeNull();
  });

  test("a file saved with CRLF or a byte order mark is the same package", () => {
    const plain = folder();
    const windows = folder();
    const a = addPackage(plain, local("shop", "1.0.0", { "lib.sky": lib("one") }));
    const b = addPackage(windows, local("shop", "1.0.0", { "lib.sky": `﻿${lib("one").replaceAll("\n", "\r\n")}` }));
    expect(b.hash).toBe(a.hash);
    expect(() => resolveProgram(`use shop { hello }\nexport pure page() -> Text { "{hello()}" }`, windows)).not.toThrow();
  });

  test("the manifest is in the hash", () => {
    const app = folder();
    addPackage(app, local("shop", "1.0.0", { "lib.sky": lib("one"), "ui.css": "p {}\n" }, { style: "ui.css" }));
    // The style is a file the manifest names; naming another file is a change of the manifest, and of the package.
    writeFileSync(join(app, "packages/shop/sky.json"), JSON.stringify({ name: "shop", version: "1.0.0" }));
    expect(() => resolveProgram(`use shop { hello }`, app)).toThrow(/does not match/);
  });

  test("a mistake in a package names the file of the package", () => {
    const app = folder();
    addPackage(app, local("shop", "1.0.0", { "lib.sky": "export pure hello() -> Int {\n  \"text\"\n}\n" }));
    expect(() => resolveProgram(`use shop { hello }\nexport pure page() -> Text { "{hello()}" }`, app)).toThrow(/^packages\/shop\/lib\.sky:2:3: shop.hello returns Int/);
  });

  test("a lock written before the hash covered the manifest is still read, and is rewritten by the next add", () => {
    const app = folder();
    mkdirSync(join(app, "packages", "shop"), { recursive: true });
    writeFileSync(join(app, "packages/shop/sky.json"), JSON.stringify({ name: "shop", version: "1.0.0" }));
    writeFileSync(join(app, "packages/shop/lib.sky"), lib("one"));
    const old = createHash("sha256").update("lib.sky\0").update(lib("one")).update("\0").digest("hex");
    writeFileSync(join(app, "sky.lock.json"), JSON.stringify({ packages: { shop: { version: "1.0.0", hash: old, path: "." } } }));
    const program = `use shop { hello }\nexport pure page() -> Text { "{hello()}" }`;
    expect(() => resolveProgram(program, app)).not.toThrow();
    addPackage(app, local("tools", "1.0.0", { "lib.sky": "export pure two() -> Int { 2 }\n" }));
    expect(JSON.parse(readFileSync(join(app, "sky.lock.json"), "utf8")).format).toBe(2);
    expect(() => resolveProgram(program, app)).not.toThrow();
  });
});

describe("where a package comes from", () => {
  test("a folder is a folder whatever the registry, a name goes to the registry, and http is for this machine", async () => {
    const app = folder();
    const pkg = local("shop", "1.0.0", { "lib.sky": lib("one") });
    expect((await addPackageSpec(app, pkg, "https://registry.invalid")).name).toBe("shop");
    const registryDir = dirname(local("tools", "1.0.0", { "lib.sky": "export pure two() -> Int { 2 }\n" }));
    expect((await addPackageSpec(app, "tools", registryDir)).name).toBe("tools");
    await expect(addPackageSpec(app, "nothing")).rejects.toThrow(/no registry is set/);
    await expect(addPackageSpec(app, "http://example.com/shop")).rejects.toThrow(/over https/);
    await expect(addPackageSpec(app, "Not A Name", undefined)).rejects.toThrow(/not a folder, a URL, or a package name/);
  });

  test("a redirect is followed only to where a package may be fetched from, and is not asked otherwise", async () => {
    const app = folder();
    const target = registry({ name: "shop", version: "1.0.0" }, { "lib.sky": lib("one") });
    let away = 0;
    const leaving = Bun.serve({
      port: 0,
      fetch(req) {
        const path = new URL(req.url).pathname;
        if (path.startsWith("/away/")) {
          away++;
          return Response.redirect(`http://example.com${path}`, 302);
        }
        return Response.redirect(`http://127.0.0.1:${target.port}${path.replace("/here", "/shop")}`, 302);
      },
    });
    await expect(addPackageSpec(app, `http://127.0.0.1:${leaving.port}/away/shop`)).rejects.toThrow(/http:\/\/example.com\/away\/shop\/sky.json: a package is fetched over https/);
    expect(away).toBe(1);
    expect(readdirSync(app)).toEqual([]);
    const added = await addPackageSpec(app, `http://127.0.0.1:${leaving.port}/here`);
    expect(added.name).toBe("shop");
    leaving.stop(true);
    target.stop(true);
  });

  test("a new package is made in an empty folder only", () => {
    const parent = folder();
    createPackage(parent, "shop");
    writeFileSync(join(parent, "shop", "lib.sky"), "// mine\n");
    expect(() => createPackage(parent, "shop")).toThrow(/already exists/);
    expect(readFileSync(join(parent, "shop", "lib.sky"), "utf8")).toBe("// mine\n");
  });
});

describe("what a package gives", () => {
  test("as names what a package gives in one file, and the package keeps its own names", () => {
    const app = folder();
    addPackage(app, local("shop", "1.0.0", { "lib.sky": "export pure base() -> Int { 2 }\nexport pure twice() -> Int { base() * 2 }\nexport record Item { id: Id }\npure helper() -> Int { 3 }\nexport pure three() -> Int { helper() }\n" }));
    const prog = resolveProgram(`use shop { base as unit, twice, three }\npure base() -> Int { 100 }\nexport pure page() -> Text { "{twice()} {unit()} {base()} {three()}" }`, app);
    // What a package declares is named by the package, so the program's base and the package's are two.
    expect([...prog.pures.keys()].sort()).toEqual(["base", "page", "shop.base", "shop.helper", "shop.three", "shop.twice"]);
    expect(JSON.stringify(prog.pures.get("shop.twice")?.body, (_, v) => (typeof v === "bigint" ? String(v) : v))).toContain('"name":"shop.base"');
    // A record is named in one file as the file likes; a private pure of the package serves its exports.
    expect(() => resolveProgram(`use shop { Item as Thing }\npure blank(t: Thing) -> Int { 1 }`, app)).not.toThrow();
    // The whole package, through its name.
    expect(() => resolveProgram(`use shop as s\nexport pure page() -> Text { "{s.twice()}" }`, app)).not.toThrow();
    expect(() => resolveProgram(`use shop\nexport pure page() -> Text { "{shop.helper()}" }`, app)).toThrow(/helper is private to packages\/shop\/lib\.sky/);
  });

  test("publish signs every kind a package can export, and refuses a package that does not compile", () => {
    const dir = local("shop", "1.0.0", {
      "lib.sky": [
        "export record Customer {\n  id: Id\n  personal name of id: Text\n}",
        "export enum Size { Small, Large }",
        "export view Card(Customer) {\n  allow anyone\n  id\n}",
        "export message Note(Customer) {\n  allow anyone\n  id\n}",
        "export pure one() -> Int { 1 }",
        "export effect touch() -> Int {\n  allow anyone\n  1\n}",
      ].join("\n") + "\n",
      "Label.skyview": "<skelpy setup>\n  props(t: Text)\n</skelpy>\n\n<template>\n  <span>{t}</span>\n</template>\n",
    });
    const signed = publishPackage(dir);
    expect(new Set(signed.map((item) => item.kind))).toEqual(new Set(EXPORTABLE));
    expect(signed.find((item) => item.name === "touch")?.signature).toBe("effect touch() -> Int");
    expect(signed.find((item) => item.name === "Customer")?.signature).toContain("personal name of id: Text");
    expect(signed.find((item) => item.name === "Label")?.signature).toBe("component Label(t: Text)");
    // Removing an enum is a change of what the package gives, so it is not a patch.
    writeFileSync(join(dir, "lib.sky"), readFileSync(join(dir, "lib.sky"), "utf8").replace("export enum Size { Small, Large }\n", ""));
    writeFileSync(join(dir, "sky.json"), JSON.stringify({ name: "shop", version: "1.0.1" }));
    expect(() => publishPackage(dir)).toThrow(/a patch cannot change/);
    writeFileSync(join(dir, "lib.sky"), "export pure one() -> Int { \"one\" }\n");
    writeFileSync(join(dir, "sky.json"), JSON.stringify({ name: "shop", version: "2.0.0" }));
    expect(() => publishPackage(dir)).toThrow();
    expect(JSON.parse(readFileSync(join(dir, "sky.published.json"), "utf8")).version).toBe("1.0.0");
  });
});

describe("a package made of files", () => {
  test("its files import each other, a program uses its front or one of its files, and its private pures serve its exports", () => {
    const app = folder();
    addPackage(app, local("money", "1.0.0", {
      "lib.sky": "import rounding { round }\n\nexport pure euros(cents: Int) -> Int { round(cents) / 100 }\n",
      "rounding.sky": "export pure round(cents: Int) -> Int { cents - cents % 100 + half() }\n\npure half() -> Int { 0 }\n",
    }));
    const prog = resolveProgram(`use money { euros }\nuse money.rounding as r\n\nexport pure page() -> Text { "{euros(250)} {r.round(250)}" }\n`, app);
    expect([...prog.pures.keys()].sort()).toEqual(["money.euros", "money.rounding.half", "money.rounding.round", "page"]);
    expect(() => resolveProgram(`use money.nowhere as n\nexport pure page() -> Text { "{n.x()}" }`, app)).toThrow(/money has no file nowhere\.sky/);
  });

  test("a file the manifest says is internal is the package's own: its files import it, and a program does not use it", () => {
    const app = folder();
    const dir = local("money", "1.0.0", {
      "lib.sky": "import rounding { round }\n\nexport pure euros(cents: Int) -> Int { round(cents) / 100 }\n",
      "rounding.sky": "export pure round(cents: Int) -> Int { cents - cents % 100 }\n",
    });
    const manifest = JSON.parse(readFileSync(join(dir, "sky.json"), "utf8"));
    writeFileSync(join(dir, "sky.json"), JSON.stringify({ ...manifest, internal: ["rounding.sky"] }));
    addPackage(app, dir);
    expect(resolveProgram(`use money { euros }\n\nexport pure page() -> Text { "{euros(250)}" }\n`, app).pures.has("money.euros")).toBe(true);
    expect(() => resolveProgram(`use money.rounding as r\n\nexport pure page() -> Text { "{r.round(250)}" }\n`, app)).toThrow(/money\.rounding is internal to the package money/);
    expect(() => checkManifest({ name: "money", version: "1.0.0", internal: ["lib.sky"] })).toThrow(/lib\.sky is the front of the package/);
    expect(() => checkManifest({ name: "money", version: "1.0.0", files: ["lib.sky"], internal: ["other.sky"] })).toThrow(/other\.sky is internal and not one of the files/);
    expect(() => checkManifest({ name: "money", version: "1.0.0", internal: ["../x.sky"] })).toThrow(/is not a file of a package/);
  });

  test("publish signs what a program may use: the front and each file that is not internal", () => {
    const dir = local("money", "1.0.0", {
      "lib.sky": "import rounding { round }\nimport tax { rate }\n\nexport pure euros(cents: Int) -> Int { round(cents) / 100 + rate() }\n",
      "rounding.sky": "export pure round(cents: Int) -> Int { cents - cents % 100 }\n",
      "tax.sky": "export pure rate() -> Int { 0 }\n",
    });
    const manifest = JSON.parse(readFileSync(join(dir, "sky.json"), "utf8"));
    writeFileSync(join(dir, "sky.json"), JSON.stringify({ ...manifest, internal: ["tax.sky"] }));
    expect(publishPackage(dir).map((sig) => sig.name).sort()).toEqual(["euros", "rounding.round"]);
    // A change to what a program may use of a file is a change to the package's promise.
    writeFileSync(join(dir, "rounding.sky"), "export pure round(cents: Int, by: Int) -> Int { cents - cents % by }\n");
    writeFileSync(join(dir, "lib.sky"), "import rounding { round }\nimport tax { rate }\n\nexport pure euros(cents: Int) -> Int { round(cents, 100) / 100 + rate() }\n");
    writeFileSync(join(dir, "sky.json"), JSON.stringify({ ...manifest, version: "1.1.0", internal: ["tax.sky"] }));
    expect(() => publishPackage(dir)).toThrow(/a minor version can only add exports/);
    // A change to an internal file is not.
    writeFileSync(join(dir, "rounding.sky"), "export pure round(cents: Int) -> Int { cents - cents % 100 }\n");
    writeFileSync(join(dir, "lib.sky"), "import rounding { round }\nimport tax { rate }\n\nexport pure euros(cents: Int) -> Int { round(cents) / 100 + rate(1) }\n");
    writeFileSync(join(dir, "tax.sky"), "export pure rate(n: Int) -> Int { n - 1 }\n");
    writeFileSync(join(dir, "sky.json"), JSON.stringify({ ...manifest, version: "1.0.1", internal: ["tax.sky"] }));
    expect(() => publishPackage(dir)).not.toThrow();
  });

  test("a package's files do not import its front, each other in a cycle, or a file it does not have", () => {
    const cases: [Record<string, string>, RegExp][] = [
      [{ "lib.sky": "export pure a() -> Int { 1 }\n", "b.sky": "import lib\n\nexport pure b() -> Int { lib.a() }\n" }, /lib\.sky is the front of loop, and its other files do not import it/],
      [{ "lib.sky": "export pure a() -> Int { 1 }\n", "b.sky": "import c\n\nexport pure b() -> Int { c.c() }\n", "c.sky": "import b\n\nexport pure c() -> Int { b.b() }\n" }, /the files of loop import each other/],
      [{ "lib.sky": "import gone\n\nexport pure a() -> Int { gone.x() }\n" }, /gone\.sky is not a file of loop/],
    ];
    for (const [files, wrong] of cases) expect(() => addPackage(folder(), local("loop", "1.0.0", files))).toThrow(wrong);
  });

  test("a log written when the program took an effect of a package by its name is read under the package's name", () => {
    const app = folder();
    addPackage(app, local("counter", "1.0.0", { "lib.sky": "export effect touch() -> Int {\n  allow anyone\n  1\n}\n" }));
    // In 0.3 the package's effect was linked into the program under the name the program took it by.
    const before = new World(load(`shared n = 0\neffect touch() -> Int {\n  allow anyone\n  1\n}\n`));
    before.call("touch", "anna", []);
    const after = new World(resolveProgram(`use counter { touch }\nshared n = 0\neffect poke() {\n  allow anyone\n  after 0.ms touch()\n}\n`, app));
    after.loadLog(before.exportLog());
    expect(after.log[0]!.name).toBe("counter.touch");
  });
});

describe("a package required by its path", () => {
  test("is read where it is, with no lock, and a built server carries it", () => {
    const root = folder();
    const common = join(root, "common");
    const app = join(root, "shop");
    mkdirSync(common, { recursive: true });
    mkdirSync(app, { recursive: true });
    writeFileSync(join(common, "sky.json"), JSON.stringify({ name: "common", version: "0.1.0" }));
    writeFileSync(join(common, "lib.sky"), "export pure greet() -> Text { \"hi\" }\n");
    writeFileSync(join(app, "sky.json"), JSON.stringify({ name: "shop", version: "1.0.0", main: "app.sky", require: { common: { path: "../common" } } }));
    const source = `use common { greet }\n\nexport pure page() -> Text { "{greet()}" }\n`;
    writeFileSync(join(app, "app.sky"), source);
    expect([...resolveProgram(source, app).pures.keys()]).toEqual(["page", "common.greet"]);
    // A change in the folder is the program's next version: there is no hash to refuse it.
    writeFileSync(join(common, "lib.sky"), "export pure greet() -> Text { \"hello\" }\n");
    expect(() => resolveProgram(source, app)).not.toThrow();
    const carried = collectProgram(join(app, "app.sky"), source);
    expect(carried.get("packages/common/lib.sky")).toContain("hello");
    expect(() => resolveProgram(source, mapTree(carried), "_program.sky")).not.toThrow();
    writeFileSync(join(app, "sky.json"), JSON.stringify({ name: "shop", version: "1.0.0", require: { common: { path: "/abs" } } }));
    expect(() => resolveProgram(source, app)).toThrow(/is not \{ "path": "..\/folder" \}/);
  });
});

describe("a package that uses another", () => {
  // A registry is a folder of packages, each in a folder of its name.
  const registryOf = (packages: Record<string, { version: string; files: Record<string, string>; require?: Record<string, string> }>) => {
    const dir = folder();
    for (const [name, pkg] of Object.entries(packages)) {
      mkdirSync(join(dir, name));
      writeFileSync(join(dir, name, "sky.json"), JSON.stringify({ name, version: pkg.version, ...(pkg.require ? { require: pkg.require } : {}) }));
      for (const [file, text] of Object.entries(pkg.files)) writeFileSync(join(dir, name, file), text);
    }
    return dir;
  };
  const money = { version: "1.2.0", files: { "lib.sky": "export pure euros(cents: Int) -> Int { cents / 100 }\n" } };
  const shop = { version: "1.0.0", require: { money: "1.0.0" }, files: { "lib.sky": "use money { euros }\n\nexport pure price(cents: Int) -> Int { euros(cents) + 1 }\n" } };

  test("installs what it requires in the lock, and the program uses only what it asked for", async () => {
    const reg = registryOf({ money, shop });
    const app = folder();
    const added = await addPackageSpec(app, "shop", reg);
    expect(added.name).toBe("shop");
    const lock = JSON.parse(readFileSync(join(app, "sky.lock.json"), "utf8"));
    expect(Object.keys(lock.packages).sort()).toEqual(["money", "shop"]);
    expect(JSON.parse(readFileSync(join(app, "sky.json"), "utf8")).require).toEqual({ shop: "1.0.0" });
    const prog = resolveProgram(`use shop { price }\n\nexport pure page() -> Text { "{price(250)}" }\n`, app);
    expect([...prog.pures.keys()].sort()).toEqual(["money.euros", "page", "shop.price"]);
    expect(() => resolveProgram(`use money { euros }\n\nexport pure page() -> Text { "{euros(250)}" }\n`, app)).toThrow(/money is not required by sky\.json/);
  });

  test("refuses a version of another major, and a use its manifest does not require", async () => {
    const reg = registryOf({ money: { ...money, version: "2.0.0" }, shop });
    await expect(addPackageSpec(folder(), "shop", reg)).rejects.toThrow(/shop requires money 1\.0\.0, and the registry has 2\.0\.0/);
    const loose = registryOf({ money, shop: { ...shop, require: undefined } });
    await expect(addPackageSpec(folder(), "shop", loose)).rejects.toThrow(/shop uses money, which its sky\.json does not require/);
  });

  test("skelpy install puts back every package of the lock, and refuses one whose files changed", async () => {
    const reg = registryOf({ money, shop });
    const app = folder();
    await addPackageSpec(app, "shop", reg);
    rmSync(join(app, "packages"), { recursive: true, force: true });
    const { installLocked } = await import("../src/package/package.ts");
    expect(await installLocked(app, reg)).toEqual([
      { name: "money", version: "1.2.0", done: "installed" },
      { name: "shop", version: "1.0.0", done: "installed" },
    ]);
    expect(() => resolveProgram(`use shop { price }\n\nexport pure page() -> Text { "{price(250)}" }\n`, app)).not.toThrow();
    expect((await installLocked(app, reg)).map((one) => one.done)).toEqual(["kept", "kept"]);
    // The registry's copy changed under the same version: nothing is installed.
    rmSync(join(app, "packages"), { recursive: true, force: true });
    writeFileSync(join(reg, "money", "lib.sky"), "export pure euros(cents: Int) -> Int { 0 }\n");
    await expect(installLocked(app, reg)).rejects.toThrow(/money 1\.2\.0 does not match the hash in sky\.lock\.json/);
    expect(existsSync(join(app, "packages", "shop"))).toBe(false);
  });
});

describe("a component a package gives", () => {
  // A program in a folder with a screen Home, which uses the package's components, and the package beside it.
  const shopWith = (files: Record<string, string>, home: string) => {
    const root = folder();
    const ui = join(root, "ui");
    const app = join(root, "app");
    mkdirSync(ui);
    mkdirSync(app);
    writeFileSync(join(ui, "sky.json"), JSON.stringify({ name: "ui", version: "1.0.0", style: "ui.css" }));
    writeFileSync(join(ui, "ui.css"), ".tag { color: teal; }\n");
    for (const [file, text] of Object.entries(files)) writeFileSync(join(ui, file), text);
    writeFileSync(join(app, "sky.json"), JSON.stringify({ name: "app", version: "1.0.0", main: "app.sky", require: { ui: { path: "../ui" } } }));
    writeFileSync(join(app, "app.sky"), "");
    writeFileSync(join(app, "Home.skyview"), home);
    return app;
  };
  const tag = "<skelpy setup>\n  props(t: Text)\n</skelpy>\n\n<template>\n  <span class=\"tag\">{t}</span>\n</template>\n";

  test("is a .skyview beside its sky.json, used by its name, and keeps the package's name beside the program's own", () => {
    const app = shopWith({ "Tag.skyview": tag }, "<skelpy setup screen home>\n  use ui.Tag as Chip\n</skelpy>\n\n<template>\n  <main>\n    <Chip t=\"x\" />\n    <Chip :t=\"'y'\" />\n    <Tag />\n  </main>\n</template>\n");
    // The program may have a component of the same name, which its folder sees: the package's is ui.Tag, used here
    // under another name.
    writeFileSync(join(app, "Tag.skyview"), "<skelpy setup>\n</skelpy>\n\n<template>\n  <b>mine</b>\n</template>\n");
    const prog = resolveProgram("", app, "app.sky");
    expect([...prog.components.keys()].sort()).toEqual(["Tag", "ui.Tag"]);
    expect(prog.styles.get("ui")).toContain("teal");
  });

  test("is a component and not a screen, takes its look from the package's style, and is not imported by a module", () => {
    const use = "<skelpy setup screen home>\n  use ui.Tag\n</skelpy>\n\n<template>\n  <Tag t=\"x\" />\n</template>\n";
    expect(() => resolveProgram("", shopWith({ "Tag.skyview": tag.replace("<skelpy setup>", "<skelpy setup screen>").replace("  props(t: Text)\n", "  params(t: Text)\n") }, use), "app.sky")).toThrow(/Tag is a screen, and a package gives components/);
    expect(() => resolveProgram("", shopWith({ "Tag.skyview": tag.replace("  props(t: Text)\n", "  props(t: Text)\n  style \"tag.css\"\n") }, use), "app.sky")).toThrow(/a view of a package takes its look from the package's style/);
    const app = shopWith({ "Tag.skyview": tag }, use);
    expect(() => resolveProgram("use ui.Tag\n", app, "app.sky")).toThrow(/is a view, and a module does not import one/);
    expect(() => resolveProgram("", shopWith({ "lib.sky": "export component Old(t: Text) { text \"{t}\" }\n" }, "<skelpy setup screen home>\n  use ui { Old }\n</skelpy>\n\n<template>\n  <Old t=\"x\" />\n</template>\n"), "app.sky")).toThrow(/a component of a package is a \.skyview file beside its sky\.json/);
  });
});

import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { dirname, join } from "path";
import { addPackage, addPackageUrl, checkManifest, createPackage, resolveProgram } from "../src/package/package.ts";

const made: string[] = [];
const folder = () => {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-pkg-"));
  made.push(dir);
  return dir;
};
afterEach(() => {
  for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true });
});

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
    expect(() => resolveProgram(`use ..{ hello }\nscreen Page { text "x" }`, app)).toThrow();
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
    const program = `use shop.two { hello }\nscreen Page { text "{hello()}" }`;
    expect(() => resolveProgram(program, app)).not.toThrow();
  });
});

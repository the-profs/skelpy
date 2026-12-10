import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { carriedBy, collectProgram, payload } from "../src/serve/bundle.ts";

describe("a built server carries its program", () => {
  test("the program after a binary is read back whole, and a binary without one carries nothing", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-carry-"));
    const source = `export shared n = 0\n`;
    writeFileSync(join(dir, "app.sky"), source);
    writeFileSync(join(dir, "app.css"), "body { color: red }\n");
    writeFileSync(join(dir, "sky.json"), JSON.stringify({ name: "app", version: "0.3.0", main: "app.sky" }));
    writeFileSync(join(dir, "Page.skyview"), "<skelpy setup screen home>\n  import app\n</skelpy>\n\n<template>\n  <p>{app.n}</p>\n</template>\n");
    const files = collectProgram(join(dir, "app.sky"), source);
    expect([...files.keys()].sort()).toEqual(["Page.skyview", "_program.sky", "app.css", "sky.json"]);
    const binary = join(dir, "server");
    const runtime = new Uint8Array([0x7f, 0x45, 0x4c, 0x46, 1, 2, 3]);
    const carried = payload({ name: "app", version: "0.3.0", runtime: "/* client */", files });
    writeFileSync(binary, Buffer.concat([runtime, carried]));
    const back = carriedBy(binary)!;
    expect(back.name).toBe("app");
    expect(back.runtime).toBe("/* client */");
    expect(back.files.get("app.css")).toBe("body { color: red }\n");
    writeFileSync(join(dir, "plain"), runtime);
    expect(carriedBy(join(dir, "plain"))).toBeNull();
    const damaged = Buffer.concat([runtime, carried]);
    damaged[runtime.length + 3] ^= 0xff;
    writeFileSync(binary, damaged);
    expect(() => carriedBy(binary)).toThrow(/damaged/);
    rmSync(dir, { recursive: true, force: true });
  });

  test("a package that does not match its lock is found when the server is built", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-carry-"));
    const source = `use shop {}\n`;
    mkdirSync(join(dir, "packages", "shop"), { recursive: true });
    writeFileSync(join(dir, "packages", "shop", "sky.json"), JSON.stringify({ name: "shop", version: "1.0.0" }));
    writeFileSync(join(dir, "packages", "shop", "lib.sky"), "export pure one() -> Int { 1 }\n");
    writeFileSync(join(dir, "sky.lock.json"), JSON.stringify({ format: 2, packages: { shop: { version: "1.0.0", hash: "0".repeat(64), path: "." } } }));
    expect(() => collectProgram(join(dir, "app.sky"), source)).toThrow(/does not match/);
    rmSync(dir, { recursive: true, force: true });
  });
});

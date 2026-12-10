import { describe, expect, test } from "bun:test";
import { folders, writeMoved } from "./helpers.ts";
import { existsSync, mkdirSync, readdirSync, writeFileSync } from "fs";
import { join } from "path";
import manifest from "../package.json";

const CLI = join(import.meta.dir, "../src/serve/cli.ts");
const folder = folders("cli");

function run(args: string[], cwd = folder(), env: Record<string, string> = {}) {
  const proc = Bun.spawnSync([process.execPath, CLI, ...args], { cwd, env: { ...process.env, ...env }, stdout: "pipe", stderr: "pipe" });
  return { code: proc.exitCode, out: new TextDecoder().decode(proc.stdout), err: new TextDecoder().decode(proc.stderr) };
}

const PROGRAM = `shared n = 0\n\neffect add(k: Int) {\n  allow caller == operator\n  n <- n + k\n}\n\nscreen Page {\n  text "{n}"\n}\n\ntest "adds" {\n  add(2) as operator\n  expect n == 2\n}\n`;

describe("the command line says what it does not know", () => {
  test("an unknown command or flag is a usage error, and help and version answer", () => {
    const typo = run(["chek", "x.sky"]);
    expect(typo.code).toBe(2);
    expect(typo.err).toContain("Did you mean check?");
    const flag = run(["dev", "x.sky", "--hots", "0.0.0.0"]);
    expect(flag.code).toBe(2);
    expect(flag.err).toContain("did you mean --host?");
    expect(run(["dev", "x.sky", "--at", "yesterday"]).code).toBe(2);
    expect(run(["dev", "x.sky", "--port", "5000x"]).code).toBe(2);
    expect(run(["dev", "x.sky"], undefined, { PORT: "abc" }).code).toBe(2);
    const help = run(["--help"]);
    expect(help.code).toBe(0);
    expect(help.out).toContain("usage: skelpy <command>");
    expect(run(["call", "--help"]).out).toContain("--remote <url>");
    const version = run(["--version"]);
    expect(version.code).toBe(0);
    expect(version.out).toContain(manifest.version);
  });

  test("a failure the command knows is one line, without a stack", () => {
    const missing = run(["check", "nope.sky"]);
    expect(missing.code).toBe(1);
    expect(missing.err.trim()).toBe("skelpy: no file nope.sky");
    const add = run(["add", "./nonexistent"]);
    expect(add.code).toBe(1);
    expect(add.err).not.toContain("    at ");
  });

  test("test with no file runs every program under the folder, and says when there is none", () => {
    const dir = folder();
    writeMoved(join(dir, "a.sky"), PROGRAM);
    mkdirSync(join(dir, "packages", "shop"), { recursive: true });
    writeFileSync(join(dir, "packages", "shop", "lib.sky"), "this is not a program\n");
    const ran = run(["test"], dir);
    expect(ran.code).toBe(0);
    expect(ran.out).toContain("1 tests in 1 program");
    const empty = run(["test"], folder());
    expect(empty.code).toBe(1);
    expect(empty.err).toContain("no tests");
  });
});

describe("the command line acts where it is told", () => {
  test("a copy goes into a folder, is read back, and never replaces a program", () => {
    const dir = folder();
    const sky = join(dir, "app.sky");
    writeMoved(sky, PROGRAM);
    expect(run(["call", "add", sky, "3"], dir).out).toBe("ok\n");
    mkdirSync(join(dir, "backups"));
    const copied = run(["copy", sky, join(dir, "backups")], dir);
    expect(copied.code).toBe(0);
    expect(copied.out).toContain("to " + join(dir, "backups", "app.sky.log"));
    const over = run(["copy", sky, sky], dir);
    expect(over.code).toBe(1);
    expect(over.err).toContain("is not a log");
    expect(readdirSync(dir).filter((name) => name.endsWith(".tmp"))).toEqual([]);
  });

  test("call prints what the effect gave back, as the next call takes it", () => {
    const dir = folder();
    const sky = join(dir, "app.sky");
    writeMoved(sky, `record Room {\n  id: Id\n  seats: Int\n}\nshared rooms: List[Room] = []\neffect open(seats: Int) -> Id {\n  allow caller == operator\n  let id = Id.new()\n  rooms[id] <- Room { id: id, seats: seats }\n  id\n}\neffect grow(id: Id, n: Int) -> Int {\n  allow caller == operator\n  if rooms[id] is some(found) {\n    rooms[id].seats <- found.seats + n\n  }\n  n\n}\nscreen Home {\n  text "x"\n}\n`);
    const opened = run(["call", "open", sky, "4"], dir).out.split("\n");
    expect(opened[0]).toBe("ok");
    expect(opened[1]).toMatch(/^[0-9a-f]{32}$/);
    expect(run(["call", "grow", sky, opened[1]!, "2"], dir).out).toBe("ok\n2\n");
  });

  test("call names the organisation an effect of one runs in", () => {
    const dir = folder();
    const sky = join(dir, "app.sky");
    writeFileSync(sky, `record Org {\n  id: Id\n  name: Text\n}\nrecord Member {\n  id: Id\n  person: Id\n}\nrecord Item {\n  id: Id\n  title: Text\n}\nshared orgs: List[Org] = []\nshared members: List[Member] = []\nshared items: List[Item] = []\ntenant Org members Member\neffect open_org(name: Text) -> Id outside tenant {\n  allow anyone\n  let id = Id.new()\n  orgs[id] <- Org { id: id, name: name }\n  id\n}\neffect add_item(title: Text) {\n  allow anyone\n  let id = Id.new()\n  items[id] <- Item { id: id, title: title }\n}\n`);
    const unnamed = run(["call", "add_item", sky, "a"], dir);
    expect(unnamed.code).toBe(2);
    expect(unnamed.err).toContain("add_item runs inside an organisation, so the call says which: --in <id>");
    const made = run(["call", "open_org", sky, "alpha"], dir).out.split("\n");
    expect(made[0]).toBe("ok");
    expect(run(["call", "add_item", sky, "a", "--in", made[1]!], dir).out.split("\n")[0]).toBe("ok");
    const nowhere = run(["call", "add_item", sky, "a", "--in", "0".repeat(32)], dir);
    expect(nowhere.code).toBe(1);
    expect(nowhere.err).toContain("forbidden");
  });

  test("add installs into the nearest program above", () => {
    const app = folder();
    writeFileSync(join(app, "sky.json"), JSON.stringify({ name: "app", version: "0.1.0" }));
    const deep = join(app, "src", "screens");
    mkdirSync(deep, { recursive: true });
    const pkg = join(folder(), "shop");
    mkdirSync(pkg);
    writeFileSync(join(pkg, "sky.json"), JSON.stringify({ name: "shop", version: "1.0.0" }));
    writeFileSync(join(pkg, "lib.sky"), "export pure one() -> Int { 1 }\n");
    expect(run(["add", pkg], deep).code).toBe(0);
    expect(existsSync(join(app, "packages", "shop", "lib.sky"))).toBe(true);
    expect(existsSync(join(deep, "packages"))).toBe(false);
  });

  test("dev answers this machine only unless it is given an address", async () => {
    const dir = folder();
    const sky = join(dir, "app.sky");
    writeMoved(sky, PROGRAM);
    const proc = Bun.spawn([process.execPath, CLI, "dev", sky, "--port", "0"], { cwd: dir, stdout: "pipe", stderr: "pipe" });
    const reader = proc.stdout.getReader();
    let text = "";
    // A server that does not start ends what it writes, so the test does not wait for it.
    while (!text.includes("\n")) {
      const read = await reader.read();
      if (read.done) break;
      text += new TextDecoder().decode(read.value);
    }
    proc.kill();
    await proc.exited;
    expect(text).toContain("this machine only");
  });
});

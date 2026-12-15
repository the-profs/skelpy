// What a program says of its own security (roadmap 6.2, docs/design/security.md), and what the server does that the
// Cyber Resilience Act asks a product to do, as reporting a call its rules refused.
import { describe, expect, test } from "bun:test";
import { createHmac } from "crypto";
import { World } from "../src/runtime/world.ts";
import { whyHistory } from "../src/tools/why.ts";
import { vint } from "../src/value/value.ts";
import { readFileSync, writeFileSync } from "fs";
import { join } from "path";
import { folders, load, serveMoved } from "./helpers.ts";

const folder = folders("security");

describe("a running server", () => {
  test("says in its log a call that allow refused, the first of a minute at once and the others counted", () => {
    const world = new World(load(`shared n = 0\neffect add(k: Int) {\n  allow caller == operator\n  n <- n + k\n}\n`));
    world.startClock(() => BigInt(Date.now()));
    for (let i = 0; i < 3; i++) expect(world.call("add", "anna", [vint(1n)]).failure).toBe("forbidden");
    const refused = world.logs.filter((line) => line.startsWith("refused add"));
    expect(refused).toHaveLength(1);
    expect(refused[0]).toMatch(/^refused add: its allow does not hold for [0-9A-Z-]+$/);
    // A caller the program names is said by its name.
    const people = new World(load(`shared n = 0\neffect add(k: Int) {\n  allow caller != operator\n  n <- n + k\n}\n`));
    people.startClock(() => BigInt(Date.now()));
    people.call("add", "operator", [vint(1n)], people.operatorId);
    expect(people.logs).toContain("refused add: its allow does not hold for the operator");
    // A test, which runs no clock, says nothing.
    const quiet = new World(load(`shared n = 0\neffect add(k: Int) {\n  allow caller == operator\n  n <- n + k\n}\n`));
    quiet.call("add", "anna", [vint(1n)]);
    expect(quiet.logs.some((line) => line.startsWith("refused"))).toBe(false);
  });
});

describe("a gate", () => {
  test("is a door another system knocks at over HTTP, signed, once for each key", async () => {
    process.env.SKELPY_TEST_HOOK = "whsec_http";
    const server = serveMoved(`secret hook = env("SKELPY_TEST_HOOK")
gate payments secret hook key event: Text {
  paid(cents: Int)
}
shared total = 0
effect paid(cents: Int) {
  allow caller == payments
  if cents <= 0 {
    reject "nothing was paid"
  }
  total <- total + cents
}
`, { port: 0, hostname: "127.0.0.1" });
    try {
      const send = async (message: unknown, signature?: string, gate = "payments") => {
        const body = JSON.stringify(message);
        const res = await fetch(`http://127.0.0.1:${server.port}/gates/${gate}`, { method: "POST", body, headers: { "x-skelpy-signature": signature ?? createHmac("sha256", "whsec_http").update(body).digest("hex") } });
        return { status: res.status, body: (await res.json()) as Record<string, unknown> };
      };
      expect(await send({ key: "evt_1", call: "paid", args: ["250"] })).toEqual({ status: 200, body: { ok: true, result: "" } });
      // Sent again, as a sender does that heard no answer, it is the one taken.
      expect(await send({ key: "evt_1", call: "paid", args: ["250"] })).toEqual({ status: 200, body: { ok: true, duplicate: true } });
      expect((await send({ key: "evt_2", call: "paid", args: ["250"] }, "0".repeat(64))).status).toBe(403);
      expect(await send({ key: "evt_3", call: "paid", args: ["many"] })).toEqual({ status: 400, body: { ok: false, failure: 'cents is Int: "many" is not a whole number' } });
      expect(await send({ key: "evt_4", call: "paid", args: ["0"] })).toEqual({ status: 200, body: { ok: false, reject: "nothing was paid" } });
      expect((await send({ key: "evt_5", call: "paid", args: ["1"] }, undefined, "nowhere")).status).toBe(400);
      const big = await fetch(`http://127.0.0.1:${server.port}/gates/payments`, { method: "POST", body: "x".repeat(70_000) });
      expect(big.status).toBe(413);
    } finally {
      server.stop(true);
    }
  });
});

describe("a gate's identity", () => {
  test("is the one the log keeps, so a caller is named the gate after a restart", () => {
    process.env.SKELPY_TEST_HOOK = "whsec_named";
    const source = `secret hook = env("SKELPY_TEST_HOOK")\ngate payments secret hook key event: Text {\n  paid(cents: Int)\n}\nshared total = 0\neffect paid(cents: Int) {\n  allow caller == payments\n  total <- total + cents\n}\n`;
    const first = new World(load(source));
    const body = JSON.stringify({ key: "evt_1", call: "paid", args: ["5"] });
    expect(first.deliver("payments", body, createHmac("sha256", "whsec_named").update(body).digest("hex")).ok).toBe(true);
    const again = new World(load(source));
    again.loadLog(first.exportLog());
    expect(whyHistory(again.prog, again.log, "total", again.named)[0]).toEndWith("paid, called by the payments: 0 -> 5");
    const read = World.reading(again.prog, first.exportLog());
    expect(whyHistory(read.prog, read.log, "total", read.named)[0]).toEndWith("paid, called by the payments: 0 -> 5");
  });
});

describe("skelpy security", () => {
  const CLI = join(import.meta.dir, "../src/serve/cli.ts");
  const program = `secret hook = env("SKELPY_TEST_HOOK")
gate payments secret hook key event: Text {
  paid(cents: Int)
}
record Note {
  id: Id
  author: Id
  personal text of author: Text
}
shared notes: List[Note] = []
shared total = 0
invariant total >= 0
effect paid(cents: Int) {
  allow caller == payments
  total <- total + cents
}
effect write(personal text of caller: Text) {
  allow anyone
  let id = Id.new()
  notes[id] <- Note { id: id, author: caller, text: text }
}
test "a payment adds" {
  gate payments key "e1" { paid(5) }
  expect total == 5
}
`;
  const run = (dir: string, args: string[]) => {
    const proc = Bun.spawnSync([process.execPath, CLI, "security", ".", ...args], { cwd: dir, stdout: "pipe", stderr: "pipe" });
    return { code: proc.exitCode, out: new TextDecoder().decode(proc.stdout), err: new TextDecoder().decode(proc.stderr) };
  };

  test("writes the report and the bill of materials from the program, and says what the manufacturer has still to give", () => {
    const dir = folder({ "sky.json": `{ "name": "notes", "version": "1.2.0", "main": "app.sky" }`, "app.sky": program });
    const done = run(dir, ["--runs", "20"]);
    expect(done.code).toBe(0);
    const text = readFileSync(join(dir, "security", "security.md"), "utf8");
    expect(text).toStartWith("# Security of notes 1.2.0");
    // The attack surface holds the gate, and the risk assessment names what this program opens to anyone.
    expect(text).toContain("`/gates/payments`: a gate, a door for another system, which calls paid as payments once for each key, signed with the secret hook");
    expect(text).toContain("Effects open to anyone that change something, which the manufacturer confirms are meant so: write.");
    expect(text).toContain("Personal fields kept for no stated purpose, which the manufacturer justifies or gives one: Note.text.");
    expect(text).toContain("  - a payment adds: held in 20 runs");
    expect(text).toContain("- where a vulnerability is reported (security.contact), Annex I, Part II, 6");
    const sbom = JSON.parse(readFileSync(join(dir, "security", "sbom.cdx.json"), "utf8"));
    expect(sbom.bomFormat).toBe("CycloneDX");
    expect(sbom.metadata.component).toMatchObject({ name: "notes", version: "1.2.0" });
    expect(sbom.components.map((one: { name: string }) => one.name)).toEqual(["skelpy", "bun"]);
    expect(sbom.services[0].name).toBe("hook");
    // The same program makes the same file.
    run(dir, ["--runs", "20"]);
    expect(JSON.parse(readFileSync(join(dir, "security", "sbom.cdx.json"), "utf8")).serialNumber).toBe(sbom.serialNumber);
    // --check fails while something is missing, and passes once the manifest says it.
    const missing = run(dir, ["--check", "--runs", "5"]);
    expect(missing.code).toBe(1);
    expect(missing.err).toContain("missing: the manufacturer, its name and its address");
    writeFileSync(join(dir, "sky.json"), JSON.stringify({ name: "notes", version: "1.2.0", main: "app.sky", security: { manufacturer: "Bottega Srl, Bologna", purpose: "Notes of a shop", contact: "security@bottega.example", disclosure: "https://bottega.example/security", support: "2031-12-31" } }));
    expect(run(dir, ["--check", "--runs", "5"]).code).toBe(0);
    const json = JSON.parse(run(dir, ["--json", "--runs", "5"]).out);
    expect(json.missing).toEqual([]);
    expect(json.sbom.metadata.component.supplier).toEqual({ name: "Bottega Srl, Bologna" });
  });

  test("a manifest whose security is not texts is refused", () => {
    const dir = folder({ "sky.json": JSON.stringify({ name: "notes", version: "1.2.0", main: "app.sky", security: { support: "soon" } }), "app.sky": program });
    const done = run(dir, ["--check"]);
    expect(done.code).not.toBe(0);
    expect(done.err).toContain('security.support "soon" is not a day, as 2031-12-31');
  });
});

// What an AI agent works with (docs/design/ai.md): `skelpy mcp`, `skelpy map`, and `skelpy check --json`.
import { describe, expect, test } from "bun:test";
import { folders } from "./helpers.ts";
import { join } from "path";
import { McpServer, MODERN, sectionsOf, TOOLS } from "../src/tools/mcp.ts";
import { diffMaps, mapText, programMap } from "../src/tools/map.ts";
import { programOf } from "./helpers.ts";
import { existsSync, symlinkSync, writeFileSync } from "fs";
import { World } from "../src/runtime/world.ts";
import { vint } from "../src/value/value.ts";

const folder = folders("ai");

const shop = `record Order {
  id: Id
  personal note of id: Text
  total: Money[eur]
}
shared orders: List[Order] = []
export shared stock = 5
view Mine(Order) {
  allow anyone
  id
  note
  total
}
export flow mine(orders) as Mine limit 10 where id == caller
export effect buy(personal note of caller: Text, total: Money[eur]) {
  allow stock > 0
  stock <- stock - 1
  orders[caller] <- Order { id: caller, note: note, total: total }
}
effect restock(n: Int) {
  allow caller == operator
  stock <- stock + n
}
test "a sale" {
  session anna
  buy("hi", 10 eur) as anna
  expect stock == 4
}
`;

// The shop's screen, and the folder of the program.
const page = `<skelpy setup screen home>
  import shop { buy, mine, stock }
</skelpy>

<template>
  <main>
    <p>{stock} left</p>
    <button type="button" @click="buy('', 10 eur)">Buy</button>
    <p s-for="order in mine key order.id">{order.total}</p>
  </main>
</template>
`;
const files = (source = shop) => ({ "sky.json": `{ "name": "shop", "version": "0.1.0", "main": "shop.sky" }`, "shop.sky": source, "Page.skyview": page });

const meta = { _meta: { "io.modelcontextprotocol/protocolVersion": MODERN } };
const rpc = (server: McpServer, method: string, params: Record<string, unknown> = {}, id: number = 1) => server.answer({ jsonrpc: "2.0", id, method, params: { ...meta, ...params } });
const call = async (server: McpServer, name: string, args: Record<string, unknown>) => {
  const reply = await rpc(server, "tools/call", { name, arguments: args });
  return reply!.result as { content: { text: string }[]; structuredContent?: Record<string, unknown>; isError: boolean };
};

describe("skelpy mcp", () => {
  test("says what it is to a client of 2026-07-28, and serves one of 2025 that sends initialize", async () => {
    const server = new McpServer(folder({}), "0.4.0");
    const discovered = (await rpc(server, "server/discover"))!.result as Record<string, unknown>;
    expect(discovered.supportedVersions).toContain("2026-07-28");
    expect(discovered.resultType).toBe("complete");
    expect(String(discovered.instructions)).toContain("call check");
    expect(discovered.ttlMs).toBeGreaterThan(0);
    const old = new McpServer(folder({}), "0.4.0");
    // Before initialize, a request without a version is not taken.
    expect((await old.answer({ jsonrpc: "2.0", id: 1, method: "tools/list" }))!.error!.code).toBe(-32600);
    const init = (await old.answer({ jsonrpc: "2.0", id: 2, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {} } }))!.result as Record<string, unknown>;
    expect(init.protocolVersion).toBe("2025-06-18");
    expect(await old.answer({ jsonrpc: "2.0", method: "notifications/initialized" })).toBeNull();
    const tools = (await old.answer({ jsonrpc: "2.0", id: 3, method: "tools/list" }))!.result as { tools: { name: string }[] };
    expect(tools.tools.map((tool) => tool.name)).toEqual(["list_sections", "get_documentation", "check", "test", "map", "surface", "processing", "security", "server_state", "server_events", "server_log", "server_windows", "server_call", "server_forget", "why"]);
    const wrong = await rpc(server, "tools/list", { _meta: { "io.modelcontextprotocol/protocolVersion": "1999-01-01" } });
    expect(wrong!.error).toMatchObject({ code: -32022, data: { requested: "1999-01-01" } });
    expect((await rpc(server, "nothing/here"))!.error!.code).toBe(-32601);
  });

  test("teaches the language from the documentation of this version", async () => {
    const server = new McpServer(folder({}), "0.4.0");
    const listed = await call(server, "list_sections", {});
    expect(listed.content[0]!.text).toContain("reference/databases:");
    const ids = (listed.structuredContent!.sections as { id: string }[]).map((section) => section.id);
    expect(ids).toContain("guide/tests");
    expect(new Set(ids).size).toBe(ids.length);
    const doc = await call(server, "get_documentation", { sections: ["reference/databases"] });
    expect(doc.content[0]!.text).toStartWith("## Databases");
    expect(doc.content[0]!.text).toContain("exec");
    const unknown = await call(server, "get_documentation", { sections: ["reference/nothing"] });
    expect(unknown.isError).toBe(true);
    const resource = (await rpc(server, "resources/read", { uri: "skelpy://docs/reference/databases" }))!.result as { contents: { text: string }[] };
    expect(resource.contents[0]!.text).toStartWith("## Databases");
    expect((await rpc(server, "resources/read", { uri: "skelpy://docs/none" }))!.error!.code).toBe(-32602);
    expect(sectionsOf().length).toBeGreaterThan(20);
  });

  test("checks a program, from disk or from the text it is given, and says each mistake with its place", async () => {
    const dir = folder(files());
    const server = new McpServer(dir, "0.4.0");
    const ok = await call(server, "check", { path: "shop.sky" });
    // The manifest or a view names the program of its folder, as agents gave them in the measure.
    for (const path of ["sky.json", "Page.skyview", "."]) expect((await call(server, "check", { path })).structuredContent).toEqual(ok.structuredContent);
    expect(ok.structuredContent).toEqual({ ok: true, errors: [] });
    const bad = await call(server, "check", { path: "shop.sky", source: shop.replace("stock <- stock - 1", "stok <- stock - 1") });
    expect(bad.isError).toBe(false);
    expect(bad.structuredContent!.ok).toBe(false);
    expect((bad.structuredContent!.errors as { line: number; reason: string }[])[0]).toMatchObject({ line: 17, reason: "unknown name stok" });
    expect(bad.content[0]!.text).toContain("--> shop.sky:17");
    // A leak is an error, and says so: a refusal that depends on a stored note tells whoever called something of it.
    const leak = await call(server, "check", { path: "shop.sky", source: shop.replace("  stock <- stock - 1\n", "  if orders[caller] is some(held) {\n    if held.note == note {\n      reject \"the same note\"\n    }\n  }\n  stock <- stock - 1\n") });
    expect(leak.structuredContent!.ok).toBe(false);
    expect(leak.content[0]!.text).toContain("a personal condition cannot reject or tell");
    // A slip of the keys has its kind, its page, and the edit that mends it.
    const slipped = (bad.structuredContent!.errors as { kind?: string; fix?: { edits: unknown[] } }[])[0]!;
    expect(slipped.kind).toBe("unknown-name");
    expect(slipped.fix!.edits).toEqual([{ line: 17, col: 3, endLine: 17, endCol: 7, text: "stock" }]);
    expect(bad.content[0]!.text).toContain("see: get_documentation errors/unknown-name");
    const page = await call(server, "get_documentation", { sections: ["errors/unknown-name"] });
    expect(page.content[0]!.text).toStartWith("## unknown-name");
    // A text checked as a file not written yet, as an agent tries a small program in a folder of its own: it said
    // there was no such file.
    const drafts = new McpServer(folder({}), "0.4.0");
    const draft = await call(drafts, "check", { path: "draft.sky", source: "shared n = 0\n" });
    expect(draft.structuredContent).toEqual({ ok: true, errors: [] });
    expect((await call(drafts, "check", { path: "draft.sky" })).content[0]!.text).toBe("no file or folder draft.sky");
    const outside = await call(server, "check", { path: "../../etc/passwd" });
    expect(outside.isError).toBe(true);
    expect(outside.content[0]!.text).toContain("outside");
    // A link inside the folder to a file outside it is outside too, and a file whose name starts with two dots is in.
    const away = folder({ "secret.sky": "shared n = 0\n" });
    // Windows makes a link only for an administrator or in developer mode.
    let linked = true;
    try {
      symlinkSync(join(away, "secret.sky"), join(dir, "linked.sky"));
    } catch {
      linked = process.platform !== "win32";
    }
    expect(linked).toBe(true);
    if (existsSync(join(dir, "linked.sky"))) expect((await call(server, "check", { path: "linked.sky" })).content[0]!.text).toContain("outside");
    writeFileSync(join(dir, "..dots.sky"), "shared n = 0\n");
    expect((await call(server, "check", { path: "..dots.sky" })).content[0]!.text).not.toContain("outside");
  });

  test("runs the tests, and maps the rules and what changed in them", async () => {
    const dir = folder({ ...files(), "before.sky": shop.replace("allow caller == operator", "allow anyone") });
    const server = new McpServer(dir, "0.4.0");
    const tested = await call(server, "test", { path: "shop.sky" });
    expect(tested.structuredContent).toEqual({ ok: true, tests: 1, failures: [] });
    const mapped = await call(server, "map", { path: "shop.sky" });
    expect(mapped.content[0]!.text).toContain("- restock(n: Int)\n  allowed when: caller == operator");
    const changed = await call(server, "map", { path: "shop.sky", diff_from: "before.sky" });
    expect(changed.content[0]!.text).toBe("~ effect restock: allow was anyone, is caller == operator");
    const broken = folder({ "x.sky": "shared n = \n" });
    expect((await call(new McpServer(broken, "0.4.0"), "test", { path: "x.sky" })).isError).toBe(true);
  });

  test("writes the security report, with its bill of materials", async () => {
    const server = new McpServer(folder(files()), "0.4.0");
    const done = await call(server, "security", { path: ".", runs: 3 });
    expect(done.isError).toBe(false);
    expect(done.content[0]!.text).toContain("## 3. Cybersecurity risk assessment");
    const said = done.structuredContent as { report: { missing: string[] }; sbom: { bomFormat: string } };
    expect(said.sbom.bomFormat).toBe("CycloneDX");
    expect(said.report.missing[0]).toStartWith("the manufacturer");
  });

  test("says what a screen receives, and why a value is what it is", async () => {
    const dir = folder(files());
    const server = new McpServer(dir, "0.4.0");
    const surface = await call(server, "surface", { path: ".", screen: "Page" });
    expect(surface.content[0]!.text).toContain("- stock: on the server, of kind Int; the window receives it whole, kept current, changed by buy, restock");
    expect((surface.structuredContent as { screen: string }).screen).toBe("Page");
    expect((await call(server, "surface", { path: ".", screen: "Nope" })).content[0]!.text).toBe("no screen is named Nope; the screens are Page");
    const reaches = await call(server, "why", { path: ".", screen: "Page", name: "order.total" });
    expect(reaches.content[0]!.text).toStartWith("order is a row of flow mine: the rows of orders where id == caller");
    // The log of the program, once the operator has restocked.
    const world = new World(programOf(files()));
    world.call("restock", "operator", [vint(2)], world.operatorId);
    writeFileSync(join(dir, "shop.sky.log"), world.exportLog());
    expect((await call(server, "why", { path: ".", name: "stock" })).content[0]!.text).toMatch(/^#1 \S+ restock, called by the operator: 5 -> 7$/);
  });

  test("every tool says its input as a JSON Schema, and the names are as the protocol asks", () => {
    for (const tool of TOOLS) {
      expect(tool.name).toMatch(/^[A-Za-z0-9_.-]{1,128}$/);
      expect((tool.inputSchema as { type: string }).type).toBe("object");
    }
  });
});

describe("skelpy map", () => {
  const map = programMap(programOf(files()));

  test("says who may call each effect, what it changes, who runs it, and what is personal", () => {
    const text = mapText(map);
    expect(text).toContain("- buy(personal note of caller: Text, total: Money[eur])\n  allowed when: stock > 0\n  run by: screen Page\n  changes: orders (a row); stock");
    expect(text).toContain("- orders: List[Order]\n  changed by: buy\n  shown on: Page, through mine");
    expect(text).toContain("- mine: rows of orders through the view Mine, where id == caller");
    expect(text).toContain("- Order: note of id");
    expect(text).not.toContain("- forget(");
  });

  test("a change to the rules is one line for each thing that changed", () => {
    const after = programMap(programOf(files(shop.replace("allow stock > 0", "allow anyone").replace(" where id == caller", ""))));
    expect(diffMaps(map, after)).toEqual([
      "~ effect buy: allow was stock > 0, is anyone",
      // Who sees each field the flow shows changed with it, and the review says so field by field.
      "~ field Order.id: seen + anyone, through view Mine and flow mine on Page",
      "~ field Order.id: seen - anyone, through view Mine and flow mine, rows where id == caller on Page",
      "~ field Order.note: seen + only the person id names, through view Mine and flow mine on Page",
      "~ field Order.note: seen - only the person id names, through view Mine and flow mine, rows where id == caller on Page",
      "~ field Order.total: seen + anyone, through view Mine and flow mine on Page",
      "~ field Order.total: seen - anyone, through view Mine and flow mine, rows where id == caller on Page",
      "~ flow mine: where was id == caller, is every row",
      // Every row of mine now reaches anyone: where those fields go changed, and the review sees it.
      "+ guarantee Order.id reaches anyone, through flow mine, and no one else",
      "+ guarantee Order.note is personal data of id, which forget clears; it reaches the person id names, through flow mine, and no one else",
      "+ guarantee Order.total reaches anyone, through flow mine, and no one else",
      "- guarantee Order.id reaches anyone, through flow mine (rows where id == caller), and no one else",
      "- guarantee Order.note is personal data of id, which forget clears; it reaches the person id names, through flow mine (rows where id == caller), and no one else",
      "- guarantee Order.total reaches anyone, through flow mine (rows where id == caller), and no one else",
    ]);
    expect(diffMaps(map, map)).toEqual([]);
  });
});

describe("skelpy check --json", () => {
  test("gives every mistake as data, and exits 1", () => {
    const dir = folder({ "bad.sky": "shared n = 0\neffect b() {\n  allow anyone\n  m <- 1\n  k <- 2\n}\n" });
    const run = Bun.spawnSync(["bun", "src/serve/cli.ts", "check", join(dir, "bad.sky"), "--json"]);
    const out = JSON.parse(run.stdout.toString());
    expect(out.ok).toBe(false);
    expect(out.errors.map((e: { line: number }) => e.line)).toEqual([4, 5]);
    expect(run.exitCode).toBe(1);
    const good = Bun.spawnSync(["bun", "src/serve/cli.ts", "check", "examples/stock/stock.sky", "--json"]);
    expect(JSON.parse(good.stdout.toString())).toEqual({ ok: true, errors: [] });
  });
});

describe("skelpy agents", () => {
  const { writeAgents } = require("../src/tools/agents.ts") as typeof import("../src/tools/agents.ts");
  const { readFileSync, mkdirSync, existsSync } = require("fs") as typeof import("fs");
  const { sectionsOf } = require("../src/tools/mcp.ts") as typeof import("../src/tools/mcp.ts");

  test("writes the server, a section of AGENTS.md, and a skill, and keeps what is the person's", () => {
    const dir = folder({ "AGENTS.md": "# Notes\n\nMine.\n", ".mcp.json": JSON.stringify({ mcpServers: { other: { command: "x" } } }) });
    expect(writeAgents(dir, "0.4.0").map((one) => one.done)).toEqual(["written", "written", "written", "written"]);
    const config = JSON.parse(readFileSync(join(dir, ".mcp.json"), "utf8"));
    expect(config.mcpServers).toEqual({ other: { command: "x" }, skelpy: { command: "skelpy", args: ["mcp"] } });
    const agents = readFileSync(join(dir, "AGENTS.md"), "utf8");
    expect(agents).toStartWith("# Notes\n\nMine.\n\n<!-- skelpy:begin -->");
    expect(agents).toContain("skelpy 0.4.0");
    const skill = readFileSync(join(dir, ".agents/skills/skelpy/SKILL.md"), "utf8");
    expect(skill).toBe(readFileSync(join(dir, ".claude/skills/skelpy/SKILL.md"), "utf8"));
    // The skill is as the specification of Agent Skills asks: a name that is its folder's, a description of at most
    // 1024 characters, and metadata of strings.
    const front = /^---\nname: (\S+)\ndescription: (.+)\nmetadata:\n  skelpy: "0.4.0"\n  generated-by: "skelpy agents"\n---\n/.exec(skill);
    expect(front?.[1]).toBe("skelpy");
    expect(front![2]!.length).toBeLessThanOrEqual(1024);
    // The sections it names are sections of this version's documentation.
    const ids = new Set(sectionsOf().map((section) => section.id));
    for (const id of skill.match(/`((?:reference|guide)\/[a-z-]+)`/g) ?? []) expect(ids.has(id.slice(1, -1))).toBe(true);
    // The tools it names are tools of the server, and so are those the server's instructions name.
    const { TOOLS, INSTRUCTIONS } = require("../src/tools/mcp.ts") as typeof import("../src/tools/mcp.ts");
    const tools = new Set(TOOLS.map((tool) => tool.name));
    const named = [...(skill.match(/`(server_[a-z]+)`/g) ?? []).map((name) => name.slice(1, -1)), ...(INSTRUCTIONS.match(/\bserver_[a-z]+/g) ?? [])];
    expect(named).toContain("server_call");
    for (const name of named) expect(tools.has(name)).toBe(true);
    expect(skill).toContain("## On a program that runs");

    // Run again, nothing changes; after an update, --check says what is stale and writes nothing.
    expect(writeAgents(dir, "0.4.0").map((one) => one.done)).toEqual(["current", "current", "current", "current"]);
    expect(writeAgents(dir, "0.5.0", true).map((one) => one.done)).toEqual(["current", "stale", "stale", "stale"]);
    expect(readFileSync(join(dir, "AGENTS.md"), "utf8")).toContain("skelpy 0.4.0");
    writeAgents(dir, "0.5.0");
    const updated = readFileSync(join(dir, "AGENTS.md"), "utf8");
    expect(updated).toContain("skelpy 0.5.0");
    expect(updated.match(/skelpy:begin/g)!.length).toBe(1);
    expect(updated).toStartWith("# Notes\n\nMine.\n");
  });

  test("a skill or a file it cannot read as its own is kept", () => {
    const dir = folder({ ".mcp.json": "{ not json" });
    mkdirSync(join(dir, ".claude/skills/skelpy"), { recursive: true });
    require("fs").writeFileSync(join(dir, ".claude/skills/skelpy/SKILL.md"), "---\nname: skelpy\ndescription: someone's own\n---\n");
    const done = writeAgents(dir, "0.4.0");
    expect(done[0]).toEqual({ file: ".mcp.json is not JSON, so skelpy does not write into it; add the server skelpy by hand", done: "kept" });
    expect(done[3]!.done).toBe("kept");
    expect(readFileSync(join(dir, ".claude/skills/skelpy/SKILL.md"), "utf8")).toContain("someone's own");
    expect(existsSync(join(dir, ".agents/skills/skelpy/SKILL.md"))).toBe(true);
  });
});

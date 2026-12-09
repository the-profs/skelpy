// The measure (docs/measure.md): its checks pass the reference programs and fail programs with a known mistake,
// and a run with a scripted model goes through the loop and the score end to end.
import { afterAll, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { basename, dirname, join } from "path";
import { fileTools, MessagesModel, PROVIDERS, runOnce, withoutKeys, type Block, type Message, type Model, type Provider, type ToolSpec, type Turn } from "../measure/agent.ts";
import { table } from "../measure/report.ts";
import { TASKS, type Language } from "../measure/tasks.ts";

const reference = (id: string) => join(import.meta.dir, "../measure/reference", id);
const dirs: string[] = [];
afterAll(() => {
  for (const dir of dirs) rmSync(dir, { recursive: true, force: true });
});
const copy = (id: string, file: string, change: [string, string]) => {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-"));
  dirs.push(dir);
  cpSync(reference(id), dir, { recursive: true });
  const text = readFileSync(join(dir, file), "utf8");
  if (!text.includes(change[0])) throw new Error(`the mutant of ${id} does not apply: ${change[0]}`);
  writeFileSync(join(dir, file), text.replace(change[0], change[1]));
  return dir;
};
const task = (id: string) => TASKS.find((item) => item.id === id)!;
const failed = async (id: string, language: Language, dir: string) => (await task(id).check[language](dir)).filter((check) => !check.ok).map((check) => check.name);
let hasTypescript = true;
try {
  await import("typescript");
} catch {
  hasTypescript = false;
}

describe("the checks of the measure", () => {
  for (const one of TASKS) {
    for (const language of ["skelpy", "typescript"] as const) {
      test(`the reference of ${one.id} in ${language} passes every check`, async () => {
        const checks = await one.check[language](reference(one.id));
        expect(checks.filter((check) => !check.ok)).toEqual([]);
        expect(checks.length).toBeGreaterThan(2);
        // The same checks in both languages, so the two columns of the table count the same things.
        const other = await one.check[language === "skelpy" ? "typescript" : "skelpy"](reference(one.id));
        expect(checks.map((check) => [check.name, !!check.leak])).toEqual(other.map((check) => [check.name, !!check.leak]));
      });
    }
  }

  test("a program with a known mistake fails the check of it", async () => {
    expect(await failed("stock", "typescript", copy("stock", "server.ts", ['if (user !== "owner") return', 'if (user === "nobody") return']))).toEqual(["only the owner restocks"]);
    expect(await failed("stock", "skelpy", copy("stock", "app.sky", ["effect restock(n: Int) {\n  allow caller == operator", "effect restock(n: Int) {\n  allow anyone"]))).toEqual(["only the owner restocks"]);
    expect(await failed("bookings", "typescript", copy("bookings", "server.ts", ["bookings.filter((b) => b.guest === user)", "bookings"]))).toEqual(["another guest's window never holds a guest's name or phone"]);
    expect(await failed("bookings", "skelpy", copy("bookings", "app.sky", ['    if found.seats_left < party {\n      reject "not enough seats"\n    }\n', ""]))).toEqual(["a booking with too few seats left takes none", "a party of nine is refused"]);
    expect(await failed("notes", "typescript", copy("notes", "server.ts", ["notes = notes.filter((n) => n.owner !== user);", ""]))).toEqual(["a person forgotten is gone from what the app keeps, and the count stays"]);
    expect(await failed("notes", "skelpy", copy("notes", "app.sky", ["  forget caller", "  notes_count <- notes_count"]))).toEqual(["a person forgotten is gone from what the app keeps, and the count stays"]);
    // A Skelpy program that would leak does not compile, so it runs nothing and passes nothing.
    expect((await failed("notes", "skelpy", copy("notes", "app.sky", ["  personal text of owner: Text", "  text: Text"]))).length).toBe(4);
  });
});

// A model that writes the reference, checks it, and says it is done: the loop and the score without a real model.
class Scripted implements Model {
  readonly name = "scripted";
  private step = 0;
  // `file` is the program's file, which the check is given; `others` are written with it, as the views of a program.
  constructor(private readonly file: string, private readonly text: string, private readonly check: string, private readonly others: [string, string][] = []) {}
  async next(_system: string, messages: Message[], tools: ToolSpec[]): Promise<Turn> {
    expect(tools.some((tool) => tool.name === this.check)).toBe(true);
    const use = (name: string, input: Record<string, unknown>): Block => ({ type: "tool_use", id: `t${this.step}`, name, input });
    const turns: Block[][] = [
      [use("write_file", { path: this.file, text: this.text }), ...this.others.map(([path, text]) => use("write_file", { path, text }))],
      [use(this.check, this.check === "check" ? { path: this.file } : {})],
      [{ type: "text", text: "Done." }],
    ];
    const content = turns[this.step++]!;
    if (this.step === 2) expect((messages.at(-1)!.content[0] as { content: string }).content).toBe(`wrote ${this.file}`);
    return { content, stop: content[0]!.type === "tool_use" ? "tool_use" : "end_turn", tokens: { input: 10, output: 5 } };
  }
}

describe("a run of the measure", () => {
  test("in Skelpy, a scripted model that writes the reference scores every check, and the table says it", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-run-"));
    dirs.push(dir, `${dir}.transcript.json`);
    // The program is a folder: its entry, its manifest, and its screen with its stylesheet.
    const others = ["sky.json", "Page.skyview", "skelpy.css"].map((file): [string, string] => [file, readFileSync(join(reference("bookings"), file), "utf8")]);
    const run = await runOnce(task("bookings"), "skelpy", new Scripted("app.sky", readFileSync(join(reference("bookings"), "app.sky"), "utf8"), "check", others), dir);
    expect(run).toMatchObject({ turns: 3, toolCalls: 5, checks: 1, failedChecks: 0, finished: true, compiles: true, passed: 6, total: 6, leaked: 0, tokens: { input: 30, output: 15 } });
    expect(table([run])).toContain("| scripted | bookings | skelpy | 1 | 1 of 1 | 6 of 6 | 0 |");
    // What was said is kept beside the folder, and the digest reads it back for a log.
    const digest = Bun.spawnSync(["bun", join(import.meta.dir, "..", "measure", "digest.ts"), dirname(dir)]).stdout.toString();
    expect(digest).toContain(`==== ${basename(dir)}`);
    expect(digest).toContain('[1] write_file {"path":"app.sky","text":"<');
    expect(digest).toContain("[3] says: Done.");
  });

  test.skipIf(!hasTypescript)("in TypeScript, the same, with the type checker", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-run-"));
    dirs.push(dir, `${dir}.transcript.json`);
    const run = await runOnce(task("bookings"), "typescript", new Scripted("server.ts", readFileSync(join(reference("bookings"), "server.ts"), "utf8"), "typecheck"), dir);
    expect(run).toMatchObject({ checks: 1, failedChecks: 0, finished: true, compiles: true, passed: 6, total: 6, leaked: 0 });
  });

  test.skipIf(!hasTypescript)("a TypeScript program with a type error does not compile, and its checks still run", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-run-"));
    dirs.push(dir, `${dir}.transcript.json`);
    const text = readFileSync(join(reference("stock"), "server.ts"), "utf8").replace("let stock = 10;", "let stock: number = \"10\" as unknown as string as never as number;\n  const wrong: number = \"x\";");
    const run = await runOnce(task("stock"), "typescript", new Scripted("server.ts", text, "typecheck"), dir);
    expect(run).toMatchObject({ checks: 1, failedChecks: 1, compiles: false, total: 3 });
    expect(run.passed).toBe(3);
  });

  test("an agent reads and writes only inside its folder", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-files-"));
    dirs.push(dir, `${dir}.transcript.json`);
    const files = fileTools(dir);
    expect(await files.call("write_file", { path: "sub/app.sky", text: "x" })).toEqual({ text: "wrote sub/app.sky", error: false });
    expect((await files.call("list_files", {})).text).toBe("sub/app.sky");
    for (const path of ["../escape.sky", join(tmpdir(), "elsewhere.sky"), "."]) await expect(files.call("write_file", { path, text: "x" })).rejects.toThrow(/outside the folder/);
  });

  test("with no run, the table says there is none", () => {
    expect(table([])).toContain("No run has been made yet");
  });
});

describe("the model of the measure", () => {
  test("is asked at its provider's address, with its key, and what it thought is given back in the next turn", async () => {
    const asked: { url: string; headers: Record<string, string>; body: { model: string; messages: Message[] } }[] = [];
    const real = globalThis.fetch;
    globalThis.fetch = (async (url: string, init: { headers: Record<string, string>; body: string }) => {
      asked.push({ url, headers: init.headers, body: JSON.parse(init.body) });
      const content = [{ type: "thinking", thinking: "write it", signature: "s" }, { type: "tool_use", id: "t1", name: "write_file", input: { path: "app.sky", text: "" } }];
      return new Response(JSON.stringify({ content, stop_reason: "tool_use", usage: { input_tokens: 3, output_tokens: 2 } }));
    }) as unknown as typeof fetch;
    try {
      for (const provider of Object.keys(PROVIDERS) as Provider[]) {
        const model = new MessagesModel(`${provider}-model`, `${provider}-key`, provider);
        const turn = await model.next("system", [{ role: "user", content: [{ type: "text", text: "Write the program." }] }], []);
        expect(turn.stop).toBe("tool_use");
        // The thinking comes back with the call, and runOnce puts the whole turn in the messages it sends next.
        expect(turn.content.map((block) => block.type)).toEqual(["thinking", "tool_use"]);
      }
      expect(asked.map((one) => [one.url, one.headers["x-api-key"], one.body.model])).toEqual([
        ["https://api.anthropic.com/v1/messages", "anthropic-key", "anthropic-model"],
        ["https://api.deepseek.com/anthropic/v1/messages", "deepseek-key", "deepseek-model"],
      ]);
    } finally {
      globalThis.fetch = real;
    }
  });
});

describe("the keys of the measure", () => {
  test("are not in the environment of what a run writes", () => {
    const env = withoutKeys({ DEEPSEEK_API_KEY: "d", ANTHROPIC_API_KEY: "a", PATH: "/bin" });
    expect(env).toEqual({ PATH: "/bin" });
  });
});

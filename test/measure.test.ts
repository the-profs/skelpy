// The measure (docs/measure.md): its checks pass the reference programs and fail programs with a known mistake,
// and a run with a scripted model goes through the loop and the score end to end.
import { afterAll, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { basename, dirname, join } from "path";
import { cached, fileTools, MessagesModel, PROVIDERS, runSession, tokensOf, withoutKeys, type Block, type Message, type Model, type Provider, type Run, type ToolSpec, type Turn } from "../measure/agent.ts";
import { ratios, table } from "../measure/report.ts";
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
    return { content, stop: content[0]!.type === "tool_use" ? "tool_use" : "end_turn", tokens: { input: 10, cached: 4, output: 5 } };
  }
}

describe("a run of the measure", () => {
  test("in Skelpy, a scripted model that writes the reference scores every check, and the table says it", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-run-"));
    dirs.push(dir, `${dir}.transcript.json`);
    // The program is a folder: its entry, its manifest, and its screen with its stylesheet.
    const others = ["sky.json", "Page.skyview", "skelpy.css"].map((file): [string, string] => [file, readFileSync(join(reference("bookings"), file), "utf8")]);
    const [run] = await runSession([task("bookings")], "skelpy", new Scripted("app.sky", readFileSync(join(reference("bookings"), "app.sky"), "utf8"), "check", others), [dir]);
    expect(run).toMatchObject({ start: "cold", turns: 3, before: { turns: 0 }, toolCalls: 5, checks: 1, failedChecks: 0, finished: true, compiles: true, passed: 6, total: 6, leaked: 0, tokens: { input: 30, cached: 12, output: 15 } });
    expect(table([run!])).toContain("| scripted | bookings | skelpy | cold | 1 | 1 of 1 | 6 of 6 | 0 | 0.0 | 0.0 | 0.0 | 3.0 | 0.0 | 45 | 12 |");
    // What was said is kept beside the folder, and the digest reads it back for a log.
    const digest = Bun.spawnSync(["bun", join(import.meta.dir, "..", "measure", "digest.ts"), dirname(dir)]).stdout.toString();
    expect(digest).toContain(`==== ${basename(dir)}`);
    expect(digest).toContain('[1] write_file {"path":"app.sky","text":"<');
    expect(digest).toContain("[3] says: Done.");
  });

  test.skipIf(!hasTypescript)("in TypeScript, the same, with the type checker", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-run-"));
    dirs.push(dir, `${dir}.transcript.json`);
    const [run] = await runSession([task("bookings")], "typescript", new Scripted("server.ts", readFileSync(join(reference("bookings"), "server.ts"), "utf8"), "typecheck"), [dir]);
    expect(run).toMatchObject({ checks: 1, failedChecks: 0, finished: true, compiles: true, passed: 6, total: 6, leaked: 0 });
  });

  test.skipIf(!hasTypescript)("a TypeScript program with a type error does not compile, and its checks still run", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-run-"));
    dirs.push(dir, `${dir}.transcript.json`);
    const text = readFileSync(join(reference("stock"), "server.ts"), "utf8").replace("let stock = 10;", "let stock: number = \"10\" as unknown as string as never as number;\n  const wrong: number = \"x\";");
    const [run] = await runSession([task("stock")], "typescript", new Scripted("server.ts", text, "typecheck"), [dir]);
    expect(run).toMatchObject({ checks: 1, failedChecks: 1, compiles: false, total: 3 });
    expect(run!.passed).toBe(3);
  });

  test("an agent reads and writes only inside its folder", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-files-"));
    dirs.push(dir, `${dir}.transcript.json`);
    const files = fileTools(dir);
    expect(await files.call("write_file", { path: "sub/app.sky", text: "x" })).toEqual({ text: "wrote sub/app.sky", error: false });
    expect((await files.call("list_files", {})).text).toBe("sub/app.sky");
    for (const path of ["../escape.sky", join(tmpdir(), "elsewhere.sky"), "."]) await expect(files.call("write_file", { path, text: "x" })).rejects.toThrow(/outside the folder/);
  });

  test("a session gives the tasks one after the other in one conversation, the first cold and the others warm", async () => {
    const base = mkdtempSync(join(tmpdir(), "skelpy-measure-session-"));
    dirs.push(base);
    const folders = ["stock", "notes", "bookings"].map((id) => join(base, id));
    // The first task reads the documentation for two turns, writes, and runs out of turns; the second is done at once;
    // the third has its own folder and its own turns.
    const seen: Message[][] = [];
    let step = 0;
    const model: Model = {
      name: "scripted",
      async next(_system, messages) {
        seen.push(messages.map((message) => ({ ...message, content: [...message.content] })));
        step++;
        const use = (name: string, input: Record<string, unknown>): Block[] => [{ type: "tool_use", id: `t${step}`, name, input }];
        const content: Block[] = step <= 2 ? use("list_sections", {}) : step <= 40 ? use("write_file", { path: "app.sky", text: "x" }) : [{ type: "text", text: "Done." }];
        return { content, stop: content[0]!.type === "text" ? "end_turn" : "tool_use", tokens: { input: 1, cached: 0, output: 1 } };
      },
    };
    const runs = await runSession(["stock", "notes", "bookings"].map(task), "skelpy", model, folders);
    expect(runs.map((run) => [run.task, run.start, run.turns, run.before.turns, run.finished])).toEqual([
      ["stock", "cold", 40, 2, false],
      ["notes", "warm", 1, 1, true],
      ["bookings", "warm", 1, 1, true],
    ]);
    // A task after one whose turns ran out is said with the answers of its last calls, so the conversation goes on.
    const second = seen[40]!.at(-1)!;
    expect(second.role).toBe("user");
    expect(second.content.map((block) => block.type)).toEqual(["tool_result", "text"]);
    expect((second.content[1] as { text: string }).text).toStartWith("The turns for that program are over.");
    expect((seen[41]!.at(-1)!.content[0] as { text: string }).text).toStartWith("That program is done.");
    // Each task writes in its own folder, and its transcript holds its own part of the conversation.
    expect(readFileSync(join(folders[0]!, "app.sky"), "utf8")).toBe("x");
    expect(() => readFileSync(join(folders[1]!, "app.sky"))).toThrow();
    const transcript = JSON.parse(readFileSync(`${folders[2]}.transcript.json`, "utf8")) as { messages: Message[] };
    expect(transcript.messages.length).toBe(2);
  });

  test("the tokens of a turn count what was read from the cache apart, and the cache is marked on the last block only", () => {
    expect(tokensOf({ input_tokens: 10, cache_creation_input_tokens: 5, cache_read_input_tokens: 100, output_tokens: 3 })).toEqual({ input: 15, cached: 100, output: 3 });
    expect(tokensOf({ input_tokens: 10, output_tokens: 3 })).toEqual({ input: 10, cached: 0, output: 3 });
    const messages: Message[] = [{ role: "user", content: [{ type: "text", text: "a" }] }, { role: "assistant", content: [{ type: "text", text: "b" }, { type: "text", text: "c" }] }];
    const marked = cached("system", messages);
    expect(marked.system).toEqual([{ type: "text", text: "system", cache_control: { type: "ephemeral" } } as Block]);
    expect(JSON.stringify(marked.messages).match(/cache_control/g)?.length).toBe(1);
    expect(marked.messages[1]!.content[1]).toMatchObject({ text: "c", cache_control: { type: "ephemeral" } });
    expect(JSON.stringify(messages)).not.toContain("cache_control");
  });

  test("the table puts cold and warm apart, and says how many times TypeScript Skelpy took", () => {
    const run = (language: "skelpy" | "typescript", start: "cold" | "warm", turns: number, before: number): Run => ({ task: "stock", language, model: "m", start, turns, before: { turns: before, tokens: { input: 0, cached: 0, output: 0 } }, toolCalls: 0, checks: 0, failedChecks: 0, leaksRefused: 0, kinds: {}, tokens: { input: turns * 100, cached: 0, output: 0 }, seconds: 0, finished: true, compiles: true, passed: 3, total: 3, leaked: 0, results: [] });
    const runs = [run("skelpy", "cold", 20, 8), run("typescript", "cold", 5, 1), run("skelpy", "warm", 10, 1), run("typescript", "warm", 5, 1)];
    expect(table(runs)).toContain("| m | stock | skelpy | warm | 1 | 1 of 1 | 3 of 3 | 0 | 0.0 | 0.0 | 1.0 | 10.0 | 0.0 | 1000 | 0 |");
    expect(ratios(runs).split("\n").slice(-2)).toEqual(["| m | cold | 1 | 4.0 to 4.0 | 3.0 to 3.0 | 4.0 to 4.0 |", "| m | warm | 1 | 2.0 to 2.0 | 2.3 to 2.3 | 2.0 to 2.0 |"]);
    // A run of before the sessions is cold, and its cached tokens and turns before writing were not counted.
    const old = { ...run("skelpy", "cold", 4, 0), start: undefined, before: undefined, tokens: { input: 1, output: 1 } } as unknown as Run;
    expect(table([old])).toContain("| m | stock | skelpy | cold | 1 | 1 of 1 | 3 of 3 | 0 | 0.0 | 0.0 | - | 4.0 | - | 2 | - |");
  });

  test("an answer cut at the length limit is said to the model, which goes on", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-measure-cut-"));
    dirs.push(dir, `${dir}.transcript.json`);
    const seen: Message[][] = [];
    let step = 0;
    const model: Model = {
      name: "scripted",
      async next(_system, messages) {
        seen.push(messages.map((message) => ({ ...message, content: [...message.content] })));
        step++;
        if (step === 1) return { content: [], stop: "max_tokens", tokens: { input: 1, cached: 0, output: 1 } };
        return { content: [{ type: "text", text: "Done." }], stop: "end_turn", tokens: { input: 1, cached: 0, output: 1 } };
      },
    };
    const [run] = await runSession([task("stock")], "skelpy", model, [dir]);
    expect(run).toMatchObject({ turns: 2, cut: 1, finished: true });
    expect((seen[1]!.at(-1)!.content[0] as { text: string }).text).toStartWith("Your answer was cut at the length limit");
    expect(seen[1]!.at(-2)!.content).toEqual([{ type: "text", text: "(cut)" }]);
  });

  test("a run the model's API ended is said, and not counted", () => {
    const run = (language: "skelpy" | "typescript", error?: string): Run => ({ task: "stock", language, model: "m", start: "cold", turns: 3, before: { turns: 1, tokens: { input: 0, cached: 0, output: 0 } }, toolCalls: 0, checks: 0, failedChecks: 0, leaksRefused: 0, kinds: {}, tokens: { input: 10, cached: 0, output: 0 }, seconds: 0, finished: !error, compiles: !error, passed: error ? 0 : 3, total: 3, leaked: 0, results: [], ...(error ? { error } : {}) });
    const text = table([run("skelpy"), run("skelpy", "ECONNRESET"), run("typescript")]);
    expect(text).toContain("| m | stock | skelpy | cold | 1 | 1 of 1 | 3 of 3 |");
    expect(text).toContain("1 run ended by the model's API, and not counted: stock in skelpy.");
  });

  test("the model's API is asked again when the connection is cut", async () => {
    const real = globalThis.fetch;
    let calls = 0;
    globalThis.fetch = (async () => {
      calls++;
      if (calls === 1) throw new Error("ECONNRESET");
      return new Response(JSON.stringify({ content: [{ type: "text", text: "Done." }], stop_reason: "end_turn", usage: { input_tokens: 1, output_tokens: 1 } }));
    }) as unknown as typeof fetch;
    try {
      const turn = await new MessagesModel("m", "k", "deepseek").next("system", [{ role: "user", content: [{ type: "text", text: "go" }] }], []);
      expect(turn.stop).toBe("end_turn");
      expect(calls).toBe(2);
    } finally {
      globalThis.fetch = real;
    }
  }, 10_000);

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
        // The thinking comes back with the call, and runSession puts the whole turn in the messages it sends next.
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

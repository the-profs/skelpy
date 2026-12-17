// The measure (docs/measure.md): its checks pass the reference programs and fail programs with a known mistake, and a
// run with a scripted model goes through the loop and the score end to end. `node --test measure/test.ts` runs it,
// with the command and the checks of the Rust build built (`cargo build --release -p skelpy -p skelpy-measure`) and
// the type checker of `npm ci --prefix scripts`; its name keeps it out of `bun test`, which runs every `*.test.ts`. The
// checks of Skelpy have tests of their own, in `measure/checks/`.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { after, describe, test } from "node:test";
import { cached, fileTools, MessagesModel, PROVIDERS, runSession, tokensOf, withoutKeys, type Block, type Message, type Model, type Provider, type Run, type ToolSpec, type Turn } from "./agent.ts";
import { ratios, table } from "./report.ts";
import { checkSkelpy, checkTypescript, TASKS } from "./tasks.ts";

const reference = (id: string) => join(import.meta.dirname, "reference", id);
const dirs: string[] = [];
after(() => {
  for (const dir of dirs) rmSync(dir, { recursive: true, force: true });
});
const folder = (prefix: string) => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir, `${dir}.transcript.json`);
  return dir;
};
const copy = (id: string, file: string, change: [string, string]) => {
  const dir = folder("skelpy-measure-");
  cpSync(reference(id), dir, { recursive: true });
  const text = readFileSync(join(dir, file), "utf8");
  if (!text.includes(change[0])) throw new Error(`the mutant of ${id} does not apply: ${change[0]}`);
  writeFileSync(join(dir, file), text.replace(change[0], change[1]));
  return dir;
};
const task = (id: string) => TASKS.find((item) => item.id === id)!;
const failed = async (id: string, dir: string) => (await checkTypescript(task(id), dir)).filter((check) => !check.ok).map((check) => check.name);

// Each field of `expected` is in `actual`, as it is, and each field of an object it gives, deeper.
function holds(actual: unknown, expected: Record<string, unknown>, at = "") {
  for (const [key, value] of Object.entries(expected)) {
    const got = (actual as Record<string, unknown>)[key];
    if (value && typeof value === "object" && !Array.isArray(value)) holds(got, value as Record<string, unknown>, `${at}${key}.`);
    else assert.deepEqual(got, value, `${at}${key}`);
  }
}

describe("the checks of the measure", () => {
  for (const one of TASKS) {
    test(`the reference of ${one.id} passes every check, in each language, by the same names`, async () => {
      const named = one.checks.map((check) => [check.name, !!check.leak]);
      assert.ok(named.length > 2);
      const typescript = await checkTypescript(one, reference(one.id));
      assert.deepEqual(typescript.filter((check) => !check.ok), []);
      assert.deepEqual(typescript.map((check) => [check.name, !!check.leak]), named);
      const skelpy = await checkSkelpy(one, reference(one.id));
      assert.equal(skelpy.compiles, true);
      assert.deepEqual(skelpy.checks.filter((check) => !check.ok), []);
      assert.deepEqual(skelpy.checks.map((check) => [check.name, !!check.leak]), named);
    });
  }

  test("a program with a known mistake fails the check of it", async () => {
    assert.deepEqual(await failed("stock", copy("stock", "server.ts", ['if (user !== "owner") return', 'if (user === "nobody") return'])), ["only the owner restocks"]);
    assert.deepEqual(await failed("bookings", copy("bookings", "server.ts", ["bookings.filter((b) => b.guest === user)", "bookings"])), ["another guest's window never holds a guest's name or phone"]);
    assert.deepEqual(await failed("notes", copy("notes", "server.ts", ["notes = notes.filter((n) => n.owner !== user);", ""])), ["a person forgotten is gone from what the app keeps, and the count stays"]);
    // A Skelpy program that would leak does not compile, so it runs nothing and passes nothing.
    assert.deepEqual(await checkSkelpy(task("notes"), copy("notes", "app.sky", ["  personal text of owner: Text", "  text: Text"])), { compiles: false, why: "25:52: a personal value needs a personal field", checks: [] });
  });
});

// A model that writes the reference, checks it, and says it is done: the loop and the score without a real model.
class Scripted implements Model {
  readonly name = "scripted";
  private step = 0;
  private readonly file: string;
  private readonly text: string;
  private readonly check: string;
  private readonly others: [string, string][];

  // `file` is the program's file, which the check is given; `others` are written with it, as the views of a program.
  constructor(file: string, text: string, check: string, others: [string, string][] = []) {
    this.file = file;
    this.text = text;
    this.check = check;
    this.others = others;
  }

  async next(_system: string, messages: Message[], tools: ToolSpec[]): Promise<Turn> {
    assert.ok(tools.some((tool) => tool.name === this.check), `no tool ${this.check}`);
    const use = (name: string, input: Record<string, unknown>): Block => ({ type: "tool_use", id: `t${this.step}`, name, input });
    const turns: Block[][] = [
      [use("write_file", { path: this.file, text: this.text }), ...this.others.map(([path, text]) => use("write_file", { path, text }))],
      [use(this.check, this.check === "check" ? { path: this.file } : {})],
      [{ type: "text", text: "Done." }],
    ];
    const content = turns[this.step++]!;
    if (this.step === 2) assert.equal((messages.at(-1)!.content[0] as { content: string }).content, `wrote ${this.file}`);
    return { content, stop: content[0]!.type === "tool_use" ? "tool_use" : "end_turn", tokens: { input: 10, cached: 4, output: 5 } };
  }
}

describe("a run of the measure", () => {
  test("in Skelpy, a scripted model that writes the reference scores every check, and the table says it", async () => {
    const dir = folder("skelpy-measure-run-");
    // The program is a folder: its entry, its manifest, and its screen with its stylesheet.
    const others = ["sky.json", "Page.skyview", "skelpy.css"].map((file): [string, string] => [file, readFileSync(join(reference("bookings"), file), "utf8")]);
    const [run] = await runSession([task("bookings")], "skelpy", new Scripted("app.sky", readFileSync(join(reference("bookings"), "app.sky"), "utf8"), "check", others), [dir]);
    holds(run, { start: "cold", turns: 3, before: { turns: 0 }, toolCalls: 5, checks: 1, failedChecks: 0, finished: true, compiles: true, passed: 6, total: 6, leaked: 0, tokens: { input: 30, cached: 12, output: 15 } });
    assert.ok(table([run!]).includes("| scripted | bookings | skelpy | cold | 1 | 1 of 1 | 6 of 6 | 0 | 0.0 | 0.0 | 0.0 | 3.0 | 0.0 | 45 | 12 |"));
    // What was said is kept beside the folder, and the digest reads it back for a log.
    const digest = spawnSync(process.execPath, [join(import.meta.dirname, "digest.ts"), dirname(dir)], { encoding: "utf8" }).stdout;
    assert.ok(digest.includes(`==== ${basename(dir)}`));
    assert.ok(digest.includes('[1] write_file {"path":"app.sky","text":"<'));
    assert.ok(digest.includes("[3] says: Done."));
  });

  test("in TypeScript, the same, with the type checker", async () => {
    const dir = folder("skelpy-measure-run-");
    const [run] = await runSession([task("bookings")], "typescript", new Scripted("server.ts", readFileSync(join(reference("bookings"), "server.ts"), "utf8"), "typecheck"), [dir]);
    holds(run, { checks: 1, failedChecks: 0, finished: true, compiles: true, passed: 6, total: 6, leaked: 0 });
  });

  test("a TypeScript program with a type error does not compile, and its checks still run", async () => {
    const dir = folder("skelpy-measure-run-");
    const text = readFileSync(join(reference("stock"), "server.ts"), "utf8").replace("let stock = 10;", "let stock: number = \"10\" as unknown as string as never as number;\n  const wrong: number = \"x\";");
    const [run] = await runSession([task("stock")], "typescript", new Scripted("server.ts", text, "typecheck"), [dir]);
    holds(run, { checks: 1, failedChecks: 1, compiles: false, total: 3, passed: 3 });
  });

  test("an agent reads and writes only inside its folder", async () => {
    const dir = folder("skelpy-measure-files-");
    const files = fileTools(dir);
    assert.deepEqual(await files.call("write_file", { path: "sub/app.sky", text: "x" }), { text: "wrote sub/app.sky", error: false });
    assert.equal((await files.call("list_files", {})).text, "sub/app.sky");
    for (const path of ["../escape.sky", join(tmpdir(), "elsewhere.sky"), "."]) await assert.rejects(files.call("write_file", { path, text: "x" }), /outside the folder/);
  });

  test("a session gives the tasks one after the other in one conversation, the first cold and the others warm", async () => {
    const base = folder("skelpy-measure-session-");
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
    assert.deepEqual(runs.map((run) => [run.task, run.start, run.turns, run.before.turns, run.finished]), [
      ["stock", "cold", 40, 2, false],
      ["notes", "warm", 1, 1, true],
      ["bookings", "warm", 1, 1, true],
    ]);
    // A task after one whose turns ran out is said with the answers of its last calls, so the conversation goes on.
    const second = seen[40]!.at(-1)!;
    assert.equal(second.role, "user");
    assert.deepEqual(second.content.map((block) => block.type), ["tool_result", "text"]);
    assert.ok((second.content[1] as { text: string }).text.startsWith("The turns for that program are over."));
    assert.ok((seen[41]!.at(-1)!.content[0] as { text: string }).text.startsWith("That program is done."));
    // Each task writes in its own folder, and its transcript holds its own part of the conversation.
    assert.equal(readFileSync(join(folders[0]!, "app.sky"), "utf8"), "x");
    assert.throws(() => readFileSync(join(folders[1]!, "app.sky")));
    const transcript = JSON.parse(readFileSync(`${folders[2]}.transcript.json`, "utf8")) as { messages: Message[] };
    assert.equal(transcript.messages.length, 2);
  });

  test("the tokens of a turn count what was read from the cache apart, and the cache is marked on the last block only", () => {
    assert.deepEqual(tokensOf({ input_tokens: 10, cache_creation_input_tokens: 5, cache_read_input_tokens: 100, output_tokens: 3 }), { input: 15, cached: 100, output: 3 });
    assert.deepEqual(tokensOf({ input_tokens: 10, output_tokens: 3 }), { input: 10, cached: 0, output: 3 });
    const messages: Message[] = [{ role: "user", content: [{ type: "text", text: "a" }] }, { role: "assistant", content: [{ type: "text", text: "b" }, { type: "text", text: "c" }] }];
    const marked = cached("system", messages);
    assert.deepEqual(marked.system, [{ type: "text", text: "system", cache_control: { type: "ephemeral" } }]);
    assert.equal(JSON.stringify(marked.messages).match(/cache_control/g)?.length, 1);
    holds(marked.messages[1]!.content[1], { text: "c", cache_control: { type: "ephemeral" } });
    assert.ok(!JSON.stringify(messages).includes("cache_control"));
  });

  test("the table puts cold and warm apart, and says how many times TypeScript Skelpy took", () => {
    const run = (language: "skelpy" | "typescript", start: "cold" | "warm", turns: number, before: number): Run => ({ task: "stock", language, model: "m", start, turns, before: { turns: before, tokens: { input: 0, cached: 0, output: 0 } }, toolCalls: 0, checks: 0, failedChecks: 0, leaksRefused: 0, kinds: {}, tokens: { input: turns * 100, cached: 0, output: 0 }, seconds: 0, finished: true, compiles: true, passed: 3, total: 3, leaked: 0, results: [] });
    const runs = [run("skelpy", "cold", 20, 8), run("typescript", "cold", 5, 1), run("skelpy", "warm", 10, 1), run("typescript", "warm", 5, 1)];
    assert.ok(table(runs).includes("| m | stock | skelpy | warm | 1 | 1 of 1 | 3 of 3 | 0 | 0.0 | 0.0 | 1.0 | 10.0 | 0.0 | 1000 | 0 |"));
    assert.deepEqual(ratios(runs).split("\n").slice(-2), ["| m | cold | 1 | 4.0 to 4.0 | 3.0 to 3.0 | 4.0 to 4.0 |", "| m | warm | 1 | 2.0 to 2.0 | 2.3 to 2.3 | 2.0 to 2.0 |"]);
    // A run of before the sessions is cold, and its cached tokens and turns before writing were not counted.
    const old = { ...run("skelpy", "cold", 4, 0), start: undefined, before: undefined, tokens: { input: 1, output: 1 } } as unknown as Run;
    assert.ok(table([old]).includes("| m | stock | skelpy | cold | 1 | 1 of 1 | 3 of 3 | 0 | 0.0 | 0.0 | - | 4.0 | - | 2 | - |"));
  });

  test("an answer cut at the length limit is said to the model, which goes on", async () => {
    const dir = folder("skelpy-measure-cut-");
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
    holds(run, { turns: 2, cut: 1, finished: true });
    assert.ok((seen[1]!.at(-1)!.content[0] as { text: string }).text.startsWith("Your answer was cut at the length limit"));
    assert.deepEqual(seen[1]!.at(-2)!.content, [{ type: "text", text: "(cut)" }]);
  });

  test("a run the model's API ended is said, and not counted", () => {
    const run = (language: "skelpy" | "typescript", error?: string): Run => ({ task: "stock", language, model: "m", start: "cold", turns: 3, before: { turns: 1, tokens: { input: 0, cached: 0, output: 0 } }, toolCalls: 0, checks: 0, failedChecks: 0, leaksRefused: 0, kinds: {}, tokens: { input: 10, cached: 0, output: 0 }, seconds: 0, finished: !error, compiles: !error, passed: error ? 0 : 3, total: 3, leaked: 0, results: [], ...(error ? { error } : {}) });
    const text = table([run("skelpy"), run("skelpy", "ECONNRESET"), run("typescript")]);
    assert.ok(text.includes("| m | stock | skelpy | cold | 1 | 1 of 1 | 3 of 3 |"));
    assert.ok(text.includes("1 run ended by the model's API, and not counted: stock in skelpy."));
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
      assert.equal(turn.stop, "end_turn");
      assert.equal(calls, 2);
    } finally {
      globalThis.fetch = real;
    }
  });

  test("with no run, the table says there is none", () => {
    assert.ok(table([]).includes("No run has been made yet"));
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
        assert.equal(turn.stop, "tool_use");
        // The thinking comes back with the call, and runSession puts the whole turn in the messages it sends next.
        assert.deepEqual(turn.content.map((block) => block.type), ["thinking", "tool_use"]);
      }
      assert.deepEqual(asked.map((one) => [one.url, one.headers["x-api-key"], one.body.model]), [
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
    assert.deepEqual(withoutKeys({ DEEPSEEK_API_KEY: "d", ANTHROPIC_API_KEY: "a", PATH: "/bin" }), { PATH: "/bin" });
  });
});

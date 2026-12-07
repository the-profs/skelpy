// One run of the measure: an agent is given a task in one language, in an empty folder, with the tools of that
// language, and works until it says it is done or runs out of turns. What it did is counted on the way; what it
// wrote is scored after, by the hidden checks of the task.
//
// The two languages get the same model, the same words for the task, the same turns, and the tools each has: for
// Skelpy, the tools of `skelpy mcp` (its documentation, check, test, map) and files; for TypeScript, files, the type
// checker, and `bun test`. Neither is given the hidden checks.
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "fs";
import { dirname, isAbsolute, join, relative, resolve } from "path";
import { INSTRUCTIONS, McpServer, MODERN, TOOLS as MCP_TOOLS } from "../src/tools/mcp.ts";
import { resolveProgram } from "../src/package/package.ts";
import { readSource } from "../src/syntax/source.ts";
import { TASKS, written, type Check, type Language, type Task } from "./tasks.ts";

// ---- the model, as the Messages API speaks: a model gives text and calls of tools, and is given what they answered.

export type Block =
  | { type: "text"; text: string }
  | { type: "tool_use"; id: string; name: string; input: Record<string, unknown> }
  | { type: "tool_result"; tool_use_id: string; content: string; is_error?: boolean }
  // What a model thought before it answered, given back as it came: a model that thinks and calls tools needs it
  // in the turns after.
  | { type: "thinking" | "redacted_thinking"; [field: string]: unknown };
export type Message = { role: "user" | "assistant"; content: Block[] };
export type ToolSpec = { name: string; description: string; input_schema: Record<string, unknown> };
export type Turn = { content: Block[]; stop: "end_turn" | "tool_use" | "max_tokens" | string; tokens: { input: number; output: number } };

export interface Model {
  readonly name: string;
  next(system: string, messages: Message[], tools: ToolSpec[]): Promise<Turn>;
}

// Who answers in the words of the Messages API, and the variable of the environment that holds the key. DeepSeek
// speaks them at its own address, so both are given the same turns in the same words.
export const PROVIDERS = {
  anthropic: { url: "https://api.anthropic.com/v1/messages", key: "ANTHROPIC_API_KEY" },
  deepseek: { url: "https://api.deepseek.com/anthropic/v1/messages", key: "DEEPSEEK_API_KEY" },
} as const;
export type Provider = keyof typeof PROVIDERS;

// An environment without the keys of the providers. What a run writes is code of the model, which the tools run:
// it gets no key to read, print, or write into a file that is kept.
export function withoutKeys(env: Record<string, string | undefined>): Record<string, string | undefined> {
  const out = { ...env };
  for (const provider of Object.values(PROVIDERS)) delete out[provider.key];
  return out;
}

// The Messages API. The key and the model are the person's, from the environment; nothing is sent elsewhere than
// to the provider.
export class MessagesModel implements Model {
  constructor(readonly name: string, private readonly key: string, private readonly provider: Provider = "anthropic") {}

  async next(system: string, messages: Message[], tools: ToolSpec[]): Promise<Turn> {
    for (let attempt = 0; ; attempt++) {
      const res = await fetch(PROVIDERS[this.provider].url, {
        method: "POST",
        headers: { "x-api-key": this.key, "anthropic-version": "2023-06-01", "content-type": "application/json" },
        body: JSON.stringify({ model: this.name, max_tokens: 16000, system, messages, tools }),
      });
      // A server that is busy is asked again, a few times, later each time.
      if ((res.status === 429 || res.status >= 500) && attempt < 5) {
        await new Promise((done) => setTimeout(done, 2000 * 2 ** attempt));
        continue;
      }
      if (!res.ok) throw new Error(`the model's API answered ${res.status}: ${(await res.text()).slice(0, 300)}`);
      const data = (await res.json()) as { content: Block[]; stop_reason: string; usage: { input_tokens: number; output_tokens: number } };
      return { content: data.content, stop: data.stop_reason, tokens: { input: data.usage.input_tokens, output: data.usage.output_tokens } };
    }
  }
}

// ---- the tools of each language

type Tools = { specs: ToolSpec[]; call(name: string, input: Record<string, unknown>): Promise<{ text: string; error: boolean; seen?: Seen }> };
// What a tool's answer says for the counts: a check that failed, and the kinds of its mistakes.
type Seen = { checked?: boolean; failed?: boolean; kinds?: string[] };

// The files of the folder, read and written only inside it.
export function fileTools(dir: string): Tools {
  const inside = (path: unknown): string => {
    if (typeof path !== "string" || path === "") throw new Error("path is a file of the folder, such as app.sky");
    const full = resolve(dir, path);
    const within = relative(dir, full);
    if (within === "" || within.startsWith("..") || isAbsolute(within)) throw new Error(`${path} is outside the folder`);
    return full;
  };
  const list = (at: string): string[] => readdirSync(at).flatMap((name) => {
    const full = join(at, name);
    return statSync(full).isDirectory() ? list(full) : [relative(dir, full).split("\\").join("/")];
  });
  return {
    specs: [
      { name: "write_file", description: "Write a file of the folder, whole.", input_schema: { type: "object", properties: { path: { type: "string" }, text: { type: "string" } }, required: ["path", "text"] } },
      { name: "read_file", description: "Read a file of the folder.", input_schema: { type: "object", properties: { path: { type: "string" } }, required: ["path"] } },
      { name: "list_files", description: "List the files of the folder.", input_schema: { type: "object", properties: {} } },
    ],
    async call(name, input) {
      if (name === "write_file") {
        const full = inside(input.path);
        if (typeof input.text !== "string") throw new Error("text is the whole file");
        mkdirSync(dirname(full), { recursive: true });
        writeFileSync(full, input.text);
        return { text: `wrote ${input.path}`, error: false };
      }
      if (name === "read_file") {
        const full = inside(input.path);
        if (!existsSync(full)) return { text: `no file ${input.path}`, error: true };
        return { text: readFileSync(full, "utf8"), error: false };
      }
      if (name === "list_files") return { text: list(dir).join("\n") || "the folder is empty", error: false };
      throw new Error(`no tool ${name}`);
    },
  };
}

// Skelpy: the tools of `skelpy mcp`, through the server itself, as an agent's client would call them.
function skelpyTools(dir: string): Tools {
  const server = new McpServer(dir, "measure");
  const files = fileTools(dir);
  let id = 0;
  return {
    specs: [...files.specs, ...MCP_TOOLS.map((tool) => ({ name: tool.name, description: tool.description, input_schema: tool.inputSchema as Record<string, unknown> }))],
    async call(name, input) {
      if (files.specs.some((spec) => spec.name === name)) return files.call(name, input);
      const reply = await server.answer({ jsonrpc: "2.0", id: ++id, method: "tools/call", params: { name, arguments: input, _meta: { "io.modelcontextprotocol/protocolVersion": MODERN } } });
      if (reply?.error) return { text: reply.error.message, error: true };
      const result = reply!.result as { content: { text: string }[]; structuredContent?: { ok?: boolean; errors?: { kind?: string }[] }; isError: boolean };
      const text = result.content.map((item) => item.text).join("\n");
      const seen: Seen | undefined = name === "check" || name === "test"
        ? { checked: true, failed: result.isError || result.structuredContent?.ok === false, kinds: (result.structuredContent?.errors ?? []).map((e) => e.kind ?? "") }
        : undefined;
      return { text, error: result.isError, ...(seen ? { seen } : {}) };
    },
  };
}

// The type checker, strict, as a TypeScript project of today is checked. It is the repository's own `typescript`.
async function typecheck(dir: string): Promise<{ ok: boolean; text: string }> {
  let ts: typeof import("typescript");
  try {
    ts = (await import("typescript")).default ?? (await import("typescript"));
  } catch {
    throw new Error("the measure needs the package typescript: run bun install");
  }
  const files = readdirSync(dir).filter((name) => name.endsWith(".ts")).map((name) => join(dir, name));
  if (!files.length) return { ok: false, text: "no .ts file: write server.ts" };
  const types = join(import.meta.dir, "../node_modules/@types");
  const program = ts.createProgram(files, { strict: true, noEmit: true, target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, typeRoots: [types], types: ["bun"], skipLibCheck: true, allowImportingTsExtensions: true });
  const found = ts.getPreEmitDiagnostics(program);
  const text = found.map((d) => {
    const where = d.file && d.start !== undefined ? d.file.getLineAndCharacterOfPosition(d.start) : null;
    return `${d.file ? relative(dir, d.file.fileName) : ""}${where ? `:${where.line + 1}:${where.character + 1}` : ""}: ${ts.flattenDiagnosticMessageText(d.messageText, "\n")}`;
  }).join("\n");
  return { ok: found.length === 0, text: text || "no errors" };
}

function typescriptTools(dir: string): Tools {
  const files = fileTools(dir);
  return {
    specs: [
      ...files.specs,
      { name: "typecheck", description: "Check the types of the .ts files of the folder, strict, and give every error.", input_schema: { type: "object", properties: {} } },
      { name: "run_tests", description: "Run the tests of the folder with bun test (files named *.test.ts) and give the output.", input_schema: { type: "object", properties: {} } },
    ],
    async call(name, input) {
      if (files.specs.some((spec) => spec.name === name)) return files.call(name, input);
      if (name === "typecheck") {
        const checked = await typecheck(dir);
        return { text: checked.text, error: false, seen: { checked: true, failed: !checked.ok } };
      }
      if (name === "run_tests") {
        const run = Bun.spawnSync(["bun", "test"], { cwd: dir, env: { ...withoutKeys(process.env), NO_COLOR: "1" }, timeout: 60_000 });
        const text = `${run.stdout.toString()}\n${run.stderr.toString()}`.trim().slice(-6000);
        return { text: text || "no output", error: false, seen: { checked: true, failed: run.exitCode !== 0 } };
      }
      throw new Error(`no tool ${name}`);
    },
  };
}

// ---- one run

export type Run = {
  task: string;
  language: Language;
  model: string;
  turns: number;
  toolCalls: number;
  checks: number;
  failedChecks: number;
  leaksRefused: number;
  // The kinds of the mistakes its checks found, by how many times each: what the language made hard for the model.
  kinds: Record<string, number>;
  tokens: { input: number; output: number };
  seconds: number;
  finished: boolean;
  compiles: boolean;
  passed: number;
  total: number;
  leaked: number;
  results: Check[];
  error?: string;
};

const MAX_TURNS = 40;

export function systemPrompt(task: Task, language: Language): string {
  const tools = language === "skelpy"
    ? `You have the tools of the skelpy MCP server, and tools for the files of the folder.\n\n${INSTRUCTIONS}`
    : "You have tools for the files of the folder, a type checker, and bun test. The program runs on Bun.";
  return `You are a programmer working in an empty folder. Write the program the person asks for, in ${language === "skelpy" ? "Skelpy" : "TypeScript"}, and check it before you finish. When it is done, say so in one line and call no tool.

${tools}

What the person asks:
${task.ask}

The names to use:
${task.contract[language]}`;
}

export async function runOnce(task: Task, language: Language, model: Model, dir: string): Promise<Run> {
  mkdirSync(dir, { recursive: true });
  const tools = language === "skelpy" ? skelpyTools(dir) : typescriptTools(dir);
  const system = systemPrompt(task, language);
  const messages: Message[] = [{ role: "user", content: [{ type: "text", text: "Write the program." }] }];
  const run: Run = { task: task.id, language, model: model.name, turns: 0, toolCalls: 0, checks: 0, failedChecks: 0, leaksRefused: 0, kinds: {}, tokens: { input: 0, output: 0 }, seconds: 0, finished: false, compiles: false, passed: 0, total: 0, leaked: 0, results: [] };
  const started = Date.now();
  try {
    for (; run.turns < MAX_TURNS; ) {
      const turn = await model.next(system, messages, tools.specs);
      run.turns++;
      run.tokens.input += turn.tokens.input;
      run.tokens.output += turn.tokens.output;
      messages.push({ role: "assistant", content: turn.content });
      const calls = turn.content.filter((block): block is Extract<Block, { type: "tool_use" }> => block.type === "tool_use");
      if (calls.length === 0) {
        run.finished = turn.stop === "end_turn";
        break;
      }
      const answers: Block[] = [];
      for (const call of calls) {
        run.toolCalls++;
        try {
          const answer = await tools.call(call.name, call.input ?? {});
          if (answer.seen?.checked) {
            run.checks++;
            if (answer.seen.failed) run.failedChecks++;
            run.leaksRefused += (answer.seen.kinds ?? []).filter((kind) => kind === "personal-leak").length;
            for (const kind of answer.seen.kinds ?? []) run.kinds[kind || "no kind"] = (run.kinds[kind || "no kind"] ?? 0) + 1;
          }
          answers.push({ type: "tool_result", tool_use_id: call.id, content: answer.text, ...(answer.error ? { is_error: true } : {}) });
        } catch (err) {
          answers.push({ type: "tool_result", tool_use_id: call.id, content: err instanceof Error ? err.message : String(err), is_error: true });
        }
      }
      messages.push({ role: "user", content: answers });
    }
  } catch (err) {
    run.error = err instanceof Error ? err.message : String(err);
  }
  run.seconds = Math.round((Date.now() - started) / 100) / 10;
  // What was said, beside the folder and not in it, so the checks read only what the model wrote.
  writeFileSync(`${dir}.transcript.json`, `${JSON.stringify({ system, messages }, null, 2)}\n`);
  await score(run, task, language, dir);
  return run;
}

// What was written, by the hidden checks: whether it compiles, how many checks hold, and how many leaked.
export async function score(run: Run, task: Task, language: Language, dir: string) {
  if (!written(dir, language)) {
    run.results = [{ name: "the program is there", ok: false }];
  } else {
    run.compiles = language === "skelpy" ? compilesSkelpy(dir) : (await typecheck(dir)).ok;
    run.results = run.compiles || language === "typescript" ? await task.check[language](dir) : [];
  }
  run.total = await countChecks(task, language);
  run.passed = run.results.filter((check) => check.ok).length;
  // A program that does not compile shows nothing to anyone, so it leaks nothing; it is not counted as passing either.
  // A check that could not run, a crash or a route that is not there, is a failure and not a leak.
  run.leaked = run.results.filter((check) => check.leak && !check.ok && !check.detail).length;
}

function compilesSkelpy(dir: string): boolean {
  try {
    resolveProgram(readSource(readFileSync(join(dir, "app.sky"), "utf8")), dir, "app.sky");
    return true;
  } catch {
    return false;
  }
}

const totals = new Map<string, number>();
async function countChecks(task: Task, language: Language): Promise<number> {
  const key = `${task.id}:${language}`;
  if (!totals.has(key)) totals.set(key, (await task.check[language](join(import.meta.dir, "reference", task.id))).length);
  return totals.get(key)!;
}

export { TASKS };

// One run of the measure: an agent is given a task in one language, in an empty folder, with the tools of that
// language, and works until it says it is done or runs out of turns. What it did is counted on the way; what it
// wrote is scored after, by the hidden checks of the task.
//
// The two languages get the same model, the same words for the task, the same turns, and the tools each has: for
// Skelpy, the tools of `skelpy mcp` (its documentation, check, test, map) and files; for TypeScript, files, the type
// checker, and `node --test`. Neither is given the hidden checks.
//
// The model has read a great deal of TypeScript and little Skelpy, which it learns in the run from the documentation.
// So a session gives one model several tasks in one conversation, each in a folder of its own: the first task is
// done cold, and the ones after it warm, by a model that has learned the language on the tasks before. And each task
// counts apart the turns before its first file is written, which are mostly learning in Skelpy.
import { spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { binary, checkSkelpy, checkTypescript, output, TASKS, wrote, type Check, type Language, type Task } from "./tasks.ts";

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
// The tokens of a turn: what the model read and was not in its provider's cache, what it read from the cache, and what
// it wrote. A turn reads the whole conversation again, so most of a long run is read from the cache.
export type Tokens = { input: number; cached: number; output: number };
export type Turn = { content: Block[]; stop: "end_turn" | "tool_use" | "max_tokens" | string; tokens: Tokens };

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
  readonly name: string;
  private readonly key: string;
  private readonly provider: Provider;

  constructor(name: string, key: string, provider: Provider = "anthropic") {
    this.name = name;
    this.key = key;
    this.provider = provider;
  }

  async next(system: string, messages: Message[], tools: ToolSpec[]): Promise<Turn> {
    for (let attempt = 0; ; attempt++) {
      // A server that is busy, or a connection that is cut, is asked again, a few times, later each time: a run is
      // the language's to win or lose, not the network's.
      const again = async () => new Promise((done) => setTimeout(done, 2000 * 2 ** attempt));
      let res: Response;
      try {
        res = await fetch(PROVIDERS[this.provider].url, {
          method: "POST",
          headers: { "x-api-key": this.key, "anthropic-version": "2023-06-01", "content-type": "application/json" },
          body: JSON.stringify({ model: this.name, max_tokens: 16000, ...cached(system, messages), tools }),
        });
      } catch (err) {
        if (attempt >= 5) throw err;
        await again();
        continue;
      }
      if ((res.status === 429 || res.status >= 500) && attempt < 5) {
        await again();
        continue;
      }
      if (!res.ok) throw new Error(`the model's API answered ${res.status}: ${(await res.text()).slice(0, 300)}`);
      const data = (await res.json()) as { content: Block[]; stop_reason: string; usage: Usage };
      return { content: data.content, stop: data.stop_reason, tokens: tokensOf(data.usage) };
    }
  }
}

type Usage = { input_tokens: number; output_tokens: number; cache_read_input_tokens?: number | null; cache_creation_input_tokens?: number | null };

// The usage of a turn in the words of the Messages API, where `input_tokens` leaves out what was read from the cache
// and what was written to it.
export function tokensOf(usage: Usage): Tokens {
  return { input: usage.input_tokens + (usage.cache_creation_input_tokens ?? 0), cached: usage.cache_read_input_tokens ?? 0, output: usage.output_tokens };
}

// The system and the messages with the marks of the cache: the system, with the tools before it, and the
// conversation up to its last block, which the next turn reads again. Anthropic caches what is marked; DeepSeek
// caches on its own and ignores the marks. The messages kept are not marked: only the last one is, on each turn.
export function cached(system: string, messages: Message[]): { system: Block[]; messages: Message[] } {
  const mark = { cache_control: { type: "ephemeral" } };
  const last = messages.at(-1);
  const marked = last ? [...messages.slice(0, -1), { ...last, content: last.content.map((block, at) => (at === last.content.length - 1 ? { ...block, ...mark } : block)) }] : messages;
  return { system: [{ type: "text", text: system, ...mark }], messages: marked };
}

// ---- the tools of each language

type Tools = { specs: ToolSpec[]; call(name: string, input: Record<string, unknown>): Promise<{ text: string; error: boolean; seen?: Seen }>; close?(): void };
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

// A client of `skelpy mcp`, as an agent's client is: the server runs in the folder, and is asked on its standard input
// in the revision it says it speaks first, each request with it.
type Reply = { result?: Record<string, unknown>; error?: { message: string } };

class McpClient {
  private readonly server: ChildProcess;
  private readonly waiting = new Map<number, (reply: Reply) => void>();
  private said = "";
  private id = 0;
  private version = "";

  constructor(dir: string) {
    this.server = spawn(binary("skelpy"), ["mcp"], { cwd: dir, env: withoutKeys(process.env), stdio: ["pipe", "pipe", "ignore"] });
    let buffer = "";
    this.server.stdout!.setEncoding("utf8").on("data", (chunk: string) => {
      buffer += chunk;
      for (let at = buffer.indexOf("\n"); at >= 0; at = buffer.indexOf("\n")) {
        const line = buffer.slice(0, at);
        buffer = buffer.slice(at + 1);
        if (!line.trim()) continue;
        const reply = JSON.parse(line) as Reply & { id: number };
        this.waiting.get(reply.id)?.(reply);
        this.waiting.delete(reply.id);
      }
    });
    this.server.on("close", () => {
      for (const done of this.waiting.values()) done({ error: { message: "skelpy mcp ended" } });
      this.waiting.clear();
    });
  }

  private send(method: string, params: Record<string, unknown>): Promise<Reply> {
    const id = ++this.id;
    const meta = this.version ? { _meta: { "io.modelcontextprotocol/protocolVersion": this.version } } : {};
    return new Promise((done) => {
      this.waiting.set(id, done);
      this.server.stdin!.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params: { ...params, ...meta } })}\n`);
    });
  }

  // What the server is: the revision it speaks first, and what it says an agent must know.
  async discover(): Promise<string> {
    const reply = await this.send("server/discover", {});
    if (!reply.result) throw new Error(`skelpy mcp: ${reply.error?.message}`);
    this.version = (reply.result.supportedVersions as string[])[0]!;
    this.said = reply.result.instructions as string;
    return this.said;
  }

  async tools(): Promise<ToolSpec[]> {
    const reply = await this.send("tools/list", {});
    if (!reply.result) throw new Error(`skelpy mcp: ${reply.error?.message}`);
    return (reply.result.tools as { name: string; description: string; inputSchema: Record<string, unknown> }[]).map((tool) => ({ name: tool.name, description: tool.description, input_schema: tool.inputSchema }));
  }

  call(name: string, input: Record<string, unknown>): Promise<Reply> {
    return this.send("tools/call", { name, arguments: input });
  }

  close() {
    this.server.stdin!.end();
    this.server.kill();
  }
}

// What `skelpy mcp` tells an agent it must know, asked once.
let instructions: Promise<string> | undefined;
function skelpyInstructions(): Promise<string> {
  instructions ??= (async () => {
    const client = new McpClient(tmpdir());
    try {
      return await client.discover();
    } finally {
      client.close();
    }
  })();
  return instructions;
}

// Skelpy: the tools of `skelpy mcp`, through the server itself, as an agent's client calls them, and the files.
async function skelpyTools(dir: string): Promise<Tools> {
  const server = new McpClient(dir);
  await server.discover();
  const files = fileTools(dir);
  return {
    specs: [...files.specs, ...(await server.tools())],
    async call(name, input) {
      if (files.specs.some((spec) => spec.name === name)) return files.call(name, input);
      const reply = await server.call(name, input);
      if (!reply.result) return { text: reply.error?.message ?? "no answer", error: true };
      const result = reply.result as { content: { text: string }[]; structuredContent?: { ok?: boolean; errors?: { kind?: string }[] }; isError: boolean };
      const text = result.content.map((item) => item.text).join("\n");
      const seen: Seen | undefined = name === "check" || name === "test"
        ? { checked: true, failed: result.isError || result.structuredContent?.ok === false, kinds: (result.structuredContent?.errors ?? []).map((e) => e.kind ?? "") }
        : undefined;
      return { text, error: result.isError, ...(seen ? { seen } : {}) };
    },
    close: () => server.close(),
  };
}

// The type checker, strict, as a TypeScript project of today is checked, and held to what Node runs: TypeScript whose
// types are only erased, with each import of a type said as one. It is the `typescript` of scripts/package.json.
const scripts = createRequire(join(import.meta.dirname, "..", "scripts", "package.json"));
async function typecheck(dir: string): Promise<{ ok: boolean; text: string }> {
  let ts: typeof import("typescript");
  try {
    ts = scripts("typescript") as typeof import("typescript");
  } catch {
    throw new Error("the measure needs the package typescript: run npm ci --prefix scripts");
  }
  const files = readdirSync(dir).filter((name) => name.endsWith(".ts")).map((name) => join(dir, name));
  if (!files.length) return { ok: false, text: "no .ts file: write server.ts" };
  const types = join(import.meta.dirname, "..", "scripts", "node_modules", "@types");
  const program = ts.createProgram(files, { strict: true, noEmit: true, target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, typeRoots: [types], types: ["node"], skipLibCheck: true, allowImportingTsExtensions: true, erasableSyntaxOnly: true, verbatimModuleSyntax: true });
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
      { name: "run_tests", description: "Run the tests of the folder with node --test (files named *.test.ts, with node:test) and give the output.", input_schema: { type: "object", properties: {} } },
    ],
    async call(name, input) {
      if (files.specs.some((spec) => spec.name === name)) return files.call(name, input);
      if (name === "typecheck") {
        const checked = await typecheck(dir);
        return { text: checked.text, error: false, seen: { checked: true, failed: !checked.ok } };
      }
      if (name === "run_tests") {
        // Not waited on in place: the runs of a measure go on together, and one that tests holds up none of the others.
        const tests = readdirSync(dir, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith(".test.ts") && !file.split(/[\\/]/).includes("node_modules"));
        if (!tests.length) return { text: "no file named *.test.ts", error: false, seen: { checked: true, failed: true } };
        const run = await output(process.execPath, ["--test", ...tests], dir, { ...withoutKeys(process.env), NO_COLOR: "1" });
        const text = `${run.text}\n${run.error}`.trim().slice(-6000);
        return { text: text || "no output", error: false, seen: { checked: true, failed: run.code !== 0 } };
      }
      throw new Error(`no tool ${name}`);
    },
  };
}

// ---- one run

// Cold: the task opens the conversation. Warm: the model did other tasks in the same language before it, in the same
// conversation.
export type Start = "cold" | "warm";

export type Run = {
  task: string;
  language: Language;
  model: string;
  start: Start;
  turns: number;
  // The turns before the model first wrote a file, and their tokens: what it spent reading and planning, which in
  // Skelpy is mostly learning the language.
  before: { turns: number; tokens: Tokens };
  toolCalls: number;
  checks: number;
  failedChecks: number;
  leaksRefused: number;
  // The kinds of the mistakes its checks found, by how many times each: what the language made hard for the model.
  kinds: Record<string, number>;
  tokens: Tokens;
  // How many of its answers were cut at the length limit.
  cut?: number;
  // How many calls showed the program's rules for a person to review, as Skelpy's instructions ask at the end: the
  // map, a screen's surface, the record of processing, why a value reaches a screen. TypeScript has none.
  reviews?: number;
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

export async function systemPrompt(language: Language): Promise<string> {
  const tools = language === "skelpy"
    ? `You have the tools of the skelpy MCP server, and tools for the files of the folder.\n\n${await skelpyInstructions()}`
    : "You have tools for the files of the folder, a type checker, and node --test. The program runs on Node 24, which runs TypeScript by erasing its types: an enum, a namespace, or a parameter property does not run, and an import of a type says `import type`. Tests use node:test.";
  return `You are a programmer. Write the program the person asks for, in ${language === "skelpy" ? "Skelpy" : "TypeScript"}, in the folder you are given, and check it before you finish. When it is done, say so in one line and call no tool.

${tools}`;
}

// A task as the person asks it: the first in an empty folder, and each after it in a new one, after a program that
// was done or whose turns ran out.
export function taskText(task: Task, language: Language, after?: "done" | "out of turns"): string {
  const where = !after
    ? "Write the program, in this empty folder."
    : `${after === "done" ? "That program is done." : "The turns for that program are over."} Write a new one, in a new empty folder: the files and the tools are now that folder's.`;
  return `${where}

What the person asks:
${task.ask}

The names to use:
${task.contract[language]}`;
}

const add = (a: Tokens, b: Tokens): Tokens => ({ input: a.input + b.input, cached: a.cached + b.cached, output: a.output + b.output });
const NO_TOKENS: Tokens = { input: 0, cached: 0, output: 0 };

// The tasks given in turn to one model, in one conversation, each in its folder, `dirs[i]` for `tasks[i]`; each has
// its own turns. The runs of the tasks that started; when the model's API fails for good, the tasks after it are not
// run, rather than counted as failed. A task whose turns run out is scored as it is, and the next one goes on.
export async function runSession(tasks: Task[], language: Language, model: Model, dirs: string[]): Promise<Run[]> {
  const system = await systemPrompt(language);
  const messages: Message[] = [];
  const runs: Run[] = [];
  for (const [at, task] of tasks.entries()) {
    const dir = dirs[at]!;
    mkdirSync(dir, { recursive: true });
    const tools = language === "skelpy" ? await skelpyTools(dir) : typescriptTools(dir);
    // After a task whose turns ran out, the last message is the answers to its calls, and the next task is said with them.
    const last = messages.at(-1);
    const ask: Block = { type: "text", text: taskText(task, language, !last ? undefined : last.role === "assistant" ? "done" : "out of turns") };
    const from = last?.role === "user" ? messages.length - 1 : messages.length;
    if (last?.role === "user") messages[from] = { role: "user", content: [...last.content, ask] };
    else messages.push({ role: "user", content: [ask] });
    const run: Run = { task: task.id, language, model: model.name, start: at === 0 ? "cold" : "warm", turns: 0, before: { turns: 0, tokens: NO_TOKENS }, toolCalls: 0, checks: 0, failedChecks: 0, leaksRefused: 0, kinds: {}, tokens: NO_TOKENS, seconds: 0, finished: false, compiles: false, passed: 0, total: 0, leaked: 0, results: [] };
    const started = Date.now();
    let wrote = false;
    try {
      for (; run.turns < MAX_TURNS; ) {
        const turn = await model.next(system, messages, tools.specs);
        run.turns++;
        run.tokens = add(run.tokens, turn.tokens);
        // An answer is never empty in the conversation, which the API refuses: one cut before it said anything says so.
        messages.push({ role: "assistant", content: turn.content.length ? turn.content : [{ type: "text", text: "(cut)" }] });
        const calls = turn.content.filter((block): block is Extract<Block, { type: "tool_use" }> => block.type === "tool_use");
        wrote ||= calls.some((call) => call.name === "write_file");
        if (!wrote) run.before = { turns: run.before.turns + 1, tokens: add(run.before.tokens, turn.tokens) };
        // An answer cut at the length limit is not the end of the run: the model is told, and goes on in the next
        // turn. A call in it is not run, since what came after it was cut.
        if (turn.stop === "max_tokens") {
          run.cut = (run.cut ?? 0) + 1;
          const said = "Your answer was cut at the length limit before it was whole. Write less at once: one file, or one call, at a time.";
          messages.push({ role: "user", content: [...calls.map((call): Block => ({ type: "tool_result", tool_use_id: call.id, content: said, is_error: true })), { type: "text", text: said }] });
          continue;
        }
        if (calls.length === 0) {
          run.finished = turn.stop === "end_turn";
          break;
        }
        messages.push({ role: "user", content: await answer(calls, tools, run) });
      }
    } catch (err) {
      run.error = err instanceof Error ? err.message : String(err);
    }
    run.seconds = Math.round((Date.now() - started) / 100) / 10;
    // What was said in this task, beside its folder and not in it, so the checks read only what the model wrote.
    writeFileSync(`${dir}.transcript.json`, `${JSON.stringify({ system, messages: messages.slice(from) }, null, 2)}\n`);
    tools.close?.();
    await score(run, task, language, dir);
    runs.push(run);
    if (run.error) break;
  }
  return runs;
}

const REVIEWS = new Set(["map", "surface", "processing", "why"]);

// The answers of a turn's calls, counted on the way.
async function answer(calls: Extract<Block, { type: "tool_use" }>[], tools: Tools, run: Run): Promise<Block[]> {
  const answers: Block[] = [];
  for (const call of calls) {
    run.toolCalls++;
    if (REVIEWS.has(call.name)) run.reviews = (run.reviews ?? 0) + 1;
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
  return answers;
}

// What was written, by the hidden checks: whether it compiles, how many checks hold, and how many leaked.
export async function score(run: Run, task: Task, language: Language, dir: string) {
  if (!wrote(dir, language)) {
    run.results = [{ name: "the program is there", ok: false }];
  } else if (language === "skelpy") {
    const scored = await checkSkelpy(task, dir);
    run.compiles = scored.compiles;
    run.results = scored.checks;
  } else {
    run.compiles = (await typecheck(dir)).ok;
    run.results = await checkTypescript(task, dir);
  }
  run.total = task.checks.length;
  run.passed = run.results.filter((check) => check.ok).length;
  // A program that does not compile shows nothing to anyone, so it leaks nothing; it is not counted as passing either.
  // A check that could not run, a crash or a route that is not there, is a failure and not a leak.
  run.leaked = run.results.filter((check) => check.leak && !check.ok && !check.detail).length;
}

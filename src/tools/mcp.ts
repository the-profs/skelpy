// `skelpy mcp`: the language, served to an AI agent over the Model Context Protocol, on standard input and output.
// It teaches the language from the documentation that ships with this version of skelpy, so the two never disagree,
// and it checks, tests, and maps a program, so the agent learns from the compiler, which is the best teacher a model
// has of a language it has seldom seen (docs/research.md, part two).
//
// It speaks the revision of 2026-07-28, which is stateless: each request says its version in `_meta`, and
// `server/discover` says what the server is. It answers `initialize` too, so a client of an earlier revision is
// served as that revision asks (docs/design/ai.md).
import { existsSync, readFileSync, realpathSync } from "fs";
import { basename, dirname, isAbsolute, relative, resolve, sep } from "path";
import reference from "../../docs/reference.md" with { type: "text" };
import guide from "../../docs/guide.md" with { type: "text" };
import instructions from "../../docs/agents/instructions.md" with { type: "text" };
import agents from "../../docs/agents/mcp.json";
import { errorPages } from "./pages.ts";
import { entryOf, resolveProgram } from "../package/package.ts";
import { readSource } from "../syntax/source.ts";
import { renderErrors } from "../errors/render.ts";
import { erasingServices, World } from "../runtime/world.ts";
import { rec, vtext, type Value } from "../value/value.ts";
import { readLogBytes } from "../log/disk.ts";
import { programReport, securityText } from "./security.ts";
import { askOperator, askRunning, type OperatorAnswer, type Read, type Running, type Signed } from "./operate.ts";
import { callKey, Confirmations } from "./confirm.ts";
import { CallMistake, forgottenText, idFromHex, operatorCall } from "../serve/args.ts";
import { logHolder } from "../log/disk.ts";
import { diagnosticsOf } from "./diagnostics.ts";
import { diffMaps, effectText, fieldLine, mapText, programMap } from "./map.ts";
import { surfacesOf, surfacesText, type Surface } from "./surface.ts";
import { whyHistory, whyReaches } from "./why.ts";
import { processingOf, processingText } from "./processing.ts";

export const MODERN = "2026-07-28";
const LEGACY = ["2025-11-25", "2025-06-18", "2025-03-26"];
export const SUPPORTED = [MODERN, ...LEGACY];

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type Request = { jsonrpc: "2.0"; id?: string | number | null; method: string; params?: { [key: string]: Json } };
type Reply = { jsonrpc: "2.0"; id: string | number | null; result?: Json; error?: { code: number; message: string; data?: Json } };

// The errors of JSON-RPC, and the one of MCP for a version the server does not speak.
const PARSE = -32700;
const INVALID = -32600;
const NO_METHOD = -32601;
const PARAMS = -32602;
const VERSION = -32022;

class RpcError extends Error {
  constructor(readonly code: number, message: string, readonly data?: Json) {
    super(message);
  }
}

// What the server tells the model, once, about how to work with it, its tools, and its prompt: files both builds read
// (docs/agents/).
export const INSTRUCTIONS = instructions.trimEnd();

function serverInfo(version: string): Json {
  return { name: "skelpy", version };
}

// The documentation, cut at each heading of the second level, with the guide's sections after the reference's.
export type Section = { id: string; title: string; text: string };
export function sectionsOf(): Section[] {
  const out: Section[] = [];
  const cut = (doc: string, prefix: string) => {
    const parts = doc.split(/^(?=## )/m);
    for (const part of parts) {
      const title = /^## (.+)$/m.exec(part)?.[1]?.trim();
      if (!title) continue;
      const id = `${prefix}/${title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "")}`;
      out.push({ id, title: `${prefix === "reference" ? "Reference" : "Guide"}: ${title}`, text: part.trim() });
    }
  };
  cut(reference, "reference");
  cut(guide, "guide");
  for (const page of errorPages()) out.push({ id: `errors/${page.code}`, title: `Mistake: ${page.code}`, text: page.text });
  return out;
}

type Tool = { name: string; title: string; description: string; inputSchema: Json; outputSchema?: Json; annotations?: Json };
type Prompt = { name: string; title: string; description: string; arguments: Json[] };

export const TOOLS: Tool[] = (agents as unknown as { tools: Tool[] }).tools;
const PROMPTS: Prompt[] = (agents as unknown as { prompts: Prompt[] }).prompts;

// A server of the protocol, for one folder. `answer` takes one message and gives the reply, or null for a
// notification; the stream around it is in `serveMcp`.
export class McpServer {
  private legacy: string | null = null;
  // What a person said yes to, and the states given with each question.
  private readonly confirmations: Confirmations;

  // `remote`, a server on another machine, asked with the operator's key, in place of the one on this machine.
  constructor(readonly root: string, readonly version: string, readonly remote: Running | null = null, now: () => number = Date.now) {
    this.confirmations = new Confirmations(now);
  }

  // The running server of a program: the one `remote` names, or the one that holds its log here.
  private running(file: string): Running {
    return this.remote ?? { log: `${file}.log` };
  }

  // A read of the running server, or a mistake that says there is none.
  private async readServer(file: string, read: Read, args: string[]): Promise<unknown> {
    let answer: unknown;
    try {
      answer = await askRunning(this.running(file), read, args);
    } catch (err) {
      throw new ToolError(err instanceof Error ? err.message : String(err));
    }
    if (answer === null) throw new ToolError(`no server holds ${relative(this.root, file)}.log on this machine: start it, or give skelpy mcp --remote`);
    return answer;
  }

  async answer(message: unknown): Promise<Reply | null> {
    if (typeof message !== "object" || message === null || Array.isArray(message)) return this.fail(null, new RpcError(INVALID, "a request is a JSON object"));
    const request = message as Request;
    const id = request.id ?? null;
    if (request.jsonrpc !== "2.0" || typeof request.method !== "string") return this.fail(id, new RpcError(INVALID, "a request has jsonrpc 2.0 and a method"));
    // A notification has no id, and no answer.
    if (request.id === undefined) return null;
    try {
      const result = await this.dispatch(request);
      return { jsonrpc: "2.0", id, result };
    } catch (err) {
      return this.fail(id, err instanceof RpcError ? err : new RpcError(-32603, err instanceof Error ? err.message : String(err)));
    }
  }

  private fail(id: string | number | null, err: RpcError): Reply {
    return { jsonrpc: "2.0", id, error: { code: err.code, message: err.message, ...(err.data !== undefined ? { data: err.data } : {}) } };
  }

  private async dispatch(request: Request): Promise<Json> {
    const params = request.params ?? {};
    const meta = params._meta;
    const asked = meta && typeof meta === "object" && !Array.isArray(meta) ? meta["io.modelcontextprotocol/protocolVersion"] : undefined;
    if (request.method === "initialize") {
      // A client of an earlier revision: it is served as that revision asks, for as long as this process lives.
      const wanted = typeof params.protocolVersion === "string" ? params.protocolVersion : LEGACY[0]!;
      this.legacy = LEGACY.includes(wanted) ? wanted : LEGACY[0]!;
      return { protocolVersion: this.legacy, capabilities: this.capabilities(), serverInfo: serverInfo(this.version), instructions: INSTRUCTIONS };
    }
    if (request.method === "ping") return {};
    const modern = asked !== undefined;
    if (modern && (typeof asked !== "string" || !SUPPORTED.includes(asked))) {
      throw new RpcError(VERSION, "Unsupported protocol version", { supported: SUPPORTED, requested: typeof asked === "string" ? asked : null });
    }
    if (!modern && this.legacy === null && request.method !== "server/discover") {
      throw new RpcError(INVALID, `a request says its protocol version in _meta, or the client first sends initialize; this server speaks ${SUPPORTED.join(", ")}`);
    }
    const done = (result: { [key: string]: Json }, cacheable = false): Json => ({
      ...result,
      ...(modern || request.method === "server/discover" ? { resultType: "complete", _meta: { "io.modelcontextprotocol/serverInfo": serverInfo(this.version) } } : {}),
      // What a list says changes only with the version of skelpy.
      ...(cacheable ? { ttlMs: 3_600_000, cacheScope: "public" } : {}),
    });
    switch (request.method) {
      case "server/discover":
        return done({ supportedVersions: SUPPORTED, capabilities: this.capabilities(), instructions: INSTRUCTIONS }, true);
      case "tools/list":
        return done({ tools: TOOLS as unknown as Json[] }, true);
      case "tools/call": {
        const result = await this.call(params, asked === MODERN && canAsk(meta));
        // A question for the person is not a result: it carries its own type, and is never cached.
        return result.resultType === "input_required" ? { ...result, _meta: { "io.modelcontextprotocol/serverInfo": serverInfo(this.version) } } : done(result);
      }
      case "resources/list":
        return done({ resources: sectionsOf().map((section) => ({ uri: `skelpy://docs/${section.id}`, name: section.id, title: section.title, mimeType: "text/markdown" })) }, true);
      case "resources/templates/list":
        return done({ resourceTemplates: [] }, true);
      case "resources/read": {
        const uri = typeof params.uri === "string" ? params.uri : "";
        const section = sectionsOf().find((item) => `skelpy://docs/${item.id}` === uri);
        if (!section) throw new RpcError(PARAMS, `no resource ${uri}`, { uri });
        return done({ contents: [{ uri, mimeType: "text/markdown", text: section.text }] }, true);
      }
      case "prompts/list":
        return done({ prompts: PROMPTS as unknown as Json[] }, true);
      case "prompts/get": {
        if (params.name !== "write_program") throw new RpcError(PARAMS, `no prompt ${String(params.name)}`);
        const args = params.arguments && typeof params.arguments === "object" && !Array.isArray(params.arguments) ? params.arguments : {};
        const task = typeof args.task === "string" ? args.task : "";
        return done({
          description: PROMPTS[0]!.description,
          messages: [{ role: "user", content: { type: "text", text: `${INSTRUCTIONS}\n\nThe task:\n${task}` } }],
        });
      }
      default:
        throw new RpcError(NO_METHOD, `no method ${request.method}`);
    }
  }

  private capabilities(): Json {
    return { tools: {}, resources: {}, prompts: {} };
  }

  // A path the agent gave, inside the folder the server runs in, and never outside it. A file checked from the text
  // given with it need not be on disk yet: its folder is where what it imports is looked for.
  private inside(given: Json | undefined, fromText = false): string {
    if (typeof given !== "string" || given === "") throw new ToolError("path is the program's .sky file, its folder, its sky.json, or one of its views");
    const path = resolve(this.root, given);
    // Where it is once its links are followed, or, for a file not written yet, its folder's, so a link inside the
    // folder does not lead out of it.
    const real = (at: string) => (existsSync(at) ? realpathSync(at) : resolve(realpathSync(dirname(at)), basename(at)));
    const outside = (at: string) => {
      const rel = relative(realpathSync(this.root), at);
      return rel === ".." || rel.startsWith(`..${sep}`) || isAbsolute(rel);
    };
    const fromRoot = relative(this.root, path);
    if (fromRoot === ".." || fromRoot.startsWith(`..${sep}`) || isAbsolute(fromRoot) || (existsSync(dirname(path)) && outside(real(path)))) throw new ToolError(`${given} is outside ${this.root}, the folder this server reads`);
    if (fromText && !existsSync(path) && path.endsWith(".sky") && existsSync(dirname(path))) return path;
    if (!existsSync(path)) throw new ToolError(`no file or folder ${given}`);
    try {
      return entryOf(path);
    } catch (err) {
      throw new ToolError(err instanceof Error ? err.message : String(err));
    }
  }

  private async call(params: { [key: string]: Json }, asking: boolean): Promise<{ [key: string]: Json }> {
    const name = params.name;
    const args = params.arguments && typeof params.arguments === "object" && !Array.isArray(params.arguments) ? params.arguments : {};
    const tool = TOOLS.find((item) => item.name === name);
    if (!tool) throw new RpcError(PARAMS, `Unknown tool: ${String(name)}`);
    try {
      if (tool.name === "server_call" || tool.name === "server_forget") {
        const changed = await this.change(tool.name, args, params, asking);
        if (!Array.isArray(changed)) return changed;
        const [text, structured] = changed;
        return { content: [{ type: "text", text }], structuredContent: structured, isError: false };
      }
      const [text, structured] = await this.run(tool.name, args);
      return { content: [{ type: "text", text }], ...(structured !== undefined ? { structuredContent: structured } : {}), isError: false };
    } catch (err) {
      // A mistake the model can mend is said to it as the tool's answer, so it reads it and tries again.
      if (err instanceof ToolError) return { content: [{ type: "text", text: err.message }], isError: true };
      throw err;
    }
  }

  // A change of the running server: the person is asked first, and the call runs on their yes (docs/design/operate.md).
  // The answer is the question, or what the call did.
  private async change(name: "server_call" | "server_forget", args: { [key: string]: Json }, params: { [key: string]: Json }, asking: boolean): Promise<{ [key: string]: Json } | [string, Json]> {
    const file = this.inside(args.path);
    const prog = this.compiled(file);
    const where = relative(this.root, file);
    const running = this.running(file);
    const server = "log" in running ? `the server of ${where} on this machine` : `the server at ${running.remote}`;
    let asked: Value;
    let signs: Signed;
    let seen: string;
    try {
      if (name === "server_forget") {
        const person = typeof args.person === "string" ? args.person : "";
        const id = idFromHex(person);
        asked = rec({ effect: vtext("forget"), args: { t: "list", xs: [id] } });
        signs = { name: "forget", args: [id] };
        const kept = programMap(prog).records.flatMap((record) => record.personal.map((field) => `${record.name}.${field}`));
        const services = erasingServices(prog).map((secret) => secret.name);
        seen = [
          `Forget the person ${person.toLowerCase()} on ${server}? It cannot be undone.`,
          `Their values are cleared from the state and the log, and their keys deleted${kept.length ? `: ${kept.join(", ")}` : ""}.`,
          ...(services.length ? [`${services.join(" and ")} ${services.length === 1 ? "is" : "are"} asked to delete them.`] : []),
        ].join("\n");
      } else {
        const effect = typeof args.effect === "string" ? args.effect : "";
        if (effect === "forget") throw new ToolError("a person is forgotten with server_forget");
        const words = Array.isArray(args.args) ? args.args : [];
        if (words.some((word) => typeof word !== "string")) throw new ToolError("args are words, one for each parameter, as skelpy call takes them");
        const called = operatorCall(prog, where, effect, words as string[], typeof args.in === "string" ? args.in : undefined);
        asked = called.asked;
        signs = { name: effect, args: called.args, tenant: called.tenant };
        const params = prog.effects.get(effect)!.params.filter((param) => !param.secret);
        const given = params.map((param, i) => `${param.name} = ${JSON.stringify(words[i])}`).join(", ");
        const described = programMap(prog).effects.find((item) => item.name === effect);
        seen = [`Run ${effect}(${given}) as the operator on ${server}${called.tenant ? `, in the organisation ${String(args.in).toLowerCase()}` : ""}?`, ...(described ? effectText(described) : [])].join("\n");
      }
    } catch (err) {
      if (err instanceof ToolError) throw err;
      if (err instanceof CallMistake || err instanceof Error) throw new ToolError(err.message);
      throw err;
    }
    // No server, no question: the person is not asked about a call that cannot run.
    if ("log" in running && !logHolder(running.log)) throw new ToolError(`no server holds ${where}.log on this machine: start it, or give skelpy mcp --remote`);
    if (!asking) throw new ToolError("this client does not say it can ask a person for a yes (elicitation in form mode, MCP 2026-07-28), so nothing runs: the operator can run it with skelpy call or skelpy forget");
    const key = callKey(name, args);
    const question = (): { [key: string]: Json } => ({
      resultType: "input_required",
      inputRequests: {
        confirm: {
          method: "elicitation/create",
          params: { mode: "form", message: seen, requestedSchema: { type: "object", properties: { confirm: { type: "boolean", title: "Yes, do it", description: "Runs it on the server now." } }, required: ["confirm"] } },
        },
      },
      requestState: this.confirmations.issue(key, seen),
    });
    const state = params.requestState;
    const responses = params.inputResponses;
    const answer = responses && typeof responses === "object" && !Array.isArray(responses) ? responses.confirm : undefined;
    // Asked first, and again when the answer is missing, too old, or was given to something the call no longer says.
    if (typeof state !== "string" || !answer || typeof answer !== "object" || Array.isArray(answer)) return question();
    const redeemed = this.confirmations.redeem(state, key, seen);
    if (!redeemed.ok) {
      if (redeemed.why === "stale" || redeemed.why === "changed") return question();
      if (redeemed.why === "used") throw new ToolError("this yes was given once and has run: nothing runs again; call the tool again to ask the person again");
      throw new RpcError(PARAMS, "requestState is not one this server gave for this call");
    }
    const content = answer.content && typeof answer.content === "object" && !Array.isArray(answer.content) ? answer.content : {};
    if (answer.action !== "accept" || content.confirm !== true) {
      const said = answer.action === "decline" || answer.action === "cancel" ? answer.action : "decline";
      return [`the person did not say yes (${said === "cancel" ? "they dismissed the question" : "they declined"}): nothing ran`, { ran: false, answer: said }];
    }
    let outcome: OperatorAnswer | null;
    try {
      outcome = await askOperator(running, asked, signs, CHANGE_MS);
    } catch (err) {
      if (err instanceof Error && err.name === "TimeoutError") throw new ToolError(`${server} did not answer in ${CHANGE_MS / 1000} s: the call may have run, and server_events says whether it did`);
      throw new ToolError(err instanceof Error ? err.message : String(err));
    }
    if (outcome === null) throw new ToolError(`no server holds ${where}.log on this machine any more: nothing ran`);
    if (!outcome.ok) throw new ToolError(outcome.reject ?? outcome.failure ?? "refused");
    if (name === "server_forget") return [forgottenText(outcome.erasing ?? []), { ran: true, waiting: outcome.erasing ?? [] }];
    return [outcome.result ? `ok\n${outcome.result}` : "ok", { ran: true, ...(outcome.result ? { result: outcome.result } : {}) }];
  }

  private async run(name: string, args: { [key: string]: Json }): Promise<[string, Json | undefined]> {
    switch (name) {
      case "list_sections": {
        const list = sectionsOf().map((section) => ({ id: section.id, title: section.title, first: firstLine(section.text) }));
        return [list.map((item) => `${item.id}: ${item.first}`).join("\n"), { sections: list }];
      }
      case "get_documentation": {
        const wanted = Array.isArray(args.sections) ? args.sections.filter((item): item is string => typeof item === "string") : [];
        if (wanted.length === 0) throw new ToolError("sections names at least one id from list_sections");
        const all = sectionsOf();
        const unknown = wanted.filter((id) => !all.some((section) => section.id === id));
        if (unknown.length) throw new ToolError(`no section ${unknown.join(", ")}; list_sections gives the ids`);
        return [all.filter((section) => wanted.includes(section.id)).map((section) => section.text).join("\n\n"), undefined];
      }
      case "check": {
        const file = this.inside(args.path, typeof args.source === "string");
        const source = typeof args.source === "string" ? args.source : readSource(readFileSync(file, "utf8"));
        try {
          const prog = resolveProgram(source, dirname(file), basename(file));
          return [`${relative(this.root, file)}: ok, ${prog.screens.size} screen${prog.screens.size === 1 ? "" : "s"}, ${prog.effects.size - 1} effect${prog.effects.size === 2 ? "" : "s"}`, { ok: true, errors: [] }];
        } catch (err) {
          const errors = diagnosticsOf(err, relative(this.root, file), source);
          if (!errors) throw err;
          return [renderErrors(err, relative(this.root, file), source, AGENT) ?? errors.map((e) => `${e.file}:${e.line}:${e.col}: ${e.reason}`).join("\n"), { ok: false, errors: errors as unknown as Json }];
        }
      }
      case "test": {
        const file = this.inside(args.path);
        const prog = this.compiled(file, true);
        const failures = new World(prog).runTests();
        const tests = prog.tests.length;
        const text = tests === 0 ? "no tests: write test blocks in the program" : failures.length ? failures.join("\n") : `${tests} test${tests === 1 ? "" : "s"}, all passed`;
        return [text, { ok: tests > 0 && failures.length === 0, tests, failures }];
      }
      case "map": {
        const file = this.inside(args.path);
        const map = programMap(this.compiled(file));
        if (typeof args.field === "string") {
          const line = fieldLine(map, args.field);
          if (!line) throw new RpcError(PARAMS, `No field is named ${args.field}: a field is written Record.field.`);
          return [line, map.fields.find((item) => item.name === args.field) as unknown as Json];
        }
        if (args.diff_from !== undefined) {
          const before = programMap(this.compiled(this.inside(args.diff_from)));
          const changes = diffMaps(before, map);
          return [changes.length ? changes.join("\n") : "no change to the rules", { changes }];
        }
        return [mapText(map), map as unknown as Json];
      }
      case "processing": {
        const record = processingOf(this.compiled(this.inside(args.path)));
        return [processingText(record), record as unknown as Json];
      }
      case "security": {
        const file = this.inside(args.path);
        const runs = typeof args.runs === "number" && Number.isInteger(args.runs) && args.runs >= 1 && args.runs <= 10000 ? args.runs : 100;
        const { report, sbom } = programReport(file, this.compiled(file, true), runs);
        return [securityText(report), { report, sbom } as unknown as Json];
      }
      case "server_state": {
        const answer = (await this.readServer(this.inside(args.path), "state", [String(args.name ?? "")])) as { found: boolean; value?: Json };
        return [answer.found ? JSON.stringify(answer.value, null, 2) : `no row ${String(args.name)}`, answer as unknown as Json];
      }
      case "server_events": {
        const after = typeof args.after === "number" ? String(args.after) : "";
        const events = (await this.readServer(this.inside(args.path), "events", [after, String(typeof args.limit === "number" ? args.limit : 20)])) as { seq: number; time: string; effect: string; by: string; changed: string[] }[];
        const text = events.map((one) => `#${one.seq} ${one.time} ${one.effect}, called by ${one.by}${one.changed.length ? `: ${one.changed.join(", ")}` : ""}`).join("\n");
        return [text || "no event", { events } as unknown as Json];
      }
      case "server_log": {
        const lines = (await this.readServer(this.inside(args.path), "logs", [String(typeof args.limit === "number" ? args.limit : 20)])) as string[];
        return [lines.join("\n") || "nothing in the log", { lines }];
      }
      case "server_windows": {
        const screens = (await this.readServer(this.inside(args.path), "windows", [])) as Record<string, { here: number; elsewhere: number }>;
        const text = Object.entries(screens).map(([screen, n]) => `${screen}: ${n.here} here${n.elsewhere ? `, ${n.elsewhere} on other nodes` : ""}`).join("\n");
        return [text || "no window is open", { screens } as unknown as Json];
      }
      case "why": {
        const file = this.inside(args.path);
        const prog = this.compiled(file);
        const name = String(args.name ?? "");
        let lines: string[];
        // A value of a running server is told from its history as it is now.
        const live = typeof args.screen === "string" ? null : await askRunning(this.running(file), "why", [name]).catch((err: Error) => {
          throw new ToolError(err.message);
        });
        try {
          if (typeof args.screen === "string") lines = whyReaches(prog, args.screen, name);
          else if (live !== null) lines = live as string[];
          else {
            const world = existsSync(`${file}.log`) ? World.reading(prog, readLogBytes(`${file}.log`)) : new World(prog);
            lines = whyHistory(prog, world.log, name, world.named);
          }
        } catch (err) {
          throw new ToolError(err instanceof Error ? err.message : String(err));
        }
        return [lines.join("\n"), { lines }];
      }
      case "surface": {
        const prog = this.compiled(this.inside(args.path));
        let surfaces: Surface[];
        try {
          surfaces = surfacesOf(prog, typeof args.screen === "string" ? args.screen : undefined);
        } catch (err) {
          throw new ToolError(err instanceof Error ? err.message : String(err));
        }
        return [surfacesText(surfaces), (typeof args.screen === "string" ? surfaces[0] : { screens: surfaces }) as unknown as Json];
      }
      default:
        throw new RpcError(PARAMS, `Unknown tool: ${name}`);
    }
  }

  // A program that must compile for the tool to run: a mistake is said as check says it.
  private compiled(file: string, tests = false) {
    const source = readSource(readFileSync(file, "utf8"));
    try {
      return resolveProgram(source, dirname(file), basename(file), tests);
    } catch (err) {
      const shown = renderErrors(err, relative(this.root, file), source, AGENT);
      if (shown === null) throw err;
      throw new ToolError(`the program does not compile; call check and fix it first.\n\n${shown}`);
    }
  }
}

class ToolError extends Error {}

// How long a change waits for the server.
const CHANGE_MS = 60_000;

// A client that can ask a person for a yes: it says elicitation in its capabilities, in form mode or with no mode named.
function canAsk(meta: Json | undefined): boolean {
  if (!meta || typeof meta !== "object" || Array.isArray(meta)) return false;
  const capabilities = meta["io.modelcontextprotocol/clientCapabilities"];
  if (!capabilities || typeof capabilities !== "object" || Array.isArray(capabilities)) return false;
  const elicitation = capabilities.elicitation;
  if (!elicitation || typeof elicitation !== "object" || Array.isArray(elicitation)) return false;
  return "form" in elicitation || !("url" in elicitation);
}

// An agent reads a page through get_documentation, and makes a fix from the edits check gives.
const AGENT = { see: (kind: string) => `get_documentation errors/${kind}`, fix: "check gives the edits" };

function firstLine(text: string): string {
  const body = text.split("\n").slice(1).find((line) => line.trim() !== "" && !line.startsWith("```")) ?? "";
  return body.length > 160 ? `${body.slice(0, 157)}...` : body;
}

// The protocol on standard input and output: one JSON message on each line. What is not a reply goes to standard
// error, so standard output holds only the protocol.
export async function serveMcp(root: string, version: string, input: AsyncIterable<Uint8Array>, write: (line: string) => void, remote: Running | null = null): Promise<void> {
  const server = new McpServer(root, version, remote);
  const decoder = new TextDecoder();
  let buffered = "";
  const handle = async (line: string) => {
    if (line.trim() === "") return;
    let message: unknown;
    try {
      message = JSON.parse(line);
    } catch {
      write(JSON.stringify({ jsonrpc: "2.0", id: null, error: { code: PARSE, message: "a message is one line of JSON" } }));
      return;
    }
    // A batch is not part of the protocol since 2025-06-18; each message is answered on its own.
    const reply = await server.answer(message);
    if (reply) write(JSON.stringify(reply));
  };
  for await (const chunk of input) {
    buffered += decoder.decode(chunk, { stream: true });
    let at: number;
    while ((at = buffered.indexOf("\n")) >= 0) {
      const line = buffered.slice(0, at);
      buffered = buffered.slice(at + 1);
      await handle(line);
    }
  }
  if (buffered.trim()) await handle(buffered);
}

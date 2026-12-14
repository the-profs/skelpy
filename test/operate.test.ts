// An agent on a running server (roadmap 6.3, docs/design/operate.md): `skelpy mcp` reads what the server holds now,
// on this machine with the token of its log's lock and from another signed with an operator's key, and never a
// person's value in clear; and it changes the state only once a person has said yes.
import { describe, expect, test } from "bun:test";
import { createHmac } from "crypto";
import { join } from "path";
import { operatorText } from "../src/runtime/call/admit.ts";
import { Confirmations } from "../src/tools/confirm.ts";
import { McpServer } from "../src/tools/mcp.ts";
import { readName } from "../src/tools/operate.ts";
import { serveProgram } from "../src/serve/http.ts";
import { logHolder } from "../src/log/disk.ts";
import { encode } from "../src/value/codec.ts";
import { rec, vint, vtext } from "../src/value/value.ts";
import { folders } from "./helpers.ts";

const folder = folders("operate");

const program = `record Note {
  id: Id
  author: Id
  personal text of author: Text
  stars: Int
}
shared notes: List[Note] = []
shared kept = 0
effect write(personal text of caller: Text) -> Id {
  allow anyone
  let id = Id.new()
  notes[id] <- Note { id: id, author: caller, text: text, stars: 0 }
  kept <- kept + 1
  id
}
effect star(id: Id) {
  allow caller == operator
  if notes[id] is some(note) {
    notes[id].stars <- note.stars + 1
  }
}
`;

async function call(server: McpServer, name: string, args: Record<string, unknown>) {
  const reply = await server.answer({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args, _meta: { "io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": { name: "test", version: "1" }, "io.modelcontextprotocol/clientCapabilities": {} } } });
  return (reply as unknown as { result: { content: { text: string }[]; structuredContent?: Record<string, unknown>; isError: boolean } }).result;
}

describe("an agent reads a running server", () => {
  test("on this machine, with the token of the log's lock, and from another with the operator's key", async () => {
    const dir = folder({ "app.sky": program, "sky.operator.json": JSON.stringify({ keys: [{ id: "agent", secret: "agent-secret", active: true }] }) });
    const file = join(dir, "app.sky");
    const local = new McpServer(dir, "0.5.0");
    // No server: the reads say so, and why reads the log on disk.
    expect((await call(local, "server_state", { path: "app.sky", name: "kept" })).content[0]!.text).toContain("no server holds app.sky.log");
    const server = serveProgram(program, { file, port: 0, hostname: "127.0.0.1" });
    try {
      const holder = logHolder(`${file}.log`)!;
      const operator = (effect: string, args: unknown[]) =>
        fetch(`http://127.0.0.1:${holder.port}/operator`, { method: "POST", headers: { "x-skelpy-operator": holder.token! }, body: encode(rec({ effect: vtext(effect), args: { t: "list", xs: args as never[] } })) }).then((res) => res.json() as Promise<{ ok: boolean; result?: string }>);
      // The operator writes the note, so it is the operator's, and stars it.
      const made = await operator("write", [vtext("a secret plan")]);
      expect(made.ok).toBe(true);
      expect((await operator("star", [{ t: "id", b: Uint8Array.from(Buffer.from(made.result!, "hex")) }])).ok).toBe(true);
      const kept = await call(local, "server_state", { path: "app.sky", name: "kept" });
      expect(kept.structuredContent).toEqual({ path: "kept", found: true, value: 1 });
      // A row as it is now, its person's value never in clear.
      const row = await call(local, "server_state", { path: "app.sky", name: `notes[${made.result}]` });
      expect(row.structuredContent!.value).toMatchObject({ stars: 1, text: "a person's value" });
      expect(row.content[0]!.text).not.toContain("a secret plan");
      const events = await call(local, "server_events", { path: "app.sky" });
      expect(events.content[0]!.text).toMatch(/^#1 \S+ write, called by the operator: kept, notes\n#2 \S+ star, called by the operator: notes$/);
      expect((await call(local, "server_events", { path: "app.sky", after: 1 })).content[0]!.text).toMatch(/^#2 /);
      expect((await call(local, "why", { path: "app.sky", name: "kept" })).content[0]!.text).toMatch(/^#1 \S+ write, called by the operator: 0 -> 1$/);
      expect((await call(local, "server_windows", { path: "app.sky" })).content[0]!.text).toBe("no window is open");
      // A remote agent signs each read with the operator's key; another key, or none, is refused.
      const remote = new McpServer(dir, "0.5.0", { remote: `http://127.0.0.1:${server.port}`, key: "agent-secret", keyId: "agent" });
      expect((await call(remote, "server_state", { path: "app.sky", name: "kept" })).structuredContent).toEqual({ path: "kept", found: true, value: 1 });
      const wrong = new McpServer(dir, "0.5.0", { remote: `http://127.0.0.1:${server.port}`, key: "not-it", keyId: "agent" });
      const refused = await call(wrong, "server_state", { path: "app.sky", name: "kept" });
      expect(refused.isError).toBe(true);
      // A stamp is used once, and signs one read with its arguments: sent again, or for another read, it is refused.
      const time = BigInt(Date.now());
      const nonce = crypto.randomUUID();
      const xs = [vtext("kept")];
      const signature = createHmac("sha256", "agent-secret").update(operatorText(readName("state"), xs, time, nonce)).digest("hex");
      const stamp = rec({ key: vtext("agent"), nonce: vtext(nonce), time: vint(time), signature: vtext(signature) });
      const signed = (read: string) => fetch(`http://127.0.0.1:${server.port}/operator`, { method: "POST", body: encode(rec({ read: vtext(read), args: { t: "list", xs }, stamp })) });
      expect((await signed("events")).status).toBe(403);
      expect((await signed("state")).status).toBe(200);
      expect((await signed("state")).status).toBe(403);
      // A read the server does not know is refused with what it knows.
      expect((await fetch(`http://127.0.0.1:${holder.port}/operator`, { method: "POST", headers: { "x-skelpy-operator": holder.token! }, body: encode(rec({ read: vtext("secrets"), args: { t: "list", xs: [] } })) })).status).toBe(400);
    } finally {
      server.stop(true);
    }
  });
});

type Result = { resultType?: string; content: { text: string }[]; structuredContent?: Record<string, unknown>; isError: boolean; inputRequests?: { confirm: { method: string; params: { mode: string; message: string; requestedSchema: unknown } } }; requestState?: string };

// A client of 2026-07-28 that can ask a person, or not, and sends a tool's call again with the person's answer.
async function change(server: McpServer, name: string, args: Record<string, unknown>, again?: { state: string; answer: unknown }, asking = true) {
  const capabilities = asking ? { elicitation: { form: {} } } : {};
  const reply = (await server.answer({
    jsonrpc: "2.0",
    id: 2,
    method: "tools/call",
    params: {
      name,
      arguments: args,
      ...(again ? { requestState: again.state, inputResponses: { confirm: again.answer } } : {}),
      _meta: { "io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": { name: "test", version: "1" }, "io.modelcontextprotocol/clientCapabilities": capabilities },
    },
  })) as unknown as { result?: Result; error?: { code: number; message: string } };
  return reply;
}

const YES = { action: "accept", content: { confirm: true } };

describe("an agent changes a running server only once a person says yes", () => {
  test("a call and a forget are asked first, run on a yes, and never on a no or twice", async () => {
    const dir = folder({ "app.sky": program, "sky.operator.json": JSON.stringify({ keys: [{ id: "agent", secret: "agent-secret", active: true }] }) });
    const file = join(dir, "app.sky");
    const local = new McpServer(dir, "0.5.0");
    // No server: nobody is asked about a call that cannot run.
    expect((await change(local, "server_call", { path: "app.sky", effect: "write", args: ["hello"] })).result!.content[0]!.text).toContain("no server holds app.sky.log");
    const server = serveProgram(program, { file, port: 0, hostname: "127.0.0.1" });
    try {
      const events = async () => ((await call(local, "server_events", { path: "app.sky" })).structuredContent!.events as unknown[]).length;
      // A client that cannot ask a person is told so, and nothing runs.
      const unasked = (await change(local, "server_call", { path: "app.sky", effect: "write", args: ["hello"] }, undefined, false)).result!;
      expect(unasked.isError).toBe(true);
      expect(unasked.content[0]!.text).toContain("does not say it can ask a person");
      // A mistake in the call is said before anyone is asked.
      expect((await change(local, "server_call", { path: "app.sky", effect: "wirte", args: [] })).result!.content[0]!.text).toContain("did you mean write?");
      expect((await change(local, "server_call", { path: "app.sky", effect: "forget", args: [] })).result!.content[0]!.text).toContain("server_forget");
      // The question: what the call does, in the words of map, and one yes; nothing has run.
      const args = { path: "app.sky", effect: "write", args: ["hello"] };
      const asked = (await change(local, "server_call", args)).result!;
      expect(asked.resultType).toBe("input_required");
      expect(asked.inputRequests!.confirm.method).toBe("elicitation/create");
      expect(asked.inputRequests!.confirm.params.mode).toBe("form");
      expect(asked.inputRequests!.confirm.params.message).toBe(`Run write(text = "hello") as the operator on the server of app.sky on this machine?\n- write(personal text of caller: Text) -> Id\n  allowed when: anyone\n  run by: a window or skelpy call\n  changes: kept; notes (a row)`);
      expect(await events()).toBe(0);
      // A no runs nothing, and a dismissed question neither.
      const no = (await change(local, "server_call", args, { state: asked.requestState!, answer: { action: "decline" } })).result!;
      expect(no.content[0]!.text).toBe("the person did not say yes (they declined): nothing ran");
      expect(no.structuredContent).toEqual({ ran: false, answer: "decline" });
      const unchecked = (await change(local, "server_call", args)).result!;
      expect((await change(local, "server_call", args, { state: unchecked.requestState!, answer: { action: "accept", content: { confirm: false } } })).result!.structuredContent).toEqual({ ran: false, answer: "decline" });
      expect(await events()).toBe(0);
      // A yes runs it once.
      const again = (await change(local, "server_call", args)).result!;
      const yes = (await change(local, "server_call", args, { state: again.requestState!, answer: YES })).result!;
      expect(yes.isError).toBe(false);
      expect(yes.content[0]!.text).toMatch(/^ok\n[0-9a-f]{32}$/);
      expect(await events()).toBe(1);
      expect((await change(local, "server_call", args, { state: again.requestState!, answer: YES })).result!.content[0]!.text).toContain("given once");
      expect(await events()).toBe(1);
      // A state the server did not give, or gave for another call, is refused; one with no answer is asked again.
      const other = (await change(local, "server_call", { ...args, args: ["other"] })).result!;
      expect((await change(local, "server_call", args, { state: other.requestState!, answer: YES })).error!.code).toBe(-32602);
      expect((await change(local, "server_call", args, { state: `${other.requestState!.split(".")[0]}.forged`, answer: YES })).error!.code).toBe(-32602);
      expect((await change(local, "server_call", args, { state: other.requestState!, answer: undefined })).result!.resultType).toBe("input_required");
      expect(await events()).toBe(1);
      // The operator may call an effect only the operator may; its own allow still decides.
      const id = yes.content[0]!.text.split("\n")[1]!;
      const star = { path: "app.sky", effect: "star", args: [id] };
      const starred = (await change(local, "server_call", star, { state: (await change(local, "server_call", star)).result!.requestState!, answer: YES })).result!;
      expect(starred.content[0]!.text).toBe("ok");
      expect((await call(local, "server_state", { path: "app.sky", name: `notes[${id}].stars` })).structuredContent!.value).toBe(1);
      // A forget says what it clears and that it cannot be undone.
      const person = "ab".repeat(16);
      const forget = { path: "app.sky", person };
      const question = (await change(local, "server_forget", forget)).result!;
      expect(question.inputRequests!.confirm.params.message).toBe(`Forget the person ${person} on the server of app.sky on this machine? It cannot be undone.\nTheir values are cleared from the state and the log, and their keys deleted: Note.text of author.`);
      expect((await change(local, "server_forget", forget, { state: question.requestState!, answer: YES })).result!.content[0]!.text).toBe("forgotten");
      expect((await call(local, "server_events", { path: "app.sky" })).content[0]!.text).toMatch(/forget, called by the operator$/m);
      // From another machine, the call is signed with the operator's key once the person said yes.
      const remote = new McpServer(dir, "0.5.0", { remote: `http://127.0.0.1:${server.port}`, key: "agent-secret", keyId: "agent" });
      const far = (await change(remote, "server_call", args)).result!;
      expect(far.inputRequests!.confirm.params.message).toStartWith(`Run write(text = "hello") as the operator on the server at http://127.0.0.1:${server.port}?`);
      expect((await change(remote, "server_call", args, { state: far.requestState!, answer: YES })).result!.content[0]!.text).toMatch(/^ok\n/);
      // A state of one process is not taken by another.
      expect((await change(local, "server_call", args, { state: far.requestState!, answer: YES })).error!.code).toBe(-32602);
    } finally {
      server.stop(true);
    }
  });

  test("a yes is taken once, for the call it was given for, within five minutes, and for what the person was shown", () => {
    let now = 1_000_000;
    const states = new Confirmations(() => now);
    const state = states.issue("call", "shown");
    expect(states.redeem(state, "another call", "shown")).toEqual({ ok: false, why: "other" });
    expect(states.redeem(state, "call", "shown differently")).toEqual({ ok: false, why: "changed" });
    expect(states.redeem(state.replace(/.$/, (c) => (c === "A" ? "B" : "A")), "call", "shown")).toEqual({ ok: false, why: "forged" });
    expect(states.redeem("nothing", "call", "shown")).toEqual({ ok: false, why: "forged" });
    expect(new Confirmations(() => now).redeem(state, "call", "shown")).toEqual({ ok: false, why: "forged" });
    expect(states.redeem(state, "call", "shown")).toEqual({ ok: true });
    expect(states.redeem(state, "call", "shown")).toEqual({ ok: false, why: "used" });
    const late = states.issue("call", "shown");
    now += 5 * 60_000 + 1;
    expect(states.redeem(late, "call", "shown")).toEqual({ ok: false, why: "stale" });
  });
});

describe("skelpy mcp, a process, on a running server", () => {
  test("a client asks the person, and the call runs on their yes", async () => {
    const dir = folder({ "app.sky": program });
    const file = join(dir, "app.sky");
    const server = serveProgram(program, { file, port: 0, hostname: "127.0.0.1" });
    const mcp = Bun.spawn(["bun", join(import.meta.dir, "../src/serve/cli.ts"), "mcp", dir], { stdin: "pipe", stdout: "pipe", stderr: "pipe" });
    try {
      const lines = mcp.stdout.pipeThrough(new TextDecoderStream()).getReader();
      let buffered = "";
      const next = async (): Promise<{ id: number; result?: Result; error?: unknown }> => {
        while (!buffered.includes("\n")) {
          const { value, done } = await lines.read();
          if (done) throw new Error("skelpy mcp ended");
          buffered += value;
        }
        const at = buffered.indexOf("\n");
        const line = buffered.slice(0, at);
        buffered = buffered.slice(at + 1);
        return JSON.parse(line);
      };
      const meta = { "io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": { name: "test", version: "1" }, "io.modelcontextprotocol/clientCapabilities": { elicitation: {} } };
      const send = (id: number, params: Record<string, unknown>) => {
        mcp.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method: "tools/call", params: { ...params, _meta: meta } })}\n`);
        mcp.stdin.flush();
      };
      const args = { path: "app.sky", effect: "write", args: ["from a process"] };
      // The client is the person's: it shows the question, and here the person says no, then yes.
      send(1, { name: "server_call", arguments: args });
      const first = (await next()).result!;
      expect(first.resultType).toBe("input_required");
      send(2, { name: "server_call", arguments: args, requestState: first.requestState, inputResponses: { confirm: { action: "cancel" } } });
      expect((await next()).result!.structuredContent).toEqual({ ran: false, answer: "cancel" });
      send(3, { name: "server_call", arguments: args });
      const second = (await next()).result!;
      send(4, { name: "server_call", arguments: args, requestState: second.requestState, inputResponses: { confirm: YES } });
      const ran = await next();
      expect(ran.id).toBe(4);
      expect(ran.result!.content[0]!.text).toMatch(/^ok\n[0-9a-f]{32}$/);
      send(5, { name: "server_state", arguments: { path: "app.sky", name: "kept" } });
      expect((await next()).result!.structuredContent).toEqual({ path: "kept", found: true, value: 1 });
    } finally {
      mcp.kill();
      await mcp.exited;
      server.stop(true);
    }
  });
});

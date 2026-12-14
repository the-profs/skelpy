// An agent on a running server (roadmap 6.3, docs/design/operate.md): `skelpy mcp` reads what the server holds now,
// on this machine with the token of its log's lock and from another signed with an operator's key, and never a
// person's value in clear.
import { describe, expect, test } from "bun:test";
import { createHmac } from "crypto";
import { join } from "path";
import { operatorText } from "../src/runtime/call/admit.ts";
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

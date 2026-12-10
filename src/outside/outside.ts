// Another system a program sends to (docs/design/outside.md): a model, asked through the Messages API, which
// Anthropic and DeepSeek speak, or a service over HTTP. Each answers a text. The address is the program's, the key
// the environment's; what is sent goes to that address only, and nothing of what comes back is run.

// A call to another system: a model asked a prompt, or a path of a service read or sent a value as JSON.
export type Asked = { method: "ask"; prompt: string } | { method: "get"; path: string } | { method: "post"; path: string; body: unknown };

// A client answers at once, as the stand-in of tests does, or later.
export type Client = (asked: Asked) => string | Promise<string>;

// The most an answer holds, in bytes: an answer that is longer fails the call, so a service cannot fill the server.
export const ANSWER_BYTES = 64 * 1024;
// How long a model is waited for, and a service.
export const MODEL_MS = 60_000;
export const SERVICE_MS = 10_000;
// The most a model writes in one answer.
export const MODEL_TOKENS = 2048;

export type OutsideSecret = { name: string; source: "model" | "http"; address: string; model?: string; env: string };

// The client of a secret, with its key. `memory://` is the stand-in of tests: a model answers the prompt it was
// asked, and a service the request it was sent, so a test reads what went out.
export function clientOf(secret: OutsideSecret, key: string): Client {
  if (secret.address.startsWith("memory://")) {
    return (asked) => (asked.method === "ask" ? asked.prompt : asked.method === "get" ? `GET ${asked.path}` : `POST ${asked.path} ${JSON.stringify(asked.body)}`);
  }
  if (!key) throw new Error(`${secret.env} is not set, so ${secret.address} is not asked`);
  return secret.source === "model" ? modelClient(secret.address, secret.model!, key) : serviceClient(secret.address, key);
}

function modelClient(address: string, model: string, key: string): Client {
  return async (asked) => {
    if (asked.method !== "ask") throw new Error("a model is asked");
    const res = await fetch(address, {
      method: "POST",
      headers: { "x-api-key": key, "anthropic-version": "2023-06-01", "content-type": "application/json" },
      body: JSON.stringify({ model, max_tokens: MODEL_TOKENS, messages: [{ role: "user", content: asked.prompt }] }),
      signal: AbortSignal.timeout(MODEL_MS),
      redirect: "error",
    });
    // What a model said of a request it refused may hold what it was sent, so only its status is said.
    if (!res.ok) throw new Error(`the model answered ${res.status}`);
    const data = (await bounded(res)) as { content?: { type: string; text?: string }[] };
    const text = (data.content ?? []).filter((block) => block.type === "text").map((block) => block.text ?? "").join("");
    return text;
  };
}

function serviceClient(address: string, key: string): Client {
  return async (asked) => {
    if (asked.method === "ask") throw new Error("a service is asked by get or post");
    const res = await fetch(pathOf(address, asked.path), {
      method: asked.method === "get" ? "GET" : "POST",
      headers: { authorization: `Bearer ${key}`, ...(asked.method === "post" ? { "content-type": "application/json" } : {}) },
      ...(asked.method === "post" ? { body: JSON.stringify(asked.body) } : {}),
      signal: AbortSignal.timeout(SERVICE_MS),
      // A redirect could take the request, and its key, to another address.
      redirect: "error",
    });
    if (!res.ok) throw new Error(`the service answered ${res.status}`);
    return (await bounded(res, false)) as string;
  };
}

// The address of a path of a service: under the service's address, and never another host or a path above it.
export function pathOf(address: string, path: string): string {
  if (!path.startsWith("/")) throw new Error(`a path starts with /, and ${JSON.stringify(path)} does not`);
  const base = new URL(address);
  const url = new URL(address.replace(/\/+$/, "") + path);
  const root = base.pathname.replace(/\/+$/, "");
  if (url.origin !== base.origin || (root && url.pathname !== root && !url.pathname.startsWith(`${root}/`)) || url.hash) {
    throw new Error(`${JSON.stringify(path)} leaves ${address}`);
  }
  return url.href;
}

// The body of an answer, read up to the limit: as JSON for a model, as text for a service.
async function bounded(res: Response, asJson = true): Promise<unknown> {
  const reader = res.body?.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const next = await reader?.read();
    if (!next || next.done) break;
    size += next.value.length;
    if (size > ANSWER_BYTES) {
      await reader!.cancel();
      throw new Error(`the answer is over ${ANSWER_BYTES} bytes`);
    }
    chunks.push(next.value);
  }
  const text = Buffer.concat(chunks).toString("utf8");
  return asJson ? JSON.parse(text) : text;
}

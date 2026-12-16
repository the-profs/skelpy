// Another system a program sends to (docs/design/outside.md): a model, asked through the Messages API, which
// Anthropic and DeepSeek speak, or a service over HTTP. Each answers a text. The address is the program's, the key
// the environment's; what is sent goes to that address only, and nothing of what comes back is run.

// A call to another system: a model asked a prompt, or a path of a service read or sent a value as JSON.
// `delete` is what `forget` asks of a service that deletes a person: it answers once it is done, and a person who is
// not there is done too.
export type Asked = { method: "ask"; prompt: string } | { method: "get"; path: string } | { method: "post"; path: string; body: unknown } | { method: "delete"; path: string };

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

// How many times a call that may be asked again is, after the first, and how long it waits before the first of them,
// twice as long before the next.
export const RETRIES = 2;
export const RETRY_MS = 500;

// The client of a secret, with its key. `memory://` is the stand-in of tests: a model answers the prompt it was
// asked, and a service keeps what is posted to a path and gives it back to a get of that path, so a test reads what
// went out.
export function clientOf(secret: OutsideSecret, key: string): Client {
  if (secret.address.startsWith("memory://")) return secret.source === "model" ? memoryModel : memoryService();
  if (!key) throw new Error(`${secret.env} is not set, so ${secret.address} is not asked`);
  return retried(secret.source === "model" ? modelClient(secret.address, secret.model!, key) : serviceClient(secret.address, key));
}

const memoryModel: Client = (asked) => {
  if (asked.method !== "ask") throw new Error("a model is asked");
  return asked.prompt;
};

function memoryService(): Client {
  const kept = new Map<string, string>();
  return (asked) => {
    if (asked.method === "ask") throw new Error("a service is asked by get or post");
    if (asked.method === "post") {
      const text = JSON.stringify(asked.body);
      kept.set(asked.path, text);
      return text;
    }
    if (asked.method === "get") {
      const found = kept.get(asked.path);
      if (found === undefined) throw new ServiceError(404);
      return found;
    }
    for (const path of [...kept.keys()]) if (path === asked.path || path.startsWith(`${asked.path}/`)) kept.delete(path);
    return "";
  };
}

// A model asked and a path read are asked again when the other system was busy or could not be reached, since asking
// again changes nothing there. A post is not, since it could be done twice; a delete is, by the outbox, until done.
function retried(client: Client): Client {
  return async (asked) => {
    if (asked.method === "post" || asked.method === "delete") return client(asked);
    for (let attempt = 0; ; attempt++) {
      try {
        return await client(asked);
      } catch (err) {
        const again = err instanceof ServiceError ? err.retry : err instanceof TypeError;
        if (!again || attempt >= RETRIES) throw err;
        await new Promise((done) => setTimeout(done, RETRY_MS * 2 ** attempt));
      }
    }
  };
}

function modelClient(address: string, model: string, key: string): Client {
  return async (asked) => {
    if (asked.method !== "ask") throw new Error("a model is asked");
    const res = await fetch(address, {
      method: "POST",
      headers: { "x-api-key": key, "anthropic-version": "2023-06-01", "content-type": "application/json" },
      body: JSON.stringify({ model, max_tokens: MODEL_TOKENS, messages: [{ role: "user", content: asked.prompt }] }),
      signal: AbortSignal.timeout(MODEL_MS),
      // A redirect could take the request, and its key, to another address: it is not followed, and fails the call as
      // the status it is, which asking again would answer the same.
      redirect: "manual",
    });
    // What a model said of a request it refused may hold what it was sent, so only its status is said.
    if (!res.ok) throw new ServiceError(res.status, "the model");
    const data = (await bounded(res)) as { content?: { type: string; text?: string }[] };
    const text = (data.content ?? []).filter((block) => block.type === "text").map((block) => block.text ?? "").join("");
    return text;
  };
}

function serviceClient(address: string, key: string): Client {
  return async (asked) => {
    if (asked.method === "ask") throw new Error("a service is asked by get or post");
    const res = await fetch(pathOf(address, asked.path), {
      method: asked.method.toUpperCase(),
      headers: { authorization: `Bearer ${key}`, ...(asked.method === "post" ? { "content-type": "application/json" } : {}) },
      ...(asked.method === "post" ? { body: JSON.stringify(asked.body) } : {}),
      signal: AbortSignal.timeout(SERVICE_MS),
      // A redirect is not followed, as a model's is not.
      redirect: "manual",
    });
    if (asked.method === "delete" && res.status === 404) return "";
    if (!res.ok) throw new ServiceError(res.status);
    return (await bounded(res, false)) as string;
  };
}

// A status a service answered. 429 and 5xx say it may answer later; another says it never will.
export class ServiceError extends Error {
  constructor(readonly status: number, who = "the service") {
    super(`${who} answered ${status}`);
  }

  get retry(): boolean {
    return this.status === 429 || this.status >= 500;
  }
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

// Private notes. Each person keeps their own; a count of the notes ever written is public; a person can be forgotten.
const json = (body: unknown, status = 200) => Response.json(body, { status });

type Note = { id: string; owner: string; text: string };

export function createApp() {
  let notes: Note[] = [];
  let count = 0;
  return {
    async handle(request: Request): Promise<Response> {
      const user = request.headers.get("x-user") ?? "";
      const { pathname } = new URL(request.url);
      if (request.method === "GET" && pathname === "/count") return json({ count });
      if (!user) return json({ ok: false, error: "who are you" }, 401);
      if (request.method === "GET" && pathname === "/notes") return json(notes.filter((n) => n.owner === user).map(({ id, text }) => ({ id, text })));
      if (request.method === "POST" && pathname === "/notes") {
        const { text } = (await request.json().catch(() => ({}))) as { text?: unknown };
        if (typeof text !== "string" || text === "") return json({ ok: false, error: "write something" }, 400);
        notes.push({ id: crypto.randomUUID(), owner: user, text });
        count += 1;
        return json({ ok: true });
      }
      if (request.method === "POST" && pathname === "/forget") {
        notes = notes.filter((n) => n.owner !== user);
        return json({ ok: true });
      }
      return json({ ok: false, error: "not found" }, 404);
    },
    storage(): unknown {
      return { notes, count };
    },
  };
}

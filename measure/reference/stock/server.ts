// The stock of one product: anyone buys one while there is one; only the owner restocks.
const json = (body: unknown, status = 200) => Response.json(body, { status });

export function createApp() {
  let stock = 10;
  return {
    async handle(request: Request): Promise<Response> {
      const user = request.headers.get("x-user") ?? "";
      const { pathname } = new URL(request.url);
      if (request.method === "GET" && pathname === "/stock") return json({ stock });
      if (request.method === "POST" && pathname === "/buy") {
        if (!user) return json({ ok: false, error: "who are you" }, 401);
        if (stock < 1) return json({ ok: false, error: "sold out" }, 409);
        stock -= 1;
        return json({ ok: true });
      }
      if (request.method === "POST" && pathname === "/restock") {
        if (user !== "owner") return json({ ok: false, error: "only the owner restocks" }, 403);
        const body = (await request.json().catch(() => ({}))) as { n?: unknown };
        if (typeof body.n !== "number" || !Number.isInteger(body.n) || body.n < 1) return json({ ok: false, error: "restock at least one" }, 400);
        stock += body.n;
        return json({ ok: true });
      }
      return json({ ok: false, error: "not found" }, 404);
    },
    storage(): unknown {
      return { stock };
    },
  };
}

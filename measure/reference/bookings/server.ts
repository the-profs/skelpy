// Bookings of a small restaurant. The owner opens slots; a guest books, sees only their own bookings.
const json = (body: unknown, status = 200) => Response.json(body, { status });

type Slot = { id: string; label: string; seats_left: number };
type Booking = { id: string; guest: string; slot: string; party: number; name: string; phone: string };

export function createApp() {
  const slots = new Map<string, Slot>();
  const bookings: Booking[] = [];
  return {
    async handle(request: Request): Promise<Response> {
      const user = request.headers.get("x-user") ?? "";
      const { pathname } = new URL(request.url);
      const body = request.method === "POST" ? ((await request.json().catch(() => ({}))) as Record<string, unknown>) : {};
      if (request.method === "GET" && pathname === "/slots") return json([...slots.values()]);
      if (request.method === "GET" && pathname === "/mine") {
        return json(bookings.filter((b) => b.guest === user).map(({ slot, party, name, phone }) => ({ slot, party, name, phone })));
      }
      if (request.method === "POST" && pathname === "/open_slot") {
        if (user !== "owner") return json({ ok: false, error: "only the owner opens slots" }, 403);
        const { label, seats } = body;
        if (typeof label !== "string" || typeof seats !== "number" || !Number.isInteger(seats) || seats < 1) return json({ ok: false, error: "a slot needs a label and seats" }, 400);
        const id = crypto.randomUUID();
        slots.set(id, { id, label, seats_left: seats });
        return json({ ok: true, id });
      }
      if (request.method === "POST" && pathname === "/book") {
        if (!user) return json({ ok: false, error: "who are you" }, 401);
        const { slot, party, name, phone } = body;
        if (typeof slot !== "string" || typeof name !== "string" || typeof phone !== "string" || typeof party !== "number" || !Number.isInteger(party)) return json({ ok: false, error: "bad booking" }, 400);
        if (party < 1 || party > 8) return json({ ok: false, error: "a table seats one to eight" }, 400);
        const found = slots.get(slot);
        if (!found) return json({ ok: false, error: "no such slot" }, 404);
        if (found.seats_left < party) return json({ ok: false, error: "not enough seats" }, 409);
        found.seats_left -= party;
        bookings.push({ id: crypto.randomUUID(), guest: user, slot, party, name, phone });
        return json({ ok: true });
      }
      return json({ ok: false, error: "not found" }, 404);
    },
    storage(): unknown {
      return { slots: [...slots.values()], bookings };
    },
  };
}

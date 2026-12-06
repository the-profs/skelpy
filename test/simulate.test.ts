// Invariants and `skelpy test --simulate` (roadmap 2.4): the rules of the state, checked after each line of a test,
// and each test run again with what a server meets between its lines, by seed.
import { describe, expect, test } from "bun:test";
import { load, World } from "../src/runtime/world.ts";
import { simulate, simulateTest } from "../src/runtime/simulate.ts";
import { diffMaps, mapText, programMap } from "../src/tools/map.ts";

// A booking that takes the seats of a slot by a message, and a cancel that gives them back. The cancel of the
// planted version also cancels a booking whose seats have not been taken yet, and so gives back seats it never took:
// a test that runs one line after another, with each message delivered at once, does not see it.
const booking = (cancelWhen: string) => `
enum State { Pending Confirmed Declined Cancelled }

record Slot {
  id: Id
  seats: Int
  left: Int
}

record Booking {
  id: Id
  slot: Id
  party: Int
  state: State
}

shared slots: List[Slot] = []
shared bookings: List[Booking] = []

invariant count(slots) { s in s.left < 0 or s.left > s.seats } == 0

effect open(seats: Int) -> Id {
  allow caller == operator
  let id = Id.new()
  slots[id] <- Slot { id: id, seats: seats, left: seats }
  id
}

effect request(slot: Id, party: Int) {
  allow anyone
  bookings[caller] <- Booking { id: caller, slot: slot, party: party, state: Pending }
  let attempt = Id.new()
  after 0.ms take(slot, party, caller) key attempt else decline(caller)
}

effect take(slot: Id, party: Int, who: Id) {
  allow caller == clock
  if slots[slot] is some(found) {
    if found.left < party {
      reject "not enough seats"
    }
    slots[slot].left <- found.left - party
    let ticket = Id.new()
    after 0.ms confirm(who) key ticket else give_back(slot, party)
  } else {
    reject "no such slot"
  }
}

effect confirm(who: Id) {
  allow caller == clock
  if bookings[who] is some(held) {
    if held.state != Pending {
      reject "the booking is gone"
    }
    bookings[who].state <- Confirmed
  } else {
    reject "the booking is gone"
  }
}

effect decline(who: Id) {
  allow caller == clock
  if bookings[who] is some(held) {
    bookings[who].state <- Declined
  }
}

effect give_back(slot: Id, party: Int) {
  allow caller == clock
  if slots[slot] is some(found) {
    slots[slot].left <- found.left + party
  }
}

effect cancel() {
  allow anyone
  if bookings[caller] is some(held) {
    if ${cancelWhen} {
      reject "nothing to cancel"
    }
    bookings[caller].state <- Cancelled
    let refund = Id.new()
    after 0.ms give_back(held.slot, held.party) key refund else give_back(held.slot, 0)
  }
}

screen Page {
  text "x"
}

test "a guest books and cancels" {
  session anna
  let slot = open(4) as operator
  request(slot, 2) as anna
  expect bookings[anna].state is Confirmed
  cancel() as anna
  expect slots[slot].left == 4
}
`;
// The planted version, and its test as one would write it: book, then cancel, and the seats are back.
const planted = booking("held.state == Cancelled or held.state == Declined").replace("  expect bookings[anna].state is Confirmed\n", "");
// The mended version cancels only what is confirmed, and its test says that it waits for the confirmation.
const mended = booking("held.state != Confirmed");

describe("invariants", () => {
  test("hold after each line of a test, and a line that breaks one fails the test", () => {
    const failures = new World(load(`shared stock = 1\ninvariant stock >= 0\neffect buy() {\n  allow anyone\n  stock <- stock - 1\n}\nscreen Page {\n  text "{stock}"\n}\ntest "two" {\n  session anna\n  buy() as anna\n  buy() as anna\n}\n`)).runTests();
    expect(failures).toEqual(["two: invariant stock >= 0 does not hold, after line 13"]);
  });

  test("are in the map, and a change to them is in its diff", () => {
    const map = programMap(load(mended));
    expect(mapText(map)).toContain("Invariants\n- count(slots) { s in s.left < 0 or s.left > s.seats } == 0");
    const loose = programMap(load(mended.replace(" or s.left > s.seats", "")));
    expect(diffMaps(map, loose)).toEqual(["+ invariant count(slots) { s in s.left < 0 } == 0", "- invariant count(slots) { s in s.left < 0 or s.left > s.seats } == 0"]);
  });

  test("read the state only, and are a Bool", () => {
    const base = (rule: string) => `shared stock = 1\n${rule}\neffect buy() {\n  allow anyone\n  stock <- stock - 1\n}\nscreen Page {\n  text "{stock}"\n}\n`;
    expect(() => load(base("invariant stock"))).toThrow(/an invariant is a Bool, found Int/);
    expect(() => load(base("invariant caller == operator"))).toThrow(/unknown name caller/);
    expect(() => load(base("invariant buy() == buy()"))).toThrow(/buy is an effect, and an invariant reads the state and does not change it/);
    // `invariant` is a word only where an item starts.
    expect(() => load(`shared invariant = 1\nscreen Page {\n  text "{invariant}"\n}\n`)).not.toThrow();
  });
});

describe("skelpy test --simulate", () => {
  test("a planted mistake that the tests pass is found by a seed, and the seed replays it", () => {
    const prog = load(planted);
    expect(new World(prog).runTests()).toEqual([]);
    const [result] = simulate(prog, 1000);
    expect(result!.broken).not.toBeNull();
    const broken = result!.broken!;
    expect(broken.reason).toContain("invariant count(slots) { s in s.left < 0 or s.left > s.seats } == 0 does not hold");
    // The same seed takes the same steps to the same place.
    expect(simulateTest(prog, prog.tests[0]!, broken.seed)).toEqual(broken);
  });

  test("the program mended holds in every run", () => {
    const prog = load(mended);
    expect(simulate(prog, 1000)).toEqual([{ test: "a guest books and cancels", runs: 1000, broken: null }]);
  });

  test("a check of an order that the server does not promise is found", () => {
    // Two people who ask at once have no order between them; this test says Anna comes first without waiting for it.
    const racing = mended.replace(`  request(slot, 2) as anna
  expect bookings[anna].state is Confirmed
  cancel() as anna
  expect slots[slot].left == 4`, `  session bruno
  request(slot, 3) as anna
  request(slot, 3) as bruno
  expect bookings[anna].state is Confirmed`);
    expect(new World(load(racing)).runTests()).toEqual([]);
    const [result] = simulate(load(racing), 1000);
    expect(result!.broken?.reason).toContain("expected bookings[anna].state is Confirmed");
  });

  test("a stop of the server between two commits keeps what the log holds, and the people of the test", () => {
    const prog = load(mended);
    let world = new World(prog);
    world.autoDeliver = false;
    world.session("anna");
    const slot = world.call("open", "operator", [{ t: "int", n: 4n }], world.operatorId).result!;
    world.call("request", "anna", [slot, { t: "int", n: 2n }]);
    expect(world.outbox.map((job) => job.name)).toEqual(["take"]);
    world = world.restarted();
    // The message waits in the outbox read back from the log, and no identity is handed out twice.
    expect(world.outbox.map((job) => job.name)).toEqual(["take"]);
    expect(world.sessions.get("anna")!.id).not.toEqual(slot);
    world.deliverCrossings();
    world.deliverCrossings();
    expect(world.brokenInvariant()).toBeNull();
  });
});

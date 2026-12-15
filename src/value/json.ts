// A value as JSON, as `skelpy person` exports it and a call sends it to a service over HTTP. A whole number that
// JavaScript cannot hold exactly is its digits, an amount its amount and its currency, an Id its 32 hex digits, a
// tag its name, and a value that may be missing null when it is. What a person's value becomes is the caller's to
// say: `personal` is given each one, sealed or not.
import { idKey, type Value } from "./value.ts";

export type PersonalValue = Value & { t: "personal" | "locked" | "sealed" };

export function jsonOf(value: Value, personal: (value: PersonalValue) => unknown): unknown {
  const inner = (v: Value) => jsonOf(v, personal);
  switch (value.t) {
    case "int":
      return Number.isSafeInteger(Number(value.n)) ? Number(value.n) : String(value.n);
    case "text":
      return value.s;
    case "bool":
      return value.v;
    case "money": {
      // The amount with its sign, `-12.50`, and the currency alone, as a service reads them back.
      const abs = value.cents < 0n ? -value.cents : value.cents;
      return { amount: `${value.cents < 0n ? "-" : ""}${abs / 100n}.${(abs % 100n).toString().padStart(2, "0")}`, currency: value.cur };
    }
    case "id":
      return idKey(value);
    case "list":
      return value.xs.map(inner);
    case "rec":
      return Object.fromEntries(value.f.map(([key, v]) => [key, inner(v)]));
    case "none":
      return null;
    case "some":
      return inner(value.v);
    case "personal":
    case "locked":
    case "sealed":
      return personal(value);
    case "forgotten":
      return "forgotten";
    case "tag":
      return value.name;
  }
}

// The values of Skelpy as a compiled screen holds them (docs/spec/values.md). What JavaScript has a value of its own
// for is held as that: a text as a string, true and false, none as null, a list as an array, and an Int as a number
// while it is one JavaScript holds exactly, a BigInt past that, which compiled code never computes with. A record is
// an object with no prototype, so a field is never mistaken for what every object of JavaScript has, with the name
// and the version of its kind under TYPE when it has one. Every other kind is one of the classes here.

export const TYPE = Symbol('type')
export class Id {
  constructor(digits) {
    this.hex = digits
  }
}
export class Money {
  constructor(amount, currency) {
    this.amount = amount
    this.currency = currency
  }
}
export class Tag {
  constructor(name) {
    this.name = name
  }
}
// A tag with the values it holds.
export class Held {
  constructor(name, values) {
    this.name = name
    this.values = values
  }
}
export class Some {
  constructor(value) {
    this.value = value
  }
}
export class Ok {
  constructor(value) {
    this.value = value
  }
}
export class Err {
  constructor(value) {
    this.value = value
  }
}
// A person's value: whose it is, the value, and until when it is kept, when it says.
export class Personal {
  constructor(who, value, until) {
    this.who = who
    this.value = value
    this.until = until
  }
}
export class Tuple {
  constructor(values) {
    this.values = values
  }
}
// A map, each key with its value, or a set, each key alone, in the order of the keys, as they came.
export class Entries {
  constructor(kind, entries) {
    this.kind = kind
    this.entries = entries
  }
}
// A value of a kind compiled code does not read, a Decimal, a day, bytes: the byte of its kind and the bytes after
// it, carried as they came.
export class Raw {
  constructor(kind, bytes) {
    this.kind = kind
    this.bytes = bytes
  }
}
export const FORGOTTEN = Object.freeze({ forgotten: true })
export const SEALED = Object.freeze({ sealed: true })
// Whether a value is a record.
export const isRec = (v) => typeof v === 'object' && v !== null && Object.getPrototypeOf(v) === null

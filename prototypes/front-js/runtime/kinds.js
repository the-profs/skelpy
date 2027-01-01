// The kinds of value that JavaScript has no value of its own for (docs/spec/values.md), as a compiled screen holds
// them: what is the same thing in JavaScript is held as JavaScript holds it, a text as a string, a list as an array,
// a record as an object, none as null, and an Int as a number while it is a safe integer, a BigInt past that, which
// the compiled code never computes with.

export const TYPE = Symbol('type')
export class Id {
  constructor(hex) {
    this.hex = hex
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
// A map, a set: their entries in the order of their keys, as they came.
export class Entries {
  constructor(kind, entries) {
    this.kind = kind
    this.entries = entries
  }
}
export class Raw {
  constructor(kind, bytes) {
    this.kind = kind
    this.bytes = bytes
  }
}
export const FORGOTTEN = Object.freeze({ forgotten: true })
export const SEALED = Object.freeze({ sealed: true })

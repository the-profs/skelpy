# Design: a program in many files

Status: proposed. To be built first (see the [roadmap](../roadmap.md)).

## The problem

A program is one `.sky` file today. A package can have many files, but a package cannot hold state, a screen, a secret, a flow, a gate, or a schedule, so it cannot carry a part of an application. A real application has parts: orders, billing, accounts, an admin area. In one file they become one long list of declarations, read from top to bottom, where nothing says which part owns what. That is the first thing a team hits, and it decides whether Skelpy reads as a serious language.

## What a module is

A module is a `.sky` file of the program. The program is the file given to `skelpy dev`, `test`, `build`, or `check`, and every module it imports, directly or through others.

```sky
// app.sky
import orders
import admin.reports

screen Home {
  text "Skelpy shop"
}
```

```sky
// orders.sky
import accounts { Customer }

export record Order {
  id: Id
  customer: Id
  total: Money[eur]
}

export shared orders: List[Order] = []

export effect place(total: Money[eur]) {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, customer: caller, total: total }
}

pure taxed(o: Order) -> Money[eur] { o.total }   // not exported: only this file sees it
```

- `import orders` reads `orders.sky` beside the program's file. `import admin.reports` reads `admin/reports.sky`. A module's name is its path from the program's folder, with `.` for `/`, so the same module has one name everywhere.
- `import orders` makes the exported names reachable as `orders.place`, `orders.Order`. `import orders { Order, place }` brings those names in without the prefix, and `import orders { place as order }` renames one. A name brought in that clashes with another in the file does not compile.
- A declaration is private to its file unless it is written with `export`. Any kind can be exported: a record, an enum, a view, a message, a pure, an effect, a component, a screen, a flow, and a `shared`.

## Who may write what

A module owns the state it declares. An exported `shared` can be read by other modules, in a pure, a screen, a flow, or an effect that locks it, but only an effect of its own module writes it. Another module changes it by calling an exported effect.

*Why:* this is what makes the files a structure and not a way to split a long text. The rows of `orders` are written in `orders.sky` and nowhere else, so a reader looks in one place for every way they change, as with a table that one service owns. It also fits the one-row transaction: an effect of another module that wants to change an order calls `orders.place`, which is a call on the same row or a crossing, as today.

## What the log sees

Modules change where a name can be seen, not what it is. A `shared`, an effect, a record, an enum, a gate, and a screen keep one name in the whole program, without the module, and two modules that declare the same one do not compile. So:

- the log, the schema header, a migration, and a URL of a screen do not depend on how the code is split. Moving a declaration from one file to another changes no log, and needs no migration;
- `forget`, `skelpy copy`, `--at`, and every rule about the log stay as they are.

A pure, a component, a view, and a flow are not in the log, and two modules may each have a private one with the same name.

## Rules

- No cycles. `orders` imports `accounts`, and `accounts` cannot import `orders`, directly or through others. The error names the cycle. A cycle means that two files are one part; the fix is a third module that both import, or one file.
- A module is read once, however many files import it.
- A module has the same declarations as a program. `secret`, `gate`, `every`, and `test` may be in any module; a secret and a gate keep one name in the program, as state does.
- A mistake is reported in its own file, `orders.sky:12:3`, and every mistake of every file is reported together, as now.
- A package is still a package: `use shop` for code that was installed and checked by its hash, which holds no state. `import` is for files of this program. The two words keep that difference visible.
- `skelpy test` runs the tests of every module of the program. A module's tests see its private names.
- The client bundle is one program, as now. Nothing about the wire changes.

## What it does not do

- No import by URL or from outside the program's folder. That is what packages are for.
- No `export *`, and no re-export in the first version. A module says what it gives.
- No module that changes how another compiles. There are no macros.

## How it is built

1. The parser keeps the `import` items. The loader reads files from the program's folder and builds the graph, refuses cycles and paths that leave the folder, and keeps the file of each declaration, so every span has its file.
2. Names are resolved per module: its own, what it imports, and what is built in. The stored names (state, effects, records, enums, secrets, gates, screens) are checked for one owner in the whole program.
3. The checker passes run on the merged program, with one new pass: a write to a `shared` from an effect of another module does not compile.
4. Packages that `use` stay on their path. A package may later import its own files the same way (roadmap: "a package that uses another").
5. Tests: the rules above, each with a program that breaks it; an example program split into modules; the reference, the guide, and the editor's go-to-definition across files.

## Open questions

- Whether `import` of a folder reads an `index.sky` in it. Proposed: no, the module name says the file.
- Whether an exported `shared` can be exported read-only by default and writable never. Proposed: yes, as above; a module that wants another to write calls its effect.

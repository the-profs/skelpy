# Design: programs in many files, folders, and packages

Status: built, released in 0.4.0, as [roadmap](../roadmap.md) 1.1 and 1.2 say; decided on 2026-12-06, and the choices marked **Decision** were made with the maintainer.

Built so far: `import` in its three forms, `export` on every named declaration, `export import`, front files, `internal` folders, state written only by its module, no cycles, unused imports refused, stored names with their module, `was` on a shared, a record, an enum, and an effect, reloading, building, and `skelpy test` on a folder. Built too: the program's manifest says `main` and `skelpy`, test files, and `skelpy graph`. Packages are made of modules, and `use` has the forms of `import`. Packages can be required by their path, and list their own files as `internal`. Built too: `skelpy move`, and `was` on secrets, gates, and screens. An enum's tags are named by its module.

## Why

A program is one `.sky` file today. A package can have many files, but it cannot hold state, a screen, a secret, a flow, a gate, or a schedule, so it cannot hold a part of an application. A real application has parts: orders, billing, accounts, an admin area. A team needs to find each part in one place, change it without reading the others, hide what is internal, and share code between programs. That is the module system. It decides whether Skelpy reads as a serious language, and it is hard to change once programs depend on it, so it is designed whole here even where it is built in steps.

What it has to give:

1. Each part of a program in its own files and folders, with a clear owner.
2. Names that say where they come from, and no name that changes meaning because of another file.
3. A public face for each part, and internals that the rest cannot reach.
4. State owned by one part, so every way it changes is in one place.
5. A way to bring in code that says whether it is part of this program or a package installed into it.
6. Code moved between files without breaking a running log.
7. Nothing that runs when a file is imported.
8. Fast, exact errors that name the file, and tools that see the whole graph.

## The units

| Unit | What it is |
| --- | --- |
| **File** | A `.sky` file. It is a **module**: the unit of privacy and of import. |
| **Folder** | A namespace that groups modules. It has no code of its own. |
| **Program** | A folder with a `sky.json` that names its entry file. It is what `skelpy dev`, `test`, `check`, and `build` run. Everything it imports, directly or not, is part of it. |
| **Package** | A folder with a `sky.json` and a version, installed into a program and checked by its hash. It cannot hold state, screens, or schedules, as today. Its modules work as a program's do. |

A single `.sky` file with no `sky.json` beside it is still a program, as in 0.3.0. Nothing that runs today has to change.

## The program's manifest

```json
{
  "name": "shop",
  "version": "1.2.0",
  "main": "app.sky",
  "skelpy": ">=0.4.0",
  "require": { "money_format": "1.0.0", "common": { "path": "../common" } }
}
```

- `main` is the entry file. `skelpy dev` with no file, or with the folder, runs it.
- `skelpy` is the oldest version of Skelpy that runs the program. An older one stops and says so.
- `require` is what `skelpy add` writes today. A `path` entry is a package from a folder of the same repository, read in place and not copied, so two programs of one repository share code without publishing it.

## Module names and paths

```
shop/
  sky.json
  app.sky                 -> the entry
  orders.sky              -> module orders
  orders.test.sky         -> tests of orders
  billing/
    invoices.sky          -> module billing.invoices
    internal/
      tax.sky             -> module billing.internal.tax
  admin/
    reports.sky           -> module admin.reports
```

- A module's name is its path from the program's folder, with `.` for `/` and without `.sky`: `billing/invoices.sky` is `billing.invoices`. So a module has one name, wherever it is imported from.
- The segments are lower case, a letter then letters, digits, and `_`. Two files whose names differ only in case, and a name Windows keeps for a device (`con`, `nul`), are refused, as for packages.
- There are no relative imports (`../x`). A path from the root is the same in every file, and a file moved to another folder keeps meaning the same thing.

## Importing

**Decision: two words. `import` brings a module of this program, and `use` brings a package.** The difference is visible in every file: what is imported is code of the program, which the team changes and which may own state; what is used was installed, is checked by its hash, and holds no state. The two take the same forms.

```sky
import orders                          // orders.place(...), orders.Order
import orders as o                     // o.place(...)
import billing.invoices { Invoice, issue }       // Invoice, issue
import billing.invoices { issue as issue_invoice }
use money_format { euros }             // a package, by the name in sky.json, as today
use money_format.rounding              // a module of a package
use money_format as mf                 // mf.euros(...)
```

- `import m` gives a name, `m` (the last segment of the path), and the module's exports are reached through it: `orders.place(id)`, `orders.Order { ... }`, a type `orders.Order`, a screen `go orders.Detail(id)`.
- `import m as x` names it `x`. Two imports whose last segment is the same need `as`.
- `import m { a, b as c }` brings those names into the file. They are used without the prefix.
- There is no `import m { * }`. A file says what it takes, so a reader knows where every name comes from.
- A name from an import that is the same as a name of the file, or as a name brought in by another import, does not compile. `as` resolves it.
- Imports come first in a file, before any declaration.
- **Decision:** an import or a `use` that the file does not use does not compile. A list of imports is then always the true list of what the file depends on. A test file may import what only its tests use.
- A module and a package with the same name do not compile: the program renames its folder, or installs the package under another name.
- `use shop { base as unit }` keeps meaning what it means in 0.3.0. It is the form with a list; the forms without one are new.

## Exporting

A declaration is private to its file. `export` makes it reachable by the files that import the module.

```sky
export record Order { ... }
export effect place(...) { ... }
export shared orders: List[Order] = []
export screen Detail(id: Id) { ... }
pure taxed(o: Order) -> Money[eur] { ... }      // private
```

- Any declaration with a name can be exported: a record, an enum, a view, a message, a pure, an effect, a component, a screen, a flow, a `shared`, a secret, a gate.
- A record's fields, an enum's tags, and a view's fields go with it. There is no private field.
- **Re-export.** `export import billing.invoices { Invoice }` gives `Invoice` to the files that import this one, as its own. That is how a folder or a package shows one front file and keeps the rest behind it.
- **Internal folders.** A module under a folder named `internal` can be imported only by modules of the folder that holds `internal`, and of the folders below it. `billing.internal.tax` is reached from `billing/invoices.sky` and not from `admin/reports.sky`. A package's `internal` modules are never reached from outside the package. No keyword is needed: the folder says it, and a reader sees it in the path.

So there are four levels, from the narrowest: private to the file, exported to the folder through `internal`, exported to the program, and, in a package, exported to the programs that install it.

## Who owns the state

A module owns the `shared` it declares. Another module may read an exported `shared`, in a pure, a screen, a flow, or an effect that locks it, but only an effect of the owning module writes or drops its rows. Another module changes them by calling one of its exported effects.

*Why:* this is what makes files a structure and not a way to cut a long text. Every way the rows of `orders` change is in `orders.sky`, as every write to a table goes through the service that owns it. It also fits rule 1: an effect of another module that changes an order calls `orders.place`, which is a call on the same row or a crossing.

The same holds for what is not state but belongs to a part: a secret is passed to an effect only in the module that declares it or that it is exported to, and a gate calls only effects that it can see.

**Decision: a folder may have a front file.** `billing.sky` beside the folder `billing/` is the module `billing`. It is where the folder says what it gives the rest of the program, by `export import`, and `import billing { Invoice }` then reaches the front and not the file behind it:

```sky
// billing.sky
export import billing.invoices { Invoice, issue }
export import billing.payments { refund }
```

The files of the folder still have their own names, and a file outside may import `billing.invoices` directly unless it is under `internal`.

## Names in the log

A `shared`, an effect, a record, an enum, a secret, a gate, and a screen are part of what is stored or sent: the log names the effect of each event and the state each write changes, the schema header names the records, and a window names its screen.

**What is stored is named by module and name.** The effect `place` of `orders.sky` is `orders.place` in the log; the state `orders` of the same file is `orders.orders`. A program in one file is its own module with an empty name, so its names are as they are today, and a log of 0.3.0 is read without change.

Moving a stored declaration to another file, or renaming it, then changes its name in the log, so it is written in the program:

```sky
export shared orders: List[Order] = [] was shop.orders
export effect place(total: Money[eur]) was shop.buy { ... }
```

`was` says the name that the log knows. The server reads the old name as the new one, every event written after uses the new name, and `skelpy check` says when a `was` is no longer needed because no log the program has kept names the old one. `skelpy move shop.orders orders` writes the move and the `was`, and rewrites the files that name it, and `skelpy move shop.orders sales.orders` the whole module, with its tests and what has no name of its own, its invariants and its jobs (built; see Modules in the reference). The same `was` renames a declaration inside one file, which is not possible today.

**Decision** taken: module and name. The other choice was one name per program, whatever the file, which needs no `was` but makes every file share one space of names, and a private pure `format` in two files would clash. It was not taken: a name that depends on every other file is what a module system is for removing.

## What a file may hold

A module may hold any declaration a program may. Some rules keep the program one program:

- **No cycles.** If `orders` imports `accounts`, `accounts` cannot import `orders`, directly or through others. The error names the cycle. A cycle says that two files are one part; the fix is a third module that both import, or one file. A cycle also makes it unclear which file owns a record that the other uses.

  Two modules can still answer each other. An enrolment asks the seats of a course for one, and must hear whether it got it; the seats need not know who asks. The message says both answers where it is sent: `after 0.ms seats.take(course, 1) key attempt then admitted(attempt) else waiting(attempt)`. `seats` imports nothing of the enrolments, and stays a module that any part of the program, or a package, can ask. Written first as `take` sending `confirm` back, as one file does it, the two modules imported each other; `projects/courses` met this, and `then` is the answer.
- **Nothing runs on import.** A file declares; it does not execute. The start value of a `shared` is a value, not code that runs. Importing a module twice is importing it once, and the order of imports changes nothing.
- **One entry.** Screens can be in any module. The first screen of the entry file is the one a window opens on, as today; `go orders.Detail(id)` opens another. A screen's URL is its module path and name, `/orders/Detail/<id>` (roadmap, step 3.5).
- **Schedules and gates** may be in any module, and they call effects that the module can see.
- **Migrations** are beside the record they migrate.

## Tests

- A module's tests are in the module, or in a file beside it whose name ends in `.test.sky`: `orders.test.sky` tests `orders.sky`. A test file sees the private names of the module it tests, and is not part of the program that runs.
- `skelpy test` runs the tests of every module of the program, and of the test files. `skelpy test --only orders` runs those of one module.
- A test file may import other modules, and use packages, as any file does.

## Packages with modules

A package is built of modules as a program is. Its manifest names its entry file, `lib.sky` by default, and what that file exports is what a program that uses the package gets: `use money_format { euros }`. Its other modules are reached as `use money_format.rounding`, unless they are under `internal`. Inside a package, its own files `import` each other. A package uses the packages it requires through its own `sky.json`, and the lock of the program holds them all (built; see Files in the reference). The rest of the rules of packages, the hash, the lock, no state, stay as they are.

## Keywords

| Word | Where | What it does | New? |
| --- | --- | --- | --- |
| `import` | where an item starts | brings a module of this program | new, a word only there |
| `as` | in an import | names a module or a name | is a keyword already |
| `export` | before a declaration, or an import | makes it reachable | was a keyword then; now on every named declaration |
| `was` | after a stored declaration | the name the log knows | new, a word only there |
| `use` | where an item starts | brings a package, with the same forms as `import` | was a keyword then; gains `as` and the form without a list |

`internal` and `.test.sky` are names of folders and files, not words of the language.

## Errors and tools

- A mistake names its file and place, `billing/invoices.sky:12:3`, and every mistake of every file is reported together, as now.
- A name that is not reached says why, and how to reach it: `taxed is private to orders.sky`, `Invoice is in billing.invoices, which this file does not import (import billing.invoices { Invoice })`, `billing.internal.tax is internal to billing`.
- `skelpy check` takes a folder and checks the program in it.
- `skelpy graph` prints the modules and who imports whom.
- `skelpy dev` runs the program as its files are written, looking at each file it read by its size and the time it was written and reading again what may have changed, on every system without a library of its own, and a built server carries every file of the program, as it carries packages today.
- The editor support goes to the definition across files and lists a module's exports.

## What is not proposed

- Imports by URL, or of files outside the program's folder. Packages, including `path` packages, are how code from elsewhere comes in.
- Code that runs on import, macros, or conditional imports.
- `import *`, and a module that changes how another compiles.
- Private fields of a record. A record is data that a view already filters for a window.

## How it is built

1. The manifest's `main`, `skelpy`, and `path` packages. Commands take a folder.
2. The parser: `import`, `import ... as`, `import ... { ... }`, `export import`, `was`, and qualified names `m.name` in expressions, types, calls, screens, and `go`.
3. The loader: reads the graph from the program's folder through the same file tree that packages use, refuses cycles, paths that leave the folder, names that differ only in case, and `internal` reached from outside.
4. Resolution per module: each name of a file is resolved once, to its module and name, and the passes after see only resolved names. Visibility, ownership of state, and unused imports are checked there.
5. Stored names with their module, and `was` read by the journal, the schema header, and the wire. A log of 0.3.0 is read as a program of one module.
6. Tests, test files, `skelpy graph`, `skelpy move`, reloading, building, and the stock example split into modules. The reference and the guide get a chapter.
7. `use` gains `as` and the form without a list, and packages are made of modules.

Steps 1 to 4 give programs in many files. Steps 5 to 7 complete it, and are in the same release, since what step 5 changes is stored.

## Open questions

- Whether `was` should be removed by `skelpy check --fix` once every log that the program keeps has been opened by the new version.

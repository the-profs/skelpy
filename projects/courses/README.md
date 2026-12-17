# Courses

Evening courses of a language school. The office opens a course with its teacher and adds seats. A student enrols: a seat is taken, or the student waits. A student who withdraws passes the seat to the first who waits. The teacher of a course marks its students. A name and a mark are the student's, and a student can ask to be forgotten. The school keeps a registry of who is admitted to which course in a database of SQLite, which never holds a name.

It is the third program of the [roadmap](../../docs/roadmap.md) (step 1.4), written as a user would write it, in the open: each thing that got in the way is fixed in the language or written down below.

```sh
cd projects/courses
bun -e 'import { Database } from "bun:sqlite"; const db = new Database("registry.db", { create: true }); db.exec(await Bun.file("registry.sql").text())'
export COURSES_DB=registry.db
bun ../../src/serve/cli.ts dev courses.sky
```

Open `http://localhost:4173` in three windows. One is the teacher: it shows "Your number: ...". The office opens the course with that number, and `skelpy call` prints the course's `Id` for the next call:

```sh
course=$(bun ../../src/serve/cli.ts call catalog.open_course courses.sky "Spanish A1" <the teacher's number> | tail -1)
bun ../../src/serve/cli.ts call seats.add_seats courses.sky $course 1
bun ../../src/serve/cli.ts call enrolments.registrations courses.sky $course
```

## What is in it

Four files, each a module with its own state:

| File | What it holds |
| --- | --- |
| `catalog.sky` | The courses and their teachers, and a copy of them that other modules read, a moment old. A student enrols through the course, which knows its teacher. |
| `seats.sky` | The seats left of each course. It knows nothing of who asks for one. |
| `enrolments.sky` | Each student's place: asked, admitted, waiting, or withdrawn, with the name and the mark. The registry. |
| `courses.sky` | `forget_me`, and the seats left of each course with its title, read from the catalog's copy (`seats_left`). `courses.test.sky` beside it holds the tests. |
| `Home.skyview` | The screen: its setup, what it imports of the modules, and its template, styled by `skelpy.css`, which `skelpy check --fix` wrote when it moved the screen from the nodes it was written with. |

`skelpy map courses.sky` says the rules in its own words: who may call each effect, what it changes, and who sees what.

**An enrolment is a chain of messages across modules.**

```
catalog.enrol  ->  enrolments.ask  ->  seats.take  then enrolments.admitted  ->  registry insert
                                                  else enrolments.waiting
```

`enrol` reads the course's row for its teacher and sends `ask`, with the student's name. `ask` writes the enrolment and asks `seats` for a seat with `then admitted(id) else waiting(id)`. `seats` imports nothing of the enrolments: the one that asks says what follows, both ways. `admitted` writes the place to the registry, once, by its key. An enrolment withdrawn while its seat was on the way gives it back when the seat arrives.

**A withdrawal passes the seat on.** `withdraw` locks the enrolments, since it changes two of them: the student's, and that of the first who waits, `first(enrolments) { e in ... } by turn`. The seat does not go back to the course and come out again; with nobody waiting, a job of the clock gives it back.

**Personal data.** The name and the mark are `personal ... of student`. The name travels in the message from `catalog` to `enrolments` marked as the student's, so a `forget` before it arrives clears it there. The student sees their own name and mark. The teacher sees the names and the marks of their class: `ClassRow` says `for teaching`, a purpose the name and the mark are kept for, and lists them `name to teacher` and `mark to teacher`, so the teacher's window receives them and every other student's receives them sealed. `skelpy processing` names the teacher among who receives them. The registry receives `Id`s only; the compiler refuses a personal value in a write to a database.

**Who may do what.** `open_course` and `add_seats` are the office's, `allow caller == operator`. `mark` is the teacher's: `allow enrolments[id] is some(held) and held.teacher == caller`. A student withdraws only their own place.

## Checks

```sh
bun src/serve/cli.ts test projects/courses/courses.sky
node projects/courses/browser.ts
```

Each test gives the registry a new database of SQLite made from `registry.sql`, with `database enrolments.registry from "registry.sql"`, and reads it back through `enrolments.registrations`. The browser check opens a teacher and two students: the office opens the course with the teacher's number, one student is admitted and the other waits, the first withdraws and the seat passes to the second in his window, the teacher sees the class by name and marks him, he sees his mark, and no student's window holds another student's name.

## What writing it turned up

Each of these was fixed, with a test, and is in the [changelog](../../CHANGELOG.md):

- A screen's `for` over a flow of another module, `for course in catalog.all_courses`, was read as a value of `presence`.
- `effect go()` and `orders.go()` said "expected a name, found go". It says that `go` is a word of the language.
- `seats` had to send `confirm` back to `enrolments`, so the two modules imported each other, which they cannot. A message now says what follows it: `after 0.ms seats.take(course) key id then admitted(id) else waiting(id)`.
- `let course = catalog.open_course("A1", carla) as operator` in a test did not parse: `as` after a call of another module.
- `flow ... sort turn where teacher == caller` did not parse: `where` had to come first.
- `locks enrolments` written in the body of an effect said "a value on a line of its own does nothing here". It says that `locks` goes in the header.
- The student's name could not go from `catalog` to `enrolments`: any personal value in a message was refused. It goes to an effect that files it as the same person's, marked in the message.
- `if name == "" { reject "write your name" }` was refused as a leak, though the refusal goes to the person who typed the name.
- `enrolments[id].mark <- some(grade)` was refused for a field that is an `Option`: a write through a row read by its id took one `Option` off too many.
- A write to a database from a module named the connection by its short name, and did not compile.
- A test could not give a connection a database. `database enrolments.registry from "registry.sql"` gives it one of SQLite, new for each test.
- `expect e.state is enrolments.Withdrawn` did not parse: a tag of another module in `is`.
- `courses.test.sky` could not import what `courses.sky` imports.
- `skelpy call catalog.open_course` printed `ok` and not the course's `Id`, which the next call needs.
- A failed `expect count(...) { ... } == 2` said `expected map == 2`.
- A write to a connection with no address named the connection twice in the server log.

Writing `then` turned up one more, older than this program: an effect renamed with `was` took again a message it had already taken.

Taken up since: the first who waits was found with two folds and a placeholder `Id`; `first(enrolments) { e in ... } by turn` finds it now (roadmap 3.2). The screen listed the seats left apart from the courses' titles; a view of the seats reads each title from a copy of the catalog now, `title = catalog.course_titles[id].title` (3.7). A personal value passed through a `let` was refused in a message; a `let` made from one person's values is that person's now (4.5). The teacher saw the class without names or marks, since a person's value reached only its subject; a view that says a purpose shows them to the teacher now (5.2).

These are not built yet, and are written as [known limits](../../docs/limits.md), each with the step of the roadmap that takes it up:

- The teacher is written into each enrolment: `my_class` chooses its rows by the enrolment's own fields, and a flow does not choose them by a copy, so the class of a teacher is known only so. A change of teacher, which the program has no effect for, would not follow.
- The teacher reads their number on the screen and gives it to the office: a person has no name the office can give (5.2, 3.1).
- `then` cannot carry what the effect it follows gave back.
- A test of a connection of PostgreSQL or MySQL has no database of its own.

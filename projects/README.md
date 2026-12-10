# Projects

`examples/` holds short programs that show one idea each. A project here is a program that someone could run: several kinds of people, personal data, and a result that has to be right when two things happen at once.

| Project | What it shows |
| --- | --- |
| [`booking`](booking) | Evening bookings for a restaurant. A request is a crossing between two rows, a refusal undoes it, a guest can be forgotten, and the deposit is published through a replica. |
| [`courses`](courses) | Evening courses of a language school, in four modules. An enrolment is a chain of messages with `then` and `else`, a withdrawal passes the seat to the first who waits, a teacher marks, a name and a mark are the student's, and a registry in SQLite holds who is admitted. Its README lists what writing it turned up. |
| [`teams`](teams) | Projects of companies, kept apart by `tenant Company members Member`. A person makes a company, is added to another by their number, and works in each at its own address, where no window or effect reads another company's rows. |

Each project has a `README.md`, tests inside the program, and a `browser.ts` that opens it in a real browser. `skelpy test` with no file runs the tests of every program under `examples/` and `projects/`.

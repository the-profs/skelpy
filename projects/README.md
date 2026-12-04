# Projects

`examples/` holds short programs that show one idea each. A project here is a program that someone could run: several kinds of people, personal data, and a result that has to be right when two things happen at once.

| Project | What it shows |
| --- | --- |
| [`booking`](booking) | Evening bookings for a restaurant. A request is a crossing between two rows, a refusal undoes it, a guest can be forgotten, and the deposit is published through a replica. |

Each project has a `README.md`, tests inside the program, and a `browser.ts` that opens it in a real browser. `skelpy test` with no file runs the tests of every program under `examples/` and `projects/`.

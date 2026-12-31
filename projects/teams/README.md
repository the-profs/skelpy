# Teams

Projects of companies, each company's kept apart from the others'. A person makes a company, is its first member, and works in it at once; a member adds a person by the number that person reads on their page; a person may be in several companies, and works in one at a time, which the address of the window names. A member adds projects and finishes them. No window, and no effect, of one company reads a row of another.

It is the program of roadmap step 5.1, written as a user would write it: what got in the way is fixed in the language or written down below.

```sh
cd projects/teams
skelpy dev teams.sky
```

Open `http://localhost:4173` in two windows of two browsers, make a company in each, and give one person's number to the other's company. The operator works in a company by naming it:

```sh
company=$(skelpy call teams.sky open_company "Acme" | tail -1)
skelpy call teams.sky add_project "Rockets" --in $company
```

## What is in it

| File | What it holds |
| --- | --- |
| `teams.sky` | The companies, their members, and their projects. `tenant Company members Member` keeps them apart: `Member` and `Project` get a field `company`, which the server fills. `open_company` runs outside any company and makes one with its first member, and the message it sends, `copy_name`, runs inside the company it made. |
| `Start.skyview` | The home screen, outside any company: the person's number, the companies they are in, through the members that name them, and a company to make. `go Projects() in m.company` opens one. |
| `Projects.skyview` | A screen of a company, at `/<company>/Projects`: its projects, its members, and a person to add. |
| `teams.test.sky` | A person in two companies, who sees and changes each company's projects only in it. |
| `browser.ts` | Two people and two companies in a real browser, one of them in both. |

## What writing it turned up

- A person gives their number to be added to a company, and a window types it as text: the language had no way to read an `Id` from a text. `Id.parse(text)` reads one, as `Int.parse` reads a number, and gives none for a text that is not 32 hex digits. A method `Id` does not have, as `Id.make()`, compiled before and failed when it ran; it does not compile now.
- `skelpy call` runs an effect as the operator, and an effect of a company runs in one: `--in <company>` names it, and a stamp of `--remote` signs it with the call.
- An effect writes one row, so the company and its first member were two: `open_company` made the company and sent `join`, which ran inside it, and until `join` was taken the person was not a member, so the window could not go into the company. The rows an effect makes of the organisation it makes are one transaction now: `open_company` writes the company and its first member, and moves the window in with `tell go Projects() in id`.
- Two members who added the same person at once made two members of them: `add_member` looked for the person and left the write to a job of its own, which ran after both had looked. No test asked. Found by [the comparison](../../docs/compare.md#the-same-behaviour), whose checks ask every stack what people do at once; the effect that looks now writes, and a test asks it with `at once`, which `skelpy test --simulate` tries in every order.
- A company's name is shown beside each of a person's memberships from a copy of the companies, `company_names`, written inside each company by `copy_name`. A copy of the organisations is kept as they are: each of its rows is the company of its Id.

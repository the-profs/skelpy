# Permissions as relationships

Status: built, released in 0.5.0: relations, read in effects, views, and screens, a person's value shown to a relation of its row or to the person a field names, and relations across organisations (the three steps below). For [roadmap](../roadmap.md) 5.2. The choices below were made with the owner on 10 December 2026: a relation is a collection of rows the compiler indexes, a person's value shown to a relation of its row is said in a view that names a purpose, and a relation crosses organisations only when it says so.

## What a program cannot say today

`allow` reads the row and the caller: `allow orders[id] is some(held) and held.owner == caller` lets the owner of an order cancel it. A project with members, a document its project's members may read, a course whose teacher sees the class, an editor and a reader of the same project: each needs a person tied to a row by a row of another collection, and a role among them. A program writes it today with a `for` over the members in every effect and a flow with a `where` that reads `caller` and nothing else, and it cannot write the view of the documents of a project its window may read at all. And a person's value reached only its subject (rule 7 of the [design limits](../design-limits.md), changed by this design), so the teacher of a course saw the class without names or marks ([`projects/courses`](../../projects/courses)).

## A relation

```sky
enum Role { Owner Editor Reader }

record Membership {
  id: Id
  project: Id
  person: Id
  role: Role
}

shared memberships: List[Membership] = []

relation members of Project in memberships by project
```

`relation members of Project in memberships by project` says that a row of `memberships` ties its `person` to the `Project` its `project` names. The collection is one collection of records with a field `person: Id` and the field it names, an `Id`; a field `role` of an enum, when it has one, is the role. It is data: a person is made a member by writing a row, and stops being one when the row is dropped, by the effects the program has for it, under their own `allow`.

`who in row.members` is a `Bool`: whether a row of the relation ties `who` to the row, where `row` is the row or its `Id`, so `project.members` reads the same when `project` is a field that names a project. `as Owner`, or `as (Owner, Editor)`, asks for the role too, a tag of the enum of the rows' `role`. The server finds the rows of one project by an index of `project`, which it carries from one write to the next, so the test costs the members of that project and not every membership.

## Where it is checked

Where `allow` is checked today, and nowhere new:

- An effect: `allow caller in id.members as (Owner, Editor)`, or of a row it reads, `allow projects[id] is some(p) and caller in p.members as Owner`. It reads the relation's rows whole, as a `count` reads a collection, so the effect `locks memberships`: what it decides is decided on the rows as they are, and a membership is not written while it runs. An effect that makes a row writes its first ties with it, each with a new `Id` and naming it, in one transaction, as an organisation is made with its first member ([rule 1](../design-limits.md#transactions)): a row's ties are kept with it.
- A view: `view Doc(Document) { allow caller in project.members ... }`. A flow of it sends a window the rows its person is a member of the project of, and only those, as a view's `allow` does today; the flow is worked out again when a membership comes or goes.
- A screen: `allow caller in project.members` in its setup, with `project` a parameter, checked when a window opens it; what it shows after comes through its flows. Its markup does not read a relation, whose rows a window is not sent.

The roadmap wrote `view Doc to project.members`. A view says who reads it in `allow`, so a relation is read there too, and there is one way to say it.

## A person's value to a relation of its row

```sky
purpose teaching "Teaching a class: the names and the marks of its students, for its teacher"

record Enrolment {
  id: Id
  course: Id
  student: Id
  personal name of student: Text for teaching
  personal mark of student: Option[Int] for teaching
}

relation teachers of Course in teachings by course

view ClassRow(Enrolment) for teaching {
  allow caller in course.teachers
  name to course.teachers
  mark to course.teachers
}
```

`name to course.teachers` sends the student's name to the windows of the people the relation ties to the enrolment's course, and to the student, whose it is; every other window receives it sealed, as today. A flow whose view lets those people alone see its rows, `allow caller in course.teachers`, sorts and searches by the name, which tells each window nothing that it does not read in the rows. `to` a field that names a person, `name to teacher`, sends it to that one person. It is said in a view, and only in a view that says a purpose the field is kept for: who receives a person's value is part of why it is kept, so `skelpy processing` lists, for the purpose, the relation and the record it ties to among the recipients, and `skelpy why` says through which relation a value reaches a window. A flow still does not filter or sort by the value, and a total does not read it, since the rows a window gets would tell it something of a value sealed for others. `forget` clears it for every window, and an effect is no more able to read another person's value than today: this is what a window is shown, and nothing an effect reads.

## With a tenant

The rows of a relation are an organisation's, as every row of a program with a tenant, so `caller in project.members` reads the memberships of the organisation the call runs in. A relation that says `across tenants`, `relation guests of Project in shares by project across tenants`, ties a person of any organisation to a row of this one: a guest, who is not a member of it. A guest opens a screen of the organisation only when the screen's `allow` reads such a relation; on it, a flow sends the guest only the rows of a view whose `allow` reads such a relation, and every other flow is empty for them; and a guest calls only an effect whose `allow` reads such a relation. What a guest sees and does is what a relation across organisations allows, and nothing that allows anyone: inside an organisation `anyone` is anyone who belongs to it, so a guest reads it false, and `allow anyone or caller in project.guests` lets in the members and the project's guests. A screen outside any organisation reads the rows of such a relation that name the caller, in every organisation, so a guest finds what is shared with them. `skelpy map` lists, with what keeps the organisations apart, the screens, the views, and the effects a guest is let into.

## What is built, in order

1. Relations: the declaration, `in row.members` and `as`, checked in effects, views, and screens, the index, the flows worked out again when a relation's rows change; `skelpy map`, `surface`, and `why` saying them. Built.
2. A person's value shown to a relation of its row, in a view that says a purpose, with the record of processing and `why`; `projects/courses`, where the teacher sees the names and the marks of the class. Built: `projects/courses` writes the teacher in each enrolment, so it shows them `to teacher`.
3. Relations across organisations: guests. Built.

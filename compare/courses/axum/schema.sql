-- Evening courses of a language school, as projects/courses says them, for SQLite.

create table if not exists people (
  id text primary key,
  -- The hash of the token its device's cookie holds.
  device blob not null unique
) without rowid;

-- A course, with its teacher. A page shows the first fifty by their titles.
create table if not exists courses (
  id text primary key,
  title text not null,
  teacher text not null
) without rowid;
create index if not exists courses_by_title on courses (title, id);

-- The seats a course has left, in the order the courses were given seats: a page shows those of the first fifty.
create table if not exists seats (
  since integer primary key,
  course text not null unique,
  "left" integer not null check ("left" >= 0)
);

-- A student's place in a course, in the order the places were asked for. The name and the mark are the student's,
-- and go when the student is forgotten. A student holds one place in a course that is not withdrawn.
create table if not exists enrolments (
  turn integer primary key,
  id text not null unique,
  course text not null references courses (id),
  teacher text not null,
  student text not null,
  state text not null check (state in ('Admitted', 'Waiting', 'Withdrawn')),
  name text,
  mark integer check (mark between 1 and 10),
  registered integer not null default 0
);
create unique index if not exists one_place_in_a_course on enrolments (course, student) where state <> 'Withdrawn';
create index if not exists enrolments_by_student on enrolments (student, turn);
create index if not exists enrolments_by_teacher on enrolments (teacher, turn);
create index if not exists the_line_of_a_course on enrolments (course, turn) where state = 'Waiting';

-- What the registry is still to be told: a student admitted, or a place taken away. Written by the transaction
-- that changes the place, and deleted once the registry holds it.
create table if not exists outbox (
  n integer primary key,
  enrolment text not null,
  course text,
  student text,
  adds integer not null
);

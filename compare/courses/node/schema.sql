-- Evening courses of a language school: what projects/courses keeps, as tables.
create type place_state as enum ('Admitted', 'Waiting', 'Withdrawn');

-- A person is a device, known by the hash of its cookie.
create table people (
  id uuid primary key default gen_random_uuid(),
  device bytea not null unique
);

-- A course, with its teacher. A page shows the first fifty by their titles.
create table courses (
  id uuid primary key default gen_random_uuid(),
  title text collate "C" not null,
  teacher uuid not null
);
create index courses_by_title on courses (title, id);

-- The seats a course has left. A page shows those of the first fifty courses that were given seats. The version is
-- one more each time the row changes: a window shows no row older than the one it has.
create table seats (
  course uuid primary key,
  "left" bigint not null check ("left" >= 0),
  since bigint generated always as identity,
  version integer not null default 0
);
create index seats_by_since on seats (since);

-- A student's place in a course, in the order the places were asked for. The name and the mark are the student's,
-- and go when the student is forgotten. A student holds one place in a course that is not withdrawn.
create table enrolments (
  id uuid primary key default gen_random_uuid(),
  turn integer generated always as identity,
  course uuid not null references courses,
  teacher uuid not null,
  student uuid not null,
  state place_state not null,
  name text,
  mark integer check (mark between 1 and 10),
  registered boolean not null default false,
  version integer not null default 0
);
create unique index one_place_in_a_course on enrolments (course, student) where state <> 'Withdrawn';
create index enrolments_by_student on enrolments (student, turn);
create index enrolments_by_teacher on enrolments (teacher, turn);
create index the_line_of_a_course on enrolments (course, turn) where state = 'Waiting';

-- What the registry is still to be told: a student admitted, or a place taken away. Written by the transaction
-- that changes the place, and deleted once the registry holds it.
create table outbox (
  id bigint generated always as identity primary key,
  enrolment uuid not null,
  course uuid,
  student uuid,
  adds boolean not null
);

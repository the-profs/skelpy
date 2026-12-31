-- The school's registry, a database of its own that the office keeps: who is admitted to which course. It holds no
-- name; the program keeps those.
create table registrations (
  enrolment uuid primary key,
  course uuid not null,
  student uuid not null
);

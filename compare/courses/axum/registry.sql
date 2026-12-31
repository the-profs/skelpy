-- The school's registry, a database of its own that the office keeps: who is admitted to which course. It holds no
-- name; the program keeps those.
create table if not exists registrations (
  enrolment text primary key,
  course text not null,
  student text not null
) without rowid;

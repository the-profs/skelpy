-- The school's registry: who is admitted to which course. It holds no name; the program keeps those.
create table registrations (
  enrolment blob primary key,
  course blob not null,
  student blob not null
);

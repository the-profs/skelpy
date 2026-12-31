-- Projects of companies, each company's kept apart: what projects/teams/teams.sky keeps, as tables.

-- A person is a device, known by the hash of its cookie.
create table people (
  id uuid primary key default gen_random_uuid(),
  device bytea not null unique
);

-- A company counts its members, so a page does not read the count from their rows.
create table companies (
  id uuid primary key default gen_random_uuid(),
  name text not null check (name <> ''),
  members integer not null default 0
);

-- A member is added by their number, which the program takes as it is typed: it may be no person's yet.
create table members (
  id uuid primary key default gen_random_uuid(),
  company uuid not null references companies,
  person uuid not null,
  unique (company, person)
);
create index members_by_person on members (person, id);

-- A page shows the projects by their titles, in the order of their characters, as the program sorts a text.
create table projects (
  id uuid primary key default gen_random_uuid(),
  company uuid not null references companies,
  title text collate "C" not null check (title <> ''),
  done boolean not null default false
);
create index projects_by_title on projects (company, title, id);

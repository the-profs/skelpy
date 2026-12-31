-- Projects of companies, each company's kept apart, as projects/teams/teams.sky says them, for SQLite.

create table if not exists people (
  id text primary key,
  -- The hash of the token its device's cookie holds.
  device blob not null unique
) without rowid;

-- A company counts its members and its projects, so a page reads neither count from their rows.
create table if not exists companies (
  id text primary key,
  name text not null check (name <> ''),
  members integer not null default 0,
  projects integer not null default 0
) without rowid;

-- A member is added by their number, which the program takes as it is typed: it may be no person's yet.
create table if not exists members (
  id text primary key,
  company text not null references companies (id),
  person text not null,
  unique (company, person)
) without rowid;
create index if not exists members_by_person on members (person, id);

-- A page shows the projects by their titles, in the order of their bytes, as the program sorts a text.
create table if not exists projects (
  id text primary key,
  company text not null references companies (id),
  title text not null check (title <> ''),
  done integer not null default 0
) without rowid;
create index if not exists projects_by_title on projects (company, title, id);

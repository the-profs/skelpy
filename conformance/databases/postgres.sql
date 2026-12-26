-- What the cases of PostgreSQL read: made by CI in the database of its job before the cases run, and again here with
-- `psql "$SKELPY_TEST_POSTGRES" -f conformance/databases/postgres.sql`.
drop schema if exists skelpy_cases cascade;
create schema skelpy_cases;
create type skelpy_cases.mood as enum ('Happy', 'Sad', 'Angry');
create table skelpy_cases.items (
  id bigint primary key,
  name text not null,
  price_cents bigint not null,
  price numeric(10, 2),
  note text,
  mood skelpy_cases.mood,
  added timestamp,
  at timestamptz,
  flag boolean,
  uid uuid
);
create table skelpy_cases.numbers (
  id int primary key,
  rate numeric not null,
  price numeric(10, 2) not null,
  level double precision not null,
  near real not null,
  small smallint not null,
  big bigint not null,
  wide numeric(39, 0)
);
insert into skelpy_cases.numbers values
  (1, 0.12345678901234567890123456789012345678, 12.50, 0.30000000000000004, 0.1, 200, 9007199254740993, 340282366920938463463374607431768211455),
  (2, 'NaN', 1, 1, 1, 1, 1, null),
  (3, 1, 1, 'Infinity', 1, 1, 1, null),
  (4, 1, 1, 1, 1, 300, 1, null);
create table skelpy_cases.data (
  id int primary key,
  born date not null,
  died date,
  photo bytea not null,
  at timestamptz not null,
  made bigint not null,
  took bigint not null,
  length interval
);
insert into skelpy_cases.data values
  (1, '2026-12-25', null, '\x00ff275c', '2026-12-23T11:12:00.250Z', 1798024320250, 5400000, '1 hour 30 minutes 0.25 seconds'),
  (2, 'infinity', null, '', '2026-12-23T11:12:00Z', 0, 0, null),
  (3, '2026-12-25', '0044-03-15 BC', '', '2026-12-23T11:12:00Z', 0, 0, null),
  (4, '10000-01-01', null, '', '2026-12-23T11:12:00Z', 0, 0, null),
  (5, '2026-12-25', null, '', '-infinity', 0, 0, null),
  (9, '2026-12-25', null, '', '2026-12-23T11:12:00Z', 0, 0, null);

create table skelpy_cases.stations (
  id int primary key,
  opens time not null,
  closes time,
  place text not null
);
insert into skelpy_cases.stations values
  (1, '06:00:30.25', null, 'Europe/Rome'),
  (2, '24:00', null, 'UTC'),
  (3, '08:00', '20:00', 'Atlantis/Centre'),
  (9, '08:00', '20:00', 'UTC');

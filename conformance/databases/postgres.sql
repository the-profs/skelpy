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

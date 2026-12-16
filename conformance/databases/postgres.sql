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

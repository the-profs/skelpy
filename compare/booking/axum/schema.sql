-- Evening bookings for one restaurant, as projects/booking/booking.sky says them, for SQLite.

create table if not exists people (
  id text primary key,
  -- The hash of the token its device's cookie holds.
  device blob not null unique
) without rowid;

create table if not exists slots (
  id text primary key,
  label text not null,
  seats_left integer not null check (seats_left >= 0)
) without rowid;
create index if not exists slots_by_label on slots (label, id);

-- A guest holds one booking: its id is the guest's.
create table if not exists bookings (
  id text primary key references people (id),
  slot text not null,
  party integer not null,
  state text not null check (state in ('Pending', 'Confirmed', 'Declined', 'Cancelled')),
  name text,
  phone text
) without rowid;

-- The deposit the host set, and the one guests are quoted, in cents.
create table if not exists amounts (
  name text primary key,
  cents integer not null
) without rowid;
insert or ignore into amounts values ('deposit', 1000), ('quoted', 1000);

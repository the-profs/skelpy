-- Evening bookings for one restaurant: what projects/booking/booking.sky keeps, as tables.
create type booking_state as enum ('Pending', 'Confirmed', 'Declined', 'Cancelled');

-- A person is a device, known by the hash of its cookie.
create table people (
  id uuid primary key default gen_random_uuid(),
  device bytea not null unique
);

-- The version of a row is one more each time the row changes: a window shows no row older than the one it has.
create table slots (
  id uuid primary key default gen_random_uuid(),
  label text collate "C" not null,
  seats_left integer not null check (seats_left >= 0),
  version integer not null default 0
);
create index slots_by_label on slots (label, id);

-- A guest holds one booking, under their own id. The name and the phone are theirs, and go when they are forgotten.
create table bookings (
  id uuid primary key references people,
  slot uuid not null,
  party integer not null,
  state booking_state not null,
  name text,
  phone text,
  version integer not null default 0
);

-- The deposit the host set, and the one guests are quoted, in cents.
create table amounts (
  name text primary key,
  cents bigint not null,
  version integer not null default 0
);
insert into amounts values ('deposit', 1000), ('quoted', 1000);

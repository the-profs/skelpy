-- What the cases of MySQL read: made by CI in the database of its job before the cases run, and again here with
-- `mysql -h 127.0.0.1 -u root -pskelpy skelpy < conformance/databases/mysql.sql`.
drop table if exists skelpy_items;
create table skelpy_items (
  id bigint primary key,
  name varchar(50) not null,
  price_cents bigint not null,
  price decimal(10, 2),
  note text,
  mood enum('Happy', 'Sad', 'Angry'),
  added datetime,
  at timestamp null,
  flag boolean,
  uid binary(16)
);
drop table if exists skelpy_numbers;
create table skelpy_numbers (
  id int primary key,
  rate decimal(65, 30) not null,
  price decimal(10, 2) not null,
  level double not null,
  near float not null,
  small smallint not null,
  big bigint unsigned not null,
  wide decimal(39, 0)
);
insert into skelpy_numbers values
  (1, 12345678.123456789012345678901234567891, 12.50, 0.30000000000000004, 0.1, 200, 18446744073709551615, 340282366920938463463374607431768211455),
  (2, 1000000000000000000000000000000000.000001, 1, 1, 1, 1, 1, null),
  (3, 1, 1, 1, 1, 300, 1, null);
drop table if exists skelpy_data;
create table skelpy_data (
  id int primary key,
  born date not null,
  died date,
  photo varbinary(255) not null,
  at timestamp(3) not null,
  made bigint not null,
  took bigint not null,
  length time(3)
);
-- The days and the times of zeros that a server keeps when it is not strict.
set sql_mode = '';
set time_zone = '+00:00';
insert into skelpy_data values
  (1, '2026-12-25', null, x'00ff275c', '2026-12-23 11:12:00.250', 1798024320250, 5400000, '01:30:00.250'),
  (2, '0000-00-00', null, '', '2026-12-23 11:12:00', 0, 0, null),
  (3, '2026-12-25', '2026-00-00', '', '2026-12-23 11:12:00', 0, 0, null),
  (4, '2026-12-25', null, '', '0000-00-00 00:00:00', 0, 0, null),
  (9, '2026-12-25', null, '', '2026-12-23 11:12:00', 0, 0, null);

drop table if exists skelpy_stations;
create table skelpy_stations (
  id int primary key,
  opens time(3) not null,
  closes time(3),
  place varchar(40) not null
);
insert into skelpy_stations values
  (1, '06:00:30.25', null, 'Europe/Rome'),
  (2, '24:00', null, 'UTC'),
  (3, '08:00', '20:00', 'Atlantis/Centre'),
  (9, '08:00', '20:00', 'UTC');

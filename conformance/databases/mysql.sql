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

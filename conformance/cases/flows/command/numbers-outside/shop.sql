create table goods (
  id integer primary key,
  level real,
  rate text,
  size integer,
  serial text,
  hash text
);
insert into goods values (1, 0.1, '12.50', 200, '18446744073709551615', null);
insert into goods values (2, 3, 4, 7, 5, '340282366920938463463374607431768211455');
insert into goods values (3, 1.5, '0.1', 300, 1, null);
insert into goods values (4, 9e999, '0.1', 1, 1, null);
insert into goods values (5, 1.5, 'NaN', 1, 1, null);
create table loose (id integer primary key, serial integer, rate numeric);
insert into loose values (1, '9223372036854775809', 12.50);
insert into loose values (2, 5, 0.12345678901234567890);

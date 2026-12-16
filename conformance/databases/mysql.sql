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

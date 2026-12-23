create table visits (
  id integer primary key,
  born date not null,
  died text,
  photo blob not null,
  at timestamp not null,
  made integer not null,
  took integer not null,
  rest
);
insert into visits values (1, '2026-12-25', null, x'00ff275c', '2026-12-23T12:12:00.250+01:00', 1798024320250, 5400000, -5000);
insert into visits values (2, '2026-02-29', null, x'', 0, 0, 0, null);
insert into visits values (3, '2026-12-25', null, x'', '2026-12-23 11:12:00', 0, 0, null);
insert into visits values (4, '2026-12-25', null, x'', 0, 0, 0, 0.5);
insert into visits values (5, '2026-12-25', null, 'a text', 0, 0, 0, null);

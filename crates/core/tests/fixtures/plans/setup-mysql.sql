create database shop; use shop;
set session cte_max_recursion_depth=1000000;
create table customers (id int primary key, name varchar(100) not null, country char(2) not null);
create table products (id int primary key, title varchar(100) not null, price decimal(10,2) not null);
create table orders (id int primary key, customer_id int not null, status varchar(10) not null, placed_at date not null, total decimal(10,2) not null);
create table order_items (order_id int not null, line int not null, product_id int not null, quantity int not null, primary key (order_id, line));
create table log (id int auto_increment primary key, note varchar(100));
create table notes_myisam (id int primary key, n int) engine=myisam;
insert into customers with recursive s(i) as (select 1 union all select i+1 from s where i<20000) select i, concat('customer ',i), elt(1+i%4,'BR','PT','US','DE') from s;
insert into products with recursive s(i) as (select 1 union all select i+1 from s where i<2000) select i, concat('product ',i), i%100 from s;
insert into orders with recursive s(i) as (select 1 union all select i+1 from s where i<200000) select i, 1+(i*7)%20000, case when i%100=0 then 'late' when i%3=0 then 'open' else 'paid' end, date_add('2024-01-01', interval i%700 day), i%500 from s;
insert into order_items select o.id, l.n, 1+(o.id*l.n)%2000, 1+l.n from orders o join (select 1 n union select 2 union select 3) l where o.id<=50000;
insert into notes_myisam values (1,1),(2,2);
delimiter //
create function writes_log(n varchar(100)) returns int modifies sql data begin insert into log(note) values (n); return 1; end//
create function snooze(n int) returns int no sql return n+sleep(0.01)//
delimiter ;
analyze table customers, products, orders, order_items;

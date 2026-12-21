-- Made-up data. Safe to run again: it starts over each time.
begin;
select setseed(0.42);
revoke create on schema public from public;
drop schema if exists coffee cascade;
create schema coffee;

create table coffee.products (id int primary key, name text not null, category text not null, price numeric(8,2) not null);
insert into coffee.products values
 (1,'Gayo single origin 250g','Beans',11.50),(2,'Toraja dark roast 250g','Beans',12.00),(3,'House blend 1kg','Beans',34.00),
 (4,'Cold brew bottle','Drinks',4.20),(5,'Oat latte','Drinks',4.80),(6,'Espresso','Drinks',2.60),
 (7,'Pour-over kit','Gear',42.00),(8,'Enamel mug','Gear',14.00);

create table coffee.customers (id int primary key, full_name text not null, email text not null, phone text, city text not null, joined_on date not null);
insert into coffee.customers
select i, (array['Ayu','Bima','Citra','Dewi','Eka','Fajar','Gita','Hadi','Intan','Joko'])[1 + i % 10] || ' ' || (array['Saputra','Lestari','Wijaya','Pratama','Utami','Santoso','Hartono'])[1 + i % 7],
  'customer' || i || '@mail.example', '+62 800 0000 ' || lpad(i::text, 4, '0'),
  (array['Jakarta','Bandung','Surabaya','Denpasar','Medan'])[1 + floor(random() * 5)::int], current_date - (30 + floor(random() * 700))::int
from generate_series(1, 240) i;

create table coffee.orders (id int primary key, customer_id int not null references coffee.customers, channel text not null, status text not null, ordered_at timestamptz not null);
insert into coffee.orders
select i, 1 + floor(random() * 240)::int, (array['Shop','Website','Wholesale'])[1 + floor(power(random(), 1.6) * 3)::int],
  case when random() < 0.04 then 'refunded' else 'paid' end, now() - (power(random(), 1.3) * 365) * interval '1 day'
from generate_series(1, 3200) i;

create table coffee.order_items (order_id int not null references coffee.orders, product_id int not null references coffee.products, quantity int not null, unit_price numeric(8,2) not null, primary key (order_id, product_id));
insert into coffee.order_items
select o.id, p.id, 1 + floor(random() * 3)::int, p.price from coffee.orders o join coffee.products p on random() < 0.28;

create table coffee.staff (id int primary key, full_name text not null, role text not null, salary numeric(10,2) not null, bank_account text not null);
insert into coffee.staff values (1,'Rani Kusuma','Head roaster',2100,'SAMPLE-0001'),(2,'Tomi Halim','Barista',1150,'SAMPLE-0002'),(3,'Sari Nugroho','Finance',1900,'SAMPLE-0003');

grant usage on schema coffee to elmu_sample_reader;
grant select on all tables in schema coffee to elmu_sample_reader;
commit;
analyze coffee.products, coffee.customers, coffee.orders, coffee.order_items, coffee.staff;

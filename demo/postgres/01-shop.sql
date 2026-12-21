-- Trailhead Outfitters: a made-up outdoor gear shop for trying Elmu against a real Postgres.
-- Every name, email and number here is invented. The same rows come out on every start.
select setseed(0.42);

create schema shop;
set search_path = shop;

create table categories (
  id    int primary key,
  name  text not null
);
insert into categories values
  (1, 'Tents'), (2, 'Backpacks'), (3, 'Sleeping bags'), (4, 'Footwear'), (5, 'Jackets'), (6, 'Cooking'), (7, 'Lights'), (8, 'Accessories');

create table products (
  id           int primary key,
  sku          text not null unique,
  name         text not null,
  category_id  int not null references categories,
  price        numeric(10, 2) not null,
  cost         numeric(10, 2) not null,
  active       boolean not null default true
);
insert into products (id, sku, name, category_id, price, cost, active) values
  (1,  'TN-RIDGE2',  'Ridgeline 2-person tent',        1, 289.00, 141.00, true),
  (2,  'TN-RIDGE4',  'Ridgeline 4-person tent',        1, 429.00, 212.00, true),
  (3,  'TN-SOLO',    'Featherlite solo tent',          1, 349.00, 160.00, true),
  (4,  'TN-DOME3',   'Basecamp dome 3',                1, 199.00, 104.00, false),
  (5,  'BP-DAY22',   'Switchback daypack 22 L',        2,  89.00,  38.00, true),
  (6,  'BP-TREK55',  'Long Trail pack 55 L',           2, 219.00,  97.00, true),
  (7,  'BP-TREK70',  'Long Trail pack 70 L',           2, 259.00, 118.00, true),
  (8,  'BP-HYD12',   'Runner hydration vest 12 L',     2, 129.00,  55.00, true),
  (9,  'SB-SUM0',    'Summit down bag -18 °C',         3, 459.00, 230.00, true),
  (10, 'SB-3SEAS',   'Three-season bag -5 °C',         3, 189.00,  84.00, true),
  (11, 'SB-QUILT',   'Camp quilt 4 °C',                3, 149.00,  66.00, true),
  (12, 'FW-HIKE-M',  'Granite hiking boot, men',       4, 179.00,  79.00, true),
  (13, 'FW-HIKE-W',  'Granite hiking boot, women',     4, 179.00,  79.00, true),
  (14, 'FW-TRAIL',   'Scree trail runner',             4, 139.00,  58.00, true),
  (15, 'FW-CAMP',    'Camp slide',                     4,  49.00,  17.00, true),
  (16, 'JK-SHELL',   'Stormfront rain shell',          5, 249.00, 104.00, true),
  (17, 'JK-DOWN',    'Ember down jacket',              5, 279.00, 121.00, true),
  (18, 'JK-FLEECE',  'Cairn fleece',                   5,  99.00,  39.00, true),
  (19, 'JK-WIND',    'Ridge wind shell',               5, 119.00,  47.00, false),
  (20, 'CK-STOVE',   'Pocket canister stove',          6,  59.00,  22.00, true),
  (21, 'CK-POT',     'Titanium pot 750 ml',            6,  45.00,  16.00, true),
  (22, 'CK-FILTER',  'Squeeze water filter',           6,  39.00,  14.00, true),
  (23, 'CK-MUG',     'Insulated camp mug',             6,  25.00,   8.00, true),
  (24, 'LT-HEAD400', 'Headlamp 400 lm',                7,  49.00,  18.00, true),
  (25, 'LT-LANTERN', 'Rechargeable lantern',           7,  69.00,  27.00, true),
  (26, 'AC-POLES',   'Carbon trekking poles',          8, 149.00,  61.00, true),
  (27, 'AC-MAP',     'Waterproof map case',            8,  19.00,   6.00, true),
  (28, 'AC-SOCKS',   'Merino hiking socks, 3 pairs',   8,  42.00,  15.00, true),
  (29, 'AC-GAITER',  'Trail gaiters',                  8,  35.00,  12.00, true),
  (30, 'AC-FIRST',   'First aid kit',                  8,  55.00,  21.00, true);

create table stores (
  id     int primary key,
  name   text not null,
  city   text not null,
  opened date not null
);
insert into stores values
  (1, 'Online',            'Online',   '2022-03-01'),
  (2, 'Boulder flagship',  'Boulder',  '2022-06-15'),
  (3, 'Portland',          'Portland', '2023-09-01'),
  (4, 'Salt Lake City',    'Salt Lake City', '2025-04-12');

create table customers (
  id          int primary key,
  first_name  text not null,
  last_name   text not null,
  email       text not null unique,
  phone       text,
  city        text not null,
  country     text not null,
  joined_at   timestamptz not null,
  newsletter  boolean not null
);
insert into customers
select n,
  f, l,
  lower(f) || '.' || lower(l) || n || '@example.com',
  case when random() < 0.8 then '+1 555 01' || lpad((n % 100)::text, 2, '0') end,
  c[1], c[2],
  timestamptz '2022-03-01' + random() * (timestamptz '2026-11-30' - timestamptz '2022-03-01'),
  random() < 0.45
from generate_series(1, 600) n,
  lateral (select (array['Avery','Jordan','Riley','Casey','Morgan','Quinn','Harper','Rowan','Sage','Emerson','Dakota','Reese','Skyler','Parker','Hayden','Logan','Elliot','Finley','Kendall','Marlow'])[1 + floor(random() * 20 + n * 0)::int] f) a,
  lateral (select (array['Nakamura','Okafor','Lindqvist','Moreau','Haddad','Kowalski','Brennan','Santos','Ivanova','Abernathy','Delacroix','Mensah','Fujita','Castillo','Novak','Ahmadi','Whitlock','Ferreira','Larsen','Osei'])[1 + floor(random() * 20 + n * 0)::int] l) b,
  lateral (select 1 + floor(random() * 10 + n * 0)::int k) k,
  lateral (select array[(array['Denver','Boulder','Portland','Seattle','Salt Lake City','Austin','Vancouver','Calgary','Chicago','Minneapolis'])[k.k],
                        (array['US','US','US','US','US','US','CA','CA','US','US'])[k.k]] c) d;

create table orders (
  id           int primary key,
  customer_id  int not null references customers,
  store_id     int not null references stores,
  ordered_at   timestamptz not null,
  status       text not null check (status in ('paid', 'shipped', 'delivered', 'refunded', 'cancelled')),
  discount     numeric(10, 2) not null default 0,
  shipping     numeric(10, 2) not null default 0
);

create table order_items (
  order_id    int not null references orders,
  product_id  int not null references products,
  quantity    int not null check (quantity > 0),
  unit_price  numeric(10, 2) not null,
  primary key (order_id, product_id)
);

-- Each lateral mentions n so Postgres draws new random numbers for every row.
-- Busier in spring and late autumn, growing each year.
insert into orders
select n,
  1 + floor(random() * 600)::int,
  s,
  t,
  case when t > now() - interval '5 days' then 'paid'
       when t > now() - interval '12 days' then 'shipped'
       when r < 0.05 then 'refunded'
       when r < 0.08 then 'cancelled'
       else 'delivered' end,
  case when random() < 0.2 then round((5 + random() * 25)::numeric, 0) else 0 end,
  case when s = 1 then 9.00 else 0 end
from generate_series(1, 6000) n,
  lateral (select timestamptz '2023-01-01' + (sqrt(random() + n * 0) * (timestamptz '2026-12-17' - timestamptz '2023-01-01')) t0) a,
  lateral (select case when extract(month from t0) in (4, 5, 11) and random() < 0.3 then t0 - interval '20 days' else t0 end t) b,
  lateral (select case when random() < 0.55 then 1 when t < '2023-09-01' then 2 when t < '2025-04-12' then 2 + floor(random() * 2)::int else 2 + floor(random() * 3)::int end s) c,
  lateral (select random() + n * 0 r) d;

insert into order_items
select o.id, p.id, 1 + floor(random() * random() * 3)::int, p.price
from orders o
cross join lateral (
  select id, price from products
  where active or o.ordered_at < '2025-01-01'
  order by random() + o.id * 0
  limit 1 + floor(random() * 3)::int
) p;

create table staff (
  id          int primary key,
  full_name   text not null,
  email       text not null unique,
  role        text not null,
  store_id    int not null references stores,
  salary      numeric(10, 2) not null,
  hired_on    date not null
);
insert into staff values
  (1,  'Mara Lindqvist',   'mara@trailhead.example',    'Store manager', 2, 74000, '2022-05-01'),
  (2,  'Tomas Okafor',     'tomas@trailhead.example',   'Sales',         2, 46000, '2022-06-01'),
  (3,  'June Nakamura',    'june@trailhead.example',    'Sales',         2, 45500, '2023-03-15'),
  (4,  'Felix Moreau',     'felix@trailhead.example',   'Store manager', 3, 72000, '2023-07-20'),
  (5,  'Ines Santos',      'ines@trailhead.example',    'Sales',         3, 44000, '2023-08-28'),
  (6,  'Odin Larsen',      'odin@trailhead.example',    'Store manager', 4, 70500, '2025-02-10'),
  (7,  'Priya Haddad',     'priya@trailhead.example',   'Sales',         4, 43500, '2025-03-30'),
  (8,  'Leo Brennan',      'leo@trailhead.example',     'Online support', 1, 48000, '2022-03-01'),
  (9,  'Zara Mensah',      'zara@trailhead.example',    'Warehouse',     1, 41000, '2022-09-12'),
  (10, 'Kai Fujita',       'kai@trailhead.example',     'Warehouse',     1, 41500, '2024-01-08');

-- Stock per product and store, named the terse way many older systems are. Notes in Elmu explain it.
create table inv_lvl (
  prod_id     int not null references products,
  str_id      int not null references stores,
  qoh         int not null,
  rop         int not null,
  lst_cnt_dt  date not null,
  primary key (prod_id, str_id)
);
insert into inv_lvl
select p.id, s.id, floor(random() * 60 + p.id * 0)::int, 5 + floor(random() * 10)::int, date '2026-12-17' - floor(random() * 40)::int
from products p cross join stores s where p.active;

-- Comments made in the database show up in Elmu as the first notes.
comment on table orders is 'Every order, online and in stores. Amounts are in US dollars.';
comment on column orders.discount is 'Money off the whole order, in US dollars.';

create index on orders (ordered_at);
create index on orders (customer_id);
create index on order_items (product_id);
analyze;

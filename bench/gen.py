"""Writes a large bucket for measuring Elmu: `python gen.py OUT` for the first version, `python gen.py OUT grow`
for the files added afterwards, `python gen.py OUT fix` for an old file corrected. Sizes come from BENCH_DAYS and BENCH_ROWS (events per day)."""
import os, sys, duckdb

out, step = sys.argv[1], (sys.argv[2] if len(sys.argv) > 2 else "first")
days, rows = int(os.environ.get("BENCH_DAYS", 365)), int(os.environ.get("BENCH_ROWS", 200_000))
c = duckdb.connect()
c.execute("set threads = 4; select setseed(0.42)")
COUNTRIES = ["US", "CA", "MX", "GB", "IE", "FR", "DE", "NL", "BE", "ES", "PT", "IT", "CH", "AT", "SE", "NO", "DK", "FI", "PL", "CZ",
             "JP", "KR", "SG", "AU", "NZ", "IN", "ID", "BR", "AR", "ZA"]
WORDS = ["alpha", "bravo", "cedar", "delta", "ember", "fjord", "grove", "harbor", "indigo", "juniper", "kelp", "lagoon", "maple", "nectar",
         "orchid", "pine", "quartz", "river", "sage", "tundra", "umber", "violet", "willow", "yarrow", "zephyr", "aspen", "birch", "coral",
         "dune", "elm", "fern", "glacier", "heath", "iris", "jade", "kestrel", "lichen", "moss", "nova"]

def events(day):
    path = f"{out}/events/date={day}/part-0.parquet"
    os.makedirs(os.path.dirname(path), exist_ok=True)
    c.execute(f"""copy (select n::bigint + epoch(date '{day}')::bigint * 1000 as event_id,
        (random() * 2000000)::int as user_id,
        timestamp '{day}' + to_microseconds((random() * 86400e6)::bigint) as ts,
        ['view', 'search', 'cart', 'checkout', 'buy', 'refund'][1 + floor(random() * 6)::int] as kind,
        '/p/' || (random() * 500)::int as page,
        {COUNTRIES}[1 + floor(random() * {len(COUNTRIES)})::int] as country,
        ['phone', 'desktop', 'tablet'][1 + floor(random() * 3)::int] as device,
        case when random() < 0.05 then round(random() * 400, 2) else 0 end as amount,
        (random() * 600000)::int as duration_ms,
        substr(md5(random()::varchar), 1, 12) as session
        from range({rows}) t(n)) to '{path}' (format parquet, compression snappy)""")

def sales(store, month):
    path = f"{out}/stores/sales_{store:03d}_{month}.csv"
    os.makedirs(os.path.dirname(path), exist_ok=True)
    c.execute(f"""copy (select date '{month}-01' + (random() * 27)::int as "Date", 'Store {store:03d}' as "Store",
        'SKU-' || (random() * 900)::int as "SKU", 1 + (random() * 6)::int as "Units", round(5 + random() * 300, 2) as "Net (USD)",
        'customer' || (random() * 90000)::int || '@example.com' as "Customer email",
        ['in store', 'pickup', 'delivery'][1 + floor(random() * 3)::int] as "Channel"
        from range(1000)) to '{path}' (header, delimiter ',')""")

def countries(note):
    os.makedirs(f"{out}/ref", exist_ok=True)
    with open(f"{out}/ref/countries.csv", "w") as f:
        f.write("Code,Name,Region\n" + "".join(f"{k},Country {k}{note},Region {i % 5}\n" for i, k in enumerate(COUNTRIES)))

if step == "first":
    from datetime import date, timedelta
    for i in range(days):
        events((date(2025, 1, 1) + timedelta(days=i)).isoformat())
    for store in range(1, 101):
        for m in range(30):
            sales(store, f"{2025 + (m // 12)}-{m % 12 + 1:02d}")
    countries("")
    for w in WORDS:
        with open(f"{out}/ref/{w}.csv", "w") as f:
            f.write("Key,Label,Weight\n" + "".join(f"{w}-{j},{w.title()} {j},{j * 1.5}\n" for j in range(200)))
elif step == "fix":
    # An old monthly file corrected, and the file that could not be read fixed.
    sales(50, "2025-06")
    with open(f"{out}/stores/sales_999_2027-08.csv", "w") as f:
        f.write("Date,Store,SKU,Units,Net (USD),Customer email,Channel\n2027-08-01,Store 999,SKU-1,1,9.5,x@example.com,pickup\n")
else:
    # A new day, ten new monthly files, a changed table, and a file that cannot be read.
    events("2026-01-01")
    for store in range(1, 11):
        sales(store, "2027-07")
    countries(" (renamed)")
    with open(f"{out}/stores/sales_999_2027-08.csv", "wb") as f:
        f.write(b"Date,Store,SKU,Units,Net (USD),Customer email,Channel\n2027-08-01,\xff\xfe\x00,1,1,1,x,\"open\n")
print("written", sum(len(fs) for _, _, fs in os.walk(out)), "files")

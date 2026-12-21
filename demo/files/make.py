"""Writes the demo bucket's files for Trailhead Outfitters. Run again to remake them: python3 demo/files/make.py"""
import csv, json, os, random, zipfile
from datetime import date, timedelta
from xml.sax.saxutils import escape

here = os.path.dirname(os.path.abspath(__file__))
out = os.path.join(here, 'bucket')
rnd = random.Random(7)
STORES = ['Online', 'Boulder flagship', 'Portland', 'Salt Lake City']

def path(name):
    p = os.path.join(out, name)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    return p

# Monthly takings per store, as finance exports them.
with open(path('finance/monthly_revenue_2025.csv'), 'w', newline='') as f:
    w = csv.writer(f)
    w.writerow(['Month', 'Store', 'Orders', 'Revenue (USD)', 'Refunds (USD)'])
    for m in range(1, 13):
        for i, s in enumerate(STORES):
            if s == 'Salt Lake City' and m < 4: continue
            season = 1.5 if m in (6, 7, 8) else 1.25 if m in (11, 12) else 1
            orders = int((260, 140, 95, 60)[i] * season * rnd.uniform(.85, 1.15))
            rev = round(orders * rnd.uniform(118, 146), 2)
            w.writerow([f'2025-{m:02}', s, orders, rev, round(rev * rnd.uniform(.015, .045), 2)])

# Ad campaigns, from the marketing team's sheet.
with open(path('marketing/campaigns.csv'), 'w', newline='') as f:
    w = csv.writer(f)
    w.writerow(['cmp_id', 'name', 'chnl', 'start', 'end', 'spend', 'clicks', 'signups'])
    names = ['Spring thaw', 'Trail running week', 'Summer basecamp', 'Back to school', 'Fall colours', 'Black Friday', 'Gift guide', 'New year, new trail']
    chans = ['search', 'social', 'email', 'video']
    d = date(2025, 3, 1)
    for i, n in enumerate(names):
        for c in rnd.sample(chans, 2):
            spend = rnd.randint(8, 45) * 100
            clicks = int(spend * rnd.uniform(1.2, 3.4))
            w.writerow([f'C{i + 1:02}{c[0].upper()}', n, c, d.isoformat(), (d + timedelta(days=rnd.choice([14, 21, 28]))).isoformat(), spend, clicks, int(clicks * rnd.uniform(.02, .07))])
        d += timedelta(days=rnd.randint(30, 50))

# Stock counts from the warehouse system, as JSON.
skus = ['TN-RIDGE2', 'TN-RIDGE4', 'TN-SOLO', 'BP-DAY22', 'BP-TREK55', 'BP-TREK70', 'BP-HYD12', 'SB-ALP20', 'FW-HIKE-M', 'FW-HIKE-W', 'JK-RAIN-M', 'JK-RAIN-W', 'CK-STOVE', 'LT-HEAD400']
with open(path('warehouse/stock_snapshot.json'), 'w') as f:
    json.dump([{'sku': s, 'location': loc, 'on_hand': rnd.randint(0, 240), 'reserved': rnd.randint(0, 20), 'counted_at': '2026-12-01'}
               for s in skus for loc in ('DEN-1', 'PDX-2')], f, indent=1)

# Support tickets, one JSON object a line. Customer emails are here on purpose: Elmu masks them.
with open(path('support/tickets_2026.jsonl'), 'w') as f:
    topics = ['Late delivery', 'Wrong size', 'Warranty claim', 'Missing part', 'Refund status', 'Product question']
    for i in range(1, 401):
        opened = date(2026, 1, 1) + timedelta(days=rnd.randint(0, 340))
        f.write(json.dumps({'ticket': 9000 + i, 'opened': opened.isoformat(), 'channel': rnd.choice(['email', 'chat', 'phone']),
                            'topic': rnd.choice(topics), 'customer_email': f'customer{rnd.randint(1, 600)}@example.com',
                            'first_reply_min': rnd.randint(3, 600), 'resolved': rnd.random() > .08}) + '\n')

# A budget workbook with two sheets. Written by hand, as Python has no Excel writer of its own.
def xlsx(p, sheets):
    def col(i):
        s = ''
        while True:
            s = chr(65 + i % 26) + s; i = i // 26 - 1
            if i < 0: return s
    def cell(r, c, v):
        ref = f'{col(c)}{r + 1}'
        if isinstance(v, (int, float)): return f'<c r="{ref}"><v>{v}</v></c>'
        return f'<c r="{ref}" t="inlineStr"><is><t>{escape(str(v))}</t></is></c>'
    with zipfile.ZipFile(p, 'w', zipfile.ZIP_DEFLATED) as z:
        names = list(sheets)
        z.writestr('[Content_Types].xml', '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
                   + ''.join(f'<Override PartName="/xl/worksheets/sheet{i + 1}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>' for i in range(len(names))) + '</Types>')
        z.writestr('_rels/.rels', '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>')
        z.writestr('xl/workbook.xml', '<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>'
                   + ''.join(f'<sheet name="{escape(n)}" sheetId="{i + 1}" r:id="rId{i + 1}"/>' for i, n in enumerate(names)) + '</sheets></workbook>')
        z.writestr('xl/_rels/workbook.xml.rels', '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   + ''.join(f'<Relationship Id="rId{i + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i + 1}.xml"/>' for i in range(len(names))) + '</Relationships>')
        for i, n in enumerate(names):
            rows = ''.join(f'<row r="{r + 1}">' + ''.join(cell(r, c, v) for c, v in enumerate(row)) + '</row>' for r, row in enumerate(sheets[n]))
            z.writestr(f'xl/worksheets/sheet{i + 1}.xml', f'<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData></worksheet>')

teams = ['Stores', 'Online', 'Marketing', 'Warehouse', 'Support', 'Office']
xlsx(path('finance/budget_2026.xlsx'), {
    'Budget': [['Team', 'Quarter', 'Planned (USD)', 'Actual (USD)']] + [[t, f'Q{q}', p, round(p * rnd.uniform(.86, 1.12)) if q < 4 else round(p * rnd.uniform(.4, .7))]
               for t in teams for q in range(1, 5) for p in [rnd.randint(30, 160) * 1000]],
    'Headcount': [['Team', 'People', 'Open roles']] + [[t, rnd.randint(3, 40), rnd.randint(0, 4)] for t in teams],
})
# Not readable by Elmu, so it is listed as left out.
with open(path('brand/logo-guidelines.pdf'), 'wb') as f: f.write(b'%PDF-1.4\n% placeholder\n')
print('done')

# Documents, for searching: policies, a support playbook, a board report and an image.
# They hold a few contact details on purpose, which Elmu masks before storing any text.
with open(path('policies/returns-and-refunds.md'), 'w') as f:
    f.write("""# Returns and refunds

Trailhead Outfitters accepts returns of unused gear within 30 days of delivery, with the receipt or order number.
Gear that has been used outdoors can be returned within 30 days only if it failed in normal use.

## Damaged or faulty items

If an item arrives damaged, we replace it free of charge, or refund it in full if it is out of stock. Customers
should send a photo within 7 days of delivery. Shipping for damaged items is always on us.

## How refunds are paid

Refunds go back to the original payment method within 5 business days of the return reaching our warehouse.
Store credit is offered as an alternative and comes with a 10% bonus.

## Exceptions

Final sale items, gift cards and personalised gear cannot be returned. Opened fuel canisters cannot be shipped back.

Questions about a return: returns@trailhead.example or +1 303 555 0142.
""")

with open(path('policies/shipping.html'), 'w') as f:
    f.write("""<!doctype html><html><head><title>Shipping</title><style>body{font:14px sans-serif}</style><script>track()</script></head>
<body><h1>Shipping</h1><p>Orders over <b>$75</b> ship free within the continental US. Standard shipping takes 3 to 5 business days.</p>
<p>Express shipping costs $18 and arrives in 1 to 2 business days when ordered before 1 pm Mountain Time.</p>
<h2>International</h2><p>We ship to Canada and Mexico. Duties are paid by the customer. We do not ship fuel canisters or bear spray abroad.</p></body></html>""")

with open(path('support/escalation-playbook.txt'), 'w') as f:
    f.write("""Support escalation playbook

Tier 1 answers order status, returns and sizing questions. Escalate to Tier 2 when a customer reports a safety
problem with gear, such as a failed carabiner, a leaking stove or a tent pole that snapped.

Safety reports are logged within one hour and the product is pulled from sale while it is checked. The customer gets
a full refund and a prepaid label, whatever the age of the item.

Warranty claims over $500 need a manager's approval. The on-call manager this quarter is Dana Ortiz, dana.ortiz@trailhead.example.
""")

def docx(p, paragraphs):
    body = ''.join(f'<w:p><w:r><w:t xml:space="preserve">{escape(t)}</w:t></w:r></w:p>' for t in paragraphs)
    with zipfile.ZipFile(p, 'w', zipfile.ZIP_DEFLATED) as z:
        z.writestr('[Content_Types].xml', '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')
        z.writestr('_rels/.rels', '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
        z.writestr('word/document.xml', f'<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>')

docx(path('policies/warranty.docx'), [
    'Trailhead lifetime warranty',
    'Tents, packs and sleeping bags made by Trailhead carry a lifetime warranty against defects in materials and workmanship.',
    'The warranty does not cover normal wear, damage from accidents, or repairs made by someone else.',
    'To make a claim, the customer brings the item to any store or sends it in with a short note. We repair it, replace it, or give store credit for its current price.',
])

def pdf(p, lines):
    text = 'BT /F1 12 Tf 72 740 Td 16 TL ' + ' '.join(f'({l.replace("(", "[").replace(")", "]")}) Tj T*' for l in lines) + ' ET'
    objs = ['<< /Type /Catalog /Pages 2 0 R >>', '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
            '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
            f'<< /Length {len(text)} >>\nstream\n{text}\nendstream', '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>']
    out, offsets = b'%PDF-1.4\n', []
    for i, o in enumerate(objs):
        offsets.append(len(out))
        out += f'{i + 1} 0 obj\n{o}\nendobj\n'.encode()
    xref = len(out)
    out += f'xref\n0 {len(objs) + 1}\n0000000000 65535 f \n'.encode() + b''.join(f'{o:010} 00000 n \n'.encode() for o in offsets)
    out += f'trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n'.encode()
    with open(p, 'wb') as f: f.write(out)

pdf(path('reports/board-update-2026-q1.pdf'), [
    'Board update, first quarter 2026',
    'Revenue grew 14% on the same quarter last year, led by online sales and the new Salt Lake City store.',
    'Returns fell to 3.1% of sales after the sizing guide was added to every product page.',
    'Next quarter we open a second Colorado store in Fort Collins and start renting tents and packs.',
    'The main risk is a delay in the summer tent shipment from our supplier.',
])

# A tiny picture: listed, never read.
with open(path('brand/logo-mark.png'), 'wb') as f:
    f.write(bytes.fromhex('89504e470d0a1a0a0000000d4948445200000001000000010806000000'
        '1f15c4890000000d49444154789c6360f8cf000000030101005b0d0a2d0000000049454e44ae426082'))

# Till sales, one file a day, as the stores' tills export them. Elmu puts them in one table, daily_sales,
# with a source_file column naming the day's file.
for d in range(30):
    day = date(2026, 11, 1) + timedelta(days=d)
    with open(path(f'daily-sales/{day.isoformat()}.csv'), 'w', newline='') as f:
        w = csv.writer(f)
        w.writerow(['Date', 'Store', 'SKU', 'Units', 'Net (USD)'])
        for s in STORES:
            for sku in rnd.sample(skus, 5):
                units = rnd.randint(1, 9) * (3 if day.weekday() >= 5 else 1)
                w.writerow([day.isoformat(), s, sku, units, round(units * rnd.uniform(24, 320), 2)])

# Web sessions in Parquet, split into month=YYYY-MM folders, are written by a test that uses DuckDB:
#   cargo test --bin elmu write_demo_parquet -- --ignored

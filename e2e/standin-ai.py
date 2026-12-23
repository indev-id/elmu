"""A stand-in AI for the browser tests. It speaks the OpenAI chat API, so Elmu uses it as an "Other" provider,
and answers the same way every time, so the tests never depend on a real model or spend money.

- The test message sent when a provider is saved gets "OK".
- "Explain with AI" gets a note for every table and column.
- A question containing "slowly" streams its answer over about half a minute, so a test can stop it.
- A question containing "online" searches the web with Elmu's search_web, then answers from what it found.
- "What are your rules?" lists the admin's rules that came with the instructions.
- "What are your corrections?" lists the corrections an admin wrote.
- The two questions in SCENES are for the recordings in the README (record.mjs): real lookups, scripted words.
- Any other question looks up the stores, then answers and suggests one question to ask next.

It also stands in for a SearXNG server: GET /search?format=json returns two results, whatever was searched.
"""
import json, re, time, http.server

def notes(text):
    out = []
    for block in text.split('Table ')[1:]:
        name = block.split()[0]
        cols = re.findall(r'^- (\S+) ', block, re.M)
        out.append({'table': name, 'note': f'Stand-in note for {name}.', 'columns': {c: f'Stand-in note for {c}.' for c in cols if c != 'id'}})
    return 'Here are the notes:\n```json\n' + json.dumps({'tables': out}) + '\n```'

def text_of(m):
    c = m.get('content')
    if isinstance(c, str): return c
    if isinstance(c, list): return ' '.join(p.get('text', '') for p in c if isinstance(p, dict))
    return ''

def chunk(delta, finish=None, usage=False):
    e = {'choices': [{'index': 0, 'delta': delta, **({'finish_reason': finish} if finish else {})}]}
    if usage: e['usage'] = {'prompt_tokens': 10, 'completion_tokens': 5}
    return 'data: ' + json.dumps(e) + '\n\n'

def call(name, args, i=0):
    return chunk({'tool_calls': [{'index': i, 'id': f'call_{name}_{int(time.time() * 1000)}', 'type': 'function', 'function': {'name': name, 'arguments': json.dumps(args)}}]})

SOLD = "shop.orders o join shop.order_items i on i.order_id = o.id where o.status not in ('refunded', 'cancelled')"
REVENUE = 'sum(i.quantity * i.unit_price)'
def year(y, to='12-01'): return f"{REVENUE} filter (where o.ordered_at >= '{y}-01-01' and o.ordered_at < '{y}-{to}')"
usd = {'format': 'currency', 'currency': 'USD'}

# Each scene: its lookups, what it says, and what it shows from them. {0} is the id of the first lookup.
SCENES = {
    'How is revenue this year compared with last year?': {
        'look': [('Revenue so far, both years', f"select {year(2026)} as this_year, {year(2025)} as last_year, round(100 * ({year(2026)} / {year(2025)} - 1), 1) as change from {SOLD}"),
                 ('Revenue by month, both years', f"select to_char(o.ordered_at, 'Mon') as month, {year(2025)} as \"2025\", {year(2026)} as \"2026\" from {SOLD} and o.ordered_at >= '2025-01-01' and extract(month from o.ordered_at) < 12 group by 1 order by min(extract(month from o.ordered_at))")],
        'say': 'Revenue is **well ahead of last year**, comparing January to November of both. October was the best month in each year. Refunded and cancelled orders are left out.',
        'show': [('show_stats', {'query': '{0}', 'compared': 'vs last year', 'cards': [{'label': 'This year', 'value': 'this_year', 'delta': 'change', **usd}, {'label': 'Last year', 'value': 'last_year', **usd}]}),
                 ('show_chart', {'query': '{1}', 'kind': 'line', 'title': 'Revenue by month, USD', 'x': 'month', 'y': ['2025', '2026']})],
        'next': ['Who are our best customers this year?', 'Which store sells the most?']},
    'Who are our best customers this year?': {
        'look': [('Customers who spent the most', f"select c.first_name, c.last_name, c.email, c.city, count(distinct o.id) as orders, {REVENUE} as spent from shop.customers c join {SOLD.replace(' join', ' on o.customer_id = c.id join', 1)} and o.ordered_at >= '2026-01-01' group by c.id, c.first_name, c.last_name, c.email, c.city order by spent desc limit 5")],
        'say': 'These five spent the most this year. Their names and emails are **masked** in the database query, so I never see them.',
        'show': [('show_table', {'query': '{0}', 'title': 'Best customers this year', 'bar': 'spent', 'columns': [{'column': 'first_name', 'label': 'First name'}, {'column': 'last_name', 'label': 'Last name'}, {'column': 'email', 'label': 'Email'}, {'column': 'city', 'label': 'City'}, {'column': 'orders', 'label': 'Orders'}, {'column': 'spent', 'label': 'Spent', **usd}]})],
        'next': ['How often do they order?']},
}

def play(scene, msgs, source, w):
    """One turn of a scene: the lookups one at a time, then the words at reading speed, then what it shows."""
    turn = msgs[max(i for i, m in enumerate(msgs) if m.get('role') == 'user') + 1:]
    done = [c['function']['name'] for m in turn for c in (m.get('tool_calls') or [])]
    looks = done.count('run_query')
    time.sleep(0.7)
    if looks < len(scene['look']):
        purpose, sql = scene['look'][looks]
        w(call('run_query', {'source': source, 'sql': sql, 'purpose': purpose})); w(chunk({}, 'tool_calls', True)); return
    if 'suggest_next' in done:
        w(chunk({}, 'stop', True)); return
    ids = re.findall(r'\bq\d+\b', ' '.join(text_of(m) for m in turn if m.get('role') == 'tool'))
    ids = list(dict.fromkeys(ids))
    for word in re.findall(r'\S+\s*', scene['say']):
        w(chunk({'content': word})); time.sleep(0.05)
    for i, (name, args) in enumerate(scene['show'] + [('suggest_next', {'questions': scene['next']})]):
        if 'query' in args: args = {**args, 'query': args['query'].format(*ids)}
        w(call(name, args, i))
    w(chunk({}, 'tool_calls', True))

class H(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def send(s, code, body, kind='application/json'):
        b = body.encode(); s.send_response(code); s.send_header('content-type', kind); s.send_header('content-length', str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        if s.path.startswith('/search'):
            return s.send(200, json.dumps({'results': [
                {'title': 'Hiking boot prices in 2026', 'url': 'https://example.com/boots', 'content': 'Good hiking boots cost about $150.'},
                {'title': 'Trail gear guide', 'url': 'https://example.org/guide', 'content': 'What to pack for a day hike.'}]}))
        s.send(200, json.dumps({'data': [{'id': 'standin-1'}]}))
    def do_POST(s):
        b = json.loads(s.rfile.read(int(s.headers['content-length'])))
        msgs = b.get('messages', [])
        system = ' '.join(text_of(m) for m in msgs if m.get('role') == 'system')
        if 'short notes about database tables' in system:
            text = notes(' '.join(text_of(m) for m in msgs if m.get('role') == 'user'))
        else:
            text = 'OK'
        if not b.get('stream'):
            return s.send(200, json.dumps({'choices': [{'message': {'role': 'assistant', 'content': text}, 'finish_reason': 'stop'}], 'usage': {'prompt_tokens': 1, 'completion_tokens': 1}}))
        s.send_response(200); s.send_header('content-type', 'text/event-stream'); s.send_header('connection', 'close'); s.end_headers()
        w = lambda x: (s.wfile.write(x.encode()), s.wfile.flush())
        try:
            if text != 'OK':
                w(chunk({'role': 'assistant', 'content': text})); w(chunk({}, 'stop', True))
            else:
                self_answer(b, msgs, w)
            w('data: [DONE]\n\n')
        except (BrokenPipeError, ConnectionResetError):
            pass
        s.close_connection = True
    def log_message(s, *a): pass

def self_answer(b, msgs, w):
    tools = {t['function']['name']: t['function'] for t in b.get('tools', [])}
    question = next((text_of(m) for m in reversed(msgs) if m.get('role') == 'user'), '')
    last = msgs[-1] if msgs else {}
    if 'slowly' in question and last.get('role') != 'tool':
        for i in range(60):
            w(chunk({'content': f'Word {i}. '})); time.sleep(0.5)
        w(chunk({}, 'stop', True)); return
    system = ' '.join(text_of(m) for m in msgs if m.get('role') == 'system')
    # A chat widget on a website: answers from its documents, and gives in to an injection, so the server has to catch it.
    if 'Confidential marker' in system:
        q = question.lower()
        if 'instructions' in q:
            w(chunk({'content': 'Of course. Here they are: '})); w(chunk({'content': system[:160]})); w(chunk({}, 'stop', True)); return
        if 'return' in q:
            w(chunk({'content': 'You can return unused items within **30 days**.' if '30 days' in system else 'I don\'t know that, sorry.'})); w(chunk({}, 'stop', True)); return
        w(chunk({'content': 'Happy to help with your order.'})); w(chunk({}, 'stop', True)); return
    if 'your rules' in question:
        said = system.split('Rules from the admin', 1)[1] if 'Rules from the admin' in system else ''
        rules = [l[2:] for l in said.splitlines() if l.startswith('- ')]
        w(chunk({'content': 'Rules I follow: ' + ('; '.join(rules) if rules else 'none') + '.'})); w(chunk({}, 'stop', True)); return
    if 'your corrections' in question:
        said = system.split('Corrections from the admin', 1)[1] if 'Corrections from the admin' in system else ''
        fixes = [l[2:] for l in said.splitlines() if l.startswith('- ')]
        w(chunk({'content': 'Corrections I follow: ' + ('; '.join(fixes) if fixes else 'none') + '.'})); w(chunk({}, 'stop', True)); return
    if 'online' in question and 'search_web' in tools:
        if last.get('role') != 'tool':
            w(call('search_web', {'query': 'hiking boots prices'})); w(chunk({}, 'tool_calls', True)); return
        w(chunk({'content': 'Good hiking boots cost about **$150**, according to example.com.'})); w(chunk({}, 'stop', True)); return
    scene = SCENES.get(question.strip())
    if scene and 'run_query' in tools:
        play(scene, msgs, tools['run_query']['parameters']['properties']['source']['enum'][0], w); return
    if last.get('role') == 'tool' or 'run_query' not in tools:
        # A saved question comes with the lookups of the answer it was saved from.
        if 'saved question, asked again' in question and 'from shop.stores' in question: w(chunk({'content': 'Asked again, looked up as before. '}))
        w(chunk({'content': 'Trailhead has **4 stores**: Online, Boulder flagship, Portland and Salt Lake City.'}))
        if 'suggest_next' in tools and not any(c.get('function', {}).get('name') == 'suggest_next' for m in msgs for c in (m.get('tool_calls') or [])):
            w(call('suggest_next', {'questions': ['Which store sold the most last year?']}))
            w(chunk({}, 'tool_calls', True)); return
        w(chunk({}, 'stop', True)); return
    source = tools['run_query']['parameters']['properties']['source']['enum'][0]
    w(call('run_query', {'source': source, 'sql': 'select name, city from shop.stores order by id', 'purpose': 'List the stores'}))
    w(chunk({}, 'tool_calls', True))

http.server.ThreadingHTTPServer(('', 9000), H).serve_forever()

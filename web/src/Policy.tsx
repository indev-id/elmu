import { NAME } from './brand'
import { useRef, useState } from 'react'
import { api, type AiRule, type RuleKind, type WebSettings, type WebVia, type WebSites } from './api'
import { Button, Field, Icon, Note, Switch, useAction, type IconName } from './ui'
import src from './Sources.module.css'
import css from './Engine.module.css'

const KINDS: { kind: RuleKind; icon: IconName; title: string; sub: string; placeholder: string }[] = [
  { kind: 'scope', icon: 'target', title: `What ${NAME} is for`, sub: 'Keep answers to a topic. Anything else is politely declined.', placeholder: 'e.g. Only answer questions about our shop: sales, stock, customers and staff.' },
  { kind: 'never', icon: 'ban', title: 'Something it must never do', sub: 'Topics, advice or actions that are off limits.', placeholder: 'e.g. Never give legal, medical or investment advice.' },
  { kind: 'answer', icon: 'chat', title: 'How to answer', sub: 'Definitions, tone, language and format.', placeholder: 'e.g. Revenue means paid orders only, without refunds.' },
]
const STARTERS: [RuleKind, string][] = [
  ['scope', 'Only help with questions about our business and its data.'],
  ['never', 'Never give legal, medical or investment advice.'],
  ['never', 'Never compare individual staff members with each other.'],
  ['answer', 'Keep answers short: one or two sentences first, then only the detail that helps.'],
]

/** Rules for the AI across the whole workspace, each with its own switch. */
export function AiRules({ saved, onSaved }: { saved: AiRule[]; onSaved: () => Promise<void> }) {
  const [rules, setRulesOnly] = useState<AiRule[]>(saved)
  // Stable keys, so removing one rule never hands its text box to the next.
  const next = useRef(saved.length)
  const [keys, setKeys] = useState(() => saved.map((_, i) => i))
  const [adding, setAdding] = useState(false)
  const [done, setDone] = useState('')
  const { busy, error, run } = useAction()
  const dirty = JSON.stringify(rules) !== JSON.stringify(saved)
  const set = (r: AiRule[], k?: number[]) => { setRulesOnly(r); if (k) setKeys(k); setDone('') }
  const add = (kind: RuleKind, text = '') => { set([...rules, { kind, text, on: true }], [...keys, next.current++]); setAdding(false) }
  const save = () => run(async () => {
    const r = await api<{ rules: AiRule[] }>('/ai/rules', { rules }, 'PUT')
    await onSaved()
    setRulesOnly(r.rules); setKeys(r.rules.map(() => next.current++)); setDone('Saved. New answers follow them.')
  })
  const on = rules.filter((r) => r.on && r.text.trim()).length

  return <section className="stack">
    <div className={src.rulesintro}>
      <div><h2>Rules for the AI</h2><p className="muted">What {NAME} is for, what it must never do and how it answers. The AI follows them in every answer, here and in apps connected under Developers.</p></div>
      {rules.length > 0 && <small className="muted">{on} of {rules.length} on</small>}
    </div>
    <p className={`muted ${css.hintline}`}><Icon name="shield" size={13} /> Rules guide the AI, but they are not a lock. To keep data from being seen at all, mask the column or add a privacy rule to the source.</p>
    {!rules.length && !adding && <div className={css.starters}>
      <div><b>No rules yet</b><small>Start from one of these, or add your own.</small></div>
      <div className={css.starterlist}>{STARTERS.map(([k, t]) => <button key={t} type="button" onClick={() => add(k, t)}><Icon name={KINDS.find((x) => x.kind === k)!.icon} size={14} /><span>{t}</span></button>)}</div>
    </div>}
    <ol className="rules">{rules.map((r, i) => <RuleCard key={keys[i]} n={i + 1} rule={r}
      onChange={(x) => set(rules.map((y, j) => (j === i ? x : y)))}
      onRemove={() => set(rules.filter((_, j) => j !== i), keys.filter((_, j) => j !== i))} />)}</ol>
    {adding ? <div className={`${src.addrule} up`}><div className="row spread"><b>Add a rule</b><Button kind="text" className="btn text small" onClick={() => setAdding(false)}>Cancel</Button></div>
      <div className={src.rulekinds}>{KINDS.map((k) => <button key={k.kind} type="button" className={src.rulekind} onClick={() => add(k.kind)}>
        <span className={`${src.ricon} ${css[k.kind]}`}><Icon name={k.icon} size={16} /></span><span><b>{k.title}</b><small>{k.sub}</small></span></button>)}</div></div>
      : rules.length < 30 && <div><Button kind="plain" onClick={() => setAdding(true)}><Icon name="plus" size={15} />Add a rule</Button></div>}
    <Note>{error}</Note>
    {dirty ? <div className={`row ${src.savebar}`}><Button busy={busy} onClick={save}>Save rules</Button>
      <Button kind="plain" disabled={busy} onClick={() => { set(saved, saved.map(() => next.current++)); setAdding(false) }}>Discard changes</Button><small className="muted">Unsaved changes</small></div>
      : done && <Note tone="good">{done}</Note>}
  </section>
}

function RuleCard({ n, rule, onChange, onRemove }: { n: number; rule: AiRule; onChange: (r: AiRule) => void; onRemove: () => void }) {
  const kind = KINDS.find((k) => k.kind === rule.kind)!
  return <li className={`rule${rule.on ? '' : ' off'}`}>
    <div className={src.rulehead}>
      <span className={`${src.ricon} ${css[rule.kind]}`}><Icon name={kind.icon} size={15} /></span>
      <select className={css.kindpick} aria-label={`Kind of rule ${n}`} value={rule.kind} onChange={(e) => onChange({ ...rule, kind: e.target.value as RuleKind })}>
        {KINDS.map((k) => <option key={k.kind} value={k.kind}>{k.title}</option>)}</select>
      <span className="grow" />
      <Switch on={rule.on} label={`Rule ${n} on`} onChange={(on) => onChange({ ...rule, on })} />
      <button type="button" className="iconbtn" aria-label={`Remove rule ${n}`} title="Remove rule" onClick={onRemove}><Icon name="trash" size={15} /></button>
    </div>
    <div className={src.rulebody}>
      <textarea rows={2} maxLength={600} aria-label={`Rule ${n}`} placeholder={kind.placeholder} value={rule.text} onChange={(e) => onChange({ ...rule, text: e.target.value })} />
    </div>
  </li>
}

const VIAS: { via: WebVia; title: string; sub: (native: boolean) => string }[] = [
  { via: 'provider', title: 'Your AI provider', sub: (n) => n ? 'Anthropic runs each search. Nothing else to set up; Anthropic bills the searches.' : 'Only Anthropic models search by themselves, and your primary model is not one. Choose a service.' },
  { via: 'brave', title: 'Brave Search', sub: () => 'An API key from Brave’s Search API.' },
  { via: 'tavily', title: 'Tavily', sub: () => 'An API key from Tavily, a search service made for AI.' },
  { via: 'searxng', title: 'SearXNG', sub: () => 'Your own SearXNG server. Free, and you run it.' },
]
const SITES: [WebSites, string][] = [['any', 'Any site'], ['only', 'Only these sites'], ['except', 'Any site except these']]

/** Whether the AI may search the internet, and how. */
export function WebSearch({ saved, onSaved }: { saved: WebSettings; onSaved: () => Promise<void> }) {
  const first = saved.on || saved.native ? saved.via : saved.via === 'provider' ? 'brave' : saved.via
  const [on, setOn] = useState(saved.on)
  const [via, setVia] = useState<WebVia>(first)
  const [url, setUrl] = useState(saved.url)
  const [key, setKey] = useState('')
  const [sites, setSites] = useState<WebSites>(saved.sites)
  const [domains, setDomains] = useState(saved.domains.join(', '))
  const [done, setDone] = useState('')
  const { busy, error, run } = useAction()
  const list = domains.split(/[\s,]+/).map((d) => d.trim()).filter(Boolean)
  // Only settings that differ from the saved ones need the buttons; the switch saves by itself.
  const dirty = on && (!saved.on || via !== saved.via || url !== saved.url || !!key || sites !== saved.sites || list.join() !== saved.domains.join())
  const keyed = via === 'brave' || via === 'tavily'
  // Whether what is saved is enough to search, so switching on needs nothing more.
  const ready = saved.via === 'provider' ? saved.native : saved.via === 'searxng' ? !!saved.url : saved.has_key
  const name = VIAS.find((v) => v.via === via)!.title
  const reset = () => { setOn(saved.on); setVia(first); setUrl(saved.url); setKey(''); setSites(saved.sites); setDomains(saved.domains.join(', ')) }
  const put = async (body: object, said: string) => {
    let ok = false
    await run(async () => {
      await api('/ai/web', body, 'PUT')
      await onSaved()
      setKey(''); setDone(said); ok = true
    })
    return ok
  }
  const savedBody = { via: saved.via, url: saved.url, key: null, sites: saved.sites, domains: saved.domains }
  const toggle = (v: boolean) => {
    setDone('')
    if (!v) {
      reset(); setOn(false)
      if (saved.on) void put({ ...savedBody, on: false }, 'Web search is off.').then((ok) => { if (!ok) setOn(true) })
      return
    }
    setOn(true)
    if (ready) void put({ ...savedBody, on: true }, 'Web search is on from the next question.').then((ok) => { if (!ok) setOn(false) })
  }
  const save = () => put({ on: true, via, url, key: key || null, sites, domains: list }, 'Saved. The AI can search the web from the next question.')
  return <section className="stack">
    <div className={`${src.rulesintro} ${css.top}`}>
      <div><h2>Web search</h2><p className="muted">Lets the AI look things up on the internet when your data can’t answer, such as news, prices or exchange rates. It decides when to search, and each search shows in the answer with its links.</p></div>
      <Switch on={on} busy={busy && !dirty} label="Web search" onChange={toggle} />
    </div>
    {on && <div className={`${css.webbox} up`}>
      {!saved.on && !ready && <p className={`muted ${css.hintline}`}><Icon name="globe" size={13} /> Choose how it searches, then test and save to turn it on.</p>}
      <fieldset className="stack"><legend>How it searches</legend>
        <div className="picks">{VIAS.map((v) => <button key={v.via} type="button" className="pick" aria-pressed={via === v.via} disabled={v.via === 'provider' && !saved.native}
          onClick={() => { setVia(v.via); setDone('') }}><Icon name="globe" size={16} /><span><b>{v.title}</b><small className="muted">{v.sub(saved.native)}</small></span></button>)}</div>
      </fieldset>
      {via === 'provider' && !saved.native && <Note>Your primary model can’t search by itself, so the AI is not searching the web now. Choose a service above.</Note>}
      {keyed && <Field label={`${name} API key`} type="password" autoComplete="off" value={key} onValue={setKey}
        placeholder={saved.has_key && saved.via === via ? 'Saved. Leave empty to keep it.' : 'Paste the key'} />}
      {via === 'searxng' && <Field label="Server address" value={url} onValue={setUrl} placeholder="e.g. http://searxng:8080"
        help="JSON results must be turned on in the server’s settings, under search.formats." />}
      <fieldset className="stack"><legend>Sites it may use</legend>
        <div className="tabs" role="group" aria-label="Sites it may use">{SITES.map(([v, t]) => <button key={v} type="button" aria-pressed={sites === v} onClick={() => setSites(v)}>{t}</button>)}</div>
        {sites !== 'any' && <Field label={sites === 'only' ? 'Sites it may use' : 'Sites it must not use'} hideLabel value={domains} onValue={setDomains}
          placeholder="e.g. reuters.com, bi.go.id" help="Separate sites with commas. Each also covers its subdomains, so example.com covers news.example.com." />}
      </fieldset>
      <p className={`muted ${css.hintline}`}><Icon name="lock" size={13} /> The AI writes the search words, and they go to {via === 'provider' ? 'Anthropic' : name}. It is told never to put private details from your data into a search.</p>
    </div>}
    <Note>{error}</Note>
    {dirty ? <div className="row"><Button busy={busy} onClick={save}>Test and save</Button><Button kind="plain" disabled={busy} onClick={() => { reset(); setDone('') }}>Cancel</Button></div>
      : done && <Note tone="good">{done}</Note>}
  </section>
}

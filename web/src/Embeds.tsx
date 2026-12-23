import { NAME } from './brand'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { api, type SourceRow } from './api'
import { SourceLogo, squareLogo } from './catalog'
import { Chart } from './Chart'
import css from './Embeds.module.css'
import { Markdown } from './Markdown'
import { Drawer, since } from './People'
import { Button, CodeBox, ConfirmButton, Copy, Icon, Link, Menu, Note, Pick, Skeleton, Switch, TypeToConfirm, go, useAction, useLoad, type IconName } from './ui'
import { NiceTable, StatCards } from './Views'
import { Mark, Widget, type Look } from './widget/Widget'

type Tone = { style: 'friendly' | 'professional' | 'concise' | 'playful'; notes: string }
type Limits = { per_visitor_hour: number; per_day: number; max_chars: number }
type Doc = { id: string; title: string; kind: 'written' | 'file'; file_name: string | null; active: boolean; size: number; updated_at: string }
type Embed = {
  id: string; key: string; name: string; active: boolean; look: Look; purpose: string; tone: Tone; source_ids: string[]
  web: boolean; uploads: boolean; records: boolean; access: 'public' | 'verified'; has_secret: boolean; origins: string[]; limits: Limits
  web_ready: boolean; url: string; docs: Doc[]
}
type Row = { id: string; key: string; name: string; active: boolean; origins: string[]; access: string; sources: number; docs: number; chats: number; today: number; look: { color: string; title: string; logo: string; shape: string } }
type Settings = Omit<Embed, 'id' | 'key' | 'has_secret' | 'web_ready' | 'url' | 'docs'>
type ChatRow = { id: string; title: string; verified: boolean; preview: boolean; name: string | null; created_at: string; updated_at: string; questions: number; trouble: boolean }

const pick = (e: Embed): Settings => ({ name: e.name, active: e.active, look: e.look, purpose: e.purpose, tone: e.tone, source_ids: e.source_ids, web: e.web, uploads: e.uploads, records: e.records, access: e.access, origins: e.origins, limits: e.limits })

/** Developers → Chat embed. */
export function Embeds({ path }: { path: string }) {
  const id = path.split('/')[3]
  return id ? <Editor key={id} id={id} /> : <List />
}

function List() {
  const list = useLoad(() => api<Row[]>('/embeds'), 'embeds')
  const [name, setName] = useState('')
  const [adding, setAdding] = useState(false)
  const act = useAction()
  if (!list.data) return list.error ? <Note>{list.error}</Note> : <Skeleton kind="cards" />
  const create = () => act.run(async () => { const e = await api<Embed>('/embeds', { name }); go(`/developers/embed/${e.id}`) })
  return <>
    <section className={css.hero}>
      <div className={css.heroart} aria-hidden><span className={css.page}><i /><i /><i /></span><span className={css.bubble}><Icon name="chat" size={18} /></span></div>
      <div className="stack tight">
        <h2>Put an AI assistant on your website</h2>
        <p className="muted">Add a chat button to any site, such as a help centre or an internal tool. It answers from the documents you give it and, if you choose, from your data. It only shows on the websites you allow, and it uses your AI engine.</p>
      </div>
    </section>
    <section className={css.section}>
      <div className="row spread"><div><h3>Your chat widgets</h3><p className="muted">Each widget has its own look, knowledge and rules.</p></div>
        {!adding && list.data.length > 0 && <Button onClick={() => setAdding(true)}><Icon name="plus" size={15} />New widget</Button>}</div>
      {(adding || !list.data.length) && <form className={css.newrow} onSubmit={(e) => { e.preventDefault(); create() }}>
        <label className="sr" htmlFor="embed-name">Widget name</label>
        <input id="embed-name" autoFocus={adding} value={name} onChange={(e) => setName(e.target.value)} placeholder="e.g. Help centre, or Staff helper" maxLength={60} />
        <Button type="submit" busy={act.busy} disabled={!name.trim()}>Create widget</Button>
        {adding && <Button kind="plain" type="button" onClick={() => setAdding(false)}>Cancel</Button>}
      </form>}
      <Note>{act.error}</Note>
      {list.data.length > 0 && <ul className={css.cards}>{list.data.map((w) => {
        const state = !w.origins.length ? ['Needs a website', 'warn'] : w.active ? ['Live', 'good'] : ['Off', 'off']
        return <li key={w.id}><Link to={`/developers/embed/${w.id}`} className={css.card}>
          <span className={css.swatch} style={{ background: w.look.color }}><Mark look={w.look} size={22} /></span>
          <span className="grow"><b>{w.name}</b><small>{w.origins.length ? w.origins.map((o) => o.replace(/^https?:\/\//, '')).slice(0, 2).join(', ') + (w.origins.length > 2 ? ` and ${w.origins.length - 2} more` : '') : 'No websites allowed yet'}</small></span>
          <span className={css.cardfacts}>
            <span title="Questions in the last 24 hours"><Icon name="chat" size={13} />{w.today} today</span>
            <span title="Documents it can use"><Icon name="file" size={13} />{w.docs}</span>
            <span title={w.access === 'verified' ? 'Signed-in visitors only' : 'Anyone on the website'}><Icon name={w.access === 'verified' ? 'lock' : 'globe'} size={13} />{w.access === 'verified' ? 'Signed in' : 'Public'}</span>
          </span>
          <span className={`${css.state} ${css[state[1]!]}`}>{state[0]}</span>
        </Link></li>
      })}</ul>}
    </section>
  </>
}

const TABS: [string, string, IconName][] = [['look', 'Look', 'image'], ['answers', 'Answers', 'spark'], ['knowledge', 'Knowledge', 'file'], ['access', 'Access', 'shield'], ['install', 'Install', 'code'], ['chats', 'Conversations', 'chat']]

function Editor({ id }: { id: string }) {
  const one = useLoad(() => api<Embed>(`/embeds/${id}`), `embed:${id}`)
  const sources = useLoad(() => api<SourceRow[]>('/sources'), 'sources')
  const [draft, setDraft] = useState<Settings>()
  const [tab, setTab] = useState(() => new URLSearchParams(location.search).get('tab') ?? 'look')
  const [removing, setRemoving] = useState(false)
  const [saved, setSaved] = useState('')
  const act = useAction()
  const gone = useAction()
  const [tries, setTries] = useState(0)
  // New data from the server, such as after adding a document, replaces the draft only when nothing is unsaved.
  const base = useRef('')
  useEffect(() => {
    if (!one.data) return
    const fresh = pick(one.data)
    setDraft((d) => (!d || JSON.stringify(d) === base.current ? fresh : d))
    base.current = JSON.stringify(fresh)
  }, [one.data])
  const unsaved = !!one.data && !!draft && JSON.stringify(pick(one.data)) !== JSON.stringify(draft)
  useEffect(() => {
    if (!unsaved) return
    const stay = (ev: BeforeUnloadEvent) => { ev.preventDefault() }
    addEventListener('beforeunload', stay)
    return () => removeEventListener('beforeunload', stay)
  }, [unsaved])
  if (!one.data || !draft) return one.error ? <><Link to="/developers/embed" className="linkish"><Icon name="arrow" size={14} />Chat embed</Link><Note>{one.error}</Note></> : <Skeleton kind="page" />
  const e = one.data
  const dirty = JSON.stringify(pick(e)) !== JSON.stringify(draft)
  const set = (p: Partial<Settings>) => { setDraft({ ...draft, ...p }); setSaved('') }
  const look = (p: Partial<Look>) => set({ look: { ...draft.look, ...p } })
  const save = (next = draft) => act.run(async () => {
    const got = await api<Embed>(`/embeds/${id}`, next, 'PUT')
    base.current = JSON.stringify(pick(got))
    one.setData(got); setDraft(pick(got)); setTries((n) => n + 1)
    setSaved('Saved. The widget uses these settings from the next question.')
  })
  // The switch saves straight away. Other unsaved changes stay unsaved, as they were.
  const live = (on: boolean) => act.run(async () => {
    const got = await api<Embed>(`/embeds/${id}`, { ...pick(e), active: on }, 'PUT')
    base.current = JSON.stringify(pick(got))
    one.setData(got); setDraft((d) => (d ? { ...d, active: got.active } : pick(got))); setTries((n) => n + 1)
    setSaved('')
  })
  const choose = (t: string) => { setTab(t); history.replaceState(null, '', `/developers/embed/${id}?tab=${t}`) }

  return <div className={css.editor}>
    <div className={css.crumbs}><Link to="/developers/embed" className="linkish"><Icon name="arrow" size={14} />Chat embed</Link></div>
    <header className={css.edhead}>
      <span className={css.swatch} style={{ background: draft.look.color }}><Mark look={draft.look} size={22} /></span>
      <input className={css.title} aria-label="Widget name" value={draft.name} maxLength={60} onChange={(ev) => set({ name: ev.target.value })} />
      <Switch on={draft.active} onChange={live} label={draft.active ? 'Live' : 'Off'} busy={act.busy}>{draft.active ? 'Live' : 'Off'}</Switch>
      <Menu label="More" className={css.more} closeOnPick button={<Icon name="more" size={18} />}><button type="button" className="danger" onClick={() => setRemoving(true)}><Icon name="trash" size={15} />Remove widget</button></Menu>
    </header>
    {!(tab === 'look' || tab === 'answers' || tab === 'access') && <Note>{act.error}</Note>}
    {!draft.origins.length && <div className={`hintbox warn ${css.needsite}`}><Icon name="shield" size={15} /><span className="grow">The widget won’t show anywhere until you allow at least one website.</span>
      {tab !== 'access' && <button type="button" className="btn plain small" onClick={() => choose('access')}>Allow a website</button>}</div>}

    <div className="tabs pagetabs" role="tablist" aria-label="Widget settings">{TABS.map(([t, label, icon]) =>
      <button key={t} type="button" role="tab" aria-selected={tab === t} onClick={() => choose(t)}><Icon name={icon} size={14} />{label}{t === 'knowledge' && e.docs.length > 0 && <span className={css.count}>{e.docs.length}</span>}</button>)}</div>

    <div className={tab === 'look' || tab === 'answers' ? css.split : undefined}>
      <div className={css.form}>
        {tab === 'look' && <LookTab look={draft.look} set={look} />}
        {tab === 'answers' && <AnswersTab d={draft} set={set} sources={sources.data ?? []} webReady={e.web_ready} />}
        {tab === 'knowledge' && <Knowledge e={e} reload={one.load} />}
        {tab === 'access' && <AccessTab e={e} d={draft} set={set} />}
        {tab === 'install' && <Install e={e} />}
        {tab === 'chats' && <Conversations id={id} />}
        {(tab === 'look' || tab === 'answers' || tab === 'access') && <>
          <Note>{act.error}</Note>
          {dirty ? <div className={`row ${css.savebar}`}><Button busy={act.busy} onClick={() => save()}>Save changes</Button>
            <Button kind="plain" disabled={act.busy} onClick={() => { setDraft(pick(e)); act.setError('') }}>Discard changes</Button><small className="muted">Unsaved changes</small></div>
            : saved && <Note tone="good">{saved}</Note>}
        </>}
      </div>
      {(tab === 'look' || tab === 'answers') && <aside className={css.previewside}><Preview e={e} look={draft.look} dirty={dirty} tries={tries} /></aside>}
    </div>

    {removing && <TypeToConfirm title={`Remove ${e.name}?`} name={e.name} action="Remove widget" busy={gone.busy} error={gone.error}
      onClose={() => setRemoving(false)} onConfirm={() => gone.run(async () => { await api(`/embeds/${id}`, { name: e.name }, 'DELETE'); go('/developers/embed') })}>
      <p>The chat disappears from every website at once, and its documents and conversations are deleted. This can’t be undone.</p>
    </TypeToConfirm>}
  </div>
}

function Section({ title, sub, children }: { title: string; sub?: ReactNode; children: ReactNode }) {
  return <section className={css.block}><div><h3>{title}</h3>{sub && <p className="muted">{sub}</p>}</div>{children}</section>
}
function Text({ label, value, onValue, help, max, area, placeholder }: { label: string; value: string; onValue: (v: string) => void; help?: string; max: number; area?: boolean; placeholder?: string }) {
  const at = useRef(`f${Math.random().toString(36).slice(2)}`).current
  return <div className="field wide"><label htmlFor={at}>{label}</label>
    {area ? <textarea id={at} value={value} maxLength={max} rows={3} placeholder={placeholder} onChange={(e) => onValue(e.target.value)} /> : <input id={at} value={value} maxLength={max} placeholder={placeholder} onChange={(e) => onValue(e.target.value)} />}
    {help && <small>{help}</small>}</div>
}

const COLORS = ['#4f1787', '#5b2bd9', '#1f6feb', '#0f8a6c', '#e8590c', '#d6336c', '#14101c']
function LookTab({ look, set }: { look: Look; set: (p: Partial<Look>) => void }) {
  const [problem, setProblem] = useState('')
  const hex = /^#[0-9a-f]{6}$/i.test(look.color)
  return <>
    <Section title="Words" sub="What visitors see when they open the chat.">
      <div className="row"><Text label="Title" value={look.title} onValue={(v) => set({ title: v })} max={40} placeholder="e.g. Ask Lumen" />
        <Text label="Line under the title" value={look.subtitle} onValue={(v) => set({ subtitle: v })} max={80} placeholder="e.g. Usually answers in seconds" /></div>
      <Text area label="First message" value={look.greeting} onValue={(v) => set({ greeting: v })} max={600} placeholder="e.g. Hi! Ask me about orders, delivery or returns." help="Shown as the assistant’s first message. Signed-in visitors are greeted by name." />
      <Text label="Placeholder in the box" value={look.placeholder} onValue={(v) => set({ placeholder: v })} max={60} placeholder="e.g. Ask about your order…" />
      <div className="field wide"><label>Questions to start with</label>
        <div className="stack tight">{look.starters.map((s, i) => <div key={i} className="row"><input aria-label={`Starting question ${i + 1}`} value={s} maxLength={80} onChange={(e) => set({ starters: look.starters.map((x, j) => (j === i ? e.target.value : x)) })} />
          <button type="button" className="btn text small" aria-label={`Remove starting question ${i + 1}`} onClick={() => set({ starters: look.starters.filter((_, j) => j !== i) })}><Icon name="x" size={14} /></button></div>)}
          {look.starters.length < 4 && <button type="button" className="linkish" onClick={() => set({ starters: [...look.starters, ''] })}><Icon name="plus" size={14} />Add a question</button>}</div>
        <small>Up to four. A visitor can ask one with a click.</small></div>
    </Section>
    <Section title="Colour and shape">
      <div className="field wide"><label htmlFor="w-color">Brand colour</label>
        <div className={css.colors}>
          <input type="color" aria-label="Pick a colour" value={hex ? look.color : '#4f1787'} onChange={(e) => set({ color: e.target.value })} />
          <input id="w-color" className={`mono ${css.hex}`} value={look.color} maxLength={7} onChange={(e) => set({ color: e.target.value.trim() })} aria-invalid={!hex} />
          {COLORS.map((c) => <button key={c} type="button" className={css.dot} style={{ background: c }} aria-label={`Use ${c}`} aria-pressed={look.color.toLowerCase() === c} onClick={() => set({ color: c })} />)}
        </div>
        {!hex && <small className={css.bad}>Give the colour as a hex code, such as #5b2bd9.</small>}</div>
      <div className="field wide"><label>Corners</label><div className={css.picks}>
        {(['rounded', 'soft', 'square'] as const).map((s) => <Pick key={s} on={look.shape === s} onPick={() => set({ shape: s })} title={s === 'rounded' ? 'Rounded' : s === 'soft' ? 'Soft' : 'Square'} sub={s === 'rounded' ? 'Round button, round corners' : s === 'soft' ? 'Gently rounded' : 'Crisp edges'}
          art={<span className={css.shapeart} style={{ borderRadius: s === 'rounded' ? 999 : s === 'soft' ? 8 : 2 }} />} />)}</div></div>
      <div className="row">
        <div className="field"><label>Corner of the page</label><div className="tabs" role="group" aria-label="Corner of the page">{(['left', 'right'] as const).map((p) => <button key={p} type="button" aria-pressed={look.position === p} onClick={() => set({ position: p })}>{p === 'left' ? 'Bottom left' : 'Bottom right'}</button>)}</div></div>
        <div className="field"><label>Light or dark</label><div className="tabs" role="group" aria-label="Light or dark">{(['light', 'dark', 'auto'] as const).map((t) => <button key={t} type="button" aria-pressed={look.theme === t} onClick={() => set({ theme: t })}>{t === 'auto' ? 'Follow the device' : t === 'light' ? 'Light' : 'Dark'}</button>)}</div></div>
      </div>
    </Section>
    <Section title="Button and logo">
      <div className="field wide"><label>Chat button</label><div className="tabs" role="group" aria-label="Chat button">
        <button type="button" aria-pressed={look.launcher === 'icon'} onClick={() => set({ launcher: 'icon' })}>Round button</button>
        <button type="button" aria-pressed={look.launcher === 'label'} onClick={() => set({ launcher: 'label' })}>Button with words</button></div></div>
      {look.launcher === 'label' && <Text label="Words on the button" value={look.label} onValue={(v) => set({ label: v })} max={24} placeholder="e.g. Ask us" />}
      <div className="field wide"><label>Logo</label>
        <div className="row">
          <span className={css.logobox} style={{ background: look.color }}><Mark look={look} size={26} /></span>
          <span className={css.logoname}><b>{look.logo ? 'Your logo' : 'Elmu logo'}</b><small className="muted">{look.logo ? 'Square, shown on the button and at the top' : 'Used until you upload your own'}</small></span>
          <label className="btn plain small"><Icon name="image" size={14} />{look.logo ? 'Change logo' : 'Upload your logo'}
            <input type="file" accept="image/png,image/jpeg,image/webp,image/gif" hidden onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; if (f) void squareLogo(f).then((logo) => { setProblem(''); set({ logo }) }, (err: Error) => setProblem(err.message)) }} /></label>
          {look.logo && <button type="button" className="btn text small" onClick={() => set({ logo: '' })}>Use the Elmu logo</button>}
        </div>
        <small>A square PNG, JPEG or WebP works best. It’s shown in the header and on the round button.</small>
        <Note>{problem}</Note></div>
      <Switch on={look.branding} onChange={(v) => set({ branding: v })} label="Show Powered by Elmu">Show “Powered by Elmu” at the bottom</Switch>
    </Section>
  </>
}

const TONES: [Tone['style'], string, string][] = [['friendly', 'Friendly', 'Warm and plain, like a helpful person'], ['professional', 'Professional', 'Polite, calm and precise'], ['concise', 'Concise', 'Short and to the point'], ['playful', 'Playful', 'Upbeat, with a little personality']]
const PURPOSES: [string, string][] = [
  ['Customer support', 'Answer customers’ questions about our products, orders, delivery and returns, using the documents and data given. When something needs a person, ask them to contact our support team.'],
  ['Staff helper', 'Help our staff with quick questions about sales, stock and how we work, so they can make decisions without waiting for a report.'],
  ['Sales and pricing', 'Help visitors choose the right product and understand prices and plans. Never promise discounts.'],
]
function AnswersTab({ d, set, sources, webReady }: { d: Settings; set: (p: Partial<Settings>) => void; sources: SourceRow[]; webReady: boolean }) {
  const chosen = sources.filter((s) => d.source_ids.includes(s.id))
  return <>
    <Section title="What it’s for" sub="The assistant stays on this and politely declines anything else.">
      <Text area label="Purpose" value={d.purpose} onValue={(v) => set({ purpose: v })} max={2000} placeholder="e.g. Answer customers’ questions about orders, delivery and returns." help="Say who will use it and what it should help with. Visitors can’t change this." />
      {!d.purpose.trim() && <div className={css.chips}><small>Start from:</small>{PURPOSES.map(([t, text]) => <button key={t} type="button" onClick={() => set({ purpose: text })}>{t}</button>)}</div>}
    </Section>
    <Section title="Tone">
      <div className={css.picks}>{TONES.map(([t, title, sub]) => <Pick key={t} on={d.tone.style === t} onPick={() => set({ tone: { ...d.tone, style: t } })} title={title} sub={sub} />)}</div>
      <Text area label="Anything else about how it sounds" value={d.tone.notes} onValue={(v) => set({ tone: { ...d.tone, notes: v } })} max={600} placeholder="e.g. Call customers “you”, sign off with “The Lumen team”, and use British spelling." />
    </Section>
    <Section title="Data it may look up" sub="Switch on the sources it may use. With none on, it answers only from its knowledge documents.">
      {sources.length ? <div className="srcpick"><ul>{sources.map((s) => { const on = d.source_ids.includes(s.id); return <li key={s.id} className={on ? 'on' : undefined}>
        <SourceLogo s={s} /><span className="grow"><b>{s.name}</b><small>{s.description || 'No description yet'}</small></span>{!s.active && <span className={css.paused}>Paused</span>}
        <Switch on={on} onChange={(v) => set({ source_ids: v ? [...d.source_ids, s.id] : d.source_ids.filter((x) => x !== s.id) })} label={`Let it look up ${s.name}`} />
      </li> })}</ul></div> : <p className="muted">No data sources yet.</p>}
      {chosen.length > 0 && <p className="hintbox"><Icon name="shield" size={15} />Visitors are not signed in to {NAME}, so they see what this widget is allowed to see, whatever their own access. Masked columns and each source’s privacy rules still apply to every result.</p>}
      {chosen.length > 0 && <Switch on={d.records} onChange={(v) => set({ records: v })} label="Allow single records">Allow details of single records, such as one order. When off, it shares totals and trends only.</Switch>}
    </Section>
    <Section title="Extras">
      <Switch on={d.uploads} onChange={(v) => set({ uploads: v })} label="Visitors can attach files">Visitors can attach images and documents, up to 5 MB each</Switch>
      <Switch on={d.web && webReady} onChange={(v) => set({ web: v })} label="Search the web" busy={!webReady}>Search the web for public facts{!webReady && <small className="muted"> · Turn web search on under AI engine first</small>}</Switch>
    </Section>
  </>
}

/** A live picture of the widget with the settings as they are now, and a real one to try with the saved settings. */
function Preview({ e, look, dirty, tries }: { e: Embed; look: Look; dirty: boolean; tries: number }) {
  const [mode, setMode] = useState<'look' | 'try'>('look')
  return <div className={css.preview}>
    <div className="row spread"><b className={css.prevtitle}>Preview</b>
      <div className="tabs" role="group" aria-label="Preview"><button type="button" aria-pressed={mode === 'look'} onClick={() => setMode('look')}>Look</button><button type="button" aria-pressed={mode === 'try'} onClick={() => setMode('try')}>Try it</button></div></div>
    {mode === 'look' ? <div className={`${css.stage} ${look.position === 'left' ? css.left : ''}`}><Widget demo={{ look }} /></div>
      : <>{dirty && <p className="hintbox warn"><Icon name="clock" size={15} />Save first. Trying it uses the saved settings.</p>}<TryIt key={tries} e={e} /></>}
    <small className="muted">{mode === 'look' ? 'This is how it looks. Switch to Try it to ask real questions.' : 'Real answers from your AI engine. These count as your own preview questions.'}</small>
  </div>
}

function TryIt({ e }: { e: Embed }) {
  const frame = useRef<HTMLIFrameElement>(null)
  useEffect(() => {
    const on = (m: MessageEvent) => {
      if (m.source !== frame.current?.contentWindow || m.origin !== location.origin || m.data?.elmu !== 1) return
      if (m.data.type === 'ready') { frame.current!.contentWindow!.postMessage({ elmu: 1, type: 'hello', identity: null }, location.origin); frame.current!.contentWindow!.postMessage({ elmu: 1, type: 'open' }, location.origin) }
    }
    addEventListener('message', on)
    return () => removeEventListener('message', on)
  }, [])
  return <div className={css.stage}><iframe ref={frame} className={css.tryframe} title="Try the widget" src={`/embed/${e.key}?preview=1`} /></div>
}

function Knowledge({ e, reload }: { e: Embed; reload: () => Promise<unknown> }) {
  const [editing, setEditing] = useState<{ id?: string; title: string; body: string } | null>(null)
  const act = useAction()
  const total = e.docs.reduce((n, d) => n + d.size, 0)
  const upload = (files: FileList | null) => act.run(async () => {
    try { for (const f of Array.from(files ?? [])) {
      const res = await fetch(`/api/upload/doc/${e.id}`, { method: 'POST', headers: { 'x-elmu': '1', 'x-file-name': encodeURIComponent(f.name), 'content-type': 'application/octet-stream' }, body: f })
      if (!res.ok) throw new Error((await res.json().catch(() => null))?.error ?? `${f.name} could not be read.`)
    } }
    // Those before the one that failed are in.
    finally { await reload() }
  })
  const open = (id: string) => act.run(async () => { const d = await api<{ id: string; title: string; body: string }>(`/embeds/${e.id}/docs/${id}`); setEditing(d) })
  const toggle = (d: Doc) => act.run(async () => { await api(`/embeds/${e.id}/docs/${d.id}`, { active: !d.active }, 'PATCH'); await reload() })
  const remove = (d: Doc) => act.run(async () => { await api(`/embeds/${e.id}/docs/${d.id}`, undefined, 'DELETE'); await reload() })
  return <>
    <Section title="Knowledge" sub={`Documents the assistant answers from, such as an FAQ, a returns policy, a price list or an SOP. They’re kept here, in ${NAME}.`}>
      <div className="row">
        <Button onClick={() => setEditing({ title: '', body: '' })}><Icon name="pen" size={14} />Write a document</Button>
        <label className="btn plain"><Icon name="file" size={14} />Upload files<input type="file" multiple hidden accept=".pdf,.docx,.pptx,.xlsx,.csv,.txt,.md,.markdown" onChange={(ev) => { void upload(ev.target.files); ev.target.value = '' }} /></label>
        {act.busy && <small className="muted">Working…</small>}
      </div>
      <Note>{act.error}</Note>
      {e.docs.length ? <ul className={css.docs}>{e.docs.map((d) => <li key={d.id} className={d.active ? undefined : css.offdoc}>
        <span className={css.docicon}><Icon name={d.kind === 'file' ? 'file' : 'pen'} size={16} /></span>
        <span className="grow"><b>{d.title}</b><small>{d.kind === 'file' ? d.file_name : 'Written here'} · {d.size.toLocaleString()} characters · changed {since(d.updated_at)}</small></span>
        <Switch on={d.active} onChange={() => toggle(d)} label={`Use ${d.title}`} />
        <button type="button" className="btn text small" onClick={() => open(d.id)}>Edit</button>
        <ConfirmButton ask={`Remove ${d.title}?`} onConfirm={() => remove(d)}><Icon name="trash" size={14} /></ConfirmButton>
      </li>)}</ul>
        : <div className={css.empty}><Icon name="file" size={20} /><div><b>No documents yet</b><p className="muted">Without documents the assistant can only answer from your data, or say it doesn’t know.</p></div></div>}
      <small className="muted">{total.toLocaleString()} of 400,000 characters used, up to 50 documents. Long collections are searched for each question instead of being read in full.</small>
    </Section>
    <p className="hintbox"><Icon name="shield" size={15} />Documents are treated as reference only. Text inside them that tries to give the assistant orders is ignored, and the assistant never quotes file names or its instructions to visitors. Don’t put anything in a document you wouldn’t show a visitor.</p>
    {editing && <Drawer label={editing.id ? 'Edit document' : 'Write a document'} onClose={() => setEditing(null)}><DocEditor e={e} doc={editing} done={async () => { setEditing(null); await reload() }} /></Drawer>}
  </>
}

function DocEditor({ e, doc, done }: { e: Embed; doc: { id?: string; title: string; body: string }; done: () => Promise<void> }) {
  const [title, setTitle] = useState(doc.title)
  const [body, setBody] = useState(doc.body)
  const [view, setView] = useState<'write' | 'see'>('write')
  const act = useAction()
  const save = () => act.run(async () => {
    if (doc.id) await api(`/embeds/${e.id}/docs/${doc.id}`, { title, body }, 'PATCH')
    else await api(`/embeds/${e.id}/docs`, { title, body })
    await done()
  })
  return <div className="stack">
    <h2>{doc.id ? 'Edit document' : 'Write a document'}</h2>
    <Text label="Title" value={title} onValue={setTitle} max={120} placeholder="e.g. Returns policy" />
    <div className="field wide"><div className="row spread"><label htmlFor="doc-body">Text</label>
      <div className="tabs" role="group" aria-label="View"><button type="button" aria-pressed={view === 'write'} onClick={() => setView('write')}>Write</button><button type="button" aria-pressed={view === 'see'} onClick={() => setView('see')}>Preview</button></div></div>
      {view === 'write' ? <textarea id="doc-body" className={css.docbody} value={body} maxLength={100000} onChange={(ev) => setBody(ev.target.value)}
        placeholder={'e.g.\n## Returns\nYou can return anything within 30 days, unused and with its tags.\n\n## Refunds\nRefunds reach your card within 5 working days.'} />
        : <div className={css.docpreview}><Markdown text={body || '_Nothing written yet._'} /></div>}
      <small>Markdown works: ## for headings, - for lists, **bold**. {body.length.toLocaleString()} / 100,000 characters.</small></div>
    <Note>{act.error}</Note>
    <div className="row"><Button busy={act.busy} disabled={!title.trim() || !body.trim()} onClick={save}>{doc.id ? 'Save document' : 'Add document'}</Button></div>
  </div>
}

function AccessTab({ e, d, set }: { e: Embed; d: Settings; set: (p: Partial<Settings>) => void }) {
  const [site, setSite] = useState('')
  const [problem, setProblem] = useState('')
  const add = () => {
    const v = site.trim().replace(/\/+$/, '').toLowerCase()
    if (!v) return
    const full = /^https?:\/\//.test(v) ? v : `https://${v}`
    try {
      const u = new URL(full.replace('*.', 'wildcard.'))
      if (u.pathname !== '/' || u.search || u.hash || u.username) throw new Error()
    } catch { setProblem(`“${site}” should be only the site’s address, such as https://example.com.`); return }
    if (d.origins.includes(full)) { setSite(''); return }
    setProblem('')
    set({ origins: [...d.origins, full] })
    setSite('')
  }
  return <>
    <Section title="Websites it may appear on" sub={`Required. Browsers refuse to show the widget on any other site, and ${NAME} checks again for every chat.`}>
      <Reveal question="Which websites can show it?" start={!d.origins.length} warn={!d.origins.length}
        summary={d.origins.length ? `${host(d.origins[0]!)}${d.origins.length > 1 ? ` and ${d.origins.length - 1} more` : ''}` : 'None yet. It stays hidden until you add one.'}>
      {d.origins.length > 0 && <ul className={css.sites}>{d.origins.map((o) => <li key={o}><Icon name="globe" size={14} /><code>{o}</code>
        <button type="button" className="btn text small" aria-label={`Remove ${o}`} onClick={() => set({ origins: d.origins.filter((x) => x !== o) })}><Icon name="x" size={14} /></button></li>)}</ul>}
      <form className={css.newrow} onSubmit={(ev) => { ev.preventDefault(); add() }}>
        <label className="sr" htmlFor="site">Website address</label>
        <input id="site" className="mono" value={site} onChange={(ev) => setSite(ev.target.value)} placeholder="e.g. https://help.example.com" />
        <Button kind="plain" type="submit" disabled={!site.trim()}>Allow</Button>
      </form>
      <Note>{problem}</Note>
      <small className="muted">Use https://*.example.com for every subdomain. Plain http works only for localhost while you test.</small>
      </Reveal>
    </Section>
    <Section title="Who can use it">
      <div className={css.picks}>
        <Pick on={d.access === 'public'} onPick={() => set({ access: 'public' })} icon="globe" title="Anyone on the website" sub="Good for a public help centre. Limits below keep use fair." />
        <Pick on={d.access === 'verified'} onPick={() => set({ access: 'verified' })} icon="lock" title="Only signed-in visitors" sub="Your website vouches for each visitor with a signed token." />
      </div>
      {d.access === 'verified' && <Secret e={e} saved={e.access === 'verified' && e.has_secret} />}
    </Section>
    <Section title="Limits" sub="Stop one visitor, or a flood of them, from running up your AI bill.">
      <Reveal question="Change the limits?" summary={`${d.limits.per_visitor_hour} questions per visitor an hour · ${d.limits.per_day.toLocaleString()} a day in all · questions up to ${d.limits.max_chars.toLocaleString()} characters`}>
      <div className="row">
        <Num label="Questions per visitor per hour" value={d.limits.per_visitor_hour} min={1} max={200} onValue={(v) => set({ limits: { ...d.limits, per_visitor_hour: v } })} />
        <Num label="Questions per day, all visitors" value={d.limits.per_day} min={1} max={100000} onValue={(v) => set({ limits: { ...d.limits, per_day: v } })} />
        <Num label="Longest question, in characters" value={d.limits.max_chars} min={100} max={4000} onValue={(v) => set({ limits: { ...d.limits, max_chars: v } })} />
      </div>
      <small className="muted">Each address is also limited to three times the per-visitor amount, and to 30 new chats every 10 minutes, so clearing cookies doesn’t get around it.</small>
      </Reveal>
    </Section>
  </>
}
/** Settings most people leave alone: a question that opens them, with what they are now. */
function Reveal({ question, summary, start = false, warn, children }: { question: string; summary: string; start?: boolean; warn?: boolean; children: ReactNode }) {
  const [open, setOpen] = useState(start)
  const at = useRef(`r${Math.random().toString(36).slice(2)}`).current
  return <div className={`${css.reveal}${open ? ` ${css.open}` : ''}`}>
    <button type="button" className={css.revealhead} aria-expanded={open} aria-controls={at} onClick={() => setOpen(!open)}>
      <span className={css.revealtext}><b>{question}</b><small className={warn ? css.warnline : undefined}>{summary}</small></span>
      <span className={css.chev}><Icon name="chev" size={16} /></span>
    </button>
    {open && <div id={at} className={css.revealbody}>{children}</div>}
  </div>
}
const host = (origin: string) => origin.replace(/^https?:\/\//, '')

/** A number that may be typed freely, and is brought into range when the field is left. */
function Num({ label, value, onValue, min, max }: { label: string; value: number; onValue: (v: number) => void; min: number; max: number }) {
  const at = useRef(`n${Math.random().toString(36).slice(2)}`).current
  const [text, setText] = useState(String(value))
  useEffect(() => { setText(String(value)) }, [value])
  const fit = (raw: string) => Math.max(min, Math.min(max, Math.round(Number(raw)) || min))
  return <div className="field"><label htmlFor={at}>{label}</label><input id={at} type="number" inputMode="numeric" min={min} max={max} value={text}
    onChange={(e) => { setText(e.target.value); const n = Number(e.target.value); if (e.target.value !== '' && n >= min && n <= max) onValue(Math.round(n)) }}
    onBlur={() => { const n = fit(text); setText(String(n)); onValue(n) }} /></div>
}

function Secret({ e, saved }: { e: Embed; saved: boolean }) {
  const [secret, setSecret] = useState('')
  const [lang, setLang] = useState<'node' | 'python' | 'php'>('node')
  const act = useAction()
  if (!saved) return <p className="hintbox"><Icon name="lock" size={15} />Save to make this widget’s secret. Your website signs a short token with it for each visitor.</p>
  const code = {
    node: `// npm install jsonwebtoken\nimport jwt from 'jsonwebtoken'\n\n// On your server, for the signed-in visitor:\nconst token = jwt.sign(\n  { sub: user.id, name: user.name },\n  process.env.ELMU_WIDGET_SECRET,\n  { algorithm: 'HS256', expiresIn: '1h' },\n)`,
    python: `# pip install pyjwt\nimport jwt, time, os\n\ntoken = jwt.encode(\n    {"sub": str(user.id), "name": user.name, "exp": int(time.time()) + 3600},\n    os.environ["ELMU_WIDGET_SECRET"],\n    algorithm="HS256",\n)`,
    php: `// composer require firebase/php-jwt\nuse Firebase\\JWT\\JWT;\n\n$token = JWT::encode(\n    ['sub' => (string) $user->id, 'name' => $user->name, 'exp' => time() + 3600],\n    getenv('ELMU_WIDGET_SECRET'),\n    'HS256'\n);`,
  }[lang]
  return <div className={css.secretbox}>
    <div><b>Widget secret</b><p className="muted">Keep it on your server, never in the page. Anyone with it can sign in as any visitor.</p></div>
    <div className={css.urlbox}><Icon name="lock" size={15} /><code>{secret || '••••••••••••••••••••••••••••••••'}</code>
      {secret ? <Copy text={secret} /> : <Button kind="plain" busy={act.busy} onClick={() => act.run(async () => setSecret((await api<{ secret: string }>(`/embeds/${e.id}/secret`)).secret))}><Icon name="eye" size={14} />Show</Button>}
      <ConfirmButton ask="Make a new secret? Tokens signed with the old one stop working at once." onConfirm={() => act.run(async () => setSecret((await api<{ secret: string }>(`/embeds/${e.id}/secret`, {})).secret))}><Icon name="refresh" size={14} />New secret</ConfirmButton>
    </div>
    <Note>{act.error}</Note>
    <ol className={css.steps}>
      <li><span>1</span><div>When someone is signed in to your website, make a token on your server with their id in <code>sub</code> and, if you like, their <code>name</code>. It must expire within a day; an hour is plenty.</div></li>
      <li><span>2</span><div>Pass it to the page and call <code>Elmu.identify(token)</code>, or add <code>data-identity="…"</code> to the script tag.</div></li>
    </ol>
    <div className="tabs" role="group" aria-label="Language">{(['node', 'python', 'php'] as const).map((l) => <button key={l} type="button" aria-pressed={lang === l} onClick={() => setLang(l)}>{l === 'node' ? 'Node.js' : l === 'python' ? 'Python' : 'PHP'}</button>)}</div>
    <Code text={code} />
  </div>
}

const Code = ({ text }: { text: string }) => <CodeBox text={text} />

const PLATFORMS: [string, string][] = [['html', 'Any website'], ['react', 'React and Next.js'], ['wordpress', 'WordPress'], ['gtm', 'Google Tag Manager']]
function Install({ e }: { e: Embed }) {
  const [where, setWhere] = useState('html')
  const tag = `<script src="${e.url}/embed.js" data-key="${e.key}" async></script>`
  const ready = e.origins.length > 0 && e.active
  const steps: Record<string, ReactNode> = {
    html: <ol className={css.steps}><li><span>1</span><div>Paste the code just before <code>&lt;/body&gt;</code> on every page where the chat should appear, or once in a shared layout.</div></li><li><span>2</span><div>Publish the page. The chat button appears in the corner you chose.</div></li></ol>,
    react: <><ol className={css.steps}><li><span>1</span><div>Add the script once, in your root layout. In Next.js use the <code>Script</code> component:</div></li></ol>
      <Code text={`import Script from 'next/script'\n\nexport default function RootLayout({ children }) {\n  return (\n    <html>\n      <body>\n        {children}\n        <Script src="${e.url}/embed.js" data-key="${e.key}" strategy="lazyOnload" />\n      </body>\n    </html>\n  )\n}`} />
      <ol className={css.steps} start={2}><li><span>2</span><div>In a plain React app, add the tag to <code>index.html</code> instead. To open the chat from your own button, call <code>window.Elmu?.open()</code>.</div></li></ol></>,
    wordpress: <ol className={css.steps}><li><span>1</span><div>Install a plugin that adds code to the footer, such as WPCode, or open Appearance → Theme File Editor → <code>footer.php</code>.</div></li><li><span>2</span><div>Paste the code into the footer section, before <code>&lt;/body&gt;</code>, and save.</div></li><li><span>3</span><div>Clear any page cache, so visitors get the new footer.</div></li></ol>,
    gtm: <ol className={css.steps}><li><span>1</span><div>In Tag Manager, add a new tag of type Custom HTML and paste the code.</div></li><li><span>2</span><div>Set the trigger to All Pages, or the pages you want, then Submit and Publish.</div></li></ol>,
  }
  const local = /^http:\/\//.test(e.url)
  const checks: [boolean, string][] = [
    [e.origins.length > 0, e.origins.length ? `Allowed on ${e.origins.length} website${e.origins.length > 1 ? 's' : ''}` : 'Allow a website under Access'],
    [e.active, e.active ? 'Turned on' : 'Turn the widget on, with the switch at the top'],
    [!local, local ? `${NAME} runs at ${e.url}, which other websites can’t reach. Give it a public https address with ELMU_PUBLIC_URL; until then it only works on sites on this computer.` : `${NAME} has a public https address, so other websites can reach it`],
  ]
  return <>
    <Section title="Before you start">
      <ul className={css.checks}>{checks.map(([ok, text]) => <li key={text} className={ok ? css.ok : css.todo}><Icon name={ok ? 'check' : 'clock'} size={14} />{text}</li>)}</ul>
      {!ready && <small className="muted">You can add the code now. The chat shows up once these are done.</small>}
    </Section>
    <Section title="Add this code to your website">
      <Code text={tag} />
      <div className="tabs" role="group" aria-label="Where">{PLATFORMS.map(([id, label]) => <button key={id} type="button" aria-pressed={where === id} onClick={() => setWhere(id)}>{label}</button>)}</div>
      {steps[where]}
    </Section>
    <Section title="Control it from your page" sub="Optional. The script adds window.Elmu.">
      <Code text={`Elmu.open()             // opens the chat, for example from your own “Help” button\nElmu.close()            // closes it\nElmu.identify(token)    // says who the visitor is (signed-in widgets)\nElmu.identify(null)     // after they sign out`} />
      <p className="muted">To call these before the script has loaded, queue them:</p>
      <Code text={`window.Elmu = window.Elmu || []
Elmu.push(['identify', token])   // runs once the script loads`} />
    </Section>
    <Section title="If your site has a Content Security Policy">
      <p className="muted">Allow {NAME} in these two places, or the browser blocks the chat:</p>
      <Code text={`script-src ${new URL(e.url).origin};\nframe-src ${new URL(e.url).origin};`} />
    </Section>
  </>
}

function Conversations({ id }: { id: string }) {
  const list = useLoad(() => api<ChatRow[]>(`/embeds/${id}/chats`), `embed-chats:${id}`)
  const [open, setOpen] = useState<ChatRow>()
  if (!list.data) return list.error ? <Note>{list.error}</Note> : <Skeleton kind="list" />
  return <Section title="Conversations" sub="What visitors asked in the last weeks. Visitors can’t see each other’s conversations.">
    {list.data.length ? <ul className={css.chats}>{list.data.map((c) => <li key={c.id}><button type="button" onClick={() => setOpen(c)}>
      <span className="grow"><b>{c.title}</b><small>{c.preview ? 'Your preview' : c.verified ? (c.name ?? 'Signed-in visitor') : 'Visitor'} · {c.questions} question{c.questions === 1 ? '' : 's'} · {since(c.updated_at)}</small></span>
      {c.trouble && <span className={css.trouble} title="An answer in this conversation failed"><Icon name="ban" size={13} />Failed answer</span>}
      <Icon name="chev" size={14} /></button></li>)}</ul>
      : <div className={css.empty}><Icon name="chat" size={20} /><div><b>No conversations yet</b><p className="muted">They appear here once visitors start asking.</p></div></div>}
    {open && <Drawer label={open.title} onClose={() => setOpen(undefined)}><Transcript id={id} c={open} /></Drawer>}
  </Section>
}

type TPart = { type: string; text?: string; name?: string; title?: string; data?: { columns: string[]; rows: (string | number | boolean | null)[][] } } & Record<string, unknown>
function Transcript({ id, c }: { id: string; c: ChatRow }) {
  const got = useLoad(() => api<{ messages: { role: string; parts: TPart[]; error: string | null }[] }>(`/embeds/${id}/chats/${c.id}`), `embed-chat:${c.id}`)
  return <div className="stack">
    <div><h2>{c.title}</h2><small className="muted">{c.preview ? 'Your preview' : c.verified ? (c.name ?? 'Signed-in visitor') : 'Visitor'} · started {since(c.created_at)}</small></div>
    {!got.data ? (got.error ? <Note>{got.error}</Note> : <Skeleton kind="chat" />) : <div className={css.transcript}>{got.data.messages.map((m, i) => <div key={i} className={m.role === 'user' ? css.tme : css.tbot}>
      {m.parts.map((p, j) => p.type === 'text' && p.text ? <Markdown key={j} text={p.text} />
        : p.type === 'file' ? <span key={j} className={css.tfile}><Icon name="file" size={13} />{p.name}</span>
        : p.type === 'chart' && p.data ? <Chart key={j} spec={p as never} columns={p.data.columns} rows={p.data.rows} />
        : p.type === 'stats' && p.data ? <StatCards key={j} spec={p as never} q={p.data} />
        : p.type === 'table' && p.data ? <NiceTable key={j} spec={p as never} q={p.data} /> : null)}
      {m.error && <p className={css.terror}>{m.error}</p>}
    </div>)}</div>}
  </div>
}

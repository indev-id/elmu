import { NAME, named } from './brand'
import { useMemo, useRef, useState, type ReactNode } from 'react'
import { api, choices, count, type Check, type Rows, type Source, type SourceRow, type Table } from './api'
import { BRANDS, BrandLogo, GROUPS, SourceLogo, brandLabel, brandOf, squareLogo, type BrandDef, type Group } from './catalog'
import { Value } from './Chat'
import { SchemaTree, type Draft } from './SchemaTree'
import { RulesEditor } from './Rules'
import { SourceForm } from './SourceForm'
import { Button, Chip, Copy, Icon, Link, Loader, Menu, Skeleton, Note, Switch, TypeToConfirm, go, useAction, useLoad, type IconName } from './ui'
import css from './Sources.module.css'
import { FilesTab } from './SourceFiles'

/** Pauses or resumes a source. Paused sources keep their settings, but nobody can ask about them. */
async function setActive(id: string, active: boolean) { await api(`/sources/${id}`, { active }, 'PATCH') }

export function Sources({ admin }: { admin: boolean }) {
  const { data, error, setData } = useLoad(() => api<SourceRow[]>('/sources'), 'sources')
  const [find, setFind] = useState('')
  const [show, setShow] = useState<'all' | 'live' | 'paused'>('all')
  const [problem, setProblem] = useState('')
  if (error) return <Note>{error}</Note>
  if (!data) return <Skeleton kind="list" />
  const q = find.trim().toLowerCase()
  const list = data.filter((s) => (show === 'all' || (show === 'live') === s.active)
    && (!q || `${s.name} ${brandLabel(brandOf(s.brand, s.kind))} ${s.place}`.toLowerCase().includes(q)))
  const paused = data.filter((s) => !s.active).length
  const flip = async (s: SourceRow, active: boolean) => {
    setProblem('')
    setData(data.map((x) => (x.id === s.id ? { ...x, active } : x)))
    try { await setActive(s.id, active) } catch (e) { setData(data); setProblem((e as Error).message) }
  }
  return <>
    <header><div><h1>Data sources</h1><p className="muted">{admin ? `Everything ${NAME} can read. It never writes to any of them.` : 'What you can ask about.'}</p></div>
      {admin && data.length > 0 && <Link to="/sources/new" className="btn primary"><Icon name="plus" />Add source</Link>}</header>
    <Note>{problem}</Note>
    {!data.length ? <Empty admin={admin} /> : <>
      {(data.length > 4 || paused > 0) && <div className="srcbar">
        <label className="findbox"><Icon name="search" size={15} /><span className="sr">Find a source</span><input type="search" placeholder="Find a source" value={find} onChange={(e) => setFind(e.target.value)} /></label>
        <div className="tabs" role="group" aria-label="Show">{([['all', `All ${data.length}`], ['live', `Live ${data.length - paused}`], ['paused', `Paused ${paused}`]] as const).map(([v, t]) =>
          <button key={v} type="button" aria-pressed={show === v} onClick={() => setShow(v)}>{t}</button>)}</div>
      </div>}
      <ul className={css.srcgrid}>{list.map((s) => <SourceCard key={s.id} s={s} admin={admin} onActive={(v) => flip(s, v)} />)}</ul>
      {!list.length && <p className="muted">Nothing matches.</p>}
    </>}
  </>
}

/** The source's picture. An admin can upload one in its place; the brand's own logo is the default. */
function LogoPicker({ source, onSaved }: { source: Source; onSaved: (logo: string) => void }) {
  const file = useRef<HTMLInputElement>(null)
  const act = useAction()
  const save = (logo: string) => act.run(async () => { await api(`/sources/${source.id}`, { logo }, 'PATCH'); onSaved(logo) })
  const pick = (f?: File) => f && act.run(async () => { const logo = await squareLogo(f); await api(`/sources/${source.id}`, { logo }, 'PATCH'); onSaved(logo) })
  return <div className={css.logopick}>
    <Menu label="Change logo" className={css.logomenu} closeOnPick button={<><SourceLogo s={source} size="big" /><span className={css.logoedit} aria-hidden><Icon name="pen" size={12} /></span></>}>
      <button type="button" onClick={() => file.current?.click()}><Icon name="image" size={15} />Upload a logo</button>
      {source.logo && <button type="button" onClick={() => save('')}><Icon name="x" size={15} />Use the {brandLabel(brandOf(source.brand, source.kind))} logo</button>}
      <small className={css.logohint}>A square image works best, at least 160 × 160. Other shapes are fitted in whole.</small>
    </Menu>
    <input ref={file} type="file" accept="image/png,image/jpeg,image/webp,image/gif,image/svg+xml" hidden onChange={(e) => { pick(e.target.files?.[0]); e.target.value = '' }} />
    {act.error && <p className={css.logoerr} role="alert">{act.error}</p>}
  </div>
}

function SourceCard({ s, admin, onActive }: { s: SourceRow; admin: boolean; onActive: (v: boolean) => void }) {
  const b = brandOf(s.brand, s.kind)
  const thing = s.kind === 'mongodb' ? 'collection' : 'table'
  return <li className={`${css.srccard}${s.active ? '' : ' paused'}`}>
    <div className={css.srctop}><SourceLogo s={s} />
      <div className="who"><Link to={`/sources/${s.id}`} className={css.stretch}><b>{s.name}</b></Link><small>{brandLabel(b)}</small></div>
      {admin ? <Switch on={s.active} label={`${s.active ? 'Pause' : 'Resume'} ${s.name}`} onChange={onActive} /> : null}</div>
    {s.description ? <p className={css.srcdesc} title={s.description}>{s.description}</p> : null}
    <span className="mono place" title={s.place}>{s.place}</span>
    <div className={css.srcfoot}>
      <span className={`${css.srcstate} ${s.active ? 'live' : 'off'}`}><i aria-hidden />{s.active ? 'Live' : 'Paused'}</span>
      <small>{count(s.tables, thing)} shared</small>
      {admin && <small>{count(s.people, 'person', 'people')} can ask</small>}
    </div>
  </li>
}

function Empty({ admin }: { admin: boolean }) {
  const top = ['sample', 'postgres', 'mysql', 'sqlserver', 'bigquery', 's3'].map((id) => BRANDS.find((b) => b.id === id)!)
  return <div className={`empty ${css.srcempty}`}>
    <h2>Nothing to read yet</h2>
    <p className="muted">{admin ? 'Connect a database, a MongoDB cluster or a bucket of files. Or try the sample company first.' : 'Ask an admin to give you access to a source.'}</p>
    {admin && <><ul className={`${css.gallery} small`}>{top.map((b) => <li key={b.id}><Tile b={b} onPick={() => go(`/sources/new/${b.id}`)} /></li>)}</ul>
      <Link to="/sources/new" className="btn plain">See all {BRANDS.filter((b) => !b.soon && b.kind !== 'sample').length} kinds of source<Icon name="arrow" size={15} /></Link></>}
  </div>
}

function Tile({ b, onPick }: { b: BrandDef; onPick: () => void }) {
  return <button type="button" className={css.tile} disabled={b.soon} onClick={onPick}>
    <BrandLogo of={b} /><span><b>{b.name}</b><small>{b.sub}</small></span>{b.soon && <Chip tone="plain">Soon</Chip>}</button>
}

/** Every kind of source, by group, with a search. `compact` starts with the most used ones. */
export function SourceGallery({ onPick, compact }: { onPick: (b: BrandDef) => void; compact?: boolean }) {
  const [find, setFind] = useState('')
  const [group, setGroup] = useState<Group | 'all'>('all')
  const [all, setAll] = useState(!compact)
  const q = find.trim().toLowerCase()
  const hits = useMemo(() => BRANDS.filter((b) => b.kind !== 'sample' && (group === 'all' || b.group === group)
    && (!q || `${b.name} ${b.sub} ${b.words ?? ''} ${b.group}`.toLowerCase().includes(q))), [q, group])
  const popular = ['postgres', 'mysql', 'sqlserver', 'bigquery', 'mongodb', 's3', 'supabase', 'mariadb'].map((id) => BRANDS.find((b) => b.id === id)!)
  return <div className="stack">
    <div className="srcbar">
      <label className="findbox"><Icon name="search" size={15} /><span className="sr">Find a kind of source</span>
        <input type="search" placeholder="Search Postgres, MongoDB, S3…" value={find} onChange={(e) => { setFind(e.target.value); if (e.target.value) setAll(true) }} /></label>
      {all && <div className="tabs groups" role="group" aria-label="Group"><button type="button" aria-pressed={group === 'all'} onClick={() => setGroup('all')}>All</button>
        {GROUPS.map(([g, t]) => <button key={g} type="button" aria-pressed={group === g} onClick={() => setGroup(g)}>{t}</button>)}</div>}
    </div>
    {!all ? <><ul className={css.gallery}>{popular.map((b) => <li key={b.id}><Tile b={b} onPick={() => onPick(b)} /></li>)}</ul>
      <div><Button kind="text" onClick={() => setAll(true)}>Show all {BRANDS.filter((b) => b.kind !== 'sample').length} kinds of source<Icon name="chev" size={15} /></Button></div></>
      : !hits.length ? <p className="muted">Nothing matches “{find}”. {NAME} reads SQL databases, MongoDB, and CSV, Parquet, JSON or Excel files in S3-style storage.</p>
      : GROUPS.filter(([g]) => hits.some((b) => b.group === g)).map(([g, title, sub]) => <section key={g} className="stack tight">
        <div className={css.grouphead}><h3>{title}</h3><small>{sub}</small></div>
        <ul className={css.gallery}>{hits.filter((b) => b.group === g).map((b) => <li key={b.id}><Tile b={b} onPick={() => onPick(b)} /></li>)}</ul></section>)}
  </div>
}

export function AddSource({ brandId }: { brandId?: string }) {
  const brand = BRANDS.find((b) => b.id === brandId && !b.soon)
  const open = (id: string) => go(`/sources/${id}`)
  if (!brand) return <>
    <header><div><h1>Add a source</h1><p className="muted">Pick what to connect. {NAME} checks every login before it saves anything, and turns down one that can write.</p></div></header>
    <SourceGallery onPick={(b) => go(`/sources/new/${b.id}`)} />
    <div className="trysample"><BrandLogo of={BRANDS[0]!} /><div className="grow"><b>Just looking?</b><small>Add a small made-up coffee company and ask it anything.</small></div>
      <Link to="/sources/new/sample" className="btn plain">Try sample data</Link></div>
  </>
  return <>
    <Link to="/sources/new" className={css.backlink}><Icon name="arrow" size={14} />All kinds of source</Link>
    <header><div className={css.titled}><BrandLogo of={brand} size="big" /><div><h1>{brand.kind === 'sample' ? 'Add sample data' : `Connect ${brand.name}`}</h1><p className="muted">{brand.kind === 'sample' ? 'A made-up coffee company, kept apart from your own data.' : brand.sub}</p></div></div></header>
    {brand.kind === 'sample' ? <SampleData onSaved={open} /> : <SourceForm key={brand.id} brand={brand} onSaved={open} wide />}
  </>
}

export function SampleData({ onSaved, after }: { onSaved: (id: string) => void; after?: ReactNode }) {
  const { busy, error, run } = useAction()
  return <div className="stack"><p className="muted">Products, customers, staff and a year of orders from a shop, a website and wholesale. Names, contact details, pay and bank accounts are masked, as they would be for real data.</p><Note>{error}</Note>
    <div className="row"><Button busy={busy} onClick={() => run(async () => onSaved((await api<{ id: string }>('/sources/sample', {})).id))}>Add sample data<Icon name="arrow" size={15} /></Button>{after}</div></div>
}

type Tab = 'read' | 'files' | 'rules' | 'preview' | 'connection'
/** Freshly loaded tables with the sharing, masks and notes changed here put back on. A column that changed its type keeps the new mask. */
function withEdits(tables: Table[], mine: Table[]): Table[] {
  return tables.map((t) => {
    const m = mine.find((x) => x.schema === t.schema && x.name === t.name)
    return !m ? t : { ...t, allowed: m.allowed, note: m.note, columns: t.columns.map((c) => {
      const o = m.columns.find((x) => x.name === c.name)
      return !o ? c : { ...c, note: o.note, masked: o.masked || (c.masked && c.type !== o.type) }
    }) }
  })
}

export function SourcePage({ id, admin }: { id: string; admin: boolean }) {
  const { data, error, load, setData } = useLoad(() => api<Source>(`/sources/${id}`), id)
  const [saved, setSaved] = useState('')
  const [dirty, setDirty] = useState(false)
  const [version, setVersion] = useState(0)
  const [tab, setTab] = useState<Tab>(admin ? 'read' : 'preview')
  const [removing, setRemoving] = useState(false)
  const act = useAction()
  const gone = useAction()
  // Kept once opened, so rules not saved yet survive a look at another tab.
  const [ruled, setRuled] = useState(false)
  if (!data) return error ? <Note>{error}</Note> : <Skeleton kind="page" />
  const patch = (change: Partial<Source>) => setData((d) => d && { ...d, ...change })
  // Loading again keeps what was changed here and not saved yet.
  const reload = async () => {
    const mine = dirty ? data.tables : undefined
    await load()
    if (mine) setData((d) => d && { ...d, tables: withEdits(d.tables, mine) })
  }
  const b = brandOf(data.brand, data.kind)
  const docs = data.kind === 'mongodb'
  const files = data.kind === 'files'
  const explain = async (batch: Table[], signal: AbortSignal) => (await api<{ tables: Draft[] }>('/sources/explain', { source: id, tables: choices(batch) }, 'POST', signal)).tables
  const save = () => act.run(async () => { await api(`/sources/${id}`, { tables: choices(data.tables) }, 'PATCH'); await load(); setDirty(false); setSaved('Saved.'); setVersion(version + 1) })
  const flip = (active: boolean) => act.run(async () => { await setActive(id, active); patch({ active }) })
  const keep = (change: { name?: string; description?: string }) => act.run(async () => {
    await api(`/sources/${id}`, change, 'PATCH')
    patch(change)
  })
  const on = data.rules.filter((r) => r.on).length
  const tabs: [Tab, string, string?][] = admin
    ? [['read', docs ? 'Collections and notes' : 'Tables and notes'], ...(files ? [['files', 'Files'] as [Tab, string]] : []), ['rules', 'Privacy rules', on ? String(on) : undefined], ['preview', 'Preview'], ['connection', 'Connection']]
    : [['preview', 'Preview']]
  return <>
    <Link to="/sources" className={css.backlink}><Icon name="arrow" size={14} />Data sources</Link>
    <header className={css.srchead}><div className={css.titled}>{admin ? <LogoPicker source={data} onSaved={(logo) => patch({ logo })} /> : <SourceLogo s={data} size="big" />}
      <div className="grow">
        {admin ? <InlineText key={`n${data.name}`} className={css.nameedit} value={data.name} max={80} label="Source name" onSave={(name) => keep({ name })} required />
          : <h1>{data.name}</h1>}
        <p className="muted">{brandLabel(b)} · <span className="mono">{data.place}</span></p>
        {admin ? <InlineText key={`d${data.description}`} className={css.aboutedit} value={data.description} max={300} label="What this source is for" multiline
            placeholder="Say what this source is for. The AI reads this to pick the right source." onSave={(description) => keep({ description })} />
          : data.description && <p className={css.srcabout}>{data.description}</p>}
      </div></div>
      {admin && <div className="row">
        <Switch on={data.active} busy={act.busy} label="Live" onChange={flip}>{data.active ? 'Live' : 'Paused'}</Switch>
        <Menu label="More" className={css['more-menu']} closeOnPick button={<Icon name="more" size={18} />}>
          <button type="button" className="danger" onClick={() => setRemoving(true)}><Icon name="trash" size={15} />Remove source</button></Menu>
      </div>}</header>
    <Note>{act.error || error}</Note>
    {!data.active && <div className={css['paused-note']}><Icon name="pause" size={15} /><span><b>Paused.</b> Nobody can ask about this source until it is switched back on. Its settings and notes are kept.</span>
      {admin && <Button kind="plain" className="btn plain small" busy={act.busy} onClick={() => flip(true)}>Resume</Button>}</div>}
    {tabs.length > 1 && <div className="tabs pagetabs" role="tablist">{tabs.map(([v, t, n]) => <button key={v} type="button" role="tab" aria-selected={tab === v} aria-pressed={tab === v} onClick={() => { setTab(v); if (v === 'rules') setRuled(true) }}>{t}{n && <span className={css.tabcount}>{n}</span>}{v === 'read' && dirty && <i className={css.dirty} aria-label="unsaved" />}</button>)}</div>}

    {tab === 'read' && admin && <section className="stack">
      <p className="muted">{docs ? 'Share collections and say what each one holds. Fields that look private are always masked.' : 'Share tables, mask private columns, and write notes that tell the AI what things mean.'}</p>
      <SchemaTree tables={data.tables} onChange={(tables) => { patch({ tables }); setDirty(true); setSaved('') }} explain={explain} documents={docs} bare={docs || data.kind === 'files'} />
      <div className={`row ${css.savebar}`}><Button busy={act.busy} disabled={!dirty} onClick={save}>Save changes</Button>{dirty ? <small>Unsaved changes</small> : <Note tone="good">{saved}</Note>}</div></section>}
    {tab === 'files' && admin && files && <FilesTab s={data} onSaved={reload} />}
    {ruled && admin && <div hidden={tab !== 'rules'}><RulesEditor id={id} rules={data.rules} onSaved={(rules) => { patch({ rules }); setVersion(version + 1) }} /></div>}
    {tab === 'preview' && <Preview key={version} source={data} dirty={dirty} />}
    {tab === 'connection' && admin && <ConnectionTab s={data} onChecked={reload} />}

    {removing && <TypeToConfirm title={`Remove ${data.name}?`} name={data.name} action="Remove source" busy={gone.busy} error={gone.error}
      onClose={() => setRemoving(false)} onConfirm={() => gone.run(async () => { await api(`/sources/${id}`, { confirm: data.name }, 'DELETE'); go('/sources') })}>
      <p>{NAME} forgets the connection, the {docs ? 'collections' : 'tables'} it may read and every note written for them. Nothing in the source itself changes.</p>
      <p>Answers that already used it stay in their chats. To stop questions for a while instead, pause it.</p>
    </TypeToConfirm>}
  </>
}

/**
 * Text that reads as text until it is hovered or focused, then edits in place, like the notes on tables and columns.
 * It saves when it loses focus or on Enter; Escape puts the old value back.
 */
function InlineText({ value, onSave, max, label, placeholder, multiline, required, className }: {
  value: string; onSave: (v: string) => void; max: number; label: string; placeholder?: string; multiline?: boolean; required?: boolean; className?: string }) {
  const [v, setV] = useState(value)
  const done = () => {
    const next = v.replace(/\s+/g, ' ').trim()
    if (required && !next) { setV(value); return }
    if (next !== value) onSave(next)
    setV(next)
  }
  return <div className={`${css.notebox} ${css.inline} ${className ?? ''}`}>
    <textarea rows={1} maxLength={max} value={v} aria-label={label} placeholder={placeholder} spellCheck={multiline}
      onChange={(e) => setV(multiline ? e.target.value : e.target.value.replace(/\n/g, ''))}
      onBlur={done}
      onKeyDown={(e) => {
        if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); e.currentTarget.blur() }
        if (e.key === 'Escape') { setV(value); const el = e.currentTarget; setTimeout(() => el.blur()) }
      }} />
  </div>
}

function ago(at?: string) {
  if (!at) return ''
  const m = Math.round((Date.now() - new Date(at).getTime()) / 60000)
  if (m < 1) return 'just now'
  if (m < 60) return `${m} min ago`
  if (m < 60 * 24) return count(Math.round(m / 60), 'hour') + ' ago'
  return new Date(at).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' })
}

/** How Elmu reaches the source, and whether the login is still safe. "Check again" also finds new tables. */
function ConnectionTab({ s, onChecked }: { s: Source; onChecked: () => Promise<unknown> }) {
  const { busy, error, run } = useAction()
  const [said, setSaid] = useState('')
  const t = s.target
  if (!t) return null
  const files = s.kind === 'files'
  const google = s.kind === 'bigquery'
  const checks = s.checks ?? []
  const fails = checks.filter((c) => c.outcome === 'fail').length
  const warns = checks.filter((c) => c.outcome === 'warn').length
  const tls: Record<string, [string, boolean]> = files ? { verify: ['HTTPS', true], require: ['HTTPS, any certificate', true], prefer: ['Plain HTTP', false] }
    : s.kind === 'mongodb' ? { verify: ['TLS, certificate verified', true], require: ['TLS', true], prefer: ['Off', false] }
    : google ? { verify: ['HTTPS', true] }
    : s.kind === 'sqlserver' ? { verify: ['Required, certificate verified', true], require: ['Required', true], prefer: ['Required', true] }
    : { verify: ['Required, certificate verified', true], require: ['Required', true], prefer: ['When the server offers it', false] }
  const [enc, safe] = tls[t.tls ?? 'prefer'] ?? ['Unknown', false]
  const rows: [IconName, string, string, boolean][] = (files
    ? [['globe', 'Endpoint', `${t.host}${t.port && t.port !== 443 ? `:${t.port}` : ''}`, true], ['globe', 'Region', t.region ?? '', false], ['bucket', 'Bucket', t.database, true],
       ['folder', 'Folder', t.prefix || 'The whole bucket', false], ['people', 'Access key ID', t.user, true]]
    : google ? [['db', 'Dataset', t.database, true], ['people', 'Service account', t.user, true]]
    : [['globe', 'Host', t.srv ? `${t.host} (found through DNS)` : `${t.host}:${t.port}`, true], ['db', 'Database', t.database, true], ['people', 'User', t.user, true],
       ...(s.kind === 'mongodb' ? [['shield', 'Auth database', t.auth_db ?? 'admin', false] as [IconName, string, string, boolean]] : [])]
  ) as [IconName, string, string, boolean][]
  const again = () => run(async () => {
    const r = await api<{ added: number; renamed?: [string, string][]; paused: boolean }>(`/sources/${s.id}/check`, {})
    await onChecked()
    const renamed = (r.renamed ?? []).map(([a, b]) => `${a} is now ${b}`).join(', ')
    const moved = renamed ? ` Renamed as its files changed, with its sharing and notes kept: ${renamed}.` : ''
    setSaid(r.paused ? 'This login can now change data, so the source was paused. Make it read-only and check again.'
      : r.added ? `All good. ${count(r.added, s.kind === 'mongodb' ? 'new collection' : 'new table')} found; ${r.added === 1 ? 'it is' : 'they are'} not shared until you turn ${r.added === 1 ? 'it' : 'them'} on.${moved}`
      : renamed ? `All good.${moved}` : 'All good. Nothing has changed.')
  })
  return <div className={css.conn}>
    <div className={`${css.connstatus} ${fails ? 'bad' : warns ? 'warn' : 'good'}`}>
      <span className={css.bigicon}><Icon name={fails ? 'x' : 'shield'} size={22} /></span>
      <div className="grow"><b>{fails ? 'This login can change data' : warns ? `Read-only, with ${count(warns, 'thing')} to look at` : 'Read-only and checked'}</b>
        <small>{s.checked_at ? `Last checked ${ago(s.checked_at)}.` : ''} {fails ? `${NAME} will not run questions on it until it is read-only.` : `${NAME} checks the login every time it is saved, and you can check again at any time.`}</small></div>
      <Button kind="plain" busy={busy} onClick={again}><Icon name="spark" size={15} />{busy ? 'Checking' : 'Check again'}</Button>
    </div>
    <Note>{error}</Note><Note tone="good">{said}</Note>
    <div className={css.conngrid}>
      <section className={css.conncard}>
        <h3>Connection</h3>
        <dl className={css.connrows}>{rows.filter(([, , v]) => v).map(([icon, k, v, copy]) => <div key={k}><dt><Icon name={icon} size={15} />{k}</dt><dd><span className="mono">{v}</span>{copy && <Copy text={v} label="" />}</dd></div>)}
          <div><dt><Icon name="lock" size={15} />{files ? 'Connection' : 'Encryption'}</dt><dd><span className={`${css.encpill} ${safe ? 'on' : 'off'}`}>{enc}</span></dd></div>
          <div><dt><Icon name="eyeoff" size={15} />{files ? 'Secret key' : google ? 'Account key' : 'Password'}</dt><dd><span className={css.secretdots} aria-label="Hidden">••••••••••</span><small>Stored encrypted, never shown again</small></dd></div></dl>
        <p className="muted small">To change these details, add the source again and remove this one.</p>
      </section>
      <section className={css.conncard}>
        <h3>Safety checks</h3>
        <ul className={css.checkcards}>{checks.map((c: Check) => <li key={c.title} className={c.outcome}>
          <span className="dot"><Icon name={c.outcome === 'pass' ? 'check' : c.outcome === 'fail' ? 'x' : 'eye'} size={12} /></span><div><b>{named(c.title)}</b><small>{named(c.detail)}</small></div></li>)}</ul>
      </section>
    </div>
  </div>
}

/** The first rows of each shared table, exactly as the AI sees them. */
function Preview({ source, dirty }: { source: Source; dirty: boolean }) {
  // Only saved choices count; the list is taken once, when this opens.
  const [shared] = useState(() => source.tables.filter((t) => t.allowed))
  const [at, setAt] = useState(0)
  const [find, setFind] = useState('')
  const docs = source.kind === 'mongodb'
  const bare = docs || source.kind === 'files'
  const label = (t: Table) => (bare ? t.name : `${t.schema}.${t.name}`)
  const pick = shared[at]
  const { data, error } = useLoad<Rows | null>(() => pick ? api<Rows>(`/sources/${source.id}/preview`, { schema: pick.schema, name: pick.name }) : Promise.resolve(null), String(at))
  if (!pick) return <section className={css.pvempty}><Icon name="eyeoff" size={20} /><p className="muted">Nothing is shared yet. Share a {docs ? 'collection' : 'table'} to preview it.</p></section>
  const q = find.trim().toLowerCase()
  const list = shared.map((t, i) => [t, i] as const).filter(([t]) => !q || label(t).toLowerCase().includes(q))
  const col = (name: string) => pick.columns.find((c) => c.name === name)
  // A column counts as hidden when it is masked, or when a privacy rule hid every value in it.
  const hidden = data ? data.columns.map((c, j) => !!col(c)?.masked || (data.rows.length > 0 && data.rows.every((r) => r[j] === '[masked]'))) : []
  const masked = hidden.filter(Boolean).length
  const rules = source.rules.filter((r) => r.on && r.type !== 'guide').length
  return <section className={css.pv}>
    <aside className={css.pvlist}>
      {shared.length > 8 && <label className="findbox small"><Icon name="search" size={14} /><span className="sr">Find</span><input type="search" placeholder="Find" value={find} onChange={(e) => setFind(e.target.value)} /></label>}
      <ul>{list.map(([t, i]) => <li key={i}><button type="button" aria-current={i === at} onClick={() => setAt(i)}>
        <Icon name={docs ? 'folder' : 'db'} size={14} /><span className="mono">{label(t)}</span>{t.approx_rows !== null && <small>{short(t.approx_rows)}</small>}</button></li>)}</ul>
    </aside>
    <div className={css.pvmain}>
      <div className={css.pvhead}>
        <div className="grow"><h3 className="mono">{label(pick)}</h3>{pick.note && <p className="muted">{pick.note}</p>}</div>
        <div className={css.pvchips}>
          <Chip tone="plain">{count(pick.columns.length, docs ? 'field' : 'column')}</Chip>
          {pick.approx_rows !== null && <Chip tone="plain">about {short(pick.approx_rows)} {docs ? 'documents' : 'rows'}</Chip>}
          {masked > 0 && <Chip tone="pink">{masked} masked</Chip>}
          {rules > 0 && <span className={css.tipchip} tabIndex={0} data-tip="Privacy rules for this source run on every result"><Chip tone="violet">{count(rules, 'rule')} applied</Chip></span>}
        </div>
      </div>
      {error ? <Note>{error}</Note> : !data ? <div className={`${css.pvgrid} loading`}><Loader label="Reading" /></div> : !data.rows.length ? <div className={`${css.pvgrid} empty`}><p className="muted">This {docs ? 'collection' : 'table'} is empty.</p></div>
        : <div className={`${css.pvgrid} scroll`} tabIndex={0} role="region" aria-label={`First rows of ${label(pick)}`}><table>
          <thead><tr><th className={css.rn} scope="col">#</th>{data.columns.map((c, i) => { const m = col(c); return <th key={i} scope="col" className={hidden[i] ? css.m : undefined}>
            <span className={css.thname}>{hidden[i] && <Icon name="lock" size={12} />}{c}</span>{m && <small>{m.type}</small>}</th> })}</tr></thead>
          <tbody>{data.rows.map((r, i) => <tr key={i}><td className={css.rn}>{i + 1}</td>{r.map((v, j) => <td key={j} className={typeof v === 'number' ? 'num' : undefined}><Value v={v} /></td>)}</tr>)}</tbody></table></div>}
      <small className={css.pvfoot}><Icon name="eye" size={13} />The first {docs ? 'documents' : 'rows'}, exactly as the AI sees them: masked columns and privacy rules are applied.{dirty && ' Save your changes to see them here.'}</small>
    </div>
  </section>
}
const short = (n: number) => n >= 1e6 ? `${(n / 1e6).toFixed(1).replace(/\.0$/, '')}M` : n >= 1e4 ? `${Math.round(n / 1e3)}k` : n.toLocaleString()

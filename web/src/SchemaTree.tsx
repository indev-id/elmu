import { NAME } from './brand'
import { useEffect, useMemo, useRef, useState } from 'react'
import { count, type Column, type Table } from './api'
import { Button, Chip, Icon, Note } from './ui'
import css from './Sources.module.css'

/** Notes the AI drafted for one table. */
/** A column's first and last day, as in "2 Jan 2024 – 4 Mar 2024". */
function span([from, to]: [string, string]) {
  const day = (d: string) => new Date(d + 'T00:00:00Z').toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' })
  return from === to ? day(from) : `${day(from)} – ${day(to)}`
}

export type Draft = { schema: string; name: string; note: string; columns: Record<string, string> }
export type Explain = (tables: Table[], signal: AbortSignal) => Promise<Draft[]>

const key = (t: Table) => `${t.schema}.${t.name}`
const ckey = (t: Table, c: Column) => `${key(t)}/${c.name}`
/** Tables go to the AI a few at a time, so progress shows and one bad answer costs little. */
function batches(tables: Table[]) {
  const out: Table[][] = []
  for (const t of tables) {
    const last = out[out.length - 1]
    if (last && last.length < 5 && last.reduce((n, x) => n + x.columns.length, 0) + t.columns.length <= 120) last.push(t)
    else out.push([t])
  }
  return out
}

/**
 * Tables and their columns as a tree. Each table can be shared or not, each column shown or masked,
 * and each of them carries a note that tells the AI what it means.
 * For `documents`, such as MongoDB, only collections are listed: their fields are not set one by one,
 * and fields that look private are masked without asking. `bare` leaves the schema off names.
 */
export function SchemaTree({ tables, onChange, explain, documents, bare }: { tables: Table[]; onChange: (t: Table[]) => void; explain?: Explain; documents?: boolean; bare?: boolean }) {
  const thing = documents ? 'collection' : 'table'
  const label = (t: Table) => (bare ? t.name : key(t))
  const [find, setFind] = useState('')
  const [open, setOpen] = useState<Set<string>>(() => new Set(tables.length <= 3 && !documents ? tables.map(key) : []))
  // Notes the AI wrote and nobody has changed since. Only these and empty notes are filled again.
  const [drafted, setDrafted] = useState<Set<string>>(new Set())
  const [run, setRun] = useState<{ done: number; total: number; now: Set<string> } | null>(null)
  const [said, setSaid] = useState<{ tone: 'good' | 'bad'; text: string } | null>(null)
  const stop = useRef<AbortController | null>(null)
  const latest = useRef(tables)
  latest.current = tables
  useEffect(() => () => stop.current?.abort(), [])

  const q = find.trim().toLowerCase()
  const shown = useMemo(() => !q ? tables.map((t) => ({ t, cols: t.columns, hit: false }))
    : tables.flatMap((t) => {
      if (key(t).toLowerCase().includes(q) || (t.note ?? '').toLowerCase().includes(q)) return [{ t, cols: t.columns, hit: false }]
      const cols = documents ? [] : t.columns.filter((c) => c.name.toLowerCase().includes(q))
      return cols.length ? [{ t, cols, hit: true }] : []
    }), [tables, q])

  const shared = tables.filter((t) => t.allowed)
  const masked = shared.reduce((n, t) => n + t.columns.filter((c) => c.masked).length, 0)
  const notes = tables.reduce((n, t) => n + (t.note ? 1 : 0) + (documents ? 0 : t.columns.filter((c) => c.note).length), 0)

  const edit = (t: Table, change: Partial<Table>) => onChange(latest.current.map((x) => (key(x) === key(t) ? { ...x, ...change } : x)))
  const editCol = (t: Table, c: Column, change: Partial<Column>) => edit(t, { columns: t.columns.map((x) => (x.name === c.name ? { ...x, ...change } : x)) })
  const forget = (k: string) => drafted.has(k) && setDrafted((d) => { const n = new Set(d); n.delete(k); return n })
  const flip = (k: string) => setOpen((o) => { const n = new Set(o); if (n.has(k)) n.delete(k); else n.add(k); return n })

  async function draft(targets: Table[]) {
    if (!explain || run) return
    const ctl = new AbortController()
    stop.current = ctl
    setSaid(null)
    const wrote = new Set<string>()
    const list = batches(targets)
    let done = 0
    try {
      for (const b of list) {
        setRun({ done, total: targets.length, now: new Set(b.map(key)) })
        const got = await explain(b, ctl.signal)
        const fresh = new Set<string>()
        onChange(latest.current.map((t) => {
          const d = got.find((x) => x.schema === t.schema && x.name === t.name)
          if (!d) return t
          const mayFill = (k: string, old?: string) => !old || drafted.has(k) || wrote.has(k)
          const note = d.note && mayFill(key(t), t.note) ? (fresh.add(key(t)), d.note) : t.note
          return { ...t, note, columns: t.columns.map((c) => {
            const n = d.columns[c.name]
            return n && mayFill(ckey(t, c), c.note) ? (fresh.add(ckey(t, c)), { ...c, note: n }) : c
          }) }
        }))
        fresh.forEach((k) => wrote.add(k))
        setDrafted((d) => new Set([...d, ...fresh]))
        done += b.length
      }
      setSaid({ tone: 'good', text: wrote.size ? `The AI drafted ${count(wrote.size, 'note')}. Each is tagged AI until you edit it. Read them through before you save.` : 'Every note was already written, so nothing changed.' })
    } catch (e) {
      if (!ctl.signal.aborted) setSaid({ tone: 'bad', text: (e as Error).message })
      else if (wrote.size) setSaid({ tone: 'good', text: `Stopped. ${count(wrote.size, 'note')} drafted so far.` })
    } finally {
      setRun(null)
      stop.current = null
    }
  }

  const allOpen = shown.length > 0 && shown.every(({ t }) => open.has(key(t)))
  return <div className="schema">
    <div className={css['schema-bar']}>
      <label className="findbox"><Icon name="search" size={15} /><span className="sr">Find a table or column</span>
        <input type="search" placeholder={documents ? 'Find a collection' : 'Find a table or column'} value={find} onChange={(e) => setFind(e.target.value)} /></label>
      {explain && (run
        ? <div className={`row ${css.explaining}`} role="status"><span className="dots" aria-hidden><i /><i /><i /></span><span>Explaining {Math.min(run.done + run.now.size, run.total)} of {run.total}</span>
            <Button kind="text" className="btn text small" onClick={() => stop.current?.abort()}>Stop</Button></div>
        : <span className={css.popwrap}><Button kind="plain" className={`btn plain ${css['ai-btn']}`} disabled={!shared.length} aria-describedby="explain-pop" onClick={() => draft(shared)}><Icon name="spark" size={15} />Explain with AI</Button>
            <div className={css.explainpop} id="explain-pop" role="tooltip"><b><Icon name="spark" size={14} />Explain with AI</b>
              {documents ? <p>Drafts a short note for each shared collection: what one document stands for, and what its fields mean. {NAME}’s AI reads these notes before it writes a query, so answers come out right.</p>
                : <p>Drafts a short note for each shared table, and for columns whose names don’t say what they hold. {NAME}’s AI reads these notes before it writes a query, so answers come out right.</p>}
              <ul><li><Icon name="eye" size={13} />Your AI reads the names, types and 3 example {documents ? 'documents of each collection. Private fields' : 'rows of each table. Masked columns'} stay hidden.</li>
                <li><Icon name="pen" size={13} />Notes you wrote are kept. Drafts are tagged AI until you edit them.</li>
                <li><Icon name="check" size={13} />Nothing is saved until you save.</li></ul></div></span>)}
    </div>
    {run && <div className={css.meter} aria-hidden><i style={{ width: `${(run.done / run.total) * 100}%` }} /></div>}
    {said && <Note tone={said.tone}>{said.text}</Note>}

    <div className={css['schema-sum']}><small>{shared.length} of {count(tables.length, thing)} shared · {documents ? `${count(masked, 'private field')} masked` : `${count(masked, 'column')} masked`} · {count(notes, 'note')}</small>
      <span className="row">
        {tables.length > 6 && <><Button kind="text" className="btn text small" onClick={() => onChange(tables.map((t) => (shown.some((s) => s.t === t) ? { ...t, allowed: true } : t)))}>Share {q ? 'found' : 'all'}</Button>
          <Button kind="text" className="btn text small" onClick={() => onChange(tables.map((t) => (shown.some((s) => s.t === t) ? { ...t, allowed: false } : t)))}>Share none</Button></>}
        {!documents && <Button kind="text" className="btn text small" onClick={() => setOpen(allOpen ? new Set() : new Set(shown.map(({ t }) => key(t))))}>{allOpen ? 'Collapse all' : 'Expand all'}</Button>}
      </span></div>

    <ul className={css.tree}>{shown.slice(0, 200).map(({ t, cols, hit }) => {
      const k = key(t)
      const name = label(t)
      const isOpen = !documents && (hit || open.has(k))
      const m = t.columns.filter((c) => c.masked)
      const busy = run?.now.has(k)
      return <li key={k} className={`${css.tnode}${t.allowed ? '' : ' off'}${busy ? ' busy' : ''}${documents ? ` ${css.flat}` : ''}`}>
        <div className={css.trow}>
          {documents ? <span className={css.twist} aria-hidden><Icon name="folder" size={14} /></span>
            : <button type="button" className={css.twist} aria-expanded={isOpen} aria-label={`${isOpen ? 'Hide' : 'Show'} the columns of ${name}`} onClick={() => flip(k)}><Icon name="chev" size={15} /></button>}
          <input type="checkbox" checked={!!t.allowed} aria-label={`Share ${name}`} onChange={(e) => edit(t, { allowed: e.target.checked })} />
          {documents ? <span className={css.tname}><span className="mono">{name}</span></span>
            : <button type="button" className={css.tname} onClick={() => flip(k)}><span className="mono">{name}</span></button>}
          <small className={css.tmeta}>{documents ? t.approx_rows !== null ? `about ${count(t.approx_rows, 'document')}` : 'a view'
            : <>{t.approx_rows !== null && `about ${count(t.approx_rows, 'row')} · `}{count(t.columns.length, 'column')}</>}</small>
          {m.length > 0 && (documents
            ? <span className={css.tipchip} tabIndex={0} data-tip={`Always masked: ${m.slice(0, 6).map((c) => c.name).join(', ')}${m.length > 6 ? '…' : ''}`}><Chip tone="pink">{count(m.length, 'private field')}</Chip></span>
            : <Chip tone="pink">{m.length} masked</Chip>)}
          {!t.allowed && <Chip tone="plain">Not shared</Chip>}
          {explain && t.allowed && <button type="button" className={`${css.tai} ${css['tip-left']}`} disabled={!!run} data-tip={`Explain this ${thing} with AI`} aria-label={`Explain ${name} with AI`} onClick={() => draft([t])}><Icon name="spark" size={14} /></button>}
        </div>
        <NoteBox className={css.tnote} value={t.note ?? ''} max={600} ai={drafted.has(k)} label={`Note about ${name}`}
          placeholder={!t.allowed ? 'Not shared, so the AI never sees it' : documents ? 'What one document is, and what its fields mean' : 'What one row is, and anything not obvious'}
          onValue={(note) => { edit(t, { note }); forget(k) }} />
        {isOpen && <ul className={`${css.tcols} up`}>{cols.map((c) => {
          const ck = ckey(t, c)
          return <li key={c.name} className={css.crow}>
            <span className={css.cname}><span className="mono">{c.name}</span><small>{c.type}{c.range && <span title="The first and last day in the files. The AI is told, so it can say when a question asks about dates outside them."> · {span(c.range)}</span>}</small></span>
            <NoteBox value={c.note ?? ''} max={300} ai={drafted.has(ck)} label={`Note about ${k}.${c.name}`} placeholder="Add a note" single
              onValue={(note) => { editCol(t, c, { note }); forget(ck) }} />
            <button type="button" className={css.maskbtn} aria-pressed={c.masked} title={c.masked ? 'The AI sees [masked] in place of each value' : 'The AI can read these values'}
              aria-label={`${c.masked ? 'Unmask' : 'Mask'} ${c.name}`} onClick={() => editCol(t, c, { masked: !c.masked })}>
              <Icon name={c.masked ? 'eyeoff' : 'eye'} size={14} />{c.masked ? 'Masked' : 'Shown'}</button>
          </li>
        })}{hit && cols.length < t.columns.length && <li className={`${css.crow} more`}><button type="button" className="btn text small" onClick={() => { setFind(''); setOpen((o) => new Set(o).add(k)) }}>Show all {t.columns.length} columns</button></li>}</ul>}
      </li>
    })}</ul>
    {shown.length > 200 && <p className="muted">Showing the first 200 of {shown.length} {thing}s. Search to narrow it down.</p>}
    {!shown.length && <p className="muted">Nothing matches “{find}”.</p>}
  </div>
}

/** Text that reads as part of the tree until it is hovered or edited. */
function NoteBox({ value, onValue, max, ai, label, placeholder, single, className }: {
  value: string; onValue: (v: string) => void; max: number; ai: boolean; label: string; placeholder: string; single?: boolean; className?: string }) {
  return <div className={`${css.notebox}${ai ? ' ai' : ''}${className ? ' ' + className : ''}`}>
    {ai && <span className={css.aitag} tabIndex={0} data-tip="Generated by AI" aria-label="Generated by AI">AI</span>}
    <textarea rows={1} maxLength={max} value={value} aria-label={label} placeholder={placeholder} spellCheck
      onChange={(e) => onValue(single ? e.target.value.replace(/\n/g, ' ') : e.target.value)}
      onKeyDown={(e) => { if (single && e.key === 'Enter') { e.preventDefault(); e.currentTarget.blur() } }} />
  </div>
}

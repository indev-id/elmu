import { NAME } from './brand'
import { useState } from 'react'
import { api, count, type SourceRow } from './api'
import { Transcript, type Part } from './Chat'
import { Popup } from './Marks'
import { Button, Chip, CodeBox, ConfirmButton, Icon, Link, Note, Pick, Skeleton, Switch, Tick, useAction, useLoad } from './ui'
import css from './Saved.module.css'

type State = 'open' | 'fixed' | 'dismissed'
type Row = { id: string; person: string; question: string; note: string; state: State; reply: string; source_ids: string[]; created_at: string; handled_at: string | null; handled_by: string | null }
type Correction = { id: string; text: string; source_ids: string[]; active: boolean; by: string | null; created_at: string }
type Full = Row & { parts: Part[]; lookups: { source: string; purpose: string; sql: string; error: string | null; rows: number }[]; corrections: Correction[] }
const when = (iso: string) => new Date(iso).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })
const STATE: Record<State, [string, 'orange' | 'green' | 'plain']> = { open: ['Waiting', 'orange'], fixed: ['Corrected', 'green'], dismissed: ['Was right', 'plain'] }

/** Answers people said look wrong, and the corrections that came of them. Admins only. */
export function Reports({ path }: { path: string }) {
  const id = path.match(/^\/reports\/([0-9a-f-]{36})$/)?.[1]
  if (id) return <ReportPage id={id} />
  const fixes = path === '/reports/corrections'
  return <>
    <header><div><h1>Reported answers</h1><p className="muted">When someone says an answer looks wrong, it comes here. What you correct, {NAME} follows from then on.</p></div></header>
    <div className="tabs pagetabs" role="tablist" aria-label="Reported answers">
      <Link to="/reports" role="tab" aria-selected={!fixes}><Icon name="flag" size={14} />Reports</Link>
      <Link to="/reports/corrections" role="tab" aria-selected={fixes}><Icon name="check" size={14} />Corrections</Link>
    </div>
    {fixes ? <Corrections /> : <List />}
  </>
}

function List() {
  const { data, error } = useLoad(() => api<Row[]>('/reports'), 'reports')
  if (!data) return error ? <Note>{error}</Note> : <Skeleton kind="list" />
  if (!data.length) return <div className={css.none}><Icon name="flag" size={22} /><div><b>No reports</b><p>Under each answer people find <b>This looks wrong</b>. What they send shows up here, with how {NAME} looked it up.</p></div></div>
  return <ul className={css.list}>{data.map((r) => <li key={r.id}><Link to={`/reports/${r.id}`} className={`${css.item} ${css.click}`}>
    <span className={css.body}><b className={css.asked}>{r.question}</b>{r.note && <span className={css.question}>“{r.note}”</span>}
      <span className={css.meta}><span>{r.person}</span><span>{when(r.created_at)}</span></span></span>
    <Chip tone={STATE[r.state][1]}>{STATE[r.state][0]}</Chip></Link></li>)}</ul>
}

function ReportPage({ id }: { id: string }) {
  const { data: r, error, load } = useLoad(() => api<Full>(`/reports/${id}`), id)
  const sources = useLoad(() => api<SourceRow[]>('/sources'), 'sources')
  const back = <Link to="/reports" className={css.crumb}><Icon name="chev" size={14} />Reported answers</Link>
  if (!r) return <><header><div>{back}<h1>Report</h1></div></header>{error ? <Note>{error}</Note> : <Skeleton kind="page" />}</>
  return <>
    <header><div>{back}<h1 className={css.askedtitle}>{r.question}</h1><p className="muted">Asked by {r.person}, reported {when(r.created_at)}.</p></div><Chip tone={STATE[r.state][1]}>{STATE[r.state][0]}</Chip></header>
    {r.note && <section className={css.said}><small>What {r.person} said is wrong</small><p>{r.note}</p></section>}
    <section className={css.part}><h2>The answer they got</h2><div className={css.answer}><Transcript messages={[{ role: 'assistant', parts: r.parts, error: null }]} files="" results="" /></div></section>
    <section className={css.part}><h2>How it was worked out</h2>
      {r.lookups.length === 0 ? <p className="muted">No data was looked up for this answer.</p> : r.lookups.map((l, i) => <details key={i} className={css.lookup}>
        <summary><Icon name="chev" size={14} /><span><b>{l.purpose || 'A lookup'}</b><small>{l.source} · {l.error ? 'did not work' : count(l.rows, 'row')}</small></span></summary>
        <CodeBox text={l.sql} label="Query" />{l.error && <Note>{l.error}</Note>}</details>)}
    </section>
    {r.state === 'open' ? <Handle r={r} sources={sources.data} problem={sources.error} onDone={load} />
      : <section className={css.part}><h2>What was decided</h2><p>{r.state === 'fixed' ? 'Marked as wrong' : 'Marked as right'}{r.handled_by && ` by ${r.handled_by}`}{r.handled_at && `, ${when(r.handled_at)}`}.</p>
        {r.reply && <p className={css.reply}>{r.reply}</p>}
        {r.corrections.map((c) => <p key={c.id} className={css.reply}><b>Correction:</b> {c.text}</p>)}
        <div className="row"><Link to="/reports/corrections" className="btn plain">See all corrections</Link></div></section>}
  </>
}

function Handle({ r, sources, problem, onDone }: { r: Full; sources?: SourceRow[]; problem: string; onDone: () => Promise<void> }) {
  const [wrong, setWrong] = useState<boolean>()
  const [text, setText] = useState('')
  const [reply, setReply] = useState('')
  const act = useAction()
  const about = (sources ?? []).filter((s) => r.source_ids.includes(s.id))
  const known = about.map((s) => s.id)
  const names = about.map((s) => s.name)
  // With its source removed, a correction would reach every question, so that takes a yes.
  const [everyone, setEveryone] = useState(false)
  const lost = !!sources && r.source_ids.length > 0 && !known.length
  const correcting = !!wrong && !!text.trim()
  const send = () => act.run(async () => {
    await api(`/reports/${r.id}`, { fixed: wrong, reply, correction: wrong && text.trim() ? { text, source_ids: known } : null })
    await onDone()
  })
  return <section className={css.part}><h2>Your decision</h2>
    <form className={`stack ${css.panel}`} onSubmit={(e) => { e.preventDefault(); send() }}>
      <div className={css.two}>
        <Pick on={wrong === true} onPick={() => setWrong(true)} icon="flag" title="It was wrong" sub={`Tell ${NAME} how to get it right.`} />
        <Pick on={wrong === false} onPick={() => setWrong(false)} icon="shield" title="It was right" sub="Explain why to the person who asked." />
      </div>
      {wrong && <div className="field"><label htmlFor="fix">What should {NAME} do from now on?</label>
        <textarea id="fix" rows={3} maxLength={600} value={text} placeholder="e.g. Sales means paid orders only. Leave out orders with status refunded." onChange={(e) => setText(e.target.value)} aria-describedby="fix-help" />
        <small id="fix-help">{names.length ? `Followed in every question about ${names.join(' and ')}.` : !sources || lost ? '' : 'Followed in every question.'} Leave it empty if you fixed the cause elsewhere, such as in a table’s note. Don’t write anything here that people asking shouldn’t know.</small>
        {lost && <Tick checked={everyone} onChange={setEveryone}>The source this was about is gone. Follow it in every question.</Tick>}</div>}
      {wrong !== undefined && <div className="field"><label htmlFor="reply">Reply to {r.person} <span className="muted">Optional</span></label>
        <textarea id="reply" rows={2} maxLength={1000} value={reply} onChange={(e) => setReply(e.target.value)} /><small>They see it under the answer in their chat.</small></div>}
      <Note>{act.error || problem}</Note>
      <div className="row"><Button type="submit" busy={act.busy} disabled={wrong === undefined || act.busy || (correcting && (!sources || (lost && !everyone)))}>{correcting ? 'Save correction' : 'Close this report'}</Button></div>
    </form></section>
}

function Corrections() {
  const { data, error, load } = useLoad(() => api<Correction[]>('/corrections'), 'corrections')
  const sources = useLoad(() => api<SourceRow[]>('/sources'), 'sources')
  const [adding, setAdding] = useState(false)
  const act = useAction()
  const about = (c: Correction) => c.source_ids.map((id) => sources.data?.find((s) => s.id === id)?.name ?? (sources.data ? 'a removed source' : '…')).join(', ')
  const change = (c: Correction, active: boolean) => act.run(async () => { await api(`/corrections/${c.id}`, { active }, 'PATCH'); await load() })
  return <>
    <div className="row spread"><p className={`muted ${css.lead}`}>The AI follows these in chats and in connected AI apps, over anything it worked out before. Chat on your website does not get them.</p>
      <Button onClick={() => setAdding(true)}><Icon name="plus" />Add a correction</Button></div>
    <Note>{error || sources.error || act.error}</Note>
    {!data ? !error && <Skeleton kind="list" /> : !data.length ? <div className={css.none}><Icon name="check" size={22} /><div><b>No corrections yet</b><p>Write one when you decide a report, or add one here if you already know what the AI gets wrong.</p></div></div>
      : <ul className={css.list}>{data.map((c) => <li key={c.id} className={css.item}>
        <Switch on={c.active} label={`Follow: ${c.text}`} busy={act.busy} onChange={(v) => change(c, v)} />
        <div className={`${css.body} ${c.active ? '' : css.off}`}><p>{c.text}</p><div className={css.meta}><span>{c.source_ids.length ? `About ${about(c)}` : 'About everything'}</span><span>{c.by ? `${c.by}, ` : ''}{when(c.created_at)}</span></div></div>
        <ConfirmButton ask="Remove it" onConfirm={() => act.run(async () => { await api(`/corrections/${c.id}`, undefined, 'DELETE'); await load() })}><Icon name="trash" size={14} /><span className="sr">Remove</span></ConfirmButton></li>)}</ul>}
    {adding && <AddCorrection sources={sources.data} onClose={() => { setAdding(false); load() }} />}
  </>
}

function AddCorrection({ sources, onClose }: { sources?: SourceRow[]; onClose: () => void }) {
  const [text, setText] = useState('')
  const [picked, setPicked] = useState<Set<string>>(new Set())
  const act = useAction()
  const flip = (id: string, on: boolean) => { const n = new Set(picked); if (on) n.add(id); else n.delete(id); setPicked(n) }
  const save = () => act.run(async () => { await api('/corrections', { text, source_ids: [...picked] }); onClose() })
  return <Popup title="Add a correction" icon="check" onClose={onClose} busy={act.busy}>
    <form className="stack" onSubmit={(e) => { e.preventDefault(); save() }}>
      <div className="field"><label htmlFor="new-fix">What should {NAME} do?</label>
        <textarea id="new-fix" rows={3} required maxLength={600} value={text} placeholder="e.g. An active customer ordered in the last 90 days." onChange={(e) => setText(e.target.value)} /></div>
      <fieldset className={css.pickers}><legend>Which sources is it about?</legend>{!sources && <p className="muted small">Loading the sources…</p>}{sources?.map((s) => <Tick key={s.id} checked={picked.has(s.id)} onChange={(v) => flip(s.id, v)}>{s.name}</Tick>)}
        <small className="muted">Only questions from people who can use all of them get it. Choose none for every question.</small></fieldset>
      <Note>{act.error}</Note>
      <div className="row"><Button type="submit" busy={act.busy} disabled={!sources || !text.trim() || act.busy}>Save</Button></div>
    </form>
  </Popup>
}

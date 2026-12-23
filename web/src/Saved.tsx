import { NAME } from './brand'
import { useEffect, useState } from 'react'
import { api, type SourceRow } from './api'
import { Popup } from './Marks'
import { Button, Chip, ConfirmButton, Field, Icon, Link, Note, Select, Skeleton, Switch, Tick, go, useAction, useLoad } from './ui'
import css from './Saved.module.css'

type Every = 'day' | 'weekday' | 'week' | 'month'
type Row = {
  id: string; title: string; question: string; source_ids: string[]; chat_id: string | null; from_chat: string | null; last_run_at: string | null; created_at: string
  every: Every | null; at: string | null; weekday: number | null; month_day: number | null; zone: string | null; email: boolean | null; paused: boolean | null; next_at: string | null; running: boolean | null; problem: string | null
}
type Data = { saved: Row[]; mail: boolean }
const DAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday']
const HERE = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
const when = (iso: string) => new Date(iso).toLocaleString(undefined, { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
const nth = (n: number) => `${n}${n % 10 === 1 && n !== 11 ? 'st' : n % 10 === 2 && n !== 12 ? 'nd' : n % 10 === 3 && n !== 13 ? 'rd' : 'th'}`
const rhythm = (r: Row) => `${r.every === 'day' ? 'Every day' : r.every === 'weekday' ? 'Every weekday' : r.every === 'week' ? `Every ${DAYS[(r.weekday ?? 1) - 1]}` : `Every month on the ${nth(r.month_day ?? 1)}`} at ${r.at?.slice(0, 5)}${r.zone !== HERE ? ` (${r.zone})` : ''}`

/** Questions the person keeps, to ask again by hand or on a schedule. */
export function Saved() {
  const { data, error, load } = useLoad(() => api<Data>('/saved'), 'saved')
  const sources = useLoad(() => api<SourceRow[]>('/sources'), 'sources')
  const [open, setOpen] = useState<{ what: 'edit' | 'schedule'; row: Row } | { what: 'new' }>()
  const act = useAction()
  // While Elmu is asking one, look again until it is done.
  const working = !!data?.saved.some((r) => r.running)
  useEffect(() => {
    if (!working) return
    const t = setInterval(load, 4000)
    return () => clearInterval(t)
  }, [working, load])
  const [asking, setAsking] = useState('')
  const run = (r: Row) => { setAsking(r.id); act.run(async () => go(`/chat/${(await api<{ chat: string }>(`/saved/${r.id}/run`, {})).chat}`)).finally(() => setAsking('')) }
  const remove = (r: Row) => act.run(async () => { await api(`/saved/${r.id}`, undefined, 'DELETE'); await load() })
  const close = () => { setOpen(undefined); load() }
  return <>
    <header><div><h1>Saved questions</h1><p className="muted">Ask them again whenever you need today’s figures, or have {NAME} ask them for you. Only you see these.</p></div>
      <Button onClick={() => setOpen({ what: 'new' })}><Icon name="plus" />New question</Button></header>
    <Note>{error || sources.error || act.error}</Note>
    {!data ? !error && <Skeleton kind="list" /> : data.saved.length === 0
      ? <div className={css.none}><Icon name="bookmark" size={22} /><div><b>Nothing saved yet</b><p>Under any answer, choose <b>Save question</b>. {NAME} then remembers how it worked the answer out, so the figures are counted the same way each time.</p></div></div>
      : <ul className={css.list}>{data.saved.map((r) => <li key={r.id} className={css.item}>
        <div className={css.body}>
          <h2>{r.title}</h2>
          {r.question.trim() !== r.title && <p className={css.question}>{r.question}</p>}
          <div className={css.meta}>
            {r.source_ids.map((id) => sources.data?.find((s) => s.id === id)).map((s, i) => s ? <span key={s.id}><Icon name="db" size={13} />{s.name}</span> : sources.data && <span key={i} className={css.gone}>A source you can’t use any more</span>)}
            {r.chat_id && r.last_run_at ? <Link to={`/chat/${r.chat_id}`}>Last asked {when(r.last_run_at)}</Link> : r.from_chat && <Link to={`/chat/${r.from_chat}`}>Open the first answer</Link>}
          </div>
          {r.every && <div className={css.plan}>
            <Icon name={r.paused ? 'pause' : 'clock'} size={15} /><span>{rhythm(r)}{r.email ? ', also by email' : ''}</span>
            {r.running ? <Chip tone="violet">Asking now</Chip> : r.paused ? <Chip tone="plain">Paused</Chip> : r.next_at && <small>Next {when(r.next_at)}</small>}
          </div>}
          {r.problem && !r.running && <p className={css.problem}><Icon name="ban" size={14} /><span>Last time: {r.problem}</span></p>}
        </div>
        <div className={css.acts}>
          <Button kind="plain" busy={asking === r.id} disabled={act.busy || !!r.running} onClick={() => run(r)}><Icon name="play" size={14} />Ask now</Button>
          <Button kind="text" onClick={() => setOpen({ what: 'schedule', row: r })}><Icon name="clock" size={14} />{r.every ? 'Change schedule' : 'Schedule'}</Button>
          <Button kind="text" onClick={() => setOpen({ what: 'edit', row: r })}><Icon name="pen" size={14} />Edit</Button>
          <ConfirmButton ask="Remove it" onConfirm={() => remove(r)}><Icon name="trash" size={14} /><span className="sr">Remove {r.title}</span></ConfirmButton>
        </div>
      </li>)}</ul>}
    {open && open.what !== 'schedule' && sources.data && <EditDialog row={open.what === 'edit' ? open.row : undefined} sources={sources.data.filter((s) => s.active || (open.what === 'edit' && open.row.source_ids.includes(s.id)))} onClose={close} />}
    {open?.what === 'schedule' && <ScheduleDialog row={open.row} mail={!!data?.mail} onClose={close} />}
  </>
}

function EditDialog({ row, sources, onClose }: { row?: Row; sources: SourceRow[]; onClose: () => void }) {
  const [title, setTitle] = useState(row?.title ?? '')
  const [question, setQuestion] = useState(row?.question ?? '')
  const [picked, setPicked] = useState(new Set((row?.source_ids ?? sources.map((s) => s.id)).filter((id) => sources.some((s) => s.id === id))))
  const act = useAction()
  const flip = (id: string, on: boolean) => { const n = new Set(picked); if (on) n.add(id); else n.delete(id); setPicked(n) }
  const save = () => act.run(async () => {
    const body = { title, question, sources: [...picked] }
    await (row ? api(`/saved/${row.id}`, body, 'PATCH') : api('/saved', body))
    onClose()
  })
  return <Popup title={row ? 'Edit question' : 'New saved question'} icon="bookmark" onClose={onClose} busy={act.busy}>
    <form className="stack" onSubmit={(e) => { e.preventDefault(); save() }}>
      <div className="field"><label htmlFor="q-text">Question</label>
        <textarea id="q-text" rows={3} required maxLength={4000} value={question} placeholder="e.g. How much did each store sell in the last 7 days?" onChange={(e) => setQuestion(e.target.value)} />
        <small>{row && question.trim() !== row.question ? `${NAME} works out a changed question from the start.` : 'Words like “last week” follow the day it is asked.'}</small></div>
      <Field label="Short name" maxLength={70} value={title} onValue={setTitle} placeholder="Optional, e.g. Weekly sales" />
      <fieldset className={css.pickers}><legend>Ask about</legend>{sources.map((s) => <Tick key={s.id} checked={picked.has(s.id)} onChange={(v) => flip(s.id, v)}>{s.name}{!s.active && ' (paused)'}</Tick>)}
        {!sources.length && <p className="muted small">You have no data source to ask about yet.</p>}</fieldset>
      <Note>{act.error}</Note>
      <div className="row"><Button type="submit" busy={act.busy} disabled={!question.trim() || !picked.size || act.busy}>Save</Button></div>
    </form>
  </Popup>
}

function ScheduleDialog({ row, mail, onClose }: { row: Row; mail: boolean; onClose: () => void }) {
  const [every, setEvery] = useState<Every>(row.every ?? 'weekday')
  const [at, setAt] = useState(row.at?.slice(0, 5) ?? '08:00')
  const [weekday, setWeekday] = useState(row.weekday ?? 1)
  const [day, setDay] = useState(row.month_day ?? 1)
  const [zone, setZone] = useState(row.zone ?? HERE)
  const [email, setEmail] = useState(!!row.email && mail)
  const [paused, setPaused] = useState(!!row.paused)
  const act = useAction()
  const save = () => act.run(async () => { await api(`/saved/${row.id}/schedule`, { every, at, weekday, month_day: day, zone, email, paused }, 'PUT'); onClose() })
  const stop = () => act.run(async () => { await api(`/saved/${row.id}/schedule`, undefined, 'DELETE'); onClose() })
  return <Popup title="Ask on a schedule" icon="clock" onClose={onClose} busy={act.busy}>
    <form className="stack" onSubmit={(e) => { e.preventDefault(); save() }}>
      <p className={css.what}>{row.title}</p>
      <div className={css.times}>
        <Select label="How often" value={every} onValue={(v) => setEvery(v as Every)} options={[['day', 'Every day'], ['weekday', 'Monday to Friday'], ['week', 'Every week'], ['month', 'Every month']]} />
        {every === 'week' && <Select label="Day" value={String(weekday)} onValue={(v) => setWeekday(Number(v))} options={DAYS.map((d, i) => [String(i + 1), d])} />}
        {every === 'month' && <Select label="Day of the month" value={String(day)} onValue={(v) => setDay(Number(v))} options={Array.from({ length: 31 }, (_, i) => [String(i + 1), nth(i + 1)])} />}
        <Field label="Time" type="time" required value={at} onValue={setAt} />
      </div>
      {every === 'month' && day > 28 && <small className="muted">In shorter months it is asked on the last day.</small>}
      {zone === HERE ? <small className="muted">In your time zone, {HERE}.</small>
        : <Select label="Time zone" value={zone} onValue={setZone} options={[[zone, zone], [HERE, `${HERE}, where you are now`]]} />}
      <div className={css.toggle}>
        <Switch on={email} onChange={setEmail} busy={!mail} label="Also send it by email">Also send it by email</Switch>
        <small className="muted">{mail ? 'To the address you sign in with. The answer is always in your chats too.' : `The answer shows up in your chats. ${NAME} can email it too, once an admin sets up a mail server under Settings.`}</small>
      </div>
      {row.every && <Switch on={paused} onChange={setPaused} label="Pause">Pause for now</Switch>}
      <Note>{act.error}</Note>
      <div className="row"><Button type="submit" busy={act.busy}>Save schedule</Button>{row.every && <Button kind="text" disabled={act.busy} onClick={stop}>Remove schedule</Button>}</div>
    </form>
  </Popup>
}

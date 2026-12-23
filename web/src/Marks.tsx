import { NAME } from './brand'
import { useState, type ReactNode } from 'react'
import { api } from './api'
import { Button, Copy, Field, Icon, Link, Note, useAction, useDialog, type IconName } from './ui'
import css from './Saved.module.css'

export type Report = { state: 'open' | 'fixed' | 'dismissed'; reply: string }
/** What the owner of a chat sees beside an answer: whether they reported it, and whether its question is saved. */
export type Marks = { id?: number; report?: Report | null; saved?: string | null }

/** A small window with one job. Closing it, by any way, calls `onClose`. `art`, such as a logo, takes the icon's place. */
export function Popup({ title, icon, art, wide, children, onClose, busy }: { title: string; icon: IconName; art?: ReactNode; wide?: boolean; children: ReactNode; onClose: () => void; busy?: boolean }) {
  const box = useDialog(busy)
  return <dialog {...box.bind} className={`confirm ${css.popup}${wide ? ` ${css.wide}` : ''}`} aria-label={title} onClose={onClose} onCancel={(e) => { if (busy) e.preventDefault() }}>
    <div className="stack">
      <div className="confirm-head">{art ?? <span className={css.dot} aria-hidden><Icon name={icon} size={16} /></span>}<h2>{title}</h2>
        <button type="button" className={`btn text ${css.close}`} aria-label="Close" disabled={busy} onClick={box.close}><Icon name="x" size={16} /></button></div>
      {children}
    </div>
  </dialog>
}

/** The row under a finished answer: copy it, save its question, or say it looks wrong. */
export function AnswerMarks({ m, words, asked }: { m: Marks; words: string; asked: string }) {
  const [now, setNow] = useState<Marks>({})
  const [open, setOpen] = useState<'save' | 'report'>()
  const act = useAction()
  const saved = now.saved !== undefined ? now.saved : m.saved
  const report = now.report !== undefined ? now.report : m.report
  const undo = () => act.run(async () => { await api(`/reports/message/${m.id}`, undefined, 'DELETE'); setNow({ ...now, report: null }) })
  return <div className={css.marks}>
    <div className={css.markrow}>
      <Copy text={words} label="Copy" />
      {m.id !== undefined && (saved
        ? <Link to="/saved" className="btn text small"><Icon name="bookmark" size={14} />Saved</Link>
        : <button type="button" className="btn text small" onClick={() => setOpen('save')}><Icon name="bookmark" size={14} />Save question</button>)}
      {m.id !== undefined && !report && <button type="button" className="btn text small" onClick={() => setOpen('report')}><Icon name="flag" size={14} />This looks wrong</button>}
    </div>
    {report && <div className={`${css.reported} ${css[report.state]}`} role="status">
      <Icon name={report.state === 'open' ? 'flag' : report.state === 'fixed' ? 'check' : 'shield'} size={15} />
      <div><b>{report.state === 'open' ? 'You reported this answer' : report.state === 'fixed' ? 'An admin corrected this' : 'An admin checked this and found it right'}</b>
        <p>{report.state === 'open' ? 'An admin will look at it. Their reply will show here.' : report.reply || (report.state === 'fixed' ? 'Ask again to get an answer with the correction.' : 'They left no note.')}</p></div>
      {report.state === 'open' && <Button kind="text" busy={act.busy} onClick={undo}>Take it back</Button>}
    </div>}
    <Note>{act.error}</Note>
    {open === 'save' && <SaveDialog message={m.id!} asked={asked} onDone={(id) => setNow({ ...now, saved: id })} onClose={() => setOpen(undefined)} />}
    {open === 'report' && <ReportDialog message={m.id!} onDone={(r) => { setNow({ ...now, report: r }); setOpen(undefined) }} onClose={() => setOpen(undefined)} />}
  </div>
}

function ReportDialog({ message, onDone, onClose }: { message: number; onDone: (r: Report) => void; onClose: () => void }) {
  const [note, setNote] = useState('')
  const act = useAction()
  const send = () => act.run(async () => onDone((await api<{ report: Report }>('/reports', { message, note })).report))
  return <Popup title="This looks wrong" icon="flag" onClose={onClose} busy={act.busy}>
    <form className="stack" onSubmit={(e) => { e.preventDefault(); send() }}>
      <div className="field"><label htmlFor="report-note">What looks wrong? <span className="muted">Optional</span></label>
        <textarea id="report-note" rows={3} maxLength={1000} autoFocus value={note} placeholder="e.g. Refunds should not count as sales." onChange={(e) => setNote(e.target.value)} /></div>
      <p className={css.quiet}><Icon name="eye" size={15} /><span>Admins will see this question and this answer, with your name. The rest of the chat stays private.</span></p>
      <Note>{act.error}</Note>
      <div className="row"><Button type="submit" busy={act.busy}>Send to an admin</Button></div>
    </form>
  </Popup>
}

function SaveDialog({ message, asked, onDone, onClose }: { message: number; asked: string; onDone: (id: string) => void; onClose: () => void }) {
  const [title, setTitle] = useState('')
  const [question, setQuestion] = useState(asked)
  const [done, setDone] = useState(false)
  const act = useAction()
  const save = () => act.run(async () => { onDone((await api<{ id: string }>('/saved', { message, title, question })).id); setDone(true) })
  if (done) return <Popup title="Question saved" icon="bookmark" onClose={onClose}>
    <p className="muted">Ask it again with one click, or have {NAME} ask it for you every day, week or month.</p>
    <div className="row"><Link to="/saved" className="btn primary">Open saved questions</Link></div>
  </Popup>
  return <Popup title="Save this question" icon="bookmark" onClose={onClose} busy={act.busy}>
    <form className="stack" onSubmit={(e) => { e.preventDefault(); save() }}>
      <div className="field"><label htmlFor="save-question">Question</label>
        <textarea id="save-question" rows={3} required maxLength={4000} value={question} onChange={(e) => setQuestion(e.target.value)} aria-describedby="save-help" />
        <small id="save-help">It is asked without the rest of this chat, so it should make sense by itself.</small></div>
      <Field label="Short name" maxLength={70} value={title} onValue={setTitle} placeholder="Optional, e.g. Weekly sales" />
      <Note>{act.error}</Note>
      <div className="row"><Button type="submit" busy={act.busy} disabled={!question.trim() || act.busy}>Save</Button></div>
    </form>
  </Popup>
}

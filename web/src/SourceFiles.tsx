import { NAME } from './brand'
import { useEffect, useRef, useState } from 'react'
import { api, count, type Source } from './api'
import { Button, Icon, Note, Switch, useAction, useLoad, type IconName } from './ui'
import css from './SourceFiles.module.css'

type Status = {
  state: 'idle' | 'running' | 'failed'; done: number; total: number; started?: string; finished?: string; error?: string
  read_documents: boolean; private: boolean
  files: number; data: number; documents: number; other: number; read: number; failed: number; skipped: number; passages: number
}
type Data = {
  state: 'idle' | 'listing' | 'downloading' | 'loading'; done: number; total: number; started?: string; error?: string
  loaded_at?: string; tables: number; files: number; skipped: string[]
}
type FileRow = { key: string; size: number; modified?: string; sort: 'data' | 'document' | 'other'; status: string; note: string; passages: number }
type Listing = { status: Status; data?: Data; folders: [string, number][]; files: FileRow[]; total: number }

const SORTS: [string, string][] = [['', 'All files'], ['document', 'Documents'], ['data', 'Data'], ['other', 'Other']]
const ICON: Record<FileRow['sort'], IconName> = { document: 'file', data: 'db', other: 'image' }

function size(b: number) {
  if (b < 1024) return `${b} B`
  if (b < 1024 * 1024) return `${Math.round(b / 1024)} KB`
  return `${(b / 1024 / 1024).toFixed(1)} MB`
}
function when(at?: string) {
  if (!at) return ''
  return new Date(at).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' })
}
function ago(at?: string) {
  if (!at) return ''
  const m = Math.round((Date.now() - new Date(at).getTime()) / 60000)
  if (m < 1) return 'just now'
  if (m < 60) return `${m} min ago`
  if (m < 60 * 24) return count(Math.round(m / 60), 'hour') + ' ago'
  return when(at)
}
function state(f: FileRow): [string, string] {
  if (f.sort === 'data') return ['Data table', 'plain']
  if (f.sort === 'other') return ['Listed only', 'plain']
  if (f.status === 'read') return [`Searchable · ${count(f.passages, 'passage')}`, 'good']
  if (f.status === 'failed') return ['Could not read', 'bad']
  if (f.status === 'skipped') return ['Skipped', 'warn']
  return ['Waiting', 'plain']
}

/** A file source's files: which folders Elmu reads, how documents are read, and how far it has got. */
export function FilesTab({ s, onSaved }: { s: Source; onSaved: () => Promise<unknown> }) {
  const [folder, setFolder] = useState('')
  const [find, setFind] = useState('')
  const [sort, setSort] = useState('')
  const [shown, setShown] = useState(find)
  useEffect(() => { const t = setTimeout(() => setShown(find), 250); return () => clearTimeout(t) }, [find])
  const q = new URLSearchParams({ folder, name: shown.trim(), sort }).toString()
  const { data, error, load } = useLoad(() => api<Listing>(`/sources/${s.id}/files?${q}`), q)
  const act = useAction()
  const [said, setSaid] = useState('')

  // While Elmu is reading, the numbers move: ask again every few seconds until it is done.
  const running = data?.status.state === 'running' || (data?.data != null && data.data.state !== 'idle')
  const loadRef = useRef(load)
  loadRef.current = load
  useEffect(() => {
    if (!running) return
    const t = setInterval(() => loadRef.current(), 2500)
    return () => clearInterval(t)
  }, [running])

  const sync = (again: boolean) => act.run(async () => {
    await api(`/sources/${s.id}/files/sync`, { again })
    setSaid(again ? 'Reading every document again.' : 'Checking for new and changed files.')
    await load()
  })

  const st = data?.status
  const parts = folder ? folder.split('/') : []
  return <div className={css.files}>
    {data?.data && <DataCard d={data.data} active={s.active} />}
    {st && <StatusCard st={st} busy={act.busy} active={s.active} onSync={sync} />}
    <Note>{act.error || error}</Note><Note tone="good">{said}</Note>
    <Settings s={s} st={st} onSaved={async () => { await onSaved(); await load(); setSaid(`Saved. ${NAME} is checking the files again.`) }} />

    <section className={css.browser}>
      <div className={css.toolbar}>
        <div className={css.crumbs} role="group" aria-label="Folder">
          <button type="button" onClick={() => setFolder('')} aria-current={!folder || undefined}><Icon name="bucket" size={15} />{s.target?.prefix ? s.target.prefix.split('/').pop() : s.target?.database}</button>
          {parts.map((p, i) => <span key={i}><Icon name="chev" size={12} /><button type="button" onClick={() => setFolder(parts.slice(0, i + 1).join('/'))} aria-current={i === parts.length - 1 || undefined}>{p}</button></span>)}
        </div>
        <div className={css.filters}>
          <div className="tabs" role="group" aria-label="Kind">{SORTS.map(([v, t]) => <button key={v} type="button" aria-pressed={sort === v} onClick={() => setSort(v)}>{t}</button>)}</div>
          <label className="findbox small"><Icon name="search" size={14} /><span className="sr">Find a file</span><input type="search" placeholder="Find a file" value={find} onChange={(e) => setFind(e.target.value)} /></label>
        </div>
      </div>

      {data && data.folders.length > 0 && <ul className={css.folders}>{data.folders.map(([name, n]) =>
        <li key={name}><button type="button" onClick={() => setFolder(folder ? `${folder}/${name}` : name)}><Icon name="folder" size={16} /><span>{name}</span><small>{count(n, 'file')}</small></button></li>)}</ul>}

      {!data ? <div className={css.loading} aria-busy><i /><i /><i /></div>
        : data.files.length === 0 ? <p className={css.empty}><Icon name="search" size={18} />{shown || sort ? 'No files match.' : folder ? `No files in this folder. It may be one ${NAME} skips.` : st?.files ? 'No files here.' : `${NAME} has not listed any files yet. Check now to list them.`}</p>
        : <>
          <table className={css.table}>
            <thead><tr><th>Name</th><th>Size</th><th>Changed</th><th>Status</th></tr></thead>
            <tbody>{data.files.map((f) => {
              const [label, tone] = state(f)
              const rel = folder ? f.key.slice(folder.length + 1) : f.key
              return <tr key={f.key}>
                <td><span className={css.name}><span className={`${css.kind} ${f.sort}`}><Icon name={ICON[f.sort]} size={14} /></span><span className="mono" title={f.key}>{rel}</span></span></td>
                <td className={css.num}>{size(f.size)}</td>
                <td className={css.num}>{when(f.modified)}</td>
                <td><span className={`${css.pill} ${tone}`}>{label}</span>{f.note && <small className={css.why}>{f.note}</small>}</td>
              </tr>
            })}</tbody>
          </table>
          {data.total > data.files.length && <p className="muted small">Showing the newest {data.files.length} of {count(data.total, 'file')}. Search or open a folder to find others.</p>}
        </>}
    </section>
  </div>
}

/** How the data files are loading into tables: where it has got to, when it last finished, and what was left out. */
function DataCard({ d, active }: { d: Data; active: boolean }) {
  const running = d.state !== 'idle'
  const pct = d.total ? Math.round((d.done / d.total) * 100) : 0
  const tone = running ? 'busy' : d.error ? 'bad' : 'good'
  const headline = running
    ? d.state === 'downloading' ? `Downloading changed files · ${d.done} of ${d.total}`
      : d.state === 'loading' ? (d.total ? `Loading tables · ${d.done.toLocaleString()} of ${count(d.total, 'file')}` : 'Loading tables')
      : 'Checking the data files'
    : d.error ? 'The last load did not finish'
    : d.loaded_at ? `${count(d.tables, 'table')} from ${count(d.files, 'data file')}`
    : 'Data files not loaded yet'
  const sub = running ? (d.loaded_at ? 'Questions use the tables loaded before until this is done. You can leave this page.' : 'Questions can use these files once this is done. You can leave this page.')
    : d.error ? d.error
    : d.loaded_at ? `Last loaded ${ago(d.loaded_at)}. Only tables whose files changed are loaded again. ${NAME} looks for changes when the source is used, at most every 5 minutes.`
    : !active ? 'Nothing is loaded while the source is paused.'
    : `${NAME} loads them the first time someone asks about this source, or when you check now.`
  return <div className={`${css.status} ${tone}`}>
    <span className={css.bigicon}><Icon name={running ? 'refresh' : d.error ? 'x' : 'db'} size={22} /></span>
    <div className="grow">
      <b>{headline}</b><small>{sub}</small>
      {running && d.total > 0 && <div className={css.bar} role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100} aria-label="Loading data files"><i style={{ width: `${pct}%` }} /></div>}
    </div>
    {d.skipped.length > 0 && <details className={css.leftout}>
      <summary><Icon name="ban" size={14} />{count(d.skipped.length, 'data file')} left out</summary>
      <ul>{d.skipped.map((f) => <li key={f}>{f}</li>)}</ul>
    </details>}
  </div>
}

function StatusCard({ st, busy, active, onSync }: { st: Status; busy: boolean; active: boolean; onSync: (again: boolean) => void }) {
  const running = st.state === 'running'
  const pct = st.total ? Math.round((st.done / st.total) * 100) : 0
  const tone = st.state === 'failed' ? 'bad' : running ? 'busy' : 'good'
  const headline = !active ? 'Paused'
    : running ? (st.total ? `Reading documents · ${st.done} of ${st.total}` : 'Checking the files')
    : st.state === 'failed' ? 'The last check did not finish'
    : !st.read_documents ? 'Files listed; documents are not read'
    : `${count(st.read, 'document')} searchable`
  const sub = !active ? 'Nothing is read while the source is paused. What was read from its documents has been removed.'
    : st.state === 'failed' ? st.error ?? ''
    : running ? `You can leave this page. ${NAME} keeps going in the background.`
    : `Checked ${ago(st.finished) || 'not yet'}. ${NAME} checks for new and changed files every hour.`
  return <div className={`${css.status} ${tone}`}>
    <span className={css.bigicon}><Icon name={st.state === 'failed' ? 'x' : running ? 'refresh' : 'file'} size={22} /></span>
    <div className="grow">
      <b>{headline}</b><small>{sub}</small>
      {running && st.total > 0 && <div className={css.bar} role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100} aria-label="Reading documents"><i style={{ width: `${pct}%` }} /></div>}
    </div>
    {active && <div className={css.statusact}>
      <Button kind="plain" busy={busy} disabled={running} onClick={() => onSync(false)}><Icon name="refresh" size={15} />Check now</Button>
    </div>}
    <dl className={css.counts}>
      <div><dt>Files</dt><dd>{st.files.toLocaleString()}</dd></div>
      <div><dt>Documents</dt><dd>{st.documents.toLocaleString()}</dd></div>
      <div><dt>Data files</dt><dd>{st.data.toLocaleString()}</dd></div>
      <div><dt>Other</dt><dd>{st.other.toLocaleString()}</dd></div>
      {(st.failed > 0 || st.skipped > 0) && <div className="warn"><dt>Not read</dt><dd>{(st.failed + st.skipped).toLocaleString()}</dd></div>}
    </dl>
  </div>
}

/** Which folders to read, and how documents are read. Saving checks the files again. */
function Settings({ s, st, onSaved }: { s: Source; st?: Status; onSaved: () => Promise<unknown> }) {
  const start = { include: s.target?.include ?? [], exclude: s.target?.exclude ?? [], read: st?.read_documents ?? true, private: st?.private ?? true }
  const [draft, setDraft] = useState(start)
  const [open, setOpen] = useState(false)
  const act = useAction()
  useEffect(() => { if (st) setDraft((d) => ({ ...d, read: st.read_documents, private: st.private })) }, [st?.read_documents, st?.private])
  const dirty = JSON.stringify(draft) !== JSON.stringify(start)
  const save = () => act.run(async () => { await api(`/sources/${s.id}`, { files: draft }, 'PATCH'); setOpen(false); await onSaved() })
  const summary = [
    draft.include.length ? `Only ${draft.include.map((f) => f + '/').join(', ')}` : 'Every folder',
    draft.exclude.length ? `except ${draft.exclude.map((f) => f + '/').join(', ')}` : '',
  ].filter(Boolean).join(' ')
  return <section className={css.settings}>
    <button type="button" className={css.settingshead} aria-expanded={open} onClick={() => setOpen(!open)}>
      <Icon name="gear" size={16} /><span className="grow"><b>What {NAME} reads</b><small>{summary} · {draft.read ? 'documents are searched' : 'documents are only listed'}{draft.read && draft.private ? ', personal details hidden' : ''}</small></span><Icon name="chev" size={14} />
    </button>
    {open && <div className={css.settingsbody}>
      <Folders label="Only these folders" help={`Leave empty to read every folder. ${NAME} only looks inside these.`} value={draft.include} onChange={(include) => setDraft({ ...draft, include })} placeholder="e.g. policies" />
      <Folders label="Skip these folders" help="Backups, exports and other clutter. Skipped files are not listed or read." value={draft.exclude} onChange={(exclude) => setDraft({ ...draft, exclude })} placeholder="e.g. backups" />
      <div className={css.switches}>
        <Switch on={draft.read} label="Read documents" onChange={(read) => setDraft({ ...draft, read })}>
          <span><b>Read documents</b><small>PDF, Word, PowerPoint, web pages and text files are split into passages the AI can search. Turning this off removes what was read.</small></span></Switch>
        <Switch on={draft.private} label="Hide personal details in documents" onChange={(v) => setDraft({ ...draft, private: v })}>
          <span><b>Hide personal details</b><small>Emails, phone numbers, card and bank account numbers are masked before any text is stored. This source's privacy rules always apply as well.</small></span></Switch>
      </div>
      <Note>{act.error}</Note>
      <div className="row"><Button busy={act.busy} disabled={!dirty} onClick={save}>Save and check again</Button>
        {dirty && <Button kind="text" onClick={() => setDraft(start)}>Discard</Button>}</div>
    </div>}
  </section>
}

function Folders({ label, help, value, onChange, placeholder }: { label: string; help: string; value: string[]; onChange: (v: string[]) => void; placeholder: string }) {
  const [text, setText] = useState('')
  const add = () => {
    const f = text.trim().replace(/^\/+|\/+$/g, '')
    if (f && !value.includes(f)) onChange([...value, f])
    setText('')
  }
  return <div className={css.folderfield}>
    <b>{label}</b><small>{help}</small>
    <div className={css.chips}>
      {value.map((f) => <span key={f} className={css.fchip}><Icon name="folder" size={13} /><span className="mono">{f}/</span>
        <button type="button" aria-label={`Remove ${f}`} onClick={() => onChange(value.filter((x) => x !== f))}><Icon name="x" size={12} /></button></span>)}
      <input value={text} placeholder={placeholder} aria-label={label} onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ',') { e.preventDefault(); add() } else if (e.key === 'Backspace' && !text && value.length) onChange(value.slice(0, -1)) }} onBlur={add} />
    </div>
  </div>
}

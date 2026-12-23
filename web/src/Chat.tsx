import { NAME } from './brand'
import { createContext, memo, useContext, useEffect, useRef, useState, type ReactNode } from 'react'
import { api, count, type Project, type SourceRow, type User } from './api'
import { Chart, words, type Cell, type ChartSpec } from './Chart'
import { Composer, bytes, type Sent } from './Composer'
import { attach, bornAs, enqueue, forget, resend, retitle, runOf, settled, start, stop, unqueue, useQueue, useRun } from './live'
import { Markdown } from './Markdown'
import { AnswerMarks, type Marks } from './Marks'
import { ShareDialog } from './Share'
import { Typed } from './Typed'
import { Backdrop, Brand, Button, ConfirmButton, Icon, Link, Note, Skeleton, go, type IconName } from './ui'
import { NiceTable, StatCards, workingOn, type StatsSpec, type TableSpec } from './Views'
import css from './Chat.module.css'

type Query = { type: 'query'; id: string; source: string; purpose: string; columns: string[]; rows: Cell[][]; truncated: boolean; ms: number; error: string | null; running: boolean; cached?: boolean; total?: number; more?: boolean }
type FilePart = { type: 'file' } & Sent
/** A web search, or a page read, with what it found. */
type Web = { type: 'web'; id: string; search: boolean; what: string; found: { title: string; url: string }[]; running: boolean; error: string | null }
/** A look through a file source's documents: a search, a document read, or a list of its files. */
type Files = { type: 'files'; id: string; source: string; action: 'search' | 'read' | 'list'; what: string; found: string[]; count: number; running: boolean; error: string | null }
export type Part = { type: 'text'; text: string } | Query | Web | Files | ({ type: 'chart'; query: string } & ChartSpec) | ({ type: 'stats' } & StatsSpec) | ({ type: 'table' } & TableSpec) | FilePart | Next
type Next = { type: 'next'; questions: string[]; clarify?: boolean }
export type Message = { role: 'user' | 'assistant'; parts: Part[]; error: string | null; kind?: string | null } & Marks
const textOf = (m?: Message) => m?.parts.map((p) => (p.type === 'text' ? p.text : '')).join('\n') ?? ''
const filesOf = (m?: Message) => (m?.parts.filter((p): p is FilePart => p.type === 'file') ?? []) as Sent[]

export function ChatPage({ id, project, user, onChange }: { id?: string; project?: Project; user: User; onChange: () => void }) {
  const [sources, setSources] = useState<SourceRow[]>()
  const [off, setOff] = useState<Set<string>>(new Set())
  const [title, setTitle] = useState('')
  const [saved, setSaved] = useState<Message[]>([])
  const [loading, setLoading] = useState(false)
  const [problem, setProblem] = useState('')
  const [draft, setDraft] = useState<string>()
  const [sharing, setSharing] = useState(false)
  // Opens the chat again, as after a lost connection.
  const [nonce, setNonce] = useState(0)
  const end = useRef<HTMLDivElement>(null)
  const stick = useRef(true)
  const run = useRun(id ?? draft)
  const waiting = useQueue(id ?? draft)
  const messages = run?.messages ?? saved
  const busy = run?.busy ?? false
  const down = (behavior?: ScrollBehavior) => { stick.current = true; requestAnimationFrame(() => end.current?.scrollIntoView({ behavior })) }

  // Paused sources cannot be asked about, so they are left out of the picker.
  useEffect(() => { api<SourceRow[]>('/sources').then((s) => setSources(s.filter((x) => x.active)), (e: Error) => setProblem(e.message)) }, [])
  useEffect(() => {
    let here = true
    const going = id ? runOf(id) : undefined
    setSaved([]); setProblem(''); setDraft(undefined); setLoading(false)
    // An answer still being written is picked up where it is, and so is a question that never got through.
    if (going?.busy || going?.unsent) { setTitle(going.title); setOff(going.off); down(); return }
    setTitle(''); setOff(new Set())
    if (!id) return
    forget(id)
    setLoading(true)
    Promise.all([api<{ title: string; sources: string[]; messages: Message[]; running: boolean }>(`/chats/${id}`), api<SourceRow[]>('/sources')]).then(([c, s]) => {
      if (!here) return
      const left = new Set(s.filter((x) => !c.sources.includes(x.id)).map((x) => x.id))
      setTitle(c.title); setOff(left)
      // Still being written on the server, as after a reload: follow it from where it is.
      if (c.running) attach(id, c.messages, c.title, left, onChange)
      // A question with no answer after it was cut off, for example when Elmu restarted.
      else setSaved(settled(c.messages))
      down()
      // Opening the chat marked it read, so its dot in the list goes.
      onChange()
    }, (e: Error) => { if (here) setProblem(e.message) }).finally(() => { if (here) setLoading(false) })
    return () => { here = false }
  }, [id, nonce])
  // A new chat's first question that failed goes when the person leaves it.
  useEffect(() => () => { if (draft && !runOf(draft)?.busy) forget(draft) }, [draft])

  // Keeps the newest words in view, until the person scrolls up to read.
  useEffect(() => {
    let was = scrollY
    const on = () => { if (innerHeight + scrollY > document.documentElement.scrollHeight - 160) stick.current = true; else if (scrollY < was) stick.current = false; was = scrollY }
    addEventListener('scroll', on, { passive: true })
    return () => removeEventListener('scroll', on)
  }, [])
  useEffect(() => { if (run && stick.current) end.current?.scrollIntoView() }, [run])
  // Words appear a little at a time, after the answer has arrived, so the view follows the page growing too.
  const talk = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const box = talk.current
    if (!box) return
    const grow = new ResizeObserver(() => { if (stick.current && (runOf(id ?? draft ?? '')?.busy || box.querySelector('.answer.typing'))) end.current?.scrollIntoView() })
    grow.observe(box)
    return () => grow.disconnect()
  }, [id, draft])

  const ask = (text: string, files: Sent[] = []) => {
    setProblem('')
    const chosen = (sources ?? []).filter((s) => !off.has(s.id)).map((s) => s.id)
    const now = id ?? draft
    if (busy && now) { enqueue(now, { text, files, sources: chosen, off, project: project?.id, onChange }); down('smooth'); return }
    const key = start({ chat: id, project: project?.id, text, files, sources: chosen, off, title, before: run?.unsent?.before ?? messages, onChange, as: draft })
    if (!id) setDraft(key)
    down('smooth')
  }
  const halt = () => { const key = id ?? draft; if (key) stop(key) }
  // Answers the last question again, in place of the answer that did not finish.
  const retry = (i: number) => {
    if (busy) return
    setProblem('')
    const chosen = (sources ?? []).filter((s) => !off.has(s.id)).map((s) => s.id)
    const now = id ?? draft
    if (now && run?.unsent) { resend(now, { sources: chosen, off, onChange }); down('smooth'); return }
    if (!id) return
    start({ chat: id, text: '', files: [], sources: chosen, off, title, before: messages.slice(0, i), onChange, again: true })
    down('smooth')
  }

  if (user.role === 'viewer') return <main className="up"><div className="empty"><h1>Nothing here yet</h1><p className="muted">Viewers open reports that others share with them. To ask questions yourself, ask an admin to make you a member.</p></div></main>
  const rename = (t: string) => { if (id && t.trim() && t !== title) { setTitle(t); retitle(id, t); api(`/chats/${id}`, { title: t }, 'PATCH').then(onChange, (e: Error) => setProblem(e.message)) } }
  const remove = () => { halt(); api(`/chats/${id}`, undefined, 'DELETE').then(() => { onChange(); go('/') }, (e: Error) => setProblem(e.message)) }
  // Stays the same when a new chat gets its id, so nothing typed meanwhile is lost.
  const place = id ? bornAs(id) ?? id : draft ?? 'new'
  const composer = <Composer key={place} sources={sources} off={off} setOff={setOff} busy={busy} stopping={!!run?.stopping} follow={messages.length > 0} onAsk={ask} onStop={halt} />
  const fresh = !loading && messages.length === 0 && !problem
  return <main className="chat">
    {fresh && !id && <Backdrop />}
    {id && <header><input aria-label="Chat title" key={title} defaultValue={title} maxLength={70} onBlur={(e) => rename(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur() }} />
      <button type="button" className={`btn text ${css.sharebtn}`} disabled={busy || messages.length === 0} title={busy ? 'Share the chat when the answer is done' : 'Share this chat'} onClick={() => setSharing(true)}><Icon name="share" />Share</button>
      <ConfirmButton ask="Delete this chat" onConfirm={remove}><Icon name="trash" /><span className="sr">Delete</span></ConfirmButton></header>}
    {sharing && id && <ShareDialog chat={id} me={user} onClose={() => setSharing(false)} />}
    <div className={css.talk} ref={talk}><RowsFrom.Provider value={id ? `/chats/${id}/results` : ''}>
      {loading ? <Skeleton kind="chat" /> : fresh ? <Welcome project={project} user={user} sources={sources} onAsk={ask} composer={composer} /> : messages.map((m, i) => m.role === 'user'
        ? <Said key={`${place}:${i}`} m={m} />
        : <Answer key={`${place}:${i}`} m={m} busy={busy && i === messages.length - 1} admin={user.role === 'admin'}
          again={i === messages.length - 1 && !busy && (id || run?.unsent) ? () => (m.kind === 'offline' ? setNonce((n) => n + 1) : retry(i)) : undefined}
          auto={i === messages.length - 1 && !!run && !run.busy && m.kind === 'busy' && !tried.has(`${id}:${i}`) ? () => { tried.add(`${id}:${i}`); retry(i) } : undefined}
          onAsk={i === messages.length - 1 && !busy && waiting.length === 0 ? ask : undefined} asked={id ? textOf(messages[i - 1]) : undefined} />)}
      {waiting.map((q, n) => <div key={q.id} className={`${css['said-wrap']} ${css.queued}`}>
        {q.text && <div className={css.said}><Markdown text={q.text} /></div>}
        {!q.text && q.files.length > 0 && <div className={css.said}><p>{q.files.length === 1 ? q.files[0]!.name : `${q.files.length} files`}</p></div>}
        <span className={css.qline}><Icon name="clock" size={13} />{n === 0 ? 'Next, once this answer is done' : `Waiting, ${n + 1} in line`}
          <button type="button" className="linkish" onClick={() => unqueue((id ?? draft)!, q.id)}>Remove</button></span>
      </div>)}
      <Note>{problem}</Note>
      <div ref={end} className="end" />
    </RowsFrom.Provider></div>
    {sources && sources.length > 0 && !fresh && <div className={css.dock}>{composer}<p>{NAME} shows how it got each answer, so check anything that matters.</p></div>}
  </main>
}

function Welcome({ project, user, sources, onAsk, composer }: { project?: Project; composer: ReactNode; user: User; sources?: SourceRow[]; onAsk: (t: string) => void }) {
  if (!sources) return <Skeleton kind="welcome" />
  if (!sources.length) return <div className="empty"><Brand art="mark" size={34} /><h1>Nothing to ask about yet</h1><p className="muted">{user.role === 'admin' ? `Add a source and ${NAME} can start answering.` : 'Ask an admin to give you access to a source.'}</p>{user.role === 'admin' && <Link to="/sources/new" className="btn primary">Add a source</Link>}</div>
  const ideas = sources.some((s) => s.name === 'Sample coffee company')
    ? ['How did revenue change month by month this year?', 'Which products bring in the most money?', 'Which cities do our customers come from?']
    : ['What can you tell me about this data?', 'What changed most over the last few months?', 'Which groups are the largest?']
  return <div className={`${css.hello} up`}><Brand art="mark" />{project && <span className={css.inside}><Icon name="folder" size={14} />{project.name}</span>}<h1>What would you like to know, {user.name.split(' ')[0]}?</h1>
    {composer}
    <div className="ideas">{ideas.map((t) => <button key={t} type="button" onClick={() => onAsk(t)}>{t}</button>)}</div></div>
}

/** A chat to read, as on a shared link. Pictures come from `files`, which checks the link. */
export function Transcript({ messages, files, results }: { messages: Message[]; files: string; results: string }) {
  return <RowsFrom.Provider value={results}>{messages.map((m, i) => m.role === 'user' ? <Said key={i} m={m} files={files} /> : <Answer key={i} m={m} busy={false} />)}</RowsFrom.Provider>
}

/** Where the rest of a saved result's rows come from. A chat opens with the first rows of each; the others load on demand. */
const RowsFrom = createContext('')
const loaded = new Map<string, Promise<Query>>()
function useAllRows(q: Query) {
  const base = useContext(RowsFrom)
  const [all, setAll] = useState<Query>()
  const get = async (): Promise<Query> => {
    if (!q.more || !base) return q
    const url = `${base}/${encodeURIComponent(q.id)}`
    let p = loaded.get(url)
    if (!p) {
      p = api<{ rows: Cell[][] }>(url).then((r) => ({ ...q, rows: r.rows, more: false }))
      loaded.set(url, p)
      p.catch(() => loaded.delete(url))
    }
    const got = await p
    setAll(got)
    return got
  }
  return { q: all ?? q, get }
}
const totalOf = (q: Query) => q.total ?? q.rows.length

/** The person's question: what they attached, then their words, formatted as they wrote them. */
const Said = memo(function Said({ m, files: base = '/api/files' }: { m: Message; files?: string }) {
  const files = filesOf(m)
  const text = textOf(m)
  return <div className={css['said-wrap']}>
    {files.length > 0 && <ul className={css.saidfiles}>{files.map((f) => f.kind === 'image'
      ? <li key={f.id}><a href={`${base}/${f.id}`} target="_blank" rel="noreferrer" title={f.name}><img src={`${base}/${f.id}`} alt={f.name} loading="lazy" /></a></li>
      : <li key={f.id} className={css.doc}><span className={css.ficon}><Icon name="file" size={18} /></span><span className={css.fmeta}><b>{f.name}</b><small>{(f.name.split('.').pop() ?? 'file').toUpperCase().slice(0, 5)} · {bytes(f.size)}</small></span></li>)}</ul>}
    {text && <div className={css.said}><Markdown text={text} /></div>}
  </div>
})

/** Answers that were tried again by themselves once, so a second failure waits for the person. */
const tried = new Set<string>()

/** Drawn again only when something in it changed, so a long chat stays quick while a new answer arrives.
 *  `asked` is the question, given only in the person's own chat, where the answer can be saved or reported. */
const Answer = memo(function Answer({ m, busy, again, auto, admin, onAsk, asked }: { m: Message; busy: boolean; asked?: string; again?: () => void; auto?: () => void; admin?: boolean; onAsk?: (t: string) => void }) {
  const queries = m.parts.filter((p): p is Query => p?.type === 'query')
  const shown = new Set(m.parts.map((p) => (p?.type === 'chart' || p?.type === 'stats' || p?.type === 'table' ? p.query : '')))
  const last = m.parts.at(-1)
  const words = textOf(m).trim()
  const q = (id: string) => queries.find((x) => x.id === id)
  const next = m.parts.find((p): p is Next => p?.type === 'next')
  // Words arriving show as typing; once nothing new has come for a moment, the working line says what is going on.
  const flowing = useFresh(busy ? `${m.parts.length}:${words.length}` : '', 900) && last?.type === 'text' && !!last.text
  const lastText = m.parts.map((p) => p?.type).lastIndexOf('text')
  return <article className={`answer${busy && flowing ? ' typing' : ''}`} aria-busy={busy}>
    {m.parts.map((p, i) => !p ? null : p.type === 'text' ? <Typed key={i} text={p.text} live={busy && i === lastText} />
      : p.type === 'query' ? !shown.has(p.id) && !p.error && <Step key={i} q={p} />
      : p.type === 'web' ? <WebStep key={i} w={p} />
      : p.type === 'files' ? <FilesStep key={i} f={p} />
        : p.type === 'stats' ? <StatCards key={i} spec={p} q={q(p.query)} details={q(p.query) && <div className="box"><Result q={q(p.query)!} /></div>} />
          : p.type === 'table' ? q(p.query) && <section key={i} className="box up" aria-label={p.title}><Result title={p.title} q={q(p.query)!} table={(r, all) => <NiceTable spec={p} q={r} total={totalOf(r)} onAll={all} />} /></section>
            : p.type === 'chart' ? <ChartCard key={i} spec={p} q={q(p.query)} /> : null)}
    {busy && !flowing && <Working parts={m.parts} />}
    {m.error && <Trouble m={m} again={again} auto={auto} admin={admin} />}
    {!busy && next && onAsk && !m.error && <Suggested next={next} onAsk={onAsk} />}
    {!busy && words && !m.error && <AnswerMarks key={m.id} m={asked === undefined ? {} : m} words={words} asked={asked ?? ''} />}
  </article>
})

/** True while `sig` changed within the last `ms`. */
function useFresh(sig: string, ms: number) {
  const [fresh, setFresh] = useState(false)
  useEffect(() => {
    if (!sig) { setFresh(false); return }
    setFresh(true)
    const t = setTimeout(() => setFresh(false), ms)
    return () => clearTimeout(t)
  }, [sig, ms])
  return fresh
}

/** What to say for each kind of trouble, and what its button does. */
const TROUBLE: Record<string, { icon: IconName; title: string; say?: string; act: string }> = {
  stopped: { icon: 'stop', title: 'You stopped this answer', say: 'Nothing after this point was looked up.', act: 'Answer it again' },
  busy: { icon: 'clock', title: 'The AI is busy right now', say: `${NAME} tried a few times without luck. This usually passes within a minute.`, act: 'Try again' },
  setup: { icon: 'spark', title: 'The AI model is not working', act: 'Try again' },
  limit: { icon: 'search', title: 'This question was too big for one answer', say: 'Try a shorter period, or ask about one part at a time.', act: 'Try again' },
  refused: { icon: 'shield', title: 'The AI did not answer this', say: 'Try asking it another way.', act: 'Try again' },
  interrupted: { icon: 'refresh', title: 'This answer was cut off', say: `${NAME} restarted before it was finished.`, act: 'Try again' },
  offline: { icon: 'globe', title: `Lost the connection to ${NAME}`, say: `Check your connection. ${NAME} keeps working on the answer meanwhile, so open this chat again in a moment to see it.`, act: 'Check again' },
  other: { icon: 'x', title: 'Something went wrong', act: 'Try again' },
}

/** What went wrong, in plain words, with the way forward. A busy AI is tried again by itself once. */
function Trouble({ m, again, auto, admin }: { m: Message; again?: () => void; auto?: () => void; admin?: boolean }) {
  const kind = m.kind && TROUBLE[m.kind] ? m.kind : 'other'
  const t = TROUBLE[kind]!
  const [left, setLeft] = useState(auto ? 15 : 0)
  const fire = useRef(auto)
  fire.current = auto
  useEffect(() => {
    if (!left) return
    const timer = setTimeout(() => (left === 1 ? fire.current?.() : setLeft(left - 1)), 1000)
    return () => clearTimeout(timer)
  }, [left])
  return <div className={`${css.trouble} ${kind}`} role={kind === 'stopped' ? 'status' : 'alert'}>
    <span className={css.troubleicon}><Icon name={t.icon} size={16} /></span>
    <div className={css.troublebody}>
      <b>{t.title}</b>
      <p>{t.say ?? m.error}{kind === 'setup' && !admin && ' Let an admin know.'}</p>
      {(again || (kind === 'setup' && admin)) && <div className={css.troubleacts}>
        {again && (left > 0
          ? <><span className={css.countdown} aria-live="polite">Trying again in {left}s</span><Button kind="text" onClick={() => setLeft(0)}>Cancel</Button><Button kind="plain" onClick={() => { setLeft(0); again() }}>Try now</Button></>
          : <Button kind={kind === 'stopped' ? 'plain' : 'primary'} onClick={again}><Icon name="refresh" size={14} />{t.act}</Button>)}
        {kind === 'setup' && admin && <Link to="/engine" className="btn text">Open AI engine</Link>}
      </div>}
    </div>
  </div>
}

/** Questions the AI suggests asking next, or, when it asked back, the answers to pick from. */
function Suggested({ next, onAsk }: { next: Next; onAsk: (t: string) => void }) {
  if (next.clarify) return <div className={`${css.choices} up`} role="group" aria-label="Pick an answer">{next.questions.map((q) => <button key={q} type="button" onClick={() => onAsk(q)}>{q}</button>)}</div>
  return <div className={`${css.nexts} up`} role="group" aria-label="Ask next"><span className={css.nexthead}>Ask next</span>
    {next.questions.map((q) => <button key={q} type="button" onClick={() => onAsk(q)}><Icon name="arrow" size={14} /><span>{q}</span></button>)}</div>
}

/** One lookup. Closed it is a single line; open it shows what came back. A lookup that failed is not shown: Elmu tried again. */
function Step({ q }: { q: Query }) {
  return <details className={`step ${q.error ? css.failed : ''}`}><summary><span className="dot">{q.running ? <span className="dots"><i /><i /><i /></span> : <Icon name={q.error ? 'x' : 'check'} size={13} />}</span>
    <b>{q.purpose || 'Looked something up'}</b><small>{q.running ? `Reading ${q.source}` : q.error ? 'Did not work' : `${q.source}, ${q.truncated ? 'first ' : ''}${count(totalOf(q), 'result')}`}</small>
    {q.cached && <small className={css.reused} title={`The same lookup ran in the last few minutes, so ${NAME} used that result instead of asking the database again.`}>Reused from a few minutes ago</small>}</summary>
    {!q.running && <Result q={q} />}</details>
}

const host = (u: string) => { try { return new URL(u).hostname.replace(/^www\./, '') } catch { return u } }

/** A web search or a page the AI read. Open, it lists the pages, each a link that opens in a new tab. */
function WebStep({ w }: { w: Web }) {
  const read = w.found[0]
  const label = w.search ? (w.what ? <>Searched the web for <q>{w.what}</q></> : 'Searched the web') : <>Read <q>{read?.title ?? host(w.what)}</q></>
  const sub = w.running ? (w.search ? 'Searching' : `Opening ${host(w.what)}`) : w.error ? w.error : w.search ? count(w.found.length, 'result') : host(read?.url ?? w.what)
  return <details className={`step ${w.error ? css.failed : ''}`}><summary><span className="dot">{w.running ? <span className="dots"><i /><i /><i /></span> : <Icon name={w.error ? 'x' : 'globe'} size={13} />}</span>
    <b>{label}</b><small>{sub}</small></summary>
    {!w.running && w.found.length > 0 && <ul className={css.weblinks}>{w.found.map((f) => <li key={f.url}>
      <a href={f.url} target="_blank" rel="noopener noreferrer nofollow"><span>{f.title}</span><small>{host(f.url)}</small><Icon name="external" size={13} /></a></li>)}</ul>}
  </details>
}

/** A document's name as people know it: the file name, without its folder or ending. */
const docName = (path: string) => (path.split('/').pop() ?? path).replace(/\.[a-z0-9]{1,5}$/i, '').replace(/[-_]+/g, ' ')

function FilesStep({ f }: { f: Files }) {
  const label = f.action === 'search' ? <>Searched {f.source} for <q>{f.what}</q></> : f.action === 'read' ? <>Read <q>{docName(f.what)}</q></> : <>Looked through the files in {f.source}</>
  const sub = f.running ? (f.action === 'search' ? 'Searching the documents' : f.action === 'read' ? 'Reading' : 'Listing') : f.error ? f.error
    : f.action === 'search' ? (f.found.length ? `Found in ${count(f.found.length, 'document')}` : 'Nothing matched') : f.action === 'read' ? count(f.count, 'passage') : count(f.count, 'file')
  const list = f.action === 'read' ? [] : f.found
  return <details className={`step ${f.error ? css.failed : ''}`}><summary><span className="dot">{f.running ? <span className="dots"><i /><i /><i /></span> : <Icon name={f.error ? 'x' : 'file'} size={13} />}</span>
    <b>{label}</b><small>{sub}</small></summary>
    {!f.running && list.length > 0 && <ul className={css.weblinks}>{list.map((k) => <li key={k}><span><span>{docName(k)}</span><small>{k.includes('/') ? k.slice(0, k.lastIndexOf('/')) : ''}</small></span></li>)}</ul>}
  </details>
}

/** The logo turns while the AI works, with a few words on what it is doing. */
function Working({ parts }: { parts: Part[] }) {
  const [tick, setTick] = useState(0)
  const tail = parts.at(-1)
  const sig = parts.length + ':' + (tail?.type === 'query' || tail?.type === 'web' || tail?.type === 'files' ? String(tail.running) : '')
  useEffect(() => { setTick(0); const t = setInterval(() => setTick((n) => n + 1), 1000); return () => clearInterval(t) }, [sig])
  const words = workingOn(parts as Parameters<typeof workingOn>[0], tick)
  return <div className={css.thinking} role="status" aria-live="polite"><Brand art="loader" size={24} /><span key={words} className={css.shimmer}>{words}</span></div>
}

function Result({ q: first, chart, title, table }: { q: Query; chart?: ReactNode; title?: string; table?: (q: Query, all: () => Promise<unknown>) => ReactNode }) {
  const [tab, setTab] = useState(chart ? 'Chart' : 'Table')
  const { q, get } = useAllRows(first)
  const [problem, setProblem] = useState('')
  const all = () => get().catch((e: Error) => { setProblem(e.message); return q })
  return <div className="stack"><div className="head">{title && <h2>{title}</h2>}{chart && <div className="tabs" role="group" aria-label="View">{['Chart', 'Table'].map((t) => <button key={t} type="button" aria-pressed={tab === t} onClick={() => setTab(t)}>{t}</button>)}</div>}
    <button type="button" className="btn text small" onClick={() => void all().then(csv)}><Icon name="down" size={15} />CSV</button></div>
    {tab === 'Chart' ? chart : table ? table(q, all) : <Grid q={q} onAll={all} />}
    <Note>{problem}</Note>
    <small className={css.fromline}>From {q.source}{q.truncated ? ', first rows only' : ''}. Read-only, with private fields hidden.</small></div>
}

function ChartCard({ spec, q }: { spec: ChartSpec; q?: Query }) {
  if (!q) return null
  return <section className="box up" aria-label={spec.title}><Result title={spec.title} q={q} chart={<Chart spec={spec} columns={q.columns} rows={q.rows} />} /></section>
}

function Grid({ q, onAll }: { q: Query; onAll: () => Promise<unknown> }) {
  const [all, setAll] = useState(false)
  const total = totalOf(q)
  const rows = all ? q.rows : q.rows.slice(0, 20)
  const num = q.columns.map((_, i) => q.rows.some((r) => r[i] !== null) && q.rows.every((r) => r[i] === null || typeof r[i] === 'number' || /^-?\d+(\.\d+)?$/.test(String(r[i]))))
  if (!q.rows.length) return <p className="muted">Nothing matched.</p>
  return <><div className="scroll" tabIndex={0} role="region" aria-label="Result"><table><thead><tr>{q.columns.map((c, i) => <th key={i} scope="col" className={num[i] ? 'num' : undefined} title={c}>{words(c)}</th>)}</tr></thead>
    <tbody>{rows.map((r, i) => <tr key={i}>{r.map((v, j) => <td key={j} className={num[j] ? 'num' : undefined}><Value v={v} /></td>)}</tr>)}</tbody></table></div>
    {total > 20 && !all && <div><Button kind="text" onClick={() => onAll().then(() => setAll(true))}>Show all {total}</Button></div>}
    {q.truncated && <small>{NAME} stopped reading after {count(total, 'result')}.</small>}</>
}
const Masked = () => <span className="masked"><Icon name="lock" size={13} />masked</span>
/** A privacy rule may hide part of a text, such as an email inside a sentence; each hidden part shows as its own chip. */
export const Value = ({ v }: { v: Cell }) => v === null ? <i>empty</i> : v === '[masked]' ? <Masked />
  : typeof v === 'string' && v.includes('[masked]') ? <>{v.split('[masked]').map((s, i) => <span key={i}>{i > 0 && <Masked />}{s}</span>)}</>
  : <>{typeof v === 'object' ? JSON.stringify(v) : String(v)}</>

function csv(q: Query) {
  // A spreadsheet runs cells that start like a formula, so those get a leading apostrophe.
  const cell = (v: Cell) => { let s = v === null ? '' : String(v); if (/^[=+\-@\t\r]/.test(s) && !/^-?\d+(\.\d+)?$/.test(s)) s = "'" + s; return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s }
  const url = URL.createObjectURL(new Blob(['﻿' + [q.columns.map(words), ...q.rows].map((r) => r.map(cell).join(',')).join('\r\n')], { type: 'text/csv' }))
  const a = document.createElement('a')
  a.href = url
  a.download = `${(q.purpose || 'elmu').replace(/[^\p{L}\p{N}]+/gu, '-').toLowerCase()}.csv`
  a.click()
  setTimeout(() => URL.revokeObjectURL(url), 1000)
}

import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent } from 'react'
import { Chart, type Cell, type ChartSpec } from '../Chart'
import { Typed } from '../Typed'
import { ElmuArt as Brand, Icon } from '../ui'
import { NiceTable, StatCards, type StatsSpec, type TableSpec } from '../Views'
import './widget.css'

export type Look = {
  color: string; shape: 'rounded' | 'soft' | 'square'; position: 'right' | 'left'; theme: 'light' | 'dark' | 'auto'
  title: string; subtitle: string; greeting: string; placeholder: string; starters: string[]
  launcher: 'icon' | 'label'; label: string; logo: string; branding: boolean
}
type Data = { columns: string[]; rows: Cell[][] }
type FileInfo = { id: string; name: string; kind: string; size: number; mime?: string }
type VPart =
  | { type: 'text'; text: string }
  | { type: 'query'; running: boolean; purpose: string; failed?: boolean }
  | { type: 'web'; running: boolean; search: boolean; what: string }
  | ({ type: 'chart'; data?: Data } & ChartSpec)
  | ({ type: 'stats'; data?: Data } & StatsSpec)
  | ({ type: 'table'; data?: Data } & TableSpec)
  | ({ type: 'file' } & FileInfo)
  | { type: 'next'; questions: string[]; clarify?: boolean }
type Msg = { role: 'user' | 'assistant'; parts: VPart[]; error: string | null }
type Boot = { session: string; look: Look; uploads: boolean; name: string | null; chat: { id: string; messages: Msg[] } | null; max_chars: number; preview: boolean }

const key = decodeURIComponent(location.pathname.split('/').filter(Boolean).pop() ?? '')
/** Where this browser tab keeps its session, so moving between the site's pages does not start a new one. */
const KEPT = `elmu:session:${key}`
const previewing = new URLSearchParams(location.search).get('preview') === '1'

/** Where the frame sits. Browsers that know say so; the others give the page that opened it. */
function ancestors(): string[] {
  const a = (location as Location & { ancestorOrigins?: DOMStringList }).ancestorOrigins
  if (a?.length) return Array.from(a)
  try { return document.referrer ? [new URL(document.referrer).origin] : [] } catch { return [] }
}
const parent = window.parent !== window ? window.parent : null
const parentOrigin = ancestors()[0]
function tell(msg: Record<string, unknown>) { parent?.postMessage({ elmu: 1, ...msg }, parentOrigin ?? '*') }

function storage(kind: 'localStorage' | 'sessionStorage'): Storage | null {
  try { const s = window[kind]; s.setItem('elmu:t', '1'); s.removeItem('elmu:t'); return s } catch { return null }
}
const local = storage('localStorage')
const session = storage('sessionStorage')
const random = () => Array.from(crypto.getRandomValues(new Uint8Array(18)), (b) => b.toString(16).padStart(2, '0')).join('')
function visitorId() {
  const k = `elmu:${previewing ? 'preview' : 'visitor'}:${key}`
  let v = local?.getItem(k) ?? ''
  if (!/^[A-Za-z0-9_-]{16,100}$/.test(v)) { v = random(); local?.setItem(k, v) }
  return v
}

/** Waits briefly for the page to say who the visitor is. */
function hello(): Promise<string | null> {
  if (!parent) return Promise.resolve(null)
  return new Promise((done) => {
    const t = setTimeout(() => finish(null), 1500)
    function on(e: MessageEvent) {
      if (e.source !== parent || (parentOrigin && e.origin !== parentOrigin) || e.data?.elmu !== 1 || e.data.type !== 'hello') return
      finish(typeof e.data.identity === 'string' ? e.data.identity : null)
    }
    function finish(v: string | null) { clearTimeout(t); removeEventListener('message', on); done(v) }
    addEventListener('message', on)
    tell({ type: 'ready' })
  })
}

class Problem extends Error { constructor(m: string, public status: number) { super(m) } }
async function call(path: string, init: RequestInit & { token?: string }) {
  const headers: Record<string, string> = { 'x-elmu': '1', ...(init.headers as Record<string, string>) }
  if (init.token) headers['x-elmu-session'] = init.token
  let res: Response
  try { res = await fetch(`/api${path}`, { ...init, headers, credentials: previewing ? 'same-origin' : 'omit' }) } catch { throw new Problem('You seem to be offline. Check your connection and try again.', 0) }
  if (!res.ok) throw new Problem((await res.json().catch(() => null))?.error ?? 'Something went wrong. Please try again.', res.status)
  return res
}

/** A colour that reads on top of the brand colour. */
export function onColor(hex: string) {
  const n = (i: number) => { const c = parseInt(hex.slice(i, i + 2), 16) / 255; return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4 }
  const l = 0.2126 * n(1) + 0.7152 * n(3) + 0.0722 * n(5)
  // White reads best on most brand colours; light ones, such as yellow, get dark text.
  return 1.05 / (l + 0.05) >= 3 ? '#ffffff' : '#14101c'
}
/** The widget's own logo, or Elmu's mark drawn in the colour that reads on the brand colour. */
export function Mark({ look, size }: { look: Pick<Look, 'logo' | 'color'>; size: number }) {
  if (look.logo) return <img src={look.logo} alt="" />
  return <span className="w-mark" style={{ '--logo': /^#[0-9a-f]{6}$/i.test(look.color) ? onColor(look.color) : '#fff' } as CSSProperties}><Brand art="mark" size={size} /></span>
}
const RADIUS = { rounded: [22, 999, 18], soft: [14, 18, 12], square: [4, 6, 4] } as const

export function Widget({ demo }: { demo?: { look: Look } }) {
  const [boot, setBoot] = useState<Boot | null>(null)
  const [failed, setFailed] = useState('')
  const [open, setOpen] = useState(() => !!demo || session?.getItem(`elmu:open:${key}`) === '1')
  const [full, setFull] = useState(false)
  const [messages, setMessages] = useState<Msg[]>([])
  const [chat, setChat] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [draft, setDraft] = useState('')
  const [files, setFiles] = useState<(FileInfo & { sending?: boolean })[]>([])
  const [notice, setNotice] = useState('')
  const [dark, setDark] = useState(() => matchMedia('(prefers-color-scheme: dark)').matches)
  const identity = useRef<string | null>(null)
  const launcherRef = useRef<HTMLButtonElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const fileRef = useRef<HTMLInputElement>(null)
  const stopRef = useRef<AbortController | null>(null)
  const [announce, setAnnounce] = useState('')
  const busyRef = useRef(false)
  const pending = useRef(false)
  const stick = useRef(true)
  const byUser = useRef(false)
  const closing = useRef(false)

  /** Starts, or picks up, the visitor's session. With `keep`, only the session changes and the chat on screen stays. */
  const start = useCallback(async (keep = false) => {
    const r = await call(`/w/${encodeURIComponent(key)}/start`, {
      method: 'POST', headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ visitor: visitorId(), ancestors: ancestors(), identity: identity.current, preview: previewing, session: previewing ? null : session?.getItem(KEPT) }),
    })
    const b = (await r.json()) as Boot
    if (!previewing) session?.setItem(KEPT, b.session)
    setBoot(b)
    setFailed('')
    if (!keep) { setChat(b.chat?.id ?? null); setMessages(b.chat?.messages ?? []) }
    return b
  }, [])

  useEffect(() => {
    if (demo) return
    let gone = false
    void hello().then((id) => { identity.current = id; return start() }).catch((e: Error) => { if (!gone) setFailed(e.message) })
    const mq = matchMedia('(prefers-color-scheme: dark)')
    const onScheme = () => setDark(mq.matches)
    mq.addEventListener('change', onScheme)
    function on(e: MessageEvent) {
      if (e.source !== parent || (parentOrigin && e.origin !== parentOrigin) || e.data?.elmu !== 1) return
      const d = e.data as { type: string; identity?: string | null; full?: boolean }
      if (d.type === 'open') { byUser.current = true; setOpen(true) }
      else if (d.type === 'close') setOpen(false)
      else if (d.type === 'layout') setFull(!!d.full)
      else if (d.type === 'identify') {
        identity.current = d.identity ?? null
        // Someone who signs in mid-answer is picked up once the answer is done.
        if (busyRef.current) pending.current = true
        else void start().catch((err: Error) => setFailed(err.message))
      }
    }
    addEventListener('message', on)
    return () => { gone = true; removeEventListener('message', on); mq.removeEventListener('change', onScheme) }
  }, [demo, start])

  const look = demo?.look ?? boot?.look
  // Tell the page how big to make the frame. A widget that may not show here stays hidden.
  const report = useCallback(() => {
    if (demo) return
    const b = launcherRef.current?.getBoundingClientRect()
    tell({ type: 'state', open, side: look?.position ?? 'right', hidden: !look && !(previewing && failed), w: Math.ceil((b?.width ?? 48) + 16), h: Math.ceil((b?.height ?? 48) + 16) })
  }, [open, look, failed, demo])
  useLayoutEffect(() => {
    report()
    if (demo) return
    session?.setItem(`elmu:open:${key}`, open ? '1' : '0')
    // Focus moves only when the visitor opened or closed the chat, never on a page load.
    if (open && byUser.current) setTimeout(() => inputRef.current?.focus({ preventScroll: true }), 60)
    if (!open && closing.current) launcherRef.current?.focus()
    byUser.current = false
    closing.current = false
    stick.current = true
  }, [open, report, demo])
  // A button with words is as wide as its words, which can change once the font arrives.
  useEffect(() => {
    const el = launcherRef.current
    if (demo || !el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(() => report())
    ro.observe(el)
    return () => ro.disconnect()
  }, [report, demo, look])
  const close = () => { closing.current = true; setOpen(false) }

  // New words keep the newest in view, unless the visitor scrolled up to read.
  useEffect(() => { if (stick.current) listRef.current?.scrollTo({ top: listRef.current.scrollHeight }) }, [messages, open])

  const ask = useCallback(async (text: string, again = false, reuse?: FileInfo[]) => {
    if (!boot || busy) return
    const sending = reuse ?? files.filter((f) => !f.sending)
    const q = text.trim()
    if (!q && !sending.length) return
    setNotice('')
    setBusy(true)
    busyRef.current = true
    stick.current = true
    const mine: Msg = { role: 'user', parts: [...sending.map((f) => ({ type: 'file' as const, ...f })), ...(q ? [{ type: 'text' as const, text: q }] : [])], error: null }
    // Trying again replaces the failed question and its answer.
    setMessages((m) => [...(again ? m.slice(0, -2) : m), mine, { role: 'assistant', parts: [], error: null }])
    if (!again) setDraft('')
    if (!reuse) setFiles([])
    const spoken: string[] = []
    const update = (f: (m: Msg) => Msg) => setMessages((all) => [...all.slice(0, -1), f(all.at(-1)!)])
    const stop = new AbortController()
    stopRef.current = stop
    let token = boot.session
    try {
      let res: Response
      try {
        res = await call(`/w/${encodeURIComponent(key)}/ask`, { method: 'POST', token, signal: stop.signal, headers: { 'content-type': 'application/json' }, body: JSON.stringify({ chat, text: q, files: sending.map((f) => f.id) }) })
      } catch (e) {
        // A session ends after a restart or a long break; start a new one and ask once more.
        if (!(e instanceof Problem) || e.status !== 401) throw e
        token = (await start(true)).session
        res = await call(`/w/${encodeURIComponent(key)}/ask`, { method: 'POST', token, signal: stop.signal, headers: { 'content-type': 'application/json' }, body: JSON.stringify({ chat, text: q, files: sending.map((f) => f.id) }) })
      }
      const reader = res.body!.pipeThrough(new TextDecoderStream()).getReader()
      let buf = ''
      let finished = false
      for (;;) {
        const { done, value } = await reader.read()
        if (done) break
        buf += value
        const lines = buf.split('\n')
        buf = lines.pop()!
        for (const l of lines) {
          if (!l.startsWith('data:')) continue
          const e = JSON.parse(l.slice(5)) as { chat?: string; i?: number; part?: VPart; text?: string; withdraw?: boolean; done?: boolean; error?: string | null }
          if (e.chat) setChat(e.chat)
          if (e.withdraw) { spoken.length = 0; update((m) => ({ ...m, parts: m.parts.map((p) => (p.type === 'text' ? { ...p, text: '' } : p)) })) }
          if (e.i !== undefined && e.text) spoken[e.i] = (spoken[e.i] ?? '') + e.text
          if (e.i !== undefined) update((m) => {
            const parts = [...m.parts]
            const was = parts[e.i!]
            parts[e.i!] = e.part ?? { type: 'text', text: (was?.type === 'text' ? was.text : '') + (e.text ?? '') }
            return { ...m, parts }
          })
          if (e.done) { finished = true; if (e.error) update((m) => ({ ...m, error: e.error! })); else setAnnounce(spoken.filter(Boolean).join(' ').slice(0, 800) || 'The answer is ready.') }
        }
      }
      if (!finished) update((m) => ({ ...m, error: 'The answer was cut off. Please try again.' }))
    } catch (e) {
      if (stop.signal.aborted) update((m) => ({ ...m, error: 'Stopped.' }))
      else if (e instanceof Problem && (e.status === 429 || e.status === 400 || e.status === 403)) {
        setMessages((all) => all.slice(0, -2))
        setDraft(q)
        setNotice(e.message)
      } else update((m) => ({ ...m, error: (e as Error).message }))
    } finally {
      stopRef.current = null
      setBusy(false)
      busyRef.current = false
      if (pending.current) { pending.current = false; void start().catch((err: Error) => setFailed(err.message)) }
    }
  }, [boot, busy, chat, files, start])
  const askRef = useRef(ask)
  askRef.current = ask
  const msgsRef = useRef(messages)
  msgsRef.current = messages
  /** Asks a failed question again, with its files. Stable, so earlier answers do not draw again. */
  const retry = useCallback((i: number) => {
    const q = msgsRef.current[i - 1]
    if (!q) return
    const text = q.parts.flatMap((p) => (p.type === 'text' ? [p.text] : [])).join('\n')
    const fs = q.parts.flatMap((p) => (p.type === 'file' ? [{ id: p.id, name: p.name, kind: p.kind, size: p.size, mime: p.mime }] : []))
    void askRef.current(text, true, fs)
  }, [])

  const attach = async (list: FileList | null) => {
    if (!boot || !list) return
    for (const f of Array.from(list).slice(0, 2 - files.length)) {
      if (f.size > 5 * 1024 * 1024) { setNotice(`${f.name} is larger than 5 MB.`); continue }
      const temp = { id: random(), name: f.name, kind: f.type.startsWith('image/') ? 'image' : 'document', size: f.size, sending: true }
      setFiles((all) => [...all, temp])
      try {
        const r = await call(`/upload/w/${encodeURIComponent(key)}`, { method: 'POST', token: boot.session, headers: { 'x-file-name': encodeURIComponent(f.name), 'content-type': 'application/octet-stream' }, body: f })
        const got = (await r.json()) as FileInfo
        setFiles((all) => all.map((x) => (x.id === temp.id ? got : x)))
      } catch (e) {
        setFiles((all) => all.filter((x) => x.id !== temp.id))
        setNotice((e as Error).message)
      }
    }
  }

  const fresh = () => { if (busy) return; setChat(null); setMessages([]); setNotice(''); inputRef.current?.focus() }

  if (!look) {
    if (previewing && failed) return <div className="w-failed" role="alert">{failed}</div>
    return null
  }
  const [panelR, launchR, bubbleR] = RADIUS[look.shape] ?? RADIUS.rounded
  const scheme = look.theme === 'auto' ? (dark ? 'dark' : 'light') : look.theme
  const style = { '--brand': look.color, '--on-brand': onColor(look.color), '--r-panel': `${panelR}px`, '--r-launch': `${launchR}px`, '--r-bubble': `${bubbleR}px`, colorScheme: scheme } as CSSProperties
  const last = messages.at(-1)
  const next = !busy && last?.role === 'assistant' && !last.error ? last.parts.find((p): p is Extract<VPart, { type: 'next' }> => p.type === 'next') : undefined
  const max = boot?.max_chars ?? 1000
  const first = boot?.name?.split(' ')[0]
  const greeting = first && look.greeting ? look.greeting.replace(/^(hi|hello|hey)(?:\s+there)?\s*([!,.])?(?=\s|$)/i, (_m, w: string, p?: string) => `${w} ${first}${p ?? '!'}`) : look.greeting

  return <div className={`w ${look.position} ${open ? 'open' : ''} ${full ? 'full' : ''} ${demo ? 'demo' : ''}`} style={style} data-scheme={scheme}>
    {open && <section className="w-panel" role="dialog" aria-label={look.title} onKeyDown={(e) => { if (e.key === 'Escape' && !demo) close() }}>
      <header className="w-head">
        <span className="w-avatar" aria-hidden><Mark look={look} size={24} /></span>
        <div className="w-titles"><b>{look.title}</b>{look.subtitle && <small>{look.subtitle}</small>}</div>
        <button type="button" className="w-icon" title="New conversation" aria-label="New conversation" onClick={fresh} disabled={busy || !messages.length}><Icon name="pen" /></button>
        {!demo && <button type="button" className="w-icon" title="Close" aria-label="Close chat" onClick={close}><Icon name="x" /></button>}
      </header>
      <div className="w-list" ref={listRef} onScroll={(e) => { const l = e.currentTarget; stick.current = l.scrollHeight - l.scrollTop - l.clientHeight < 80 }}>
        {boot?.preview && <p className="w-preview"><Icon name="eye" size={13} />Preview. Questions here count as yours and are marked preview.</p>}
        {greeting && <div className="w-msg bot"><Bubble><p>{greeting}</p></Bubble></div>}
        {!messages.length && look.starters.length > 0 && <div className="w-chips">{look.starters.map((s) => <button key={s} type="button" onClick={() => void ask(s)}>{s}</button>)}</div>}
        {messages.map((m, i) => m.role === 'user'
          ? <div key={i} className="w-msg me"><div className="w-bubble">{m.parts.map((p, j) => p.type === 'file' ? <span key={j} className="w-file"><Icon name={p.kind === 'image' ? 'image' : 'file'} size={13} />{p.name}</span> : p.type === 'text' ? <p key={j}>{p.text}</p> : null)}</div></div>
          : <Answer key={i} i={i} m={m} live={busy && i === messages.length - 1} again={i === messages.length - 1 && m.error && m.error !== 'Stopped.' ? retry : undefined} />)}
        {next && <div className="w-chips">{next.questions.map((s) => <button key={s} type="button" onClick={() => void ask(s)}>{s}</button>)}</div>}
      </div>
      <p className="sr" role="status" aria-live="polite">{announce}</p>
      {notice && <p className="w-notice" role="alert">{notice}</p>}
      <form className="w-compose" onSubmit={(e) => { e.preventDefault(); void ask(draft) }}>
        {files.length > 0 && <div className="w-files">{files.map((f) => <span key={f.id} className="w-file">{f.sending ? <Brand art="loader" size={14} /> : <Icon name={f.kind === 'image' ? 'image' : 'file'} size={13} />}{f.name}
          {!f.sending && <button type="button" aria-label={`Remove ${f.name}`} onClick={() => setFiles((all) => all.filter((x) => x.id !== f.id))}><Icon name="x" size={12} /></button>}</span>)}</div>}
        <div className="w-row">
          {boot?.uploads && <>
            <button type="button" className="w-icon" title="Attach a file" aria-label="Attach a file" disabled={busy || files.length >= 2} onClick={() => fileRef.current?.click()}><Icon name="clip" /></button>
            <input ref={fileRef} type="file" hidden multiple accept="image/png,image/jpeg,image/gif,image/webp,.pdf,.docx,.pptx,.xlsx,.csv,.txt,.md" onChange={(e) => { void attach(e.target.files); e.target.value = '' }} />
          </>}
          <textarea ref={inputRef} rows={1} value={draft} maxLength={max} placeholder={look.placeholder || 'Ask a question…'} aria-label="Your question" disabled={!boot && !demo}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e: KeyboardEvent<HTMLTextAreaElement>) => { if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); void ask(draft) } }} />
          {busy
            ? <button type="button" className="w-send" aria-label="Stop" title="Stop" onClick={() => stopRef.current?.abort()}><Icon name="stop" /></button>
            : <button type="submit" className="w-send" aria-label="Send" title="Send" disabled={(!draft.trim() && !files.some((f) => !f.sending)) || files.some((f) => f.sending)}><Icon name="send" /></button>}
        </div>
        {draft.length > max * 0.8 && <small className="w-count">{draft.length} / {max}</small>}
      </form>
      <footer className="w-foot"><span>AI answers can be wrong. Check anything important.</span>{look.branding && <a href="https://github.com/indev-id/elmu" target="_blank" rel="noopener noreferrer">Powered by Elmu</a>}</footer>
    </section>}
    <button ref={launcherRef} type="button" className={`w-launch ${look.launcher}`} aria-expanded={open} aria-label={open ? 'Close chat' : look.launcher === 'label' ? undefined : `Open chat: ${look.title}`} onClick={() => { if (open) close(); else { byUser.current = true; setOpen(true) } }} hidden={open && !demo}>
      {open ? <Icon name="x" size={22} /> : look.launcher === 'label' ? <><Mark look={look} size={20} /><span>{look.label || look.title}</span></> : <Mark look={look} size={30} />}
    </button>
  </div>
}

const Bubble = ({ children }: { children: React.ReactNode }) => <div className="w-bubble md">{children}</div>

const WORKING = ['Thinking', 'Looking into it', 'Checking the details', 'Putting the answer together']
function Working({ parts }: { parts: VPart[] }) {
  const [tick, setTick] = useState(0)
  useEffect(() => { const t = setInterval(() => setTick((n) => n + 1), 1600); return () => clearInterval(t) }, [])
  const tail = parts.at(-1)
  const words = tail?.type === 'query' && tail.running ? (tail.purpose ? `Looking up ${tail.purpose.charAt(0).toLowerCase()}${tail.purpose.slice(1)}` : 'Looking that up')
    : tail?.type === 'web' && tail.running ? 'Searching the web' : WORKING[Math.min(WORKING.length - 1, tick)]!
  return <div className="w-working" role="status"><Brand art="loader" size={22} /><span key={words}>{words}</span></div>
}

const Answer = memo(function Answer({ m, i: at, live, again }: { m: Msg; i: number; live: boolean; again?: (i: number) => void }) {
  const lastText = m.parts.map((p) => p.type).lastIndexOf('text')
  const writing = live && m.parts.at(-1)?.type === 'text' && !!(m.parts.at(-1) as { text: string }).text
  const shown = m.parts.filter((p) => (p.type === 'text' && p.text) || p.type === 'chart' || p.type === 'stats' || p.type === 'table')
  return <div className="w-msg bot">
    {shown.length > 0 && <div className="w-answer">{m.parts.map((p, i) => {
      if (p.type === 'text') return p.text ? <div key={i} className="w-bubble"><Typed text={p.text} live={live && i === lastText} /></div> : null
      if (p.type === 'chart' && p.data?.rows.length) return <figure key={i} className="w-card">{p.title && <figcaption>{p.title}</figcaption>}<Chart spec={p} columns={p.data.columns} rows={p.data.rows} /></figure>
      if (p.type === 'stats' && p.data) return <div key={i} className="w-card"><StatCards spec={p} q={p.data} /></div>
      if (p.type === 'table' && p.data?.rows.length) return <figure key={i} className="w-card">{p.title && <figcaption>{p.title}</figcaption>}<NiceTable spec={p} q={p.data} /></figure>
      return null
    })}</div>}
    {live && !writing && <Working parts={m.parts} />}
    {m.error && <div className="w-error" role="alert"><span>{m.error}</span>{again && <button type="button" onClick={() => again(at)}><Icon name="refresh" size={13} />Try again</button>}</div>}
  </div>
})

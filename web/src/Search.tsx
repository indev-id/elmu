import { useEffect, useMemo, useRef, useState } from 'react'
import { api, type Library } from './api'
import { Icon, Note, go } from './ui'
import css from './Sidebar.module.css'

type Hit = { id: string; title: string; project: string | null; updated_at: string; snippet?: string | null }
const WAIT = 130

/** A sheet of glass over the page. Typing searches titles and everything said in every chat. */
export function Search({ library, onClose }: { library?: Library; onClose: () => void }) {
  const box = useRef<HTMLDialogElement>(null)
  const list = useRef<HTMLDivElement>(null)
  const seen = useRef(new Map<string, Hit[]>())
  const [text, setText] = useState('')
  const [found, setFound] = useState<{ q: string; hits: Hit[] }>()
  const [at, setAt] = useState(0)
  const [problem, setProblem] = useState('')
  const q = text.trim().replace(/\s+/g, ' ').toLowerCase()

  const recent = useMemo<Hit[]>(() => {
    const names = new Map(library?.projects.map((p) => [p.id, p.name]))
    return [...(library?.chats ?? [])].sort((a, b) => b.updated_at.localeCompare(a.updated_at)).slice(0, 8).map((c) => ({ ...c, project: (c.project_id && names.get(c.project_id)) || null }))
  }, [library])

  useEffect(() => { const d = box.current!; if (!d.open) d.showModal() }, [])
  useEffect(() => {
    setProblem('')
    if (!q) { setFound(undefined); return }
    const known = seen.current.get(q)
    if (known) { setFound({ q, hits: known }); return }
    // A short pause while typing, and an older search never overwrites a newer one.
    const stop = new AbortController()
    const t = setTimeout(() => api<Hit[]>('/chats/search', { q }, 'POST', stop.signal).then((hits) => { seen.current.set(q, hits); setFound({ q, hits }) }, (e: Error) => { if (!stop.signal.aborted) setProblem(e.message) }), WAIT)
    return () => { clearTimeout(t); stop.abort() }
  }, [q])

  // The last results stay up while the next ones load, so the list never flickers.
  const hits = q ? found?.hits ?? [] : recent
  useEffect(() => setAt(0), [found, q === ''])
  useEffect(() => { list.current?.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' }) }, [at])
  const open = (h?: Hit) => { if (h) { onClose(); go(`/chat/${h.id}`) } }
  const none = q && found?.q === q && !found.hits.length

  return <dialog ref={box} className="search" aria-label="Search chats" onClose={onClose} onPointerDown={(e) => { if (e.target === box.current) box.current.close() }}>
    <div className={css.sheet}>
      <div className="ask"><Icon name="search" size={18} /><input autoFocus type="text" role="combobox" aria-label="Search chats" aria-expanded aria-controls="hits" aria-activedescendant={hits[at] ? `hit-${at}` : undefined} placeholder="Search your chats" maxLength={200} autoComplete="off" spellCheck={false} value={text} onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); if (hits.length) setAt((at + (e.key === 'ArrowDown' ? 1 : hits.length - 1)) % hits.length) }
          if (e.key === 'Enter' && (!q || found?.q === q)) { e.preventDefault(); open(hits[at]) }
        }} /><button type="button" className={css.esc} aria-label="Close search" onClick={() => box.current?.close()}>Esc</button></div>
      <Note>{problem}</Note>
      {none ? <div className="none"><span><Icon name="search" size={18} /></span><b>Nothing matches “{text.trim()}”</b><p>Try fewer words, or a word from the question or the answer.</p></div>
        : !q && !recent.length ? <div className="none"><span><Icon name="chat" size={18} /></span><b>No chats yet</b><p>Once you ask a question, you can find it again here.</p></div>
          : hits.length > 0 && <>{!q && <small className="over">Recent</small>}<div id="hits" role="listbox" aria-label={q ? 'Results' : 'Recent chats'} ref={list} className="hits">{hits.map((h, i) =>
            <div key={h.id} id={`hit-${i}`} role="option" aria-selected={i === at} className={css.hit} onPointerMove={() => { if (at !== i) setAt(i) }} onClick={() => open(h)}>
              <Icon name="chat" /><div><b><Title text={h.title} q={found?.q ?? ''} /></b>{h.snippet && <p><Snippet text={h.snippet} /></p>}</div>
              <small>{h.project && <span><Icon name="folder" size={13} />{h.project}</span>}{when(h.updated_at)}</small></div>)}</div></>}
      <span className="sr" role="status">{q && found?.q === q ? `${found.hits.length} found` : ''}</span>
    </div>
  </dialog>
}

function Title({ text, q }: { text: string; q: string }) {
  const words = q.match(/[\p{L}\p{N}]+/gu)
  if (!words) return <>{text}</>
  return <>{text.split(new RegExp(`(?<![\\p{L}\\p{N}])(${words.join('|')})`, 'giu')).map((s, i) => (i % 2 ? <mark key={i}>{s}</mark> : s))}</>
}
/** The server wraps matches in two control characters, so the text is never treated as HTML. */
const Snippet = ({ text }: { text: string }) => <>{text.replace(/[*#`|]+/g, '').split(/[\u0002\u0003]/).map((s, i) => (i % 2 ? <mark key={i}>{s}</mark> : s))}</>

function when(at: string) {
  const d = new Date(at)
  const now = new Date()
  if (d.toDateString() === now.toDateString()) return d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
  return d.toLocaleDateString(undefined, { day: 'numeric', month: 'short', ...(d.getFullYear() === now.getFullYear() ? {} : { year: 'numeric' }) })
}

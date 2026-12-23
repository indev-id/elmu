import { NAME, named } from './brand'
import { useSyncExternalStore } from 'react'
import { api, ApiError } from './api'
import type { Message, Part } from './Chat'
import type { Sent } from './Composer'
import { go } from './ui'

type Event = { chat?: string; i?: number; text?: string; part?: Part; done?: boolean; error?: string | null; kind?: string | null; message?: number | null }
/** `unsent` is the question as asked, when the server never took it, so it can be sent again. */
export type Run = { title: string; off: Set<string>; messages: Message[]; busy: boolean; control: AbortController; stopping?: boolean; unsent?: Ask }

// Answers live here rather than in the page, so they carry on while the person looks at another chat.
const runs = new Map<string, Run>()
const watchers = new Set<() => void>()
const tell = () => watchers.forEach((f) => f())
const watch = (f: () => void) => { watchers.add(f); return () => { watchers.delete(f) } }
let drafts = 0

/** Questions asked while an answer was still being written. Each is asked, in order, once the one before it is done. */
export type Queued = { id: number; text: string; files: Sent[]; sources: string[]; off: Set<string>; project?: string; onChange: () => void }
const queues = new Map<string, Queued[]>()
const NONE: Queued[] = []
let queued = 0
export const useQueue = (key?: string) => useSyncExternalStore(watch, () => (key ? queues.get(key) ?? NONE : NONE))
export const enqueue = (key: string, q: Omit<Queued, 'id'>) => { queues.set(key, [...(queues.get(key) ?? []), { ...q, id: ++queued }]); tell() }
export const unqueue = (key: string, id: number) => {
  const left = (queues.get(key) ?? []).filter((q) => q.id !== id)
  if (left.length) queues.set(key, left); else queues.delete(key)
  tell()
}

export const useRun = (key?: string) => useSyncExternalStore(watch, () => (key ? runs.get(key) : undefined))
const stateOf = (r: Run) => (r.busy ? 'busy' : r.messages.at(-1)?.error ? 'stopped' : 'done')
/** How the chats asked in this window stand, as one string so that words arriving do not redraw the list. */
export const useStates = () => useSyncExternalStore(watch, () => [...runs].map(([id, r]) => `${id}:${stateOf(r)}`).join(' '))
export const runOf = (key: string) => runs.get(key)
/** The stand-in key a chat had before the server gave it an id, so what is on the page stays put when it changes. */
const born = new Map<string, string>()
export const bornAs = (chat: string) => born.get(chat)
export const forget = (key: string) => { if (runs.delete(key)) tell() }
/** Asks the server to stop the answer. Closing the page does not stop it, so this is the only way. */
export const stop = (key: string) => {
  const r = runs.get(key)
  if (!r?.busy || r.stopping) return
  runs.set(key, { ...r, stopping: true })
  tell()
  if (!key.startsWith('draft-')) api(`/chats/${key}/stop`, {}).catch(() => {})
}
export const stopAll = () => { queues.clear(); runs.forEach((r) => r.control.abort()); runs.clear(); tell() }
export const retitle = (key: string, title: string) => { const r = runs.get(key); if (r) { runs.set(key, { ...r, title }); tell() } }

type Ask = { chat?: string; project?: string; text: string; files: Sent[]; sources: string[]; off: Set<string>; title: string; before: Message[]; onChange: () => void; again?: boolean; as?: string }
const blank = (): Message => ({ role: 'assistant', parts: [], error: null })
const headers = { 'x-elmu': '1', 'content-type': 'application/json' }

/** Asks, and returns the key to follow the answer by: the chat's id, or a stand-in until a new chat has one.
 *  With `again`, the last question is answered again in place of the answer that failed.
 *  With `as`, a new chat keeps the stand-in it has, as when its first question is sent again. */
export function start(ask: Ask) {
  const { chat, project, text, files, sources, off, title, before, onChange, again, as } = ask
  // The same one-line name the server gives it, without Markdown marks.
  const named = text.split('\n').filter((l) => !l.trimStart().startsWith('```')).map((l) => l.trimStart().replace(/^(?:\d{1,4}[.)]|[-*+•])\s+/, '')).join(' ').replace(/\*\*|`/g, '').replace(/\s+/g, ' ').trim() || 'Question about an attached file'
  const asked: Part[] = [...files.map((f) => ({ type: 'file' as const, ...f })), ...(text ? [{ type: 'text' as const, text }] : [])]
  const messages = again ? [...before, blank()] : [...before, { role: 'user' as const, parts: asked, error: null }, blank()]
  const body = JSON.stringify({ chat: chat ?? null, project: project ?? null, text, sources, files: files.map((f) => f.id), again: !!again })
  return follow(chat ?? as ?? `draft-${++drafts}`, { ask, title: chat ? title : named.length > 70 ? named.slice(0, 69) + '…' : named, off, messages, onChange,
    // A queued question may start while the person looks at another page, so it belongs to its own chat's address.
    here: chat ? `/chat/${chat}` : location.pathname },
    (signal) => fetch('/api/chats/ask', { method: 'POST', signal, headers, body }))
}

/** Sends a question again that never reached the server. */
export function resend(key: string, now: Pick<Ask, 'sources' | 'off' | 'onChange'>) {
  const ask = runs.get(key)?.unsent
  if (ask) start({ ...ask, ...now, as: key })
}

/** Picks up an answer the server is still writing, as after a reload or from another tab. */
export function attach(chat: string, saved: Message[], title: string, off: Set<string>, onChange: () => void) {
  if (runs.get(chat)?.busy) return chat
  return follow(chat, { title, off, messages: [...saved, blank()], onChange, here: `/chat/${chat}` },
    (signal) => fetch(`/api/chats/${chat}/live`, { signal, headers }))
}

/** A saved chat that ends on a question was cut off before its answer, for example when Elmu restarted. */
export const settled = (ms: Message[]): Message[] => ms.at(-1)?.role === 'user' ? [...ms, { role: 'assistant', parts: [], error: 'This answer was interrupted before it finished.', kind: 'interrupted' }] : ms

const asks = (ms: Message[]) => ms.filter((m) => m.role === 'user').length

/** A refusal from the server, as opposed to a connection that dropped. */
class Refused extends Error {}
const wait = (ms: number, signal: AbortSignal) => new Promise<void>((done) => { const t = setTimeout(done, ms); signal.addEventListener('abort', () => { clearTimeout(t); done() }, { once: true }) })

type Follow = { title: string; off: Set<string>; messages: Message[]; onChange: () => void; here: string; ask?: Ask }
function follow(first: string, { title, off, messages, onChange, here, ask }: Follow, open: (signal: AbortSignal) => Promise<Response>) {
  let key = first
  // Whether the server took the question.
  let heard = false
  const control = new AbortController()
  const put = (f: (r: Run) => Run) => { const r = runs.get(key); if (r?.control === control) { runs.set(key, f(r)); tell() } }
  const last = (f: (m: Message) => Message) => put((r) => ({ ...r, messages: [...r.messages.slice(0, -1), f(r.messages.at(-1)!)] }))
  runs.set(key, { title, off, busy: true, control, messages })
  tell()

  const on = (e: Event) => {
    heard = true
    if (e.chat && e.chat !== key) {
      const draft = key
      const r = runs.get(draft)
      if (!r) return
      key = e.chat
      runs.set(key, r)
      born.set(key, draft)
      // Questions waiting behind the first one follow it to its new chat.
      const waiting = queues.get(draft)
      if (waiting) { queues.delete(draft); queues.set(key, waiting) }
      // Only follow the new chat if the person is still where they asked.
      if (location.pathname === here) go(`/chat/${key}`)
      here = `/chat/${key}`
      runs.delete(draft)
      tell()
      onChange()
      // Stop was pressed before the chat had an id to stop it by.
      if (r.stopping) api(`/chats/${key}/stop`, {}).catch(() => {})
    }
    if (e.i !== undefined) last((m) => {
      const parts = [...m.parts]
      const was = parts[e.i!]
      parts[e.i!] = e.part ?? { type: 'text', text: (was?.type === 'text' ? was.text : '') + e.text }
      return { ...m, parts }
    })
    if (e.done) {
      last((m) => ({ ...m, error: e.error ? named(e.error) : null, kind: e.kind ?? null, id: e.message ?? undefined }))
      // The chat may have been opened just after this answer was saved, so it is not shown twice.
      if (e.message) put((r) => ({ ...r, messages: r.messages.filter((m, i) => m.id !== e.message || i === r.messages.length - 1) }))
    }
  }

  /** The answer finished while nobody was listening; the saved chat has all of it. */
  const finished = async () => {
    const c = await api<{ messages: Message[] }>(`/chats/${key}`).catch((e: Error) => { if (e instanceof ApiError && e.status === 404) throw new Refused(e.message); return null })
    // Unless the question never got there, which shows in the saved chat having no more questions than before.
    if (c && ask && !ask.again && !heard && asks(c.messages) <= asks(ask.before)) throw new Refused('Your question did not get through.')
    if (c) put((r) => ({ ...r, messages: settled(c.messages) }))
    return !!c
  }

  const run = async () => {
    let problem: Error | undefined
    try {
      const res = await open(control.signal)
      // It may finish between the chat being opened and this.
      if (!ask && res.status === 404 ? await finished() : await read(res, on)) return
    }
    catch (e) { if (e instanceof Refused || control.signal.aborted) throw e; problem = e as Error }
    // The server keeps writing the answer when the connection drops, so follow it again from the start.
    for (let n = 0; !key.startsWith('draft-') && n < 12 && !control.signal.aborted; n++) {
      await wait(Math.min(8000, 500 * 2 ** n), control.signal)
      const res = await fetch(`/api/chats/${key}/live`, { signal: control.signal, headers }).catch(() => null)
      if (!res) continue
      if (res.status === 404) {
        if (await finished()) return
        continue
      }
      last((m) => ({ ...m, parts: [], error: null }))
      try { if (await read(res, on)) return } catch (e) { if (e instanceof Refused) throw e; problem = e as Error }
    }
    if (control.signal.aborted) throw new Error('aborted')
    throw problem ?? new Error('The connection dropped before the answer was finished.')
  }
  run()
    .catch((e: Error) => {
      const aborted = control.signal.aborted, refused = e instanceof Refused
      const unsent = ask && !heard && !aborted ? ask : undefined
      if (unsent) put((r) => ({ ...r, unsent }))
      last((m) => ({ ...m, parts: m.parts.map((p) => (p && 'running' in p && p.running ? { ...p, running: false, error: 'Stopped.' } : p)),
        error: aborted ? 'You stopped this answer.' : unsent && !refused ? `${NAME} could not be reached. Check your connection, then try again.` : e.message || `${NAME} could not answer.`,
        kind: aborted ? 'stopped' : refused || unsent ? 'other' : 'offline' }))
    })
    .finally(async () => {
      put((r) => ({ ...r, busy: false, stopping: false }))
      // An answer that finished in front of the person counts as read; one out of sight keeps its dot.
      const seen = location.pathname === here && !key.startsWith('draft-')
      if (seen) await api(`/chats/${key}/read`, {}).catch(() => {})
      // A question that never got through stays where it was asked, and those behind it wait.
      const draft = key.startsWith('draft-')
      if (runs.get(key)?.control === control && runs.get(key)?.unsent && (!draft || location.pathname === here)) { onChange(); return }
      const [next, ...rest] = queues.get(key) ?? []
      if (next) {
        if (rest.length) queues.set(key, rest); else queues.delete(key)
        // Without a chat to follow on from, such as when the first question failed, the rest cannot be asked.
        if (draft) { queues.delete(key); tell() }
        else {
          const r = runs.get(key)
          start({ chat: key, project: next.project, text: next.text, files: next.files, sources: next.sources, off: next.off, title: r?.title ?? title, before: r?.messages ?? [], onChange: next.onChange })
          onChange()
          return
        }
      }
      // Out of sight, the saved copy is enough.
      if (runs.get(key)?.control === control && !seen) forget(key)
      onChange()
    })
  return key
}

/** Hears about changes to the person's chats from the server, and calls `changed` shortly after each.
 *  It connects again by itself, waiting longer each time the server cannot be reached. */
export function listen(changed: () => void): () => void {
  const stop = new AbortController()
  let soon: ReturnType<typeof setTimeout> | undefined
  const nudge = () => { clearTimeout(soon); soon = setTimeout(changed, 150) }
  void (async () => {
    for (let wait = 1000; !stop.signal.aborted;) {
      try {
        const res = await fetch('/api/news', { headers: { 'x-elmu': '1' }, signal: stop.signal })
        if (res.status === 401) return
        if (res.ok && res.body) {
          wait = 1000
          // Anything missed while away is picked up by looking once on connecting.
          nudge()
          const reader = res.body.pipeThrough(new TextDecoderStream()).getReader()
          for (let buf = ''; ;) {
            const { done, value } = await reader.read()
            if (done) break
            buf += value
            const lines = buf.split('\n')
            buf = lines.pop()!
            if (lines.some((l) => l.startsWith('data:') && l.includes('"chats"'))) nudge()
          }
        }
      } catch { if (stop.signal.aborted) return }
      await new Promise((r) => setTimeout(r, wait))
      wait = Math.min(wait * 2, 30_000)
    }
  })()
  return () => { stop.abort(); clearTimeout(soon) }
}

/** Reads the answer as the server sends it, and says whether it got to the end. */
async function read(res: Response, on: (e: Event) => void) {
  if (!res.ok || !res.body) throw new Refused(named((await res.json().catch(() => null))?.error ?? 'Elmu could not answer.'))
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader()
  let buf = ''
  let finished = false
  for (;;) {
    const { done, value } = await reader.read()
    if (done) break
    buf += value
    const lines = buf.split('\n')
    buf = lines.pop()!
    for (const l of lines) if (l.startsWith('data:')) { const e = JSON.parse(l.slice(5)) as Event; finished ||= !!e.done; on(e) }
  }
  return finished
}

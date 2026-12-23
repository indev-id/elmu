import { NAME } from './brand'
import { useEffect, useRef, useState, type DragEvent, type FormEvent } from 'react'
import type { SourceRow } from './api'
import { SourceLogo, brandLabel, brandOf } from './catalog'
import { Editor, type EditorHandle } from './Editor'
import { Icon } from './ui'
import css from './Chat.module.css'

export type Sent = { id: string; name: string; mime: string; size: number; kind: 'image' | 'document' }
type Pending = { key: number; name: string; size: number; kind: 'image' | 'document'; preview?: string; done?: Sent; error?: string }

const ACCEPT = 'image/png,image/jpeg,image/gif,image/webp,.pdf,.docx,.pptx,.xlsx,.xls,.ods,.csv,.tsv,.txt,.md,.json,.xml,.html,.log,.sql,.yaml,.yml'
const MAX_FILES = 6
/** Larger photos are scaled down first: the model sees no more than this, and the upload is quicker. */
const MAX_SIDE = 2000
let keys = 0

export function Composer({ sources, off, setOff, busy, stopping, follow, onAsk, onStop }: {
  sources?: SourceRow[]; off: Set<string>; setOff: (s: Set<string>) => void; busy: boolean; stopping?: boolean; follow: boolean
  onAsk: (text: string, files: Sent[]) => void; onStop: () => void
}) {
  const editor = useRef<EditorHandle>(null)
  const picker = useRef<HTMLInputElement>(null)
  const [empty, setEmpty] = useState(true)
  const [files, setFiles] = useState<Pending[]>([])
  const [over, setOver] = useState(false)
  const [warn, setWarn] = useState('')
  const on = sources?.filter((s) => !off.has(s.id)) ?? []
  const loading = files.some((f) => !f.done && !f.error)
  const ready = files.filter((f) => f.done).map((f) => f.done!)
  // While an answer is being written, a new question waits its turn.
  const can = on.length > 0 && !loading && (!empty || ready.length > 0)

  const held = useRef(files)
  held.current = files
  useEffect(() => () => held.current.forEach((f) => f.preview && URL.revokeObjectURL(f.preview)), [])

  const send = (e?: FormEvent) => {
    e?.preventDefault()
    if (!can) return
    const text = editor.current!.markdown()
    if (text.length > 8000) { setWarn('That question is too long. Keep it under 8,000 characters.'); return }
    onAsk(text, ready)
    editor.current!.clear()
    files.forEach((f) => f.preview && URL.revokeObjectURL(f.preview))
    setFiles([]); setWarn('')
  }

  const add = (list: File[]) => {
    setWarn('')
    const room = MAX_FILES - files.length
    if (list.length > room) setWarn(`Attach up to ${MAX_FILES} files to one question.`)
    for (const file of list.slice(0, Math.max(0, room))) {
      const image = /^image\/(png|jpeg|gif|webp)$/.test(file.type)
      const p: Pending = { key: ++keys, name: file.name || 'Pasted image', size: file.size, kind: image ? 'image' : 'document', preview: image ? URL.createObjectURL(file) : undefined }
      setFiles((f) => [...f, p])
      const set = (c: Partial<Pending>) => setFiles((f) => f.map((x) => (x.key === p.key ? { ...x, ...c } : x)))
      upload(file, p.name, image).then((done) => set({ done }), (e: Error) => set({ error: e.message }))
    }
    editor.current?.focus()
  }
  const drop = (e: DragEvent) => { if (!e.dataTransfer.types.includes('Files')) return; e.preventDefault(); setOver(false); add([...e.dataTransfer.files]) }

  return <form className={`${css.composer} ${over ? 'over' : ''}`} onSubmit={send}
    onDragOver={(e) => { if (e.dataTransfer.types.includes('Files')) { e.preventDefault(); setOver(true) } }} onDragLeave={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node)) setOver(false) }} onDrop={drop}>
    {files.length > 0 && <ul className="attached" aria-label="Attached files">{files.map((f) => <li key={f.key} className={f.error ? css.failed : f.done ? '' : 'loading'} title={f.error ?? f.name}>
      {f.preview ? <img src={f.preview} alt="" /> : <span className={css.ficon}><Icon name="file" size={18} /></span>}
      <span className={css.fmeta}><b>{f.name}</b><small>{f.error ?? (f.done ? kindOf(f.name, f.kind) + ' · ' + bytes(f.size) : 'Uploading…')}</small></span>
      <button type="button" className={css.fx} aria-label={`Remove ${f.name}`} onClick={() => { if (f.preview) URL.revokeObjectURL(f.preview); setFiles(files.filter((x) => x.key !== f.key)) }}><Icon name="x" size={12} /></button>
    </li>)}</ul>}
    <Editor handle={editor} label="Ask a question" placeholder={follow ? 'Ask a follow-up' : 'Ask a question about your data'} onSend={() => send()} onChange={setEmpty} onFiles={add} />
    {warn && <p className={css.cwarn} role="alert">{warn}</p>}
    <div className="row">
      <div className="tools">
        <button type="button" className="iconbtn attach" aria-label="Attach files" title="Attach images or documents" onClick={() => picker.current?.click()}><Icon name="clip" size={17} /></button>
        <input ref={picker} type="file" multiple accept={ACCEPT} hidden onChange={(e) => { add([...(e.target.files ?? [])]); e.target.value = '' }} />
        <SourcePicker sources={sources ?? []} off={off} setOff={setOff} />
      </div>
      <div className="sends">
        {busy && <button type="button" className={`send ${css.stopper}`} aria-label={stopping ? 'Stopping' : 'Stop this answer'} title={stopping ? 'Stopping…' : 'Stop this answer. Closing the page lets it carry on.'} disabled={stopping} onClick={onStop}><Icon name="stop" /></button>}
        {(!busy || can) && <button type="submit" className="send" aria-label={busy ? 'Ask next' : 'Send'} title={busy ? 'Asked as soon as this answer is done' : undefined} disabled={!can}><Icon name="send" /></button>}
      </div>
    </div>
    {over && <div className={css.dropzone} aria-hidden><Icon name="clip" size={20} />Drop to attach</div>}
  </form>
}

const kindOf = (name: string, kind: string) => kind === 'image' ? 'Image' : (name.split('.').pop() ?? 'File').toUpperCase().slice(0, 5)
export const bytes = (n: number) => n < 1024 ? `${n} B` : n < 1024 * 1024 ? `${Math.round(n / 1024)} KB` : `${(n / 1024 / 1024).toFixed(1)} MB`

async function upload(file: File, name: string, image: boolean): Promise<Sent> {
  const body = image ? await shrink(file) : file
  const res = await fetch('/api/files/new', { method: 'POST', body, headers: { 'x-elmu': '1', 'x-file-name': encodeURIComponent(name), 'content-type': 'application/octet-stream' } })
  const v = await res.json().catch(() => null)
  if (!res.ok) throw new Error(v?.error ?? (res.status === 413 ? 'That file is too large.' : 'The upload did not work.'))
  return v as Sent
}
/** Scales a large photo down in the browser. Small images and animations are sent as they are. */
async function shrink(file: File): Promise<Blob> {
  if (file.type === 'image/gif') return file
  try {
    const bmp = await createImageBitmap(file)
    const scale = Math.min(1, MAX_SIDE / Math.max(bmp.width, bmp.height))
    if (scale === 1 && file.size < 4 * 1024 * 1024) { bmp.close(); return file }
    const c = document.createElement('canvas')
    c.width = Math.round(bmp.width * scale); c.height = Math.round(bmp.height * scale)
    c.getContext('2d')!.drawImage(bmp, 0, 0, c.width, c.height)
    bmp.close()
    const type = file.type === 'image/png' && file.size < 4 * 1024 * 1024 ? 'image/png' : 'image/jpeg'
    return await new Promise<Blob>((ok) => c.toBlob((b) => ok(b ?? file), type, 0.88))
  } catch { return file }
}

/** Which sources a question may use. "All sources" also takes in sources added later. */
function SourcePicker({ sources, off, setOff }: { sources: SourceRow[]; off: Set<string>; setOff: (s: Set<string>) => void }) {
  const [open, setOpen] = useState(false)
  const [find, setFind] = useState('')
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!open) return
    const away = (e: PointerEvent) => { if (!box.current?.contains(e.target as Node)) setOpen(false) }
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); setOpen(false); box.current?.querySelector<HTMLButtonElement>('.picktrigger')?.focus() } }
    addEventListener('pointerdown', away)
    addEventListener('keydown', key, true)
    return () => { removeEventListener('pointerdown', away); removeEventListener('keydown', key, true) }
  }, [open])
  const on = sources.filter((s) => !off.has(s.id))
  const all = on.length === sources.length && sources.length > 0
  const label = !on.length ? 'Choose sources' : all ? 'All sources' : on.length === 1 ? on[0]!.name : `${on.length} sources`
  const flip = (id: string) => { const n = new Set(off); if (!n.delete(id)) n.add(id); setOff(n) }
  const only = (id: string) => setOff(new Set(sources.filter((s) => s.id !== id).map((s) => s.id)))
  const q = find.trim().toLowerCase()
  const list = sources.filter((s) => !q || s.name.toLowerCase().includes(q) || brandLabel(brandOf(s.brand, s.kind)).toLowerCase().includes(q))
  return <div className={css.picker} ref={box}>
    <button type="button" className={`picktrigger ${!on.length ? 'none' : ''}`} aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen(!open)}>
      <span className={css.logostack} aria-hidden>{(on.length ? on : sources).slice(0, 3).map((s) => <SourceLogo key={s.id} s={s} />)}</span>
      <span>{label}</span><Icon name="chev" size={14} />
    </button>
    {open && <div className={`${css.pickpanel} up`} role="dialog" aria-label="Sources to use">
      <div className={css.pickhead}><b>Ask about</b><small>{on.length} of {sources.length}</small></div>
      {sources.length > 6 && <label className="findbox small"><Icon name="search" size={14} /><span className="sr">Find a source</span><input type="search" autoFocus placeholder="Find a source" value={find} onChange={(e) => setFind(e.target.value)} /></label>}
      <button type="button" className={`${css.pickrow} all`} role="menuitemcheckbox" aria-checked={all} onClick={() => setOff(new Set())}>
        <span className={`logo ${css.allmark}`} aria-hidden><Icon name="db" size={16} /></span><span className={css.pname2}><b>All sources</b><small>{NAME} picks the right ones for each question</small></span><Check on={all} />
      </button>
      <div className={css.pickrule} />
      <div className={css.picklist}>{list.map((s) => { const b = brandOf(s.brand, s.kind); const yes = !off.has(s.id); return <div key={s.id} className={css.pickline}>
        <button type="button" className={css.pickrow} role="menuitemcheckbox" aria-checked={yes} onClick={() => flip(s.id)}>
          <SourceLogo s={s} /><span className={css.pname2}><b>{s.name}</b><small>{s.description || brandLabel(b)}</small></span><Check on={yes} /></button>
        {sources.length > 1 && <button type="button" className={css.onlybtn} onClick={() => only(s.id)} aria-label={`Use only ${s.name}`}>Only</button>}
      </div> })}
        {!list.length && <p className="muted small">No source matches.</p>}</div>
    </div>}
  </div>
}
const Check = ({ on }: { on: boolean }) => <span className={`${css.pcheck} ${on ? 'on' : ''}`} aria-hidden>{on && <Icon name="check" size={12} />}</span>

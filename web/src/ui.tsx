import { NAME, brand, type Look } from './brand'
import { Component, useCallback, useEffect, useId, useRef, useState, type ComponentProps, type MouseEvent, type PointerEvent as Press, type ReactNode } from 'react'
import loaderSvg from '../../brand/elmu-loader.svg?raw'
import logoSvg from '../../brand/elmu-logo.svg?raw'
import markSvg from '../../brand/elmu-mark.svg?raw'

export const MAC = /Mac|iPhone|iPad/.test(navigator.platform)

const ICONS = {
  sun: 'M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8M12 2.500v2M12 19.500v2M2.500 12h2M19.500 12h2M5.300 5.300l1.400 1.400M17.300 17.300l1.400 1.400M5.300 18.700l1.400-1.400M17.300 6.700l1.400-1.400',
  moon: 'M20 14.500A8.500 8.500 0 0 1 9.500 4 8.500 8.500 0 1 0 20 14.500',
  screen: 'M3.500 5h17v11h-17zM9 20h6M12 16v4',
  menu: 'M4 8h16M4 16h16',
  trash: 'M4.500 7h15M9 7V4.500h6V7M6.500 7l1 13h9l1-13',
  gear: 'M12 15.200a3.200 3.200 0 1 0 0-6.400 3.200 3.200 0 0 0 0 6.400M19.400 13.500l1.600 1.200-1.800 3.100-1.900-.700a7.500 7.500 0 0 1-2.300 1.300l-.300 2.100h-3.600l-.300-2.100a7.500 7.500 0 0 1-2.300-1.300l-1.900.700-1.800-3.100 1.600-1.200a7.500 7.500 0 0 1 0-3l-1.600-1.200 1.800-3.100 1.900.700a7.500 7.500 0 0 1 2.300-1.300l.300-2.100h3.600l.300 2.100a7.500 7.500 0 0 1 2.300 1.300l1.900-.700 1.800 3.100-1.600 1.200a7.500 7.500 0 0 1 0 3',
  panel: 'M6 4.500h12a2.500 2.500 0 0 1 2.500 2.500v10a2.500 2.500 0 0 1-2.500 2.500H6A2.500 2.500 0 0 1 3.500 17V7A2.500 2.500 0 0 1 6 4.500M9.500 4.500v15',
  search: 'M10.500 17a6.500 6.500 0 1 0 0-13 6.500 6.500 0 0 0 0 13M15.500 15.500L20 20',
  folder: 'M3.500 18V6h6l2 2.500h9V18a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1',
  folderOpen: 'M3.500 18V6h6l2 2.500H19V11M3.500 18.500L6.500 11H21.500l-2.700 7.500z',
  folderAdd: 'M3.500 18V6h6l2 2.500h9V18a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1M12 11v5.500M9.250 13.750h5.500',
  pen: 'M4.500 19.500l1-4L16 5l3 3L8.500 18.500z',
  more: 'M6 12h.01M12 12h.01M18 12h.01',
  up: 'M12 19V5M6 11l6-6 6 6',
  low: 'M12 5v14M6 13l6 6 6-6',
  out: 'M10 4.500H5v15h5M15 8l4 4-4 4M19 12H9.500',
  chat: 'M4 5h16v11H9l-5 4z',
  send: 'M12 19V5M5 12l7-7 7 7',
  down: 'M12 4v11M7 11l5 5 5-5M5 20h14',
  stop: 'M7 7h10v10H7z',
  db: 'M4 6c0-4 16-4 16 0s-16 4-16 0v12c0 4 16 4 16 0V6M4 12c0 4 16 4 16 0',
  people: 'M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7M2.5 20c0-8 13-8 13 0M16 4.500a3.500 3.500 0 0 1 0 6.500M18 14.500c2 .7 3.500 2.500 3.500 5.500',
  shield: 'M12 3l8 3v6c0 5-3.500 7.500-8 9-4.500-1.500-8-4-8-9V6z',
  spark: 'M12 3l2 7 7 2-7 2-2 7-2-7-7-2 7-2z',
  plus: 'M12 5v14M5 12h14',
  check: 'M5 12.500l4.500 4.500L19 7',
  lock: 'M6 11h12v9H6zM8.500 11V8a3.500 3.500 0 0 1 7 0v3',
  mail: 'M3.500 6h17v12h-17zM4 6.500l8 6.500 8-6.500',
  link: 'M10 14a4 4 0 0 0 5.700 0l3-3a4 4 0 0 0-5.700-5.700l-1 1M14 10a4 4 0 0 0-5.700 0l-3 3a4 4 0 0 0 5.700 5.700l1-1',
  clock: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18M12 7.500V12l3 2',
  user: 'M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8M4.500 20.500c0-7 15-7 15 0',
  refresh: 'M19.500 12a7.500 7.500 0 1 1-2.200-5.300M19.500 4.500v4h-4',
  share: 'M12 15V3.500M7.500 8 12 3.500 16.500 8M8 11.500H5.500V20.500h13V11.500H16',
  code: 'M8 7l-5 5 5 5M16 7l5 5-5 5',
  copy: 'M9 9h11v11H9zM5 15H4V4h11v1',
  x: 'M6 6l12 12M18 6L6 18',
  image: 'M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15 9h.01',
  arrow: 'M5 12h14M13 6l6 6-6 6',
  chev: 'M7 10l5 5 5-5',
  bucket: 'M4.500 6.500c0-2.700 15-2.700 15 0l-1.800 12c-.300 2.300-11.100 2.300-11.400 0zM4.500 6.500c0 2.700 15 2.700 15 0',
  file: 'M6.500 3.500h7l4 4v13h-11zM13.500 3.500v4h4M9 13h6M9 16.500h6',
  flag: 'M5.500 21V4M5.500 5c4-2.500 7 2 13 0v9c-6 2-9-2.500-13 0',
  bookmark: 'M7 4h10v16l-5-4-5 4z',
  pause: 'M9 6v12M15 6v12',
  play: 'M8 5.500v13l10-6.500z',
  target: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18M12 16.500a4.500 4.500 0 1 0 0-9 4.500 4.500 0 0 0 0 9M12 12.010V12',
  ban: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18M5.700 5.700l12.600 12.600',
  external: 'M14 4h6v6M20 4l-8.500 8.500M18 13.500V19a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5.500',
  globe: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18M3 12h18M12 3c2.500 2.500 3.500 5.500 3.500 9s-1 6.500-3.500 9c-2.500-2.500-3.500-5.500-3.500-9s1-6.500 3.500-9',
  eye: 'M2.500 12c4-8 15-8 19 0-4 8-15 8-19 0M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6',
  clip: 'M19 11.500l-7.400 7.400a4.500 4.500 0 0 1-6.400-6.400l7.800-7.800a3 3 0 0 1 4.300 4.300l-7.700 7.700a1.500 1.500 0 0 1-2.100-2.100L14.500 7.500',
  eyeoff: 'M4 4l16 16M9.900 5.200C14.400 4.300 19 6.500 21.500 12a13 13 0 0 1-2.400 3.400M6.400 6.900A13 13 0 0 0 2.500 12c2.800 5.600 8.600 7.600 13.400 5.700M9.900 9.900a3 3 0 0 0 4.200 4.200',
}
export type IconName = keyof typeof ICONS
export const Icon = ({ name, size = 16 }: { name: IconName; size?: number }) => (
  <svg aria-hidden width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round"><path d={ICONS[name]} /></svg>
)

/** Moves between pages without reloading. */
export function go(path: string) {
  history.pushState(null, '', path)
  dispatchEvent(new PopStateEvent('popstate'))
  scrollTo(0, 0)
}
export function usePath() {
  const [path, set] = useState(location.pathname)
  useEffect(() => {
    const on = () => set(location.pathname)
    addEventListener('popstate', on)
    return () => removeEventListener('popstate', on)
  }, [])
  return path
}
export function Link({ to, ...p }: { to: string } & ComponentProps<'a'>) {
  const click = (e: MouseEvent) => {
    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button) return
    e.preventDefault()
    go(to)
  }
  return <a href={to} onClick={click} {...p} />
}

/** Runs one async action at a time and keeps its error for display. */
export function useAction() {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const run = useCallback(async (f: () => Promise<unknown>) => {
    setBusy(true)
    setError('')
    try { await f() } catch (e) { setError(e instanceof Error ? e.message : String(e)) } finally { setBusy(false) }
  }, [])
  return { busy, error, run, setError }
}
export function useLoad<T>(f: () => Promise<T>, key: string) {
  const [data, setData] = useState<T>()
  const [error, setError] = useState('')
  // Only the newest answer counts, so a slow one from before cannot replace it.
  const asked = useRef(0)
  const load = useCallback(() => {
    const n = ++asked.current
    return f().then((d) => { if (n === asked.current) { setData(d); setError('') } }, (e: Error) => { if (n === asked.current) setError(e.message) })
  }, [key])
  useEffect(() => { setData(undefined); setError(''); load(); return () => { asked.current++ } }, [load])
  return { data, error, load, setData }
}

/** A window over the page. It opens with the first box ready to type in, and a click outside closes it only
 *  while nothing was typed, so a slip does not lose the words. */
export function useDialog(busy?: boolean, focus = true) {
  const box = useRef<HTMLDialogElement>(null)
  const typed = useRef(false)
  useEffect(() => {
    if (box.current?.open) return
    box.current?.showModal()
    if (focus) box.current?.querySelector<HTMLElement>('textarea, input, select')?.focus()
  }, [])
  return { close: () => box.current?.close(), bind: { ref: box, onInput: () => { typed.current = true },
    onPointerDown: (e: Press) => { if (e.target === box.current && !busy && !typed.current) box.current?.close() } } }
}

/** Shows a way forward when a page breaks, instead of an empty window. */
export class Safe extends Component<{ children: ReactNode }, { broke: boolean }> {
  state = { broke: false }
  static getDerivedStateFromError() { return { broke: true } }
  render() {
    return this.state.broke ? <div className="empty" role="alert"><h1>This page stopped working</h1><p className="muted">Reload it to carry on. If {NAME} was just updated, that is all it needs.</p>
      <button type="button" className="btn primary" onClick={() => location.reload()}>Reload</button></div> : this.props.children
  }
}

/** A drawn picture as a small data: URL. Safari cannot write WebP, so there it is made smaller until it fits. */
export function packed(c: HTMLCanvasElement): string {
  const png = c.toDataURL('image/png')
  if (png.length < 120_000) return png
  const webp = c.toDataURL('image/webp', 0.9)
  if (webp.startsWith('data:image/webp')) return webp
  const half = document.createElement('canvas')
  half.width = Math.max(1, Math.round(c.width * 0.7)); half.height = Math.max(1, Math.round(c.height * 0.7))
  half.getContext('2d')!.drawImage(c, 0, 0, half.width, half.height)
  return packed(half)
}

/** Grey shapes in the layout of the page that is loading, so nothing jumps when it arrives. */
export function Skeleton({ kind }: { kind: 'chat' | 'welcome' | 'list' | 'page' | 'cards' }) {
  const b = (w: string, h = 12, r = 6) => <i style={{ width: w, height: h, borderRadius: r }} />
  const body = kind === 'chat' ? <>
      <div className="sk-said">{b('46%', 38, 14)}</div>
      <div className="sk-col">{b('92%')}{b('86%')}{b('64%')}</div>
      <div className="sk-card">{b('30%', 14)}{b('100%', 120, 10)}</div>
      <div className="sk-said">{b('34%', 38, 14)}</div>
      <div className="sk-col">{b('88%')}{b('52%')}</div></>
    : kind === 'welcome' ? <div className="sk-col sk-hello">{b('34px', 34, 10)}{b('52%', 26)}{b('100%', 108, 16)}<div className="sk-row">{b('28%', 30, 9)}{b('34%', 30, 9)}{b('24%', 30, 9)}</div></div>
      : kind === 'list' ? <><div className="sk-col">{b('30%', 24)}{b('55%')}</div><div className="sk-grid">{[0, 1, 2, 3].map((i) => <div key={i} className="sk-card">{b('34px', 34, 10)}{b('60%', 14)}{b('85%')}</div>)}</div></>
        : kind === 'cards' ? <><div className="sk-col">{b('30%', 24)}{b('55%')}</div>{[0, 1, 2].map((i) => <div key={i} className="sk-card sk-line">{b('34px', 34, 10)}<div className="sk-col">{b('40%', 14)}{b('70%')}</div></div>)}</>
          : <><div className="sk-row">{b('46px', 46, 13)}<div className="sk-col">{b('36%', 24)}{b('58%')}</div></div><div className="sk-row">{b('80px', 30, 9)}{b('80px', 30, 9)}{b('80px', 30, 9)}</div><div className="sk-card">{b('100%', 14)}{b('92%', 14)}{b('96%', 14)}{b('70%', 14)}</div></>
  return <div className={`skeleton sk-${kind}`} role="status" aria-busy="true" aria-label="Loading">{body}</div>
}
export const Loader = ({ label = 'Loading' }: { label?: string }) => <div className="loader" role="status"><Brand art="loader" size={40} /><span>{label}</span></div>
export const Note = ({ children, tone = 'bad' }: { children: ReactNode; tone?: 'bad' | 'good' }) => children ? <p className={`note ${tone}`} role={tone === 'bad' ? 'alert' : 'status'}>{children}</p> : null
export const Chip = ({ children, tone = 'violet' }: { children: ReactNode; tone?: 'violet' | 'pink' | 'orange' | 'green' | 'plain' }) => <span className={`chip ${tone}`}>{children}</span>

export function Button({ kind = 'primary', busy, children, ...p }: { kind?: 'primary' | 'plain' | 'danger' | 'text'; busy?: boolean } & ComponentProps<'button'>) {
  return <button type="button" {...p} className={p.className ?? `btn ${kind}`} disabled={busy || p.disabled} aria-busy={busy}>{busy && <span className="dots" aria-hidden><i /><i /><i /></span>}{children}</button>
}
/** Asks once more before doing something that cannot be undone. */
export function ConfirmButton({ ask, onConfirm, children, busy }: { ask: string; onConfirm: () => void; children: ReactNode; busy?: boolean }) {
  const [sure, set] = useState(false)
  if (!sure) return <Button kind="text" busy={busy} onClick={() => set(true)}>{children}</Button>
  return <span className="row"><Button kind="danger" autoFocus onClick={() => { set(false); onConfirm() }}>{ask}</Button><Button kind="text" onClick={() => set(false)}>Cancel</Button></span>
}

/** An on and off switch. */
export function Switch({ on, onChange, label, busy, children }: { on: boolean; onChange: (v: boolean) => void; label: string; busy?: boolean; children?: ReactNode }) {
  return <label className={`switch${busy ? ' busy' : ''}`}><input type="checkbox" role="switch" checked={on} disabled={busy} aria-label={children ? undefined : label} onChange={(e) => onChange(e.target.checked)} />
    <span className="knob" aria-hidden />{children && <span>{children}</span>}</label>
}

/** A window that asks before something is removed for good. The name must be typed, so it is never one stray click. */
export function TypeToConfirm({ title, name, children, action, onConfirm, onClose, busy, error }: {
  title: string; name: string; children: ReactNode; action: string; onConfirm: () => void; onClose: () => void; busy?: boolean; error?: string }) {
  const box = useDialog(busy)
  const [typed, setTyped] = useState('')
  const ok = typed.trim() === name.trim()
  return <dialog {...box.bind} className="confirm" aria-labelledby="confirm-title" onClose={onClose}>
    <form method="dialog" className="stack" onSubmit={(e) => { e.preventDefault(); if (ok && !busy) onConfirm() }}>
      <div className="confirm-head"><span className="danger-dot" aria-hidden><Icon name="trash" size={16} /></span><h2 id="confirm-title">{title}</h2></div>
      <div className="muted stack tight">{children}</div>
      <Field label={`Type “${name}” to confirm`} autoFocus autoComplete="off" spellCheck={false} value={typed} onValue={setTyped} />
      <Note>{error}</Note>
      <div className="row end"><Button kind="text" disabled={busy} onClick={box.close}>Cancel</Button><Button kind="danger" type="submit" busy={busy} disabled={!ok}>{action}</Button></div>
    </form>
  </dialog>
}

const LETTERS = 'abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789'
/** About 100 bits from the browser's secure random source, in groups that are easy to read back. */
export function strongPassword() {
  const limit = 2 ** 32 - (2 ** 32 % LETTERS.length)
  const one = new Uint32Array(1)
  const out: string[] = []
  while (out.length < 18) { crypto.getRandomValues(one); if (one[0]! < limit) out.push(LETTERS[one[0]! % LETTERS.length]!) }
  return [0, 6, 12].map((i) => out.slice(i, i + 6).join('')).join('-')
}

/** A labelled input. Password inputs get a show/hide button, and new ones can be generated. */
export function Field({ label, help, wide, mono, value, onValue, aside, generate, hideLabel, ...p }: { label: string; help?: ReactNode; wide?: boolean; mono?: boolean; value: string; onValue: (v: string) => void; aside?: ReactNode; generate?: boolean; hideLabel?: boolean } & Omit<ComponentProps<'input'>, 'value'>) {
  const id = useId()
  const [shown, setShown] = useState(false)
  const [made, setMade] = useState(false)
  const secret = p.type === 'password'
  const note = made && value ? <>A strong password is filled in. Save it in your password manager. <Copy text={value} /></> : help
  const input = <input id={id} className={mono ? 'mono' : undefined} value={value} onChange={(e) => { onValue(e.target.value); setMade(false) }} aria-describedby={note ? id + 'h' : undefined}
    {...p} {...(secret ? { type: shown ? 'text' : 'password', spellCheck: false, autoCapitalize: 'off', autoCorrect: 'off' } : {})} />
  return <div className={wide ? 'field wide' : 'field'}>
    <div className={hideLabel && !aside && !generate ? 'sr' : 'labelrow'}><label htmlFor={id} className={hideLabel ? 'sr' : undefined}>{label}</label>{aside}
      {generate && <button type="button" className="linkish" onClick={() => { onValue(strongPassword()); setShown(true); setMade(true) }}><Icon name="spark" size={13} />Generate a strong one</button>}</div>
    {secret ? <div className="secret">{input}<button type="button" className="eye" aria-label={shown ? 'Hide password' : 'Show password'} title={shown ? 'Hide' : 'Show'} aria-pressed={shown} onClick={() => setShown(!shown)}><Icon name={shown ? 'eyeoff' : 'eye'} /></button></div> : input}
    {note && <small id={id + 'h'}>{note}</small>}</div>
}
export function Select({ label, value, onValue, options, hideLabel, help }: { label: string; value: string; onValue: (v: string) => void; options: [string, string][]; hideLabel?: boolean; help?: string }) {
  const id = useId()
  return <div className="field"><label htmlFor={id} className={hideLabel ? 'sr' : undefined}>{label}</label>
    <select id={id} value={value} onChange={(e) => onValue(e.target.value)} aria-describedby={help ? `${id}-help` : undefined}>{options.map(([v, t]) => <option key={v} value={v}>{t}</option>)}</select>
    {help && <small id={`${id}-help`}>{help}</small>}</div>
}
export const Tick = ({ checked, onChange, children }: { checked: boolean; onChange: (v: boolean) => void; children: ReactNode }) => (
  <label className="tick"><input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} /><span>{children}</span></label>
)
export function Pick({ on, onPick, title, sub, icon, art }: { on: boolean; onPick: () => void; title: string; sub: string; icon?: IconName; art?: ReactNode }) {
  return <button type="button" className="pick" aria-pressed={on} onClick={onPick}>{art ?? (icon && <Icon name={icon} />)}<span><b>{title}</b><small>{sub}</small></span></button>
}
export function Copy({ text, label = 'Copy' }: { text: string; label?: string }) {
  const [done, set] = useState(false)
  const copy = async () => {
    // The clipboard is only available on https and localhost.
    try { await navigator.clipboard.writeText(text); set(true); setTimeout(() => set(false), 1600) } catch { prompt('Copy this:', text) }
  }
  return <button type="button" className="btn text small" onClick={copy}><Icon name={done ? 'check' : 'copy'} size={14} />{done ? 'Copied' : label}</button>
}

/** Light colouring for code to copy: comments, strings and a few keywords. */
const TOKENS = /((?<=^|\s)\/\/[^\n]*|<!--[\s\S]*?-->|(?<=^|\s)(?:#|--)\s[^\n]*|"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|\b(?:import|from|export|default|function|return|const|let|await|async|def|grant|select|usage|create)\b)/gim
function paint(code: string): ReactNode[] {
  return code.split(TOKENS).map((t, i) => i % 2 === 0 ? t
    : <span key={i} className={/^(\/\/|<!--|#|--)/.test(t) ? 'c' : /^["']/.test(t) ? 's' : 'k'}>{t}</span>)
}
export const CodeBox = ({ text, label }: { text: string; label?: string }) =>
  <div className="codebox"><pre><code>{paint(text)}</code></pre><Copy text={text} label={label} /></div>

// Inlined, so the dark strokes can follow the theme. These are our own files, never user content.
const ART = { logo: logoSvg, mark: markSvg, loader: loaderSvg }
export const ElmuArt = ({ art, size, label }: { art: keyof typeof ART; size?: number; label?: string }) =>
  <span className="brand" style={size ? { height: size } : undefined} role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true} dangerouslySetInnerHTML={{ __html: ART[art].replace(/#180161/g, 'var(--logo)').replace(' role="img"', '') }} />

/** A tile with the name's first letter, for a brand with no square logo. */
const Letter = ({ name }: { name: string }) => <svg viewBox="0 0 32 32" aria-hidden><rect width="32" height="32" rx="9" fill="var(--fill)" /><text x="16" y="16.5" fill="#fff" fontSize="18" fontWeight="650" textAnchor="middle" dominantBaseline="central">{[...name][0]?.toUpperCase()}</text></svg>

/** The brand an admin chose under Settings, in the places Elmu's own logo has. */
export function OwnBrand({ look, art, size, label }: { look: Look; art: keyof typeof ART; size?: number; label?: string }) {
  const wide = look.wordmark && !!look.logo
  const picture = look.logo && (art === 'logo' || !wide) ? <img src={look.logo} alt="" /> : <Letter name={look.name} />
  return <span className={art === 'loader' ? 'brand own pulsing' : 'brand own'} style={size ? { height: size } : undefined} role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
    {picture}{art === 'logo' && !wide && <b>{look.name}</b>}</span>
}
const OWN = brand.logo !== '' || NAME !== 'Elmu'
export const Brand = (p: { art: keyof typeof ART; size?: number; label?: string }) => OWN ? <OwnBrand look={brand} {...p} /> : <ElmuArt {...p} />

/** Elmu's copyright and source, at the foot of every page. It stays whatever the brand is. */
export const Copyright = ({ className = '' }: { className?: string }) =>
  <p className={`copyright ${className}`}>© {new Date().getFullYear()} <a href="https://github.com/indev-id/elmu" target="_blank" rel="noopener noreferrer">Elmu</a></p>

/** The logo's strokes as a wide, soft backdrop. */
export function Backdrop({ tall }: { tall?: boolean }) {
  // Its own ids, so two on one page each keep their own colours.
  const id = useId()
  return <div className="art" aria-hidden><svg viewBox="0 0 1200 460" preserveAspectRatio={tall ? 'xMidYMid slice' : 'none'}>
  <defs>
    <linearGradient id={`${id}a0`} x1="0" y1="0" x2="1" y2="1"><stop style={{ stopColor: 'var(--w0)' }} /><stop offset=".55" style={{ stopColor: 'var(--w1)' }} /><stop offset="1" style={{ stopColor: 'var(--w2)' }} /></linearGradient>
    <linearGradient id={`${id}a1`} x1="0" y1=".6" x2="1" y2="0"><stop style={{ stopColor: 'var(--w3)' }} /><stop offset=".5" style={{ stopColor: 'var(--w4)' }} /><stop offset="1" style={{ stopColor: 'var(--w5)' }} /></linearGradient>
    <linearGradient id={`${id}a2`} x1="0" y1=".7" x2="1" y2="0"><stop style={{ stopColor: 'var(--w6)' }} /><stop offset=".55" style={{ stopColor: 'var(--w7)' }} /><stop offset="1" style={{ stopColor: 'var(--w8)' }} /></linearGradient>
    <linearGradient id={`${id}a3`} x1="0" y1=".5" x2="1" y2="0"><stop style={{ stopColor: 'var(--w9)' }} /><stop offset=".6" style={{ stopColor: 'var(--w10)' }} /><stop offset="1" style={{ stopColor: 'var(--w11)' }} /></linearGradient>
    <filter id={`${id}soft`} x="-10%" y="-20%" width="120%" height="140%"><feGaussianBlur stdDeviation="7" /></filter>
  </defs>
  <path fill={`url(#${id}a0)`} d="M0 0H1200V460H0z" />
  <g filter={`url(#${id}soft)`}>
    <path fill={`url(#${id}a1)`} d="M-20 190C340 190 700 150 1000 -60H1260V120C900 290 420 300 -20 300z" />
    <path fill={`url(#${id}a2)`} d="M-20 262C420 272 860 210 1260 10V260C880 372 400 366 -20 366z" />
    <path fill={`url(#${id}a3)`} d="M-20 336C420 350 900 310 1260 168V480H-20z" />
  </g>
</svg></div>
}

/** A button that opens a small panel above itself. */
/** `closeOnPick` shuts it once one of its buttons is pressed, for menus of plain actions. */
export function Menu({ button, children, className = '', label, closeOnPick }: { button: ReactNode; children: ReactNode; className?: string; label?: string; closeOnPick?: boolean }) {
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!open) return
    const away = (e: PointerEvent) => { if (!box.current?.contains(e.target as Node)) setOpen(false) }
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape') { setOpen(false); box.current?.querySelector('button')?.focus() } }
    addEventListener('pointerdown', away)
    addEventListener('keydown', key)
    return () => { removeEventListener('pointerdown', away); removeEventListener('keydown', key) }
  }, [open])
  return <div className={`menu ${className}`} ref={box}><button type="button" aria-expanded={open} aria-label={label} onClick={() => setOpen(!open)}>{button}</button>{open && <div className="pop" onClick={(e) => { if (closeOnPick && (e.target as HTMLElement).closest('button')) setOpen(false) }}>{children}</div>}</div>
}

const THEMES: [string, string, IconName][] = [['light', 'Light', 'sun'], ['dark', 'Dark', 'moon'], ['', 'Auto', 'screen']]
/** Light unless chosen otherwise; Auto follows the device. public/theme.js applies the choice before the first paint. */
export function Theme({ compact }: { compact?: boolean }) {
  const [on, set] = useState(() => document.documentElement.dataset.theme ?? '')
  const pick = (t: string) => {
    set(t)
    if (t) document.documentElement.dataset.theme = t
    else delete document.documentElement.dataset.theme
    try { localStorage.setItem('theme', t || 'auto') } catch { /* private window */ }
  }
  return <div className="tabs" role="group" aria-label="Theme">{THEMES.map(([v, t, icon]) => <button key={t} type="button" aria-pressed={on === v} aria-label={t} title={t} onClick={() => pick(v)}><Icon name={icon} size={14} />{!compact && t}</button>)}</div>
}

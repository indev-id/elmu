import { useState, type ReactNode } from 'react'
import { colorOf, words, type Cell, type Color } from './Chart'
import { Icon } from './ui'
import css from './Chat.module.css'

export type Format = 'number' | 'currency' | 'percent'
export type Stat = { label: string; value: string; format?: Format; currency?: string; delta?: string }
export type Col = { column: string; label?: string; format?: Format; currency?: string }
export type StatsSpec = { query: string; title: string; cards: Stat[]; compared: string }
export type TableSpec = { query: string; title: string; columns: Col[]; bar?: string | null; color?: Color | null }
type Result = { columns: string[]; rows: Cell[][] }

const num = (v: Cell) => (v === null || v === '' ? null : Number.isFinite(Number(v)) ? Number(v) : null)

/** Writes a number the way a person reads it, in the browser's own language. */
export function show(v: Cell, format?: Format, currency?: string, compact = false): string {
  const n = num(v)
  if (v === null) return '—'
  if (n === null || !format) return typeof v === 'number' ? n!.toLocaleString(undefined, { maximumFractionDigits: 2 }) : String(v)
  const o: Intl.NumberFormatOptions = compact && Math.abs(n) >= 100_000 ? { notation: 'compact', maximumFractionDigits: 1 } : { maximumFractionDigits: Math.abs(n) < 100 ? 2 : 0 }
  try {
    // Whole amounts drop the cents, so a column of round figures reads cleanly; others keep two places.
    if (format === 'currency' && currency) return n.toLocaleString(undefined, { style: 'currency', currency, ...(compact && Math.abs(n) >= 100_000 ? o : { minimumFractionDigits: Number.isInteger(n) ? 0 : 2, maximumFractionDigits: Number.isInteger(n) ? 0 : 2 }) })
  } catch { /* an unknown currency code falls through to a plain number */ }
  if (format === 'percent') return `${n.toLocaleString(undefined, { maximumFractionDigits: 1 })}%`
  return n.toLocaleString(undefined, o)
}

/** Headline figures. A change shows its direction with an arrow and a sign, never colour alone. */
export function StatCards({ spec, q, details }: { spec: StatsSpec; q?: Result; details?: ReactNode }) {
  const [open, setOpen] = useState(false)
  if (!q?.rows.length) return null
  const row = q.rows[0]!
  const at = (c: string) => q.columns.indexOf(c)
  return <section className="stats up" aria-label={spec.title || 'Key figures'}>
    {spec.title && <h3>{spec.title}</h3>}
    <div className={css.statgrid} data-n={spec.cards.length}>{spec.cards.map((c, i) => {
      const d = c.delta ? num(row[at(c.delta)] ?? null) : null
      return <div key={i} className={css.stat}>
        <span className={css.slabel}>{c.label}</span>
        <b className={css.svalue} title={show(row[at(c.value)] ?? null, c.format, c.currency)}>{show(row[at(c.value)] ?? null, c.format, c.currency, true)}</b>
        {d !== null && <span className={`${css.sdelta} ${d > 0 ? css.rise : d < 0 ? css.fall : ''}`}>
          <Icon name={d > 0 ? 'up' : d < 0 ? 'low' : 'arrow'} size={13} />{d > 0 ? '+' : ''}{d.toLocaleString(undefined, { maximumFractionDigits: 1 })}%{spec.compared && <small>{spec.compared}</small>}</span>}
      </div>
    })}</div>
    {details && <button type="button" className={css.howlink} aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="code" size={13} />{open ? 'Hide the numbers behind this' : 'See the numbers behind this'}</button>}
    {open && details}
  </section>
}

/** A result laid out to read row by row, with an optional bar to compare one number. */
export function NiceTable({ spec, q, total = q.rows.length, onAll }: { spec: TableSpec; q: Result; total?: number; onAll?: () => Promise<unknown> }) {
  const [all, setAll] = useState(false)
  const at = (c: string) => q.columns.indexOf(c)
  const numeric = (c: Col) => !!c.format || q.rows.every((r) => r[at(c.column)] === null || typeof r[at(c.column)] === 'number')
  const bar = spec.bar ? spec.columns.find((c) => c.column === spec.bar) : undefined
  const max = bar ? Math.max(0, ...q.rows.map((r) => Math.abs(num(r[at(bar.column)] ?? null) ?? 0))) || 1 : 1
  const rows = all ? q.rows : q.rows.slice(0, 15)
  return <>
    <div className={`scroll ${css.nice}`} tabIndex={0} role="region" aria-label={spec.title}><table>
      <thead><tr>{spec.columns.map((c) => <th key={c.column} scope="col" className={numeric(c) ? 'num' : undefined}>{c.label || words(c.column)}</th>)}</tr></thead>
      <tbody>{rows.map((r, i) => <tr key={i}>{spec.columns.map((c) => {
        const v = r[at(c.column)] ?? null
        const text = show(v, c.format, c.currency)
        if (c === bar) {
          const n = num(v)
          return <td key={c.column} className={`num ${css.barcell}`}><span className={css.cellbar} aria-hidden><i style={{ width: `${n === null ? 0 : (Math.abs(n) / max) * 100}%`, background: colorOf(spec.color) }} className={n !== null && n < 0 ? css.neg : ''} /></span>{text}</td>
        }
        return <td key={c.column} className={numeric(c) ? 'num' : undefined}>{v === '[masked]' ? <span className="masked"><Icon name="lock" size={13} />masked</span> : text}</td>
      })}</tr>)}</tbody></table></div>
    {total > 15 && !all && <div><button type="button" className="btn text small" onClick={() => void (onAll ? onAll() : Promise.resolve()).then(() => setAll(true))}>Show all {total} rows</button></div>}
  </>
}

/** What the AI is doing right now, in a few words. */
export function workingOn(parts: { type: string; running?: boolean; purpose?: string; source?: string; text?: string; search?: boolean; what?: string; action?: string }[], tick: number): string {
  const last = parts.at(-1)
  if (!last) return ['Reading your question', 'Looking over your sources', 'Working out where to look'][Math.min(2, Math.floor(tick / 3))]!
  if (last.type === 'query' && last.running) return `${tick < 20 ? 'Looking' : 'Still looking'} up ${lower(last.purpose || 'the data')} in ${last.source}${tick < 20 ? '' : '. Large lookups take a minute or two'}`
  if (last.type === 'query') return tick < 4 ? 'Reading the results' : 'Deciding what to look at next'
  if (last.type === 'web' && last.running) return last.search ? `Searching the web for “${last.what}”` : 'Reading a web page'
  if (last.type === 'web') return tick < 4 ? 'Reading what it found' : 'Putting the answer together'
  if (last.type === 'files' && last.running) return last.action === 'search' ? `Searching the documents for “${last.what}”` : last.action === 'read' ? 'Reading a document' : 'Looking through the files'
  if (last.type === 'files') return tick < 4 ? 'Reading what it found' : 'Putting the answer together'
  if (last.type === 'chart') return 'Drawing the chart'
  if (last.type === 'stats' || last.type === 'table') return 'Laying out the results'
  return tick < 3 ? 'Thinking it through' : 'Checking the numbers'
}
const lower = (s: string) => (/^[A-Z][a-z]/.test(s) ? s[0]!.toLowerCase() + s.slice(1) : s)

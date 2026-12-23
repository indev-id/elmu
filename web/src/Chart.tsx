import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import css from './Chat.module.css'

/** Checked as a set for colour-blind readers, in this order, in light and dark mode. Some sit under 3:1
 *  on the light card, so every bar carries its value as text and every chart has a table view. */
export const PALETTE = ['violet', 'orange', 'teal', 'blue', 'pink', 'amber'] as const
export type Color = (typeof PALETTE)[number]
export const colorOf = (c?: Color | null) => `var(--c-${c && PALETTE.includes(c) ? c : 'violet'})`
export type Cell = string | number | boolean | null
export type ChartSpec = { kind: 'bar' | 'line'; title: string; x: string; y: string[]; color?: Color | null }
type Series = { name: string; color: string; values: (number | null)[] }

const full = (n: number) => n.toLocaleString('en', { maximumFractionDigits: Math.abs(n) < 10 ? 2 : Math.abs(n) < 1000 ? 1 : 0 })
const short = (n: number) => n.toLocaleString('en', { notation: 'compact', maximumFractionDigits: 1 })
/** A column name as words people read: net_revenue and netRevenue both become “Net revenue”. */
export const words = (s: string) => {
  const t = s.replace(/^[A-Za-z]\w*\./, '').replace(/([a-z\d])([A-Z])/g, '$1 $2').replace(/[_\-.]+/g, ' ').replace(/\s+/g, ' ').trim().toLowerCase()
  const w = t.replace(/\b(id|url|sku|vat|usd|eur|idr|gbp)\b/g, (m) => m.toUpperCase())
  return w ? w[0]!.toUpperCase() + w.slice(1) : s
}
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']

/** Shows whole days and whole months the way people write them. */
function labels(cells: Cell[]): string[] {
  const days = cells.map((c) => String(c ?? '').match(/^(\d{4})-(\d\d)-(\d\d)(?:[ T]00:00:00(?:\.0+)?(?:Z|[+-]00(?::?00)?)?)?$/))
  if (!days.every(Boolean)) return cells.map((c) => (c === null ? 'None' : String(c)))
  const month = days.every((d) => d![3] === '01') && days.length > 1
  return days.map((d) => { const m = MONTHS[Number(d![2]) - 1]; return month ? `${m} ${d![1]}` : `${Number(d![3])} ${m} ${d![1]}` })
}

export function Chart({ spec, columns, rows }: { spec: ChartSpec; columns: string[]; rows: Cell[][] }) {
  const at = (c: string) => columns.indexOf(c)
  const x = labels(rows.map((r) => r[at(spec.x)] ?? null))
  // One series takes the colour the AI picked; several always take the palette in order, so each keeps its colour.
  const series: Series[] = spec.y.map((name, i) => ({ name: words(name), color: spec.y.length === 1 ? colorOf(spec.color) : colorOf(PALETTE[i]), values: rows.map((r) => { const v = r[at(name)]; return v === null || v === undefined || v === '' || !Number.isFinite(Number(v)) ? null : Number(v) }) }))
  if (!series.some((s) => s.values.some((v) => v !== null))) return <p className="muted">There are no numbers to draw here. The table shows what came back.</p>
  return <div className="chart">
    {series.length > 1 && <div className={css.legend}>{series.map((s) => <span key={s.name}><i className={spec.kind} style={{ background: s.color }} />{s.name}</span>)}</div>}
    {spec.kind === 'bar' ? <Bars x={x} series={series} /> : <Lines x={x} series={series} title={spec.title} />}
  </div>
}

function Bars({ x, series }: { x: string[]; series: Series[] }) {
  const all = series.flatMap((s) => s.values).filter((v) => v !== null)
  const low = Math.min(0, ...all)
  const span = Math.max(0, ...all) - low || 1
  const zero = (-low / span) * 100
  return <ul className={css.bars}>{x.map((label, i) => <li key={i}><span className="name" title={label}>{label}</span><div>{series.map((s) => {
    const v = s.values[i] ?? null
    const w = v === null ? 0 : (Math.abs(v) / span) * 100
    return <div className={css['bar-one']} key={s.name}><div className={css.track}>
      <i className={v !== null && v < 0 ? css.neg : ''} style={{ left: `${v !== null && v < 0 ? zero - w : zero}%`, width: `${w}%`, background: s.color }} />
      <span style={{ left: `${v !== null && v < 0 ? zero : zero + w}%` }}>{series.length > 1 && <span className="sr">{s.name} </span>}{v === null ? 'None' : full(v)}</span></div></div>
  })}</div></li>)}</ul>
}

/** Round tick values that cover the range. */
function ticks(min: number, max: number) {
  if (min === max) { max += Math.abs(max) || 1 }
  const raw = (max - min) / 4
  const p = 10 ** Math.floor(Math.log10(raw))
  const step = [1, 2, 2.5, 5, 10].map((m) => m * p).find((s) => s >= raw) ?? raw
  const out: number[] = []
  for (let i = Math.floor(min / step); ; i++) { out.push(Number((i * step).toPrecision(12))); if (i * step >= max) return out }
}

function Lines({ x, series, title }: { x: string[]; series: Series[]; title: string }) {
  const box = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(640)
  const [on, setOn] = useState<number>()
  useEffect(() => {
    const o = new ResizeObserver(([e]) => setWidth(Math.max(240, e!.contentRect.width)))
    o.observe(box.current!)
    return () => o.disconnect()
  }, [])
  const all = series.flatMap((s) => s.values).filter((v) => v !== null)
  const [lo, hi] = [Math.min(...all), Math.max(...all)]
  // Starts at zero unless that would flatten the line.
  const t = ticks(lo >= 0 && lo < hi * 0.6 ? 0 : lo, hi)
  const [min, max] = [t[0]!, t.at(-1)!]
  const tick = max >= 10000 || min <= -10000 ? short : full
  const [left, right, top, bottom, height] = [Math.max(...t.map((v) => tick(v).length)) * 7.5 + 14, 20, 12, 26, 210]
  const px = (i: number) => left + (x.length < 2 ? 0 : (i / (x.length - 1)) * (width - left - right))
  const py = (v: number) => top + (1 - (v - min) / (max - min)) * (height - top - bottom)
  // A missing value leaves a gap instead of a made-up line.
  const path = (vs: (number | null)[]) => vs.map((v, i) => (v === null ? '' : `${i && vs[i - 1] !== null ? 'L' : 'M'}${px(i).toFixed(1)} ${py(v).toFixed(1)}`)).join('')
  const every = Math.ceil(x.length / Math.max(2, Math.floor((width - left) / (Math.max(...x.map((l) => l.length)) * 7 + 24))))
  const find = (clientX: number) => {
    const at = clientX - box.current!.getBoundingClientRect().left
    setOn(Math.max(0, Math.min(x.length - 1, Math.round(((at - left) / (width - left - right)) * (x.length - 1)))))
  }
  const keys = (e: KeyboardEvent) => {
    const d = { ArrowRight: 1, ArrowLeft: -1 }[e.key]
    if (!d) return
    e.preventDefault()
    setOn(Math.max(0, Math.min(x.length - 1, (on ?? (d > 0 ? -1 : x.length)) + d)))
  }
  return <div className={css.lines} ref={box} tabIndex={0} role="img" aria-label={`${title}. Line chart of ${x.length} points. The table has every value.`}
    onPointerMove={(e) => find(e.clientX)} onPointerDown={(e) => find(e.clientX)} onPointerLeave={() => setOn(undefined)} onKeyDown={keys} onBlur={() => setOn(undefined)}>
    <svg width={width} height={height} aria-hidden>
      {t.map((v) => <g key={v}><line x1={left} x2={width - right} y1={py(v)} y2={py(v)} className="grid" /><text x={left - 8} y={py(v) + 4} textAnchor="end">{tick(v)}</text></g>)}
      {x.map((l, i) => i % every === 0 && <text key={i} x={px(i)} y={height - 8} textAnchor={i === 0 ? 'start' : i === x.length - 1 ? 'end' : 'middle'}>{l}</text>)}
      {on !== undefined && <line x1={px(on)} x2={px(on)} y1={top} y2={height - bottom} className={css.hair} />}
      {series.map((s) => { const end = s.values.findLastIndex((v) => v !== null); const dots = on === undefined ? [end] : [on]
        return <g key={s.name}><path d={path(s.values)} fill="none" style={{ stroke: s.color }} strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />
          {dots.map((i) => { const v = s.values[i]; return v !== null && v !== undefined && <circle key={i} cx={px(i)} cy={py(v)} r="5" style={{ fill: s.color }} strokeWidth="2" /> })}</g> })}
    </svg>
    {on !== undefined && <div className={css.tip} style={{ left: Math.max(80, Math.min(width - 80, px(on))) }}><small>{x[on]}</small>{series.map((s) => <div key={s.name}><i style={{ background: s.color }} /><b>{s.values[on] === null ? 'None' : full(s.values[on]!)}</b> {series.length > 1 && s.name}</div>)}</div>}
  </div>
}

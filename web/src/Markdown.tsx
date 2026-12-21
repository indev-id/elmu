import { Fragment, type ReactNode } from 'react'

/** A small, safe subset of Markdown. It never makes links, images or HTML, so text that came out of
 *  a database cannot load or open anything. */
export const Markdown = ({ text }: { text: string }) => <div className="md">{blocks(text.replace(/\r/g, '').replace(/!\[[^\]]*\]\([^)]*\)/g, '').replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, '$1 ($2)').split('\n'))}</div>

const inline = (s: string): ReactNode[] =>
  s.split(/(`[^`]+`|\*\*[^*]+(?:\*[^*]+)*\*\*|\*[^*\s][^*]*\*)/g).map((p, i) =>
    /^`.+`$/.test(p) ? <code key={i}>{p.slice(1, -1)}</code>
      : /^\*\*.+\*\*$/.test(p) ? <strong key={i}>{inline(p.slice(2, -2))}</strong>
        : /^\*[^*].*\*$/.test(p) ? <em key={i}>{p.slice(1, -1)}</em>
          : <Fragment key={i}>{p}</Fragment>)

const cells = (l: string) => l.trim().replace(/^\||\|$/g, '').split('|').map((c) => c.trim())
const ITEM = /^(\s*)(?:[-*+]|\d+[.)])\s+(.*)$/

function blocks(lines: string[]): ReactNode[] {
  const out: ReactNode[] = []
  let i = 0
  const at = (n: number) => lines[n] ?? ''
  while (i < lines.length) {
    const l = at(i)
    const key = i
    if (!l.trim()) { i++; continue }
    if (l.startsWith('```')) {
      const code: string[] = []
      for (i++; i < lines.length && !at(i).startsWith('```'); i++) code.push(at(i))
      i++
      out.push(<pre key={key}>{code.join('\n')}</pre>)
    } else if (/^\s{0,3}>/.test(l)) {
      const inner: string[] = []
      for (; i < lines.length && /^\s{0,3}>/.test(at(i)); i++) inner.push(at(i).replace(/^\s{0,3}>\s?/, ''))
      out.push(<blockquote key={key}>{blocks(inner)}</blockquote>)
    } else if (/^#{1,6}\s/.test(l)) {
      out.push(<h3 key={key}>{inline(l.replace(/^#+\s+/, ''))}</h3>)
      i++
    } else if (/^\s*([-*_])\s*(\1\s*){2,}$/.test(l)) {
      out.push(<hr key={key} />)
      i++
    } else if (l.includes('|') && /^[\s|:-]*-[\s|:-]*$/.test(at(i + 1)) && at(i + 1).includes('|')) {
      const head = cells(l)
      const right = cells(at(i + 1)).map((c) => c.endsWith(':'))
      const rows: string[][] = []
      for (i += 2; i < lines.length && at(i).includes('|'); i++) rows.push(cells(at(i)))
      const side = (j: number) => (right[j] ? 'num' : undefined)
      out.push(<div className="scroll" key={key}><table><thead><tr>{head.map((c, j) => <th key={j} scope="col" className={side(j)}>{inline(c)}</th>)}</tr></thead>
        <tbody>{rows.map((r, n) => <tr key={n}>{head.map((_, j) => <td key={j} className={side(j)}>{inline(r[j] ?? '')}</td>)}</tr>)}</tbody></table></div>)
    } else if (ITEM.test(l)) {
      const numbered = /^\s*\d/.test(l)
      const base = l.match(ITEM)![1]!.length
      const items: { text: string; under: string[] }[] = []
      for (; i < lines.length; i++) {
        const m = at(i).match(ITEM)
        if (m && m[1]!.length <= base + 1) items.push({ text: m[2]!, under: [] })
        else if (at(i).trim() && (m || /^\s+/.test(at(i)))) items.at(-1)!.under.push(at(i).slice(Math.min(base + 2, at(i).search(/\S/))))
        else break
      }
      const list = items.map((t, n) => <li key={n}>{inline(t.text)}{t.under.length > 0 && blocks(t.under)}</li>)
      out.push(numbered ? <ol key={key} start={Number(l.match(/\d+/)![0])}>{list}</ol> : <ul key={key}>{list}</ul>)
    } else {
      const para = [l]
      for (i++; i < lines.length && at(i).trim() && !/^(#{1,6}\s|```|\s{0,3}>)/.test(at(i)) && !ITEM.test(at(i)) && !at(i).includes('|'); i++) para.push(at(i))
      out.push(<p key={key}>{inline(para.join('\n'))}</p>)
    }
  }
  return out
}

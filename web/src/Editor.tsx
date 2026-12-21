import { useEffect, useImperativeHandle, useRef, type ClipboardEvent, type KeyboardEvent, type RefObject } from 'react'
import css from './Chat.module.css'

/**
 * The question box. It formats as you type and sends Markdown:
 * "1. " or "- " at the start of a line starts a list, "> " a quote, three backticks a code block,
 * `code` and **bold** close into place, and pasted formatting is kept.
 * In a list Tab nests an item under the one above and Shift + Tab brings it back out.
 * In a paragraph Enter sends; in a list, quote or code block it continues them, and twice ends them.
 * Cmd or Ctrl + Enter always sends.
 *
 * Nothing pasted is ever put in the page as HTML: it is read into Markdown first and built again from that.
 */
export type EditorHandle = { focus: () => void; clear: () => void; markdown: () => string; empty: () => boolean }

const ZW = '\u200B'
const BLOCKS = new Set(['P', 'UL', 'OL', 'PRE', 'BLOCKQUOTE'])

export function Editor({ handle, placeholder, onSend, onChange, onFiles, label }: {
  handle: RefObject<EditorHandle | null>; placeholder: string; label: string
  onSend: () => void; onChange: (empty: boolean) => void; onFiles: (f: File[]) => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const changed = () => { const r = box.current!; normalize(r); const e = isEmpty(r); r.classList.toggle('blank', e); onChange(e) }

  useImperativeHandle(handle, () => ({
    focus: () => focusEnd(box.current!),
    clear: () => { box.current!.replaceChildren(para()); changed() },
    markdown: () => toMarkdown(box.current!),
    empty: () => isEmpty(box.current!),
  }))
  useEffect(() => { const r = box.current!; if (!r.firstChild) r.append(para()); r.classList.add('blank'); r.focus() }, [])

  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.nativeEvent.isComposing) return
    const r = box.current!
    const mod = e.metaKey || e.ctrlKey
    if (mod && !e.shiftKey && ['b', 'i', 'e'].includes(e.key.toLowerCase())) { e.preventDefault(); wrapSelection(r, ({ b: 'STRONG', i: 'EM', e: 'CODE' } as const)[e.key.toLowerCase() as 'b' | 'i' | 'e']); changed(); return }
    if (e.key === 'Tab' && !mod && !e.altKey) {
      const at = where(r)
      // Outside a list or code block Tab moves on to the next control, as it should.
      if (at?.pre && !e.shiftKey) { e.preventDefault(); insertText('  '); changed(); return }
      if (!at?.li) return
      e.preventDefault()
      if (e.shiftKey) outdent(at.li); else indent(at.li)
      changed()
      return
    }
    if (e.key === 'Enter') {
      if (mod) { e.preventDefault(); onSend(); return }
      const at = where(r)
      if (!at) return
      e.preventDefault()
      if (at.pre) { codeEnter(at.pre); changed(); return }
      if (at.li) { listEnter(at.li); changed(); return }
      if (at.quote) { quoteEnter(at.quote, at.line!); changed(); return }
      if (e.shiftKey) { split(at.block); changed(); return }
      onSend()
      return
    }
    if (e.key === 'Backspace') {
      const at = where(r)
      if (!at || !atStart(at.li ?? at.line ?? at.block)) return
      if (at.li) { e.preventDefault(); if (nested(at.li)) outdent(at.li); else unlist(at.li); changed() }
      else if (at.quote) { e.preventDefault(); unquote(at.quote, at.line!); changed() }
      else if (at.pre && !text(at.pre).replace(/\n$/, '')) { e.preventDefault(); const p = para(); at.pre.replaceWith(p); caretIn(p, 0); changed() }
    }
  }

  // Shapes typed at the start of a line, and inline marks closed by their last character.
  const typed = (e: InputEvent) => {
    const r = box.current!
    // Text can arrive a key at a time or several characters at once (autocorrect, dictation), so both are read.
    if ((e.inputType === 'insertText' || e.inputType === 'insertReplacementText') && e.data) {
      const at = where(r)
      if (at && !at.pre) {
        if (!at.li && at.block.tagName === 'P' && e.data.includes('`') && text(at.block).trim() === '```') fence(at.block)
        else {
          if (!at.li && at.block.tagName === 'P' && /\s/.test(e.data)) shape(at.block)
          const host = where(r)
          const block = host ? host.li ?? host.block : null
          if (block && e.data.includes('`')) while (inlineMark(block, /`([^`\n]+)`/, 'CODE'));
          if (block && e.data.includes('*')) while (inlineMark(block, /\*\*([^*\n]+)\*\*/, 'STRONG'));
        }
      }
    }
    changed()
  }
  useEffect(() => {
    const r = box.current!
    const on = (e: Event) => typed(e as InputEvent)
    r.addEventListener('input', on)
    return () => r.removeEventListener('input', on)
  })

  const paste = (e: ClipboardEvent<HTMLDivElement>) => {
    const files = [...e.clipboardData.files]
    if (files.length) { e.preventDefault(); onFiles(files); return }
    e.preventDefault()
    const r = box.current!
    const at = where(r)
    const plain = e.clipboardData.getData('text/plain')
    if (at?.pre) { insertText(plain); changed(); return }
    const html = e.clipboardData.getData('text/html')
    const md = html ? fromHtml(html) : plain
    insertBlocks(r, md)
    changed()
  }

  return <div ref={box} className={`${css.editor} blank`} contentEditable suppressContentEditableWarning role="textbox" aria-multiline="true" aria-label={label}
    data-placeholder={placeholder} spellCheck onKeyDown={keys} onPaste={paste} onDrop={(e) => { if (e.dataTransfer.files.length) { e.preventDefault(); onFiles([...e.dataTransfer.files]) } }} />
}

// ---- Where the caret is

const para = () => { const p = document.createElement('p'); p.append(document.createElement('br')); return p }
const text = (n: Node) => (n.textContent ?? '').replaceAll(ZW, '')

function where(root: HTMLElement) {
  const s = getSelection()
  if (!s?.rangeCount || !root.contains(s.anchorNode)) return null
  let n: Node | null = s.anchorNode
  let li: HTMLLIElement | undefined, pre: HTMLPreElement | undefined
  while (n && n.parentNode !== root) {
    if (n instanceof HTMLLIElement && !li) li = n
    if (n instanceof HTMLPreElement) pre = n
    n = n.parentNode
  }
  if (!n) return null
  if (n instanceof HTMLPreElement) pre = n
  // In a quote, the line is the paragraph inside it that holds the caret.
  const quote = n instanceof HTMLQuoteElement ? n : undefined
  let line: HTMLElement | undefined
  if (quote) { let m: Node | null = s.anchorNode; while (m && m.parentNode !== quote) m = m.parentNode; if (m instanceof HTMLElement) line = m }
  return { block: n as HTMLElement, li, pre, quote, line, range: s.getRangeAt(0) }
}
function caretIn(el: Node, offset: number) {
  const r = document.createRange()
  r.setStart(el, offset)
  r.collapse(true)
  const s = getSelection()!
  s.removeAllRanges()
  s.addRange(r)
}
function focusEnd(root: HTMLElement) {
  root.focus()
  const r = document.createRange()
  r.selectNodeContents(root.lastChild ?? root)
  r.collapse(false)
  const s = getSelection()!
  s.removeAllRanges()
  s.addRange(r)
}
function atStart(el: HTMLElement) {
  const s = getSelection()!
  if (!s.isCollapsed) return false
  const r = document.createRange()
  r.selectNodeContents(el)
  r.setEnd(s.anchorNode!, s.anchorOffset)
  return r.toString().replaceAll(ZW, '') === ''
}
/** Text from the start of the block to the caret. */
function before(el: HTMLElement) {
  const s = getSelection()!
  const r = document.createRange()
  r.selectNodeContents(el)
  r.setEnd(s.anchorNode!, s.anchorOffset)
  return r.toString()
}

// ---- Shapes

/** Splits a block at the caret and puts the caret at the start of the second half. */
function split(block: HTMLElement) {
  const s = getSelection()!
  if (!s.isCollapsed) s.getRangeAt(0).deleteContents()
  const r = document.createRange()
  r.selectNodeContents(block)
  r.setStart(s.anchorNode!, s.anchorOffset)
  const tail = r.extractContents()
  const next = document.createElement(block.tagName)
  next.append(tail)
  if (!text(next) && !next.querySelector('br')) next.append(document.createElement('br'))
  if (!text(block) && !block.querySelector('br')) block.append(document.createElement('br'))
  block.after(next)
  caretIn(next, 0)
  return next
}

function listEnter(li: HTMLLIElement) {
  if (!ownText(li).trim()) return nested(li) ? outdent(li) : unlist(li)
  // A nested list under the item stays with it; only the item's own words are split.
  const sub = [...li.children].filter(isList)
  sub.forEach((l) => l.remove())
  const next = split(li)
  li.append(...sub)
  return next
}
const isList = (n: Element) => n.tagName === 'UL' || n.tagName === 'OL'
const ownText = (li: HTMLElement) => [...li.childNodes].filter((c) => !(c instanceof HTMLElement && isList(c))).map(text).join('')
const nested = (li: HTMLLIElement) => li.parentElement?.parentElement instanceof HTMLLIElement

/** Tab: the item goes into a list under the item above it, of the same kind as its own list. */
function indent(li: HTMLLIElement) {
  const prev = li.previousElementSibling
  if (!(prev instanceof HTMLLIElement)) return
  const keep = caretOffset(li)
  const own = li.parentElement!.tagName
  let sub = [...prev.children].reverse().find(isList)
  if (!sub) { sub = document.createElement(own); if (own === 'OL') sub.removeAttribute('start'); prev.append(sub) }
  sub.append(li)
  // Items that were nested under this one come up to its level, after it.
  for (const inner of [...li.children].filter(isList)) { sub.append(...inner.children); inner.remove() }
  restore(li, keep)
}
/** Shift + Tab: the item comes out to the level of the item it sits under, taking the items after it with it. */
function outdent(li: HTMLLIElement) {
  const list = li.parentElement!
  const parent = list.parentElement
  if (!(parent instanceof HTMLLIElement)) { unlist(li); return }
  const keep = caretOffset(li)
  const after = [...list.children].slice([...list.children].indexOf(li) + 1)
  if (after.length) {
    let sub = [...li.children].reverse().find(isList)
    if (!sub) { sub = document.createElement(list.tagName); li.append(sub) }
    sub.append(...after)
  }
  parent.after(li)
  if (!list.children.length) list.remove()
  restore(li, keep)
}
function caretOffset(li: HTMLElement) {
  const s = getSelection()!
  const r = document.createRange()
  r.selectNodeContents(li)
  r.setEnd(s.anchorNode!, s.anchorOffset)
  return r.toString().length
}
function restore(li: HTMLElement, n: number) {
  const first = li.firstChild
  if (!first || (first instanceof HTMLElement && isList(first))) { const t = document.createTextNode(ZW); li.prepend(t); caretIn(t, 1); return }
  caretIn(...point(li, n))
}

/** Enter in a quote adds a line to it; Enter on an empty line ends the quote. */
function quoteEnter(quote: HTMLElement, line: HTMLElement) {
  if (!text(line).trim()) { unquote(quote, line); return }
  split(line)
}
/** Takes a line out of its quote as a paragraph, splitting the quote around it if needed. */
function unquote(quote: HTMLElement, line: HTMLElement) {
  const after = [...quote.children].slice([...quote.children].indexOf(line) + 1)
  quote.after(line)
  if (after.length) { const rest = document.createElement('blockquote'); rest.append(...after); line.after(rest) }
  if (!quote.children.length) quote.remove()
  if (!line.firstChild) line.append(document.createElement('br'))
  caretIn(line, 0)
}
/** Takes an item out of its list as a paragraph, splitting the list around it if needed. */
function unlist(li: HTMLLIElement) {
  const list = li.parentElement!
  const p = document.createElement('p')
  const sub = [...li.children].filter(isList)
  sub.forEach((l) => l.remove())
  p.append(...li.childNodes)
  if (!p.firstChild) p.append(document.createElement('br'))
  // Items nested under it, then the rest of the list, carry on below as a list.
  const after = [...sub.flatMap((l) => [...l.children]), ...[...list.children].slice([...list.children].indexOf(li) + 1)]
  li.remove()
  list.after(p)
  if (after.length) {
    const rest = document.createElement(list.tagName)
    rest.append(...after)
    p.after(rest)
  }
  if (!list.children.length) list.remove()
  caretIn(p, 0)
}

function codeEnter(pre: HTMLPreElement) {
  // Enter on an empty last line leaves the block.
  if (atEnd(pre) && text(pre).endsWith('\n')) {
    pre.textContent = text(pre).replace(/\n$/, '')
    const p = para()
    pre.after(p)
    caretIn(p, 0)
    return
  }
  // A new line at the very end only shows once something follows it, so a zero-width space holds it open.
  insertText(atEnd(pre) ? '\n' + ZW : '\n')
}
function atEnd(el: HTMLElement) {
  const s = getSelection()!
  const r = document.createRange()
  r.selectNodeContents(el)
  r.setStart(s.anchorNode!, s.anchorOffset)
  return r.toString().replaceAll(ZW, '') === ''
}
function insertText(t: string) {
  const s = getSelection()!
  const r = s.getRangeAt(0)
  r.deleteContents()
  const node = document.createTextNode(t)
  r.insertNode(node)
  caretIn(node, t.length)
}

/** "1. ", "- " or "* " at the start of a paragraph turns it into a list, and "> " into a quote. The caret stays where it was. */
function shape(p: HTMLElement) {
  const q = (p.textContent ?? '').match(/^>[\s\u00A0]/)
  if (q && before(p).length >= 2) return quoteIt(p)
  const m = (p.textContent ?? '').match(/^(?:(\d{1,4})[.)]|[-*+•])[\s\u00A0]/)
  const pos = before(p).length
  if (!m || pos < m[0].length) return
  const cut = document.createRange()
  cut.setStart(...point(p, 0))
  cut.setEnd(...point(p, m[0].length))
  cut.deleteContents()
  const list = document.createElement(m[1] ? 'ol' : 'ul')
  if (m[1] && m[1] !== '1') list.setAttribute('start', m[1])
  const li = document.createElement('li')
  li.append(...p.childNodes)
  if (!text(li) && !li.querySelector('br')) li.append(document.createElement('br'))
  // Joins a list right above of the same kind, so numbering carries on.
  const prev = p.previousElementSibling
  if (prev?.tagName === list.tagName) { prev.append(li); p.remove() } else { list.append(li); p.replaceWith(list) }
  caretIn(...point(li, pos - m[0].length))
}
function quoteIt(p: HTMLElement) {
  const pos = before(p).length
  const cut = document.createRange()
  cut.setStart(...point(p, 0))
  cut.setEnd(...point(p, 2))
  cut.deleteContents()
  if (!text(p) && !p.querySelector('br')) p.append(document.createElement('br'))
  // Joins a quote right above, so it carries on.
  const prev = p.previousElementSibling
  if (prev?.tagName === 'BLOCKQUOTE') prev.append(p)
  else { const quote = document.createElement('blockquote'); p.replaceWith(quote); quote.append(p) }
  caretIn(...point(p, pos - 2))
}
/** The text position n characters into an element. */
function point(el: Node, n: number): [Node, number] {
  const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
  let last: Text | null = null
  for (let t = w.nextNode() as Text | null; t; t = w.nextNode() as Text | null) { if (n <= t.length) return [t, n]; n -= t.length; last = t }
  return last ? [last, last.length] : [el, 0]
}
function fence(p: HTMLElement) {
  const pre = document.createElement('pre')
  pre.append(document.createTextNode(''))
  p.replaceWith(pre)
  caretIn(pre.firstChild!, 0)
}

/** Wraps the first finished `x` or **x** before the caret into code or bold. Says whether it found one. */
function inlineMark(block: HTMLElement, re: RegExp, tag: 'CODE' | 'STRONG') {
  const s = getSelection()!
  const anchor = s.anchorNode, offset = s.anchorOffset
  const w = document.createTreeWalker(block, NodeFilter.SHOW_TEXT)
  for (let t = w.nextNode() as Text | null; t; t = w.nextNode() as Text | null) {
    const head = t === anchor ? t.data.slice(0, offset) : t.data
    const m = t.parentElement?.closest('code, strong, b, pre') ? null : re.exec(head)
    if (m && m[1]!.trim()) {
      const end = m.index + m[0].length
      const r = document.createRange()
      r.setStart(t, m.index)
      r.setEnd(t, end)
      r.deleteContents()
      const el = document.createElement(tag)
      el.textContent = m[1]!
      r.insertNode(el)
      // Text before the caret's own line keeps the caret where it is; the selection follows the change.
      if (t === anchor) {
        const after = el.nextSibling
        if (end === head.length || !(after instanceof Text)) { const gap = document.createTextNode(ZW); el.after(gap); caretIn(gap, 1) }
        else caretIn(after, head.length - end)
      }
      return true
    }
    if (t === anchor) break
  }
  return false
}
function wrapSelection(root: HTMLElement, tag: 'STRONG' | 'EM' | 'CODE') {
  const s = getSelection()
  if (!s?.rangeCount || s.isCollapsed || !root.contains(s.anchorNode)) return
  const r = s.getRangeAt(0)
  const el = document.createElement(tag)
  el.append(document.createTextNode(r.toString()))
  r.deleteContents()
  r.insertNode(el)
  const gap = document.createTextNode(ZW)
  el.after(gap)
  caretIn(gap, 1)
}

/** Keeps the box made of paragraphs, lists and code blocks, whatever the browser did. */
function normalize(root: HTMLElement) {
  let loose: HTMLElement | null = null
  for (const n of [...root.childNodes]) {
    if (n instanceof HTMLElement && BLOCKS.has(n.tagName)) { loose = null; continue }
    if (n instanceof HTMLElement && (n.tagName === 'DIV' || /^H\d$/.test(n.tagName))) {
      const p = document.createElement('p'); p.append(...n.childNodes); n.replaceWith(p); loose = null; continue
    }
    if (n instanceof Text && !n.data.trim() && !loose) { n.remove(); continue }
    if (!loose) { loose = document.createElement('p'); n.before(loose) }
    loose.append(n)
  }
  // A quote holds lines, each a paragraph.
  for (const q of root.querySelectorAll(':scope > blockquote')) {
    for (const n of [...q.childNodes]) {
      if (n instanceof HTMLElement && n.tagName === 'P') continue
      if (n instanceof Text && !n.data.trim()) { n.remove(); continue }
      const p = document.createElement('p'); n.before(p); p.append(n)
    }
    if (!q.firstChild) q.remove()
  }
  if (!root.firstChild) root.append(para())
}
const isEmpty = (root: HTMLElement) => !text(root).trim() && !root.querySelector('pre')

// ---- Markdown out

function inline(n: Node): string {
  if (n instanceof Text) return n.data.replaceAll(ZW, '')
  if (!(n instanceof HTMLElement)) return ''
  const inner = () => [...n.childNodes].map(inline).join('')
  switch (n.tagName) {
    case 'BR': return '\n'
    case 'STRONG': case 'B': { const t = inner(); return t.trim() ? `**${t}**` : t }
    case 'EM': case 'I': { const t = inner(); return t.trim() ? `*${t}*` : t }
    case 'CODE': return `\`${n.textContent?.replaceAll(ZW, '') ?? ''}\``
    case 'UL': case 'OL': return '\n' + list(n, 1)
    default: return inner()
  }
}
function list(l: HTMLElement, depth: number): string {
  const start = Number(l.getAttribute('start') ?? 1)
  return [...l.children].map((li, i) => {
    const mark = l.tagName === 'OL' ? `${start + i}. ` : '- '
    const own = [...li.childNodes].filter((c) => !(c instanceof HTMLElement && (c.tagName === 'UL' || c.tagName === 'OL'))).map(inline).join('').replace(/\n+$/, '').replace(/\n/g, '\n' + '   '.repeat(depth))
    const sub = [...li.children].filter((c) => c.tagName === 'UL' || c.tagName === 'OL').map((c) => list(c as HTMLElement, depth + 1)).join('\n')
    return '   '.repeat(depth - 1) + mark + own + (sub ? '\n' + sub : '')
  }).join('\n')
}
export function toMarkdown(root: HTMLElement) {
  const out: string[] = []
  for (const b of root.children) {
    const el = b as HTMLElement
    if (el.tagName === 'PRE') out.push('```\n' + text(el).replace(/\n$/, '') + '\n```')
    else if (el.tagName === 'UL' || el.tagName === 'OL') out.push(list(el, 1), '')
    else if (el.tagName === 'BLOCKQUOTE') out.push([...el.children].map((p) => '> ' + inline(p).replace(/\n$/, '').replace(/\n/g, '\n> ')).join('\n'), '')
    else out.push(inline(el).replace(/\n$/, ''))
  }
  return out.join('\n').replace(/\n{3,}/g, '\n\n').trim()
}

// ---- Pasting

/** Reads pasted HTML into Markdown. The document is parsed inert: nothing in it runs or loads. */
export function fromHtml(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html')
  const out: string[] = []
  const words = (n: Node): string => {
    if (n instanceof Text) return n.data.replace(/\s+/g, ' ')
    if (!(n instanceof HTMLElement)) return ''
    const inner = () => [...n.childNodes].map(words).join('')
    const weight = n.style?.fontWeight
    switch (n.tagName) {
      case 'BR': return '\n'
      case 'STRONG': return wrap('**', inner())
      // Google Docs wraps everything in a <b> that is not bold.
      case 'B': return weight === 'normal' || weight === '400' ? inner() : wrap('**', inner())
      case 'EM': case 'I': return wrap('*', inner())
      case 'CODE': return '`' + (n.textContent ?? '') + '`'
      case 'SCRIPT': case 'STYLE': case 'TEMPLATE': return ''
      default: return inner()
    }
  }
  const walk = (n: Node, depth = 0) => {
    if (!(n instanceof HTMLElement)) { const t = words(n).trim(); if (t) out.push(t); return }
    // A wrapper around blocks (Google Docs puts everything in one <b>) is looked through.
    if (!/^(UL|OL|PRE|TABLE|SCRIPT|STYLE|TEMPLATE|HEAD|BLOCKQUOTE)$/.test(n.tagName) && n.querySelector(BLOCK)) { for (const c of n.childNodes) walk(c, depth); return }
    switch (n.tagName) {
      case 'SCRIPT': case 'STYLE': case 'TEMPLATE': case 'HEAD': return
      case 'PRE': out.push('```\n' + (n.textContent ?? '').replace(/\n$/, '') + '\n```'); return
      case 'UL': case 'OL': {
        let i = Number(n.getAttribute('start') ?? 1)
        for (const li of n.children) {
          if (li.tagName !== 'LI') continue
          const own = [...li.childNodes].filter((c) => !(c instanceof HTMLElement && /^(UL|OL)$/.test(c.tagName))).map(words).join('').trim()
          out.push('   '.repeat(depth) + (n.tagName === 'OL' ? `${i++}. ` : '- ') + own)
          for (const sub of li.children) if (/^(UL|OL)$/.test(sub.tagName)) walk(sub, depth + 1)
        }
        if (!depth) out.push('')
        return
      }
      case 'TABLE': {
        const rows = [...n.querySelectorAll('tr')].map((r) => [...r.children].map((c) => words(c).trim().replace(/\|/g, '/')))
        if (rows.length) { out.push('| ' + rows[0]!.join(' | ') + ' |', '|' + rows[0]!.map(() => ' --- ').join('|') + '|', ...rows.slice(1).map((r) => '| ' + r.join(' | ') + ' |'), '') }
        return
      }
      case 'BLOCKQUOTE': {
        const inner = fromHtml(n.innerHTML)
        if (inner) out.push(inner.split('\n').map((l) => '> ' + l).join('\n'), '')
        return
      }
      case 'P': case 'DIV': case 'LI': case 'H1': case 'H2': case 'H3': case 'H4': case 'H5': case 'H6': case 'SECTION': case 'ARTICLE': case 'BODY': {
        const t = words(n).trim()
        if (t) out.push(/^H\d$/.test(n.tagName) ? wrap('**', t) : t)
        return
      }
      default: { const t = words(n).trim(); if (t) out.push(t) }
    }
  }
  walk(doc.body)
  return out.join('\n').replace(/\n{3,}/g, '\n\n').trim()
}
const BLOCK = 'p, div, ul, ol, li, pre, table, h1, h2, h3, h4, h5, h6, blockquote, section, article'
const wrap = (m: string, t: string) => (t.trim() ? `${m}${t.trim()}${m}` : t)

/** Builds editor blocks from Markdown, as elements, never as HTML text. */
function blocks(md: string): HTMLElement[] {
  const lines = md.replace(/\r/g, '').split('\n')
  const out: HTMLElement[] = []
  const ITEM = /^(\s*)(?:(\d+)[.)]|[-*+•])\s+(.*)$/
  for (let i = 0; i < lines.length;) {
    const l = lines[i]!
    if (l.startsWith('```')) {
      const code: string[] = []
      for (i++; i < lines.length && !lines[i]!.startsWith('```'); i++) code.push(lines[i]!)
      i++
      const pre = document.createElement('pre'); pre.textContent = code.join('\n'); out.push(pre)
    } else if (/^>/.test(l)) {
      const quote = document.createElement('blockquote')
      for (; i < lines.length && /^>/.test(lines[i]!); i++) {
        const t = lines[i]!.replace(/^>\s?/, '')
        if (!t.trim()) continue
        const p = document.createElement('p'); p.append(...marks(t)); quote.append(p)
      }
      if (quote.firstChild) out.push(quote)
    } else if (ITEM.test(l)) {
      // Indented items nest under the item above them, as deep as they go.
      const top = l.match(ITEM)!
      const ordered = !!top[2]
      const list = document.createElement(ordered ? 'ol' : 'ul')
      if (ordered && top[2] !== '1') list.setAttribute('start', top[2]!)
      const stack: { list: HTMLElement; indent: number }[] = [{ list, indent: top[1]!.replace(/\t/g, '    ').length }]
      for (; i < lines.length; i++) {
        const m = lines[i]!.match(ITEM)
        if (!m) break
        const depth = m[1]!.replace(/\t/g, '    ').length
        while (stack.length > 1 && depth < stack.at(-1)!.indent) stack.pop()
        let here = stack.at(-1)!
        if (depth > here.indent + 1 && here.list.lastElementChild) {
          const sub = document.createElement(m[2] ? 'ol' : 'ul')
          here.list.lastElementChild.append(sub)
          here = { list: sub, indent: depth }
          stack.push(here)
        } else if (stack.length === 1 && !!m[2] !== ordered) break
        const li = document.createElement('li'); li.append(...marks(m[3]!)); here.list.append(li)
      }
      out.push(list)
    } else if (!l.trim()) { i++ }
    else { const p = document.createElement('p'); p.append(...marks(l)); out.push(p); i++ }
  }
  return out
}
function marks(s: string): Node[] {
  return s.split(/(`[^`]+`|\*\*[^*]+\*\*|\*[^*\s][^*]*\*)/g).filter(Boolean).map((p) => {
    if (/^`.+`$/.test(p)) { const c = document.createElement('code'); c.textContent = p.slice(1, -1); return c }
    if (/^\*\*.+\*\*$/.test(p)) { const b = document.createElement('strong'); b.textContent = p.slice(2, -2); return b }
    if (/^\*.+\*$/.test(p)) { const i = document.createElement('em'); i.textContent = p.slice(1, -1); return i }
    return document.createTextNode(p)
  })
}
function insertBlocks(root: HTMLElement, md: string) {
  const made = blocks(md)
  const at = where(root)
  if (!made.length) return
  if (!at) { root.append(...made); focusEnd(root); return }
  // One paragraph goes in where the caret is, as words.
  if (made.length === 1 && made[0]!.tagName === 'P') {
    const s = getSelection()!
    const r = s.getRangeAt(0)
    r.deleteContents()
    const nodes = [...made[0]!.childNodes]
    const frag = document.createDocumentFragment()
    frag.append(...nodes)
    const last = nodes.at(-1)!
    r.insertNode(frag)
    if (last instanceof Text) caretIn(last, last.length); else { const gap = document.createTextNode(ZW); last.parentNode!.insertBefore(gap, last.nextSibling); caretIn(gap, 1) }
    return
  }
  // Inside a list or code, several blocks go in as plain lines.
  if (at.li || at.pre) { insertText(md); return }
  const next = split(at.block)
  let after: Element = at.block
  for (const b of made) { after.after(b); after = b }
  if (!text(at.block).trim()) at.block.remove()
  if (!text(next).trim()) next.remove()
  const end = document.createRange()
  end.selectNodeContents(after)
  end.collapse(false)
  getSelection()!.removeAllRanges()
  getSelection()!.addRange(end)
}

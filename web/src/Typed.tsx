import { useEffect, useRef, useState } from 'react'
import { Markdown } from './Markdown'

/** Writes an answer out at an even pace as it arrives, and holds back half-arrived marks so they do not flash. */
export function Typed({ text, live }: { text: string; live: boolean }) {
  const typing = useRef(live)
  if (live) typing.current = true
  const [shown, setShown] = useState(live ? 0 : text.length)
  const full = useRef(text)
  full.current = text
  const behind = typing.current && shown < text.length
  useEffect(() => {
    if (!behind) return
    let frame = 0
    let at = performance.now()
    const step = (now: number) => {
      const dt = Math.min(64, now - at)
      at = now
      setShown((n) => {
        const left = full.current.length - n
        // Around 90 characters a second when keeping up, much faster when far behind.
        const pace = Math.max(90, left * 5)
        return Math.min(full.current.length, n + Math.max(1, Math.round((pace * dt) / 1000)))
      })
      frame = requestAnimationFrame(step)
    }
    frame = requestAnimationFrame(step)
    return () => cancelAnimationFrame(frame)
  }, [behind])
  return <Markdown text={typing.current ? tidy(text.slice(0, shown), live || shown < text.length) : text} />
}

/** Hides Markdown that is only half there, so marks do not flash before the text they wrap arrives. */
export function tidy(s: string, partial: boolean) {
  if (!partial) return s
  // A word cut in half reads as a typo for a moment; wait for the rest of it.
  s = s.replace(/[\p{L}\p{N}]+$/u, '')
  const lines = s.split('\n')
  // A table row only becomes a table once its next line comes, so hold back a table that is still arriving.
  while (lines.length && lines.at(-1)!.trimStart().startsWith('|')) lines.pop()
  let out = lines.join('\n')
  const marks = (re: RegExp) => (out.match(re) ?? []).length
  if (marks(/```/g) % 2 === 0) {
    if (marks(/\*\*/g) % 2) out = out.slice(0, out.lastIndexOf('**')) + out.slice(out.lastIndexOf('**') + 2)
    if (marks(/`/g) % 2) out = out.slice(0, out.lastIndexOf('`')) + out.slice(out.lastIndexOf('`') + 1)
  }
  return out.replace(/[*_#>-]+\s*$/, '')
}

// Compares two recordings made with LOOKS=<name> and lists every element whose computed style changed.
// Usage: node looks-diff.mjs before after
import { readdirSync, readFileSync } from 'node:fs'
const [a, b] = process.argv.slice(2)
let changed = 0
for (const f of readdirSync(`looks/${a}`).filter((f) => f.endsWith('.json'))) {
  const x = JSON.parse(readFileSync(`looks/${a}/${f}`, 'utf8'))
  let y
  try { y = JSON.parse(readFileSync(`looks/${b}/${f}`, 'utf8')) } catch { console.log(`${f}: missing in ${b}`); changed++; continue }
  const lines = []
  for (const k of new Set([...Object.keys(x), ...Object.keys(y)])) {
    if (!x[k] || !y[k]) { lines.push(`  ${k}: only in ${x[k] ? a : b}`); continue }
    const d = Object.keys(x[k]).filter((p) => x[k][p] !== y[k][p]).map((p) => `${p}: ${x[k][p]} → ${y[k][p]}`)
    if (d.length) lines.push(`  ${k}\n    ${d.join('\n    ')}`)
  }
  if (lines.length) { console.log(`${f.replace('.json', '')}: ${lines.length} elements differ`); console.log(lines.slice(0, 40).join('\n')); changed += lines.length }
  else console.log(`${f.replace('.json', '')}: same`)
}
process.exit(changed ? 1 : 0)

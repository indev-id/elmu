import { NAME } from './brand'
import { useRef, useState } from 'react'
import { api, type Detect, type Rule } from './api'
import { Button, Icon, Note, Switch, useAction } from './ui'
import css from './Sources.module.css'

const DETECT: [Detect, string, string][] = [
  ['email', 'Email addresses', 'e.g. ayu@example.com'],
  ['phone', 'Phone numbers', 'e.g. +62 812 3456 7890'],
  ['card', 'Payment card numbers', 'Checked with the card checksum'],
  ['iban', 'Bank account numbers', 'IBAN, e.g. DE89 3704 0044 0532 0130 00'],
  ['ip', 'IP addresses', 'e.g. 192.168.1.20'],
  ['custom', 'A pattern of your own', 'A regular expression, e.g. EMP-\\d{5}'],
]
const KINDS = [
  { type: 'values', icon: 'eyeoff', title: 'Hide values that look like…', sub: 'Emails, phone numbers, card numbers and more, in any column', enforced: true },
  { type: 'columns', icon: 'lock', title: 'Hide columns named…', sub: 'Every value in matching columns or fields, e.g. *salary*', enforced: true },
  { type: 'guide', icon: 'chat', title: 'Tell the AI a rule', sub: 'Plain words, e.g. only show salaries as team averages', enforced: false },
] as const

const blank = (type: Rule['type']): Rule => type === 'values' ? { type, detect: 'email', pattern: '', on: true } : type === 'columns' ? { type, names: [], on: true } : { type, text: '', on: true }

/**
 * Privacy rules for a whole source. Elmu applies the first two kinds to every result after it is fetched,
 * before the AI or the person sees it. The third is told to the AI, which is asked to follow it.
 */
export function RulesEditor({ id, rules: saved, onSaved }: { id: string; rules: Rule[]; onSaved: (r: Rule[]) => void }) {
  const [rules, setRulesOnly] = useState<Rule[]>(saved)
  // Stable keys, so removing one rule never hands its inputs to the next.
  const next = useRef(saved.length)
  const [keys, setKeys] = useState(() => saved.map((_, i) => i))
  const setRules = (r: Rule[], k?: number[]) => { setRulesOnly(r); if (k) setKeys(k) }
  const [adding, setAdding] = useState(false)
  const [done, setDone] = useState('')
  const { busy, error, run } = useAction()
  const dirty = JSON.stringify(rules) !== JSON.stringify(saved)
  const edit = (i: number, r: Rule) => { setRules(rules.map((x, j) => (j === i ? r : x))); setDone('') }
  const save = () => run(async () => {
    const tidy = rules.map((r) => r.type === 'columns' ? { ...r, names: r.names.flatMap((n) => n.split(',')).map((n) => n.trim()).filter(Boolean) } : r)
    await api(`/sources/${id}`, { rules: tidy }, 'PATCH')
    setRules(tidy); onSaved(tidy); setDone('Saved. The rules apply from the next question.')
  })

  return <section className="stack">
    <div className={css.rulesintro}>
      <div><h2>Privacy rules</h2><p className="muted">Rules for this whole source. {NAME} checks every result against them after it is fetched, before the AI or anyone else sees it.</p></div>
      <ul className={css.legend2}><li><span className={`${css.pill} ${css.enforced}`}><Icon name="shield" size={12} />Enforced</span>{NAME} hides the data itself</li><li><span className={`${css.pill} ${css.guidance}`}><Icon name="chat" size={12} />Guidance</span>The AI is told to follow it</li></ul>
    </div>
    {!rules.length && !adding && <div className={css.rulesempty}><Icon name="shield" size={20} /><div><b>No rules yet</b><small>Columns you masked are already hidden. Add a rule to catch private data anywhere in this source.</small></div></div>}
    <ol className="rules">{rules.map((r, i) => <RuleCard key={keys[i]} n={i + 1} rule={r} onChange={(x) => edit(i, x)} onRemove={() => { setRules(rules.filter((_, j) => j !== i), keys.filter((_, j) => j !== i)); setDone('') }} />)}</ol>
    {adding ? <div className={`${css.addrule} up`}><div className="row spread"><b>Add a rule</b><Button kind="text" className="btn text small" onClick={() => setAdding(false)}>Cancel</Button></div>
      <div className={css.rulekinds}>{KINDS.map((k) => <button key={k.type} type="button" className={css.rulekind} onClick={() => { setRules([...rules, blank(k.type)], [...keys, next.current++]); setAdding(false); setDone('') }}>
        <span className={`${css.ricon} ${k.enforced ? css.enforced : css.guidance}`}><Icon name={k.icon} size={16} /></span><span><b>{k.title}</b><small>{k.sub}</small></span></button>)}</div></div>
      : rules.length < 20 && <div><Button kind="plain" onClick={() => setAdding(true)}><Icon name="plus" size={15} />Add a rule</Button></div>}
    <Note>{error}</Note>
    <div className={`row ${css.savebar}`}><Button busy={busy} disabled={!dirty} onClick={save}>Save rules</Button>{dirty ? <small>Unsaved changes</small> : <Note tone="good">{done}</Note>}</div>
  </section>
}

function RuleCard({ n, rule, onChange, onRemove }: { n: number; rule: Rule; onChange: (r: Rule) => void; onRemove: () => void }) {
  const kind = KINDS.find((k) => k.type === rule.type)!
  const [names, setNames] = useState(rule.type === 'columns' ? rule.names.join(', ') : '')
  return <li className={`rule${rule.on ? '' : ' off'}`}>
    <div className={css.rulehead}>
      <span className={`${css.ricon} ${kind.enforced ? css.enforced : css.guidance}`}><Icon name={kind.icon} size={15} /></span>
      <b className="grow">{kind.title.replace('…', '')}</b>
      <span className={`${css.pill} ${kind.enforced ? css.enforced : css.guidance}`}>{kind.enforced ? 'Enforced' : 'Guidance'}</span>
      <Switch on={rule.on} label={`Rule ${n} on`} onChange={(on) => onChange({ ...rule, on })} />
      <button type="button" className="iconbtn" aria-label={`Remove rule ${n}`} title="Remove rule" onClick={onRemove}><Icon name="trash" size={15} /></button>
    </div>
    {rule.type === 'values' && <div className={css.rulebody}>
      <div className={css.detects} role="group" aria-label="What to hide">{DETECT.map(([d, label]) =>
        <button key={d} type="button" aria-pressed={rule.detect === d} onClick={() => onChange({ ...rule, detect: d })}>{label}</button>)}</div>
      {rule.detect === 'custom'
        ? <input className="mono" aria-label="Pattern" placeholder="e.g. EMP-\d{5}" maxLength={200} value={rule.pattern ?? ''} onChange={(e) => onChange({ ...rule, pattern: e.target.value })} />
        : <small>{DETECT.find(([d]) => d === rule.detect)![2]}. Only the matching part is hidden, so “write to ayu@example.com” reads “write to [masked]”.</small>}
    </div>}
    {rule.type === 'columns' && <div className={css.rulebody}>
      <input className="mono" aria-label="Column names" placeholder="e.g. *salary*, national_id, dob" value={names}
        onChange={(e) => { setNames(e.target.value); onChange({ ...rule, names: e.target.value.split(',').map((x) => x.trim()).filter(Boolean) }) }} />
      <small>Separate names with commas. * matches anything, so *salary* also hides base_salary and salary_band. Applies to every table and to fields inside documents.</small>
    </div>}
    {rule.type === 'guide' && <div className={css.rulebody}>
      <textarea rows={2} maxLength={500} aria-label="Rule for the AI" placeholder="e.g. Never name individual customers; report them as counts or by city." value={rule.text} onChange={(e) => onChange({ ...rule, text: e.target.value })} />
      <small>The AI is told to follow this strictly, but it is not a lock. For data that must never be seen, use an enforced rule or mask the column.</small>
    </div>}
  </li>
}

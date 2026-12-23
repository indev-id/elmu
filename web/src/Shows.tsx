import { NAME } from './brand'
import { useEffect, useState, type CSSProperties, type ReactNode } from 'react'
import { Icon } from './ui'
import css from './Shows.module.css'

/* The moving pictures beside the sign-in pages: what the product does, and how a password is reset.
 * The numbers and names in them are made up. */

type Scene = { title: string; text: string; ends: number; draw: (at: number) => ReactNode }
const STILL = () => matchMedia('(prefers-reduced-motion: reduce)').matches
/** One step of a scene: typing moves a letter at a time. */
const TICK = 45

/** Plays scenes one after another, over the words that go with each. Decoration only: the words are the content. */
function Show({ scenes, label }: { scenes: Scene[]; label: string }) {
  const [still] = useState(STILL)
  const [{ n, at }, set] = useState({ n: 0, at: still ? Infinity : 0 })
  const [paused, setPaused] = useState(still)
  useEffect(() => {
    if (paused) return
    const t = setInterval(() => set((s) => s.at < scenes[s.n]!.ends ? { ...s, at: s.at + 1 } : { n: (s.n + 1) % scenes.length, at: 0 }), TICK)
    return () => clearInterval(t)
  }, [paused, scenes])
  const scene = scenes[n]!
  const last = scenes.length - 1
  return <>
    <div className={css.stage} aria-hidden><div key={n} className={css.scene}>{scene.draw(at)}</div></div>
    <div className={`glass pitch ${css.words}`} role="group" aria-label={label}>
      <div key={n} className={css.said}><p className="big">{scene.title}</p><p>{scene.text}</p></div>
      <div className={css.controls}>
        {scenes.map((s, i) => <button key={s.title} type="button" className={css.step} aria-label={`${i + 1} of ${last + 1}: ${s.title}`} aria-current={i === n ? 'step' : undefined}
          onClick={() => set({ n: i, at: paused ? Infinity : 0 })}><i style={{ '--part': i < n ? 1 : i > n ? 0 : Math.min(1, at / s.ends) } as CSSProperties} /></button>)}
        <button type="button" className={css.play} aria-label={paused ? 'Play the preview' : 'Pause the preview'} title={paused ? 'Play' : 'Pause'} onClick={() => { if (paused && at > scene.ends) set({ n, at: 0 }); setPaused(!paused) }}>
          <svg aria-hidden width="12" height="12" viewBox="0 0 12 12" fill="currentColor">{paused ? <path d="M3 1.6v8.8L10.4 6z" /> : <path d="M2.5 1.5h2.4v9H2.5zM7.1 1.5h2.4v9H7.1z" />}</svg></button>
      </div>
    </div>
  </>
}

// ---- Asking a question ------------------------------------------------------------------------

/** A question typed out, the lookup, then its answer. */
function Asked({ at, q, look, children }: { at: number; q: string; look: string; children: (since: number) => ReactNode }) {
  const typed = Math.min(q.length, at), sent = q.length + 8, found = sent + 26
  return <div className={css.window}>
    <div className={css.thread}>
      {at >= sent && <p className={css.question}>{q}</p>}
      {at >= sent + 6 && <p className={`${css.look} ${at >= found ? css.done : ''}`}><Icon name={at >= found ? 'check' : 'db'} size={13} />{look}<span><Icon name="eye" size={12} />Read-only</span></p>}
      {at >= found && <div className={css.answer}>{children(at - found)}</div>}
    </div>
    <div className={css.box}><span>{at < sent ? <>{q.slice(0, typed)}<i className={css.caret} /></> : <em>Ask a question…</em>}</span><b className={at >= q.length && at < sent ? css.press : undefined}><Icon name="arrow" size={14} /></b></div>
  </div>
}

const STORES: [string, number, string][] = [['Harbour', 100, '412'], ['Old Town', 78, '321'], ['Station', 61, '251'], ['Airport', 37, '152']]
const WEEKS = [30, 34, 31, 40, 44, 41, 52, 58, 55, 66, 72, 80]
const POINTS = WEEKS.map((v, i) => `${8 + i * (284 / 11)},${96 - v}`)
const PEOPLE: [string, string][] = [['Maya R.', '38'], ['Tomás L.', '31'], ['Ines K.', '27']]

const ASKING: Scene[] = [
  { title: 'Ask your data in plain words.', text: `Type a question the way you would say it. ${NAME} finds the answer and draws the chart.`, ends: 190,
    draw: (at) => <Asked at={at} q="Which store sold the most last month?" look="Looked at orders and stores">{(t) => <>
      <p><b>Harbour</b> sold the most, with 412 orders.</p>
      <ul className={css.bars}>{STORES.map(([name, part, n], i) => <li key={name}><span>{name}</span><i><b style={{ width: t > 6 + i * 3 ? `${part}%` : 0 }} /></i><small className={t > 16 + i * 3 ? css.in : undefined}>{n}</small></li>)}</ul></>}</Asked> },
  { title: 'It only ever reads.', text: `${NAME} runs on your own server and looks things up with a read-only login, so nothing in your data can change.`, ends: 185,
    draw: (at) => <Asked at={at} q="How are weekly sales going?" look="Looked at 12 weeks of orders">{(t) => <>
      <p>Up most weeks, and <b>38% higher</b> than a month ago.</p>
      <svg className={`${css.line} ${t > 5 ? css.drawn : ''}`} viewBox="0 0 300 100"><path className={css.under} d={`M8,96 L${POINTS.join(' L')} L292,96z`} /><polyline pathLength={1} points={POINTS.join(' ')} /><circle cx="292" cy="16" r="4" /></svg></>}</Asked> },
  { title: 'Private columns stay private.', text: 'An admin picks what is masked and who may ask about what. Hidden values never reach the AI or the answer.', ends: 195,
    draw: (at) => <Asked at={at} q="Who are our most loyal customers?" look="Looked at customers and orders">{(t) => <>
      <p>These three ordered most often this year.</p>
      <table className={css.table}><thead><tr><th>Name</th><th><Icon name="lock" size={11} />Email</th><th>Orders</th></tr></thead>
        <tbody>{PEOPLE.map(([name, n], i) => <tr key={name} className={t > 5 + i * 4 ? css.in : undefined}><td>{name}</td><td><span className={`${css.mask} ${t > 26 + i * 4 ? css.shut : ''}`}><i>{name.split(' ')[0]!.toLowerCase()}@mail.example</i><b>masked</b></span></td><td>{n}</td></tr>)}</tbody></table></>}</Asked> },
]
export const AskShow = () => <Show scenes={ASKING} label={`What ${NAME} does`} />

// ---- Resetting a password ---------------------------------------------------------------------

const SECRET = 16
const RESET: Scene[] = [
  { title: 'An admin makes you a link.', text: 'Nobody sees your password, not even them. The link works once, within a day.', ends: 130,
    draw: (at) => <div className={css.window}><div className={css.sheet}>
      <p className={css.cap}>People and access</p>
      <div className={css.person}><span className={css.face}>Y</span><div><b>You</b><small>Forgot your password</small></div><span className={`${css.act} ${at > 30 && at < 40 ? css.press : ''}`}>{at < 40 ? 'Reset link' : <><Icon name="check" size={13} />Made</>}</span></div>
      <div className={`${css.link} ${at > 44 ? css.in : ''}`}><Icon name="link" size={15} /><span>/reset#<i>{'k7Qm2xVd9RfLw4'.slice(0, Math.max(0, Math.min(14, at - 48)))}</i></span><small>Works once</small></div>
      <div className={`${css.sent} ${at > 78 ? css.in : ''}`}><Icon name="arrow" size={14} />Sent to you in chat</div>
    </div></div> },
  { title: 'Pick a strong one.', text: 'At least 12 characters. Longer is stronger, or let a strong one be made for you.', ends: 125,
    draw: (at) => { const n = Math.max(0, Math.min(SECRET, Math.floor((at - 10) / 3))); return <div className={css.window}><div className={css.sheet}>
      <p className={css.cap}>New password</p>
      <div className={css.secret}><Icon name="lock" size={15} /><span>{Array.from({ length: n }, (_, i) => <i key={i} />)}{n < SECRET && <i className={css.caret} />}</span></div>
      <div className={css.meter}>{[4, 8, 12, 16].map((need) => <i key={need} className={n >= need ? (n >= 12 ? css.strong : css.weak) : undefined} />)}</div>
      <ul className={css.ticks}><li className={n >= 12 ? css.ok : undefined}><Icon name="check" size={13} />At least 12 characters</li><li className={n >= SECRET ? css.ok : undefined}><Icon name="check" size={13} />Only you know it</li></ul>
      <div className={`${css.save} ${n >= SECRET ? css.ready : ''} ${at > 74 && at < 82 ? css.press : ''}`}>Save and sign in</div>
    </div></div> } },
  { title: 'You’re back in, and only you.', text: 'Your new password signs you out everywhere else, so an old session can’t linger.', ends: 130,
    draw: (at) => <div className={css.window}><div className={`${css.sheet} ${css.middle}`}>
      <span className={`${css.shield} ${at > 12 ? css.in : ''}`}><Icon name="shield" size={34} /></span>
      <b className={css.welcome}>Password changed</b>
      <ul className={css.devices}>{[['This browser', true], ['Office laptop', false], ['Old phone', false]].map(([name, here], i) => { const out = !here && at > 34 + i * 10; return <li key={String(name)} className={out ? css.out : undefined}><Icon name="screen" size={15} /><span>{name}</span><small className={here || !out ? css.live : undefined}>{here ? 'Signed in' : out ? 'Signed out' : 'Signed in'}</small></li> })}</ul>
    </div></div> },
]
const FROM_LINK = RESET.slice(1)
export const PasswordShow = ({ from = 0 }: { from?: 0 | 1 }) => <Show scenes={from ? FROM_LINK : RESET} label="How a reset works" />

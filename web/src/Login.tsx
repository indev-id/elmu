import { useEffect, useState, type FormEvent, type ReactNode } from 'react'
import { api } from './api'
import { Backdrop, Brand, Button, CodeBox, Field, Link, Loader, Note, Theme, useAction } from './ui'
import css from './Login.module.css'

/** The form on a plain page, the brand's backdrop beside it. */
export const Split = ({ children, side, className = 'half' }: { children: ReactNode; side?: ReactNode; className?: string }) =>
  <div className={`${css.split} ${className}`}>
    <main><div className="column"><Brand art="logo" size={26} label="Elmu" />{children}</div></main>
    <aside className={css.deco}><Backdrop tall /><div className={css.corner}><Theme compact /></div>{side ?? <Pitch />}</aside>
  </div>

const Pitch = () => <div className="glass pitch"><p className="big">Ask your data in plain words.</p><p>Elmu runs on your own server, only ever reads, and keeps private columns private.</p></div>
export const Head = ({ title, sub, eyebrow }: { title: ReactNode; sub?: ReactNode; eyebrow?: string }) =>
  <div className="lead">{eyebrow && <p className="eyebrow">{eyebrow}</p>}<h1>{title}</h1>{sub && <p className="muted">{sub}</p>}</div>

// Carried to the reset page, so its command already has the right address.
let typed = ''

export function Login({ workspace, onDone }: { workspace?: string | null; onDone: () => Promise<void> }) {
  const [email, setEmail] = useState(typed)
  const [password, setPassword] = useState('')
  const { busy, error, run } = useAction()
  const submit = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/login', { email, password }); await onDone() }) }
  return <Split><div className="pane up"><Head title="Welcome back" sub={workspace ? <>Sign in to <b>{workspace}</b>.</> : 'Sign in to ask your data.'} />
    <form className="stack" onSubmit={submit}>
      <Field label="Email" type="email" autoComplete="username" required autoFocus placeholder="e.g. alex@company.com" value={email} onValue={(v) => { setEmail(v); typed = v }} />
      <Field label="Password" type="password" autoComplete="current-password" required value={password} onValue={setPassword} aside={<Link to="/forgot" className="linkish">Forgot password?</Link>} />
      <Note>{error}</Note><Button type="submit" busy={busy} className="btn primary full">Sign in</Button>
    </form></div></Split>
}

export function Forgot() {
  const command = `docker compose exec elmu elmu reset-link ${typed.trim() || 'you@example.com'}`
  return <Split><div className="pane up"><Head title="Reset your password" sub="Elmu runs on your own server and does not send email, so the reset link comes from an admin." />
    <ol className={css.howto}>
      <li><div><b>Ask an admin for a reset link</b><span>They open People and access and choose Reset link next to your name.</span></div></li>
      <li><div><b>Open it and choose a new password</b><span>The link works once, within a day.</span></div></li>
    </ol>
    <div className="box stack"><b>Are you the only admin?</b><p className="muted">Run this on the machine where Elmu runs, then open the link it prints.</p>
      <CodeBox text={command} /></div>
    <div><Link to="/" className="btn text">Back to sign in</Link></div></div></Split>
}

/** Opens a one-time link from an invite or a reset, then asks for what is still missing. */
function useLink(path: string) {
  const [token] = useState(location.hash.slice(1))
  const [email, setEmail] = useState<string>()
  const [name, setName] = useState('')
  const [bad, setBad] = useState('')
  useEffect(() => { api<{ email: string; name?: string }>(path, { token }).then((r) => { setEmail(r.email); setName(r.name ?? '') }, (e: Error) => setBad(e.message)) }, [path, token])
  return { token, email, name, bad }
}
const Closed = ({ why }: { why: string }) => <Split><div className="pane up"><Head title="This link is closed" sub={why} /><div><Link to="/" className="btn primary">Go to sign in</Link></div></div></Split>

export function Reset({ onDone }: { onDone: () => Promise<void> }) {
  const { token, email, bad } = useLink('/reset/open')
  const [password, setPassword] = useState('')
  const { busy, error, run } = useAction()
  if (bad) return <Closed why={bad} />
  if (!email) return <Loader />
  const submit = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/reset', { token, password }); history.replaceState(null, '', '/'); await onDone() }) }
  return <Split><div className="pane up"><Head title="Choose a new password" sub={<>For <b>{email}</b>. You will be signed out everywhere else.</>} />
    <form className="stack" onSubmit={submit}>
      <input className="sr" type="email" autoComplete="username" value={email} readOnly tabIndex={-1} aria-hidden />
      <Field label="New password" type="password" generate autoComplete="new-password" required minLength={12} autoFocus help="At least 12 characters" value={password} onValue={setPassword} />
      <Note>{error}</Note><Button type="submit" busy={busy} className="btn primary full">Save and sign in</Button>
    </form></div></Split>
}

export function Invite({ onDone }: { onDone: () => Promise<void> }) {
  const { token, email, name: guess, bad } = useLink('/invites/open')
  const [name, setName] = useState<string>()
  const [password, setPassword] = useState('')
  const { busy, error, run } = useAction()
  if (bad) return <Closed why={bad} />
  if (!email) return <Loader />
  const submit = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/invites/accept', { token, name: name ?? guess, password }); await onDone() }) }
  return <Split><div className="pane up"><Head title="You’re invited" sub={<>Set up your account for <b>{email}</b>.</>} />
    <form className="stack" onSubmit={submit}>
      <input className="sr" type="email" autoComplete="username" value={email} readOnly tabIndex={-1} aria-hidden />
      <Field label="Your name" autoComplete="name" required maxLength={80} placeholder="e.g. Alex Morgan" help={name === undefined && guess ? 'Filled in from your email. Change it if it is not right.' : undefined} value={name ?? guess} onValue={setName} />
      <Field label="Password" type="password" generate autoFocus autoComplete="new-password" required minLength={12} help="At least 12 characters" value={password} onValue={setPassword} />
      <Note>{error}</Note><Button type="submit" busy={busy} className="btn primary full">Join</Button>
    </form></div></Split>
}

/** After an admin set someone's password, they are asked once per visit to choose one only they know. */
export function ChoosePassword({ email, onDone, onLater }: { email: string; onDone: () => Promise<void>; onLater: () => void }) {
  const [current, setCurrent] = useState('')
  const [password, setPassword] = useState('')
  const { busy, error, run } = useAction()
  const submit = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/me/password', { current, password }); await onDone() }) }
  return <Split><div className="pane up"><Head title="Choose your own password" sub={<>An admin set the password for <b>{email}</b>. Choose one only you know.</>} />
    <form className="stack" onSubmit={submit}>
      <input className="sr" type="email" autoComplete="username" value={email} readOnly tabIndex={-1} aria-hidden />
      <Field label="The password you were given" type="password" autoComplete="current-password" required autoFocus value={current} onValue={setCurrent} />
      <Field label="New password" type="password" generate autoComplete="new-password" required minLength={12} help="At least 12 characters" value={password} onValue={setPassword} />
      <Note>{error}</Note><Button type="submit" busy={busy} className="btn primary full">Save and continue</Button>
      <button type="button" className={`linkish ${css['center-link']}`} onClick={onLater}>Not now</button>
    </form></div></Split>
}

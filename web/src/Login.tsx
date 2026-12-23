import { NAME } from './brand'
import { useEffect, useState, type FormEvent, type ReactNode } from 'react'
import { api, type Role, type Sso } from './api'
import { SsoLogo } from './ssoBrands'
import { AskShow, PasswordShow } from './Shows'
import { Backdrop, Brand, Button, CodeBox, Field, Copyright, Link, Loader, Note, Theme, useAction } from './ui'
import css from './Login.module.css'

/** The form on a plain page, the brand's backdrop beside it. */
export const Split = ({ children, side, className = 'half' }: { children: ReactNode; side?: ReactNode; className?: string }) =>
  <div className={`${css.split} ${className}`}>
    <main><div className="column"><Brand art="logo" size={26} label={NAME} />{children}</div><Copyright /></main>
    <aside className={css.deco}><Backdrop tall /><div className={css.corner}><Theme compact /></div>{side ?? <AskShow />}</aside>
  </div>

export const Head = ({ title, sub, eyebrow }: { title: ReactNode; sub?: ReactNode; eyebrow?: string }) =>
  <div className="lead">{eyebrow && <p className="eyebrow">{eyebrow}</p>}<h1>{title}</h1>{sub && <p className="muted">{sub}</p>}</div>

// Carried to the reset page, so its command already has the right address.
let typed = ''

/** Why company sign-in sent the person back, by the word the server put in the address. */
const SSO_SAYS: Record<string, string> = {
  'not-invited': 'That account is not part of this workspace yet. Ask an admin to invite you.',
  'turned-off': 'Your account is turned off. Ask an admin to turn it on.',
  denied: 'The sign-in was cancelled.',
  expired: 'The sign-in took too long, or was started in another window. Try again.',
  unreachable: `${NAME} could not reach your company’s sign-in service. Try again in a moment, or ask an admin.`,
  failed: `Your company sign-in did not go through. Try again. If it keeps happening, an admin can see why in ${NAME}’s log.`,
  'no-email': 'Your company sign-in did not give your email address. Ask an admin.',
  personal: 'That is a personal Google account with a company address, which cannot be used here. Choose your account from your company’s Google Workspace, or ask an admin.',
  taken: 'Another company account already uses this email here. Ask an admin.',
  off: 'Company sign-in is turned off. Sign in with your password.',
}
function ssoProblem() {
  const why = new URLSearchParams(location.search).get('sso')
  if (why) history.replaceState(null, '', location.pathname)
  return why ? SSO_SAYS[why] ?? SSO_SAYS.failed! : ''
}

/** Off to the company's sign-in, coming back to this page afterwards. */
export const ssoHref = () => {
  const here = location.pathname + location.search
  return here === '/' ? '/auth/sso' : `/auth/sso?next=${encodeURIComponent(here)}`
}
export const Or = ({ children }: { children: ReactNode }) => <p className={css.or}><span>{children}</span></p>

export function Login({ workspace, sso, onDone }: { workspace?: string | null; sso?: Sso | null; onDone: () => Promise<void> }) {
  const [email, setEmail] = useState(typed)
  const [password, setPassword] = useState('')
  const [problem] = useState(ssoProblem)
  // With passwords for admins only, the form waits behind a link.
  const [withPassword, setWithPassword] = useState(!sso?.admin_passwords_only)
  const { busy, error, run } = useAction()
  const submit = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/login', { email, password }); await onDone() }) }
  return <Split><div className="pane up"><Head title="Welcome back" sub={workspace ? <>Sign in to <b>{workspace}</b>.</> : 'Sign in to ask your data.'} />
    <Note>{problem}</Note>
    {sso && <a className="btn sso full" href={ssoHref()}><SsoLogo kind={sso.provider} />Continue with {sso.label}</a>}
    {sso && (withPassword ? <Or>{sso.admin_passwords_only ? 'Admins can also use a password' : 'or use your password'}</Or>
      : <button type="button" className={`linkish ${css['center-link']}`} onClick={() => setWithPassword(true)}>Admin? Sign in with a password</button>)}
    {withPassword && <form className="stack" onSubmit={submit}>
      <Field label="Email" type="email" autoComplete="username" required autoFocus={!sso} placeholder="e.g. alex@company.com" value={email} onValue={(v) => { setEmail(v); typed = v }} />
      <Field label="Password" type="password" autoComplete="current-password" required value={password} onValue={setPassword} aside={<Link to="/forgot" className="linkish">Forgot password?</Link>} />
      <Note>{error}</Note><Button type="submit" busy={busy} className={`btn ${sso ? 'plain' : 'primary'} full`}>Sign in</Button>
    </form>}</div></Split>
}

export function Forgot() {
  const command = `docker compose exec elmu elmu reset-link ${typed.trim() || 'you@example.com'}`
  return <Split side={<PasswordShow />}><div className="pane up"><Head title="Reset your password" sub={`${NAME} runs on your own server, and reset links come from an admin.`} />
    <ol className={css.howto}>
      <li><div><b>Ask an admin for a reset link</b><span>They open People and access and choose Reset link next to your name.</span></div></li>
      <li><div><b>Open it and choose a new password</b><span>The link works once, within a day.</span></div></li>
    </ol>
    <div className="box stack"><b>Are you the only admin?</b><p className="muted">Run this on the machine where {NAME} runs, then open the link it prints.</p>
      <CodeBox text={command} /></div>
    <div><Link to="/" className="btn text">Back to sign in</Link></div></div></Split>
}

/** Opens a one-time link from an invite or a reset, then asks for what is still missing. */
function useLink(path: string) {
  const [token] = useState(location.hash.slice(1))
  const [email, setEmail] = useState<string>()
  const [name, setName] = useState('')
  const [role, setRole] = useState<Role>()
  const [bad, setBad] = useState('')
  useEffect(() => { api<{ email: string; name?: string; role?: Role }>(path, { token }).then((r) => { setEmail(r.email); setName(r.name ?? ''); setRole(r.role) }, (e: Error) => setBad(e.message)) }, [path, token])
  return { token, email, name, role, bad }
}
const Closed = ({ why }: { why: string }) => <Split><div className="pane up"><Head title="This link is closed" sub={why} /><div><Link to="/" className="btn primary">Go to sign in</Link></div></div></Split>

export function Reset({ onDone }: { onDone: () => Promise<void> }) {
  const { token, email, bad } = useLink('/reset/open')
  const [password, setPassword] = useState('')
  const { busy, error, run } = useAction()
  if (bad) return <Closed why={bad} />
  if (!email) return <Loader />
  const submit = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/reset', { token, password }); history.replaceState(null, '', '/'); await onDone() }) }
  return <Split side={<PasswordShow from={1} />}><div className="pane up"><Head title="Choose a new password" sub={<>For <b>{email}</b>. You will be signed out everywhere else.</>} />
    <form className="stack" onSubmit={submit}>
      <input className="sr" type="email" autoComplete="username" value={email} readOnly tabIndex={-1} aria-hidden />
      <Field label="New password" type="password" generate autoComplete="new-password" required minLength={12} autoFocus help="At least 12 characters" value={password} onValue={setPassword} />
      <Note>{error}</Note><Button type="submit" busy={busy} className="btn primary full">Save and sign in</Button>
    </form></div></Split>
}

export function Invite({ sso, onDone }: { sso?: Sso | null; onDone: () => Promise<void> }) {
  const { token, email, name: guess, role, bad } = useLink('/invites/open')
  const [name, setName] = useState<string>()
  const [password, setPassword] = useState('')
  const { busy, error, run } = useAction()
  if (bad) return <Closed why={bad} />
  if (!email) return <Loader />
  const submit = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/invites/accept', { token, name: name ?? guess, password }); await onDone() }) }
  const password_ok = !sso?.admin_passwords_only || role === 'admin'
  return <Split><div className="pane up"><Head title="You’re invited" sub={<>Set up your account for <b>{email}</b>.</>} />
    {sso && <div className="stack tight"><a className="btn sso full" href="/auth/sso"><SsoLogo kind={sso.provider} />Join with {sso.label}</a>
      <p className={`muted ${css.small}`}>Sign in there as {email}.</p></div>}
    {sso && password_ok && <Or>or choose a password</Or>}
    {password_ok && <form className="stack" onSubmit={submit}>
      <input className="sr" type="email" autoComplete="username" value={email} readOnly tabIndex={-1} aria-hidden />
      <Field label="Your name" autoComplete="name" required maxLength={80} placeholder="e.g. Alex Morgan" help={name === undefined && guess ? 'Filled in from your email. Change it if it is not right.' : undefined} value={name ?? guess} onValue={setName} />
      <Field label="Password" type="password" generate autoFocus={!sso} autoComplete="new-password" required minLength={12} help="At least 12 characters" value={password} onValue={setPassword} />
      <Note>{error}</Note><Button type="submit" busy={busy} className={`btn ${sso ? 'plain' : 'primary'} full`}>Join</Button>
    </form>}</div></Split>
}

/** After an admin set someone's password, they are asked once per visit to choose one only they know. */
export function ChoosePassword({ email, onDone, onLater }: { email: string; onDone: () => Promise<void>; onLater: () => void }) {
  const [current, setCurrent] = useState('')
  const [password, setPassword] = useState('')
  const { busy, error, run } = useAction()
  const submit = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/me/password', { current, password }); await onDone() }) }
  return <Split side={<PasswordShow from={1} />}><div className="pane up"><Head title="Choose your own password" sub={<>An admin set the password for <b>{email}</b>. Choose one only you know.</>} />
    <form className="stack" onSubmit={submit}>
      <input className="sr" type="email" autoComplete="username" value={email} readOnly tabIndex={-1} aria-hidden />
      <Field label="The password you were given" type="password" autoComplete="current-password" required autoFocus value={current} onValue={setCurrent} />
      <Field label="New password" type="password" generate autoComplete="new-password" required minLength={12} help="At least 12 characters" value={password} onValue={setPassword} />
      <Note>{error}</Note><Button type="submit" busy={busy} className="btn primary full">Save and continue</Button>
      <button type="button" className={`linkish ${css['center-link']}`} onClick={onLater}>Not now</button>
    </form></div></Split>
}

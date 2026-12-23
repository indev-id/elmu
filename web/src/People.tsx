import { NAME } from './brand'
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { api, count, type Invite, type Person, type Role, type SourceRow, type User } from './api'
import { SourceLogo } from './catalog'
import { Button, Chip, ConfirmButton, Copy, Field, Icon, Link, Note, Pick, Skeleton, Switch, useAction, useDialog, useLoad, type IconName } from './ui'
import { CompanySignIn } from './Sso'
import { SSO_NAMES, SsoLogo } from './ssoBrands'
import css from './People.module.css'

const ROLES: { role: Role; title: string; sub: string; icon: IconName }[] = [
  { role: 'member', title: 'Member', sub: 'Asks questions about the sources you choose.', icon: 'chat' },
  { role: 'viewer', title: 'Viewer', sub: 'Opens chats others share. Asks nothing.', icon: 'eye' },
  { role: 'admin', title: 'Admin', sub: 'Every source. Manages people, sources and the AI.', icon: 'shield' },
]
const roleName = (r: Role) => ROLES.find((x) => x.role === r)!.title

/** A name to start from: ayu.putri+work@example.com becomes “Ayu Putri”. The server makes the same guess. */
export function nameFromEmail(email: string) {
  const local = (email.split('@')[0] ?? '').split('+')[0] ?? ''
  const name = local.split(/[^\p{L}]+/u).filter(Boolean).map((w) => w[0]!.toUpperCase() + w.slice(1).toLowerCase()).join(' ')
  return (name || local).slice(0, 80)
}
const initials = (name: string) => name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]).join('').toUpperCase() || '?'

const DAY = 864e5
/** “just now”, “5 min ago”, “3 hours ago”, “yesterday”, “4 days ago”, then the date. */
export function since(at: string) {
  const m = Math.max(0, Math.round((Date.now() - new Date(at).getTime()) / 60000))
  if (m < 1) return 'just now'
  if (m < 60) return `${m} min ago`
  if (m < 60 * 24) return count(Math.round(m / 60), 'hour') + ' ago'
  const d = Math.round(m / 60 / 24)
  if (d === 1) return 'yesterday'
  if (d < 14) return `${d} days ago`
  return day(at)
}
const day = (at: string) => new Date(at).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' })
const daysLeft = (at: string) => Math.ceil((new Date(at).getTime() - Date.now()) / DAY)

type State = 'active' | 'pending' | 'expired' | 'off'
type Entry = { kind: 'person'; id: string; name: string; email: string; role: Role; state: State; p: Person } | { kind: 'invite'; id: string; name: string; email: string; role: Role; state: State; i: Invite }
const STATES: Record<State, [string, 'green' | 'orange' | 'pink' | 'plain']> = { active: ['Active', 'green'], pending: ['Invited', 'orange'], expired: ['Link expired', 'pink'], off: ['Turned off', 'plain'] }
const Status = ({ s }: { s: State }) => <Chip tone={STATES[s][1]}>{STATES[s][0]}</Chip>
const Face = ({ name, faded }: { name: string; faded?: boolean }) => <span className={`${css.avatar}${faded ? ` ${css.faded}` : ''}`} aria-hidden>{initials(name)}</span>

type Data = { people: Person[]; invites: Invite[]; invite_days: number }

export function People({ me }: { me: User }) {
  const people = useLoad(() => api<Data>('/people'), 'people')
  const sources = useLoad(() => api<SourceRow[]>('/sources'), 'sources')
  const [find, setFind] = useState('')
  const [show, setShow] = useState<'all' | State>('all')
  const [open, setOpen] = useState<string>()
  const [inviting, setInviting] = useState(false)
  const problem = people.error || sources.error
  if (problem) return <Note>{problem}</Note>
  if (!people.data || !sources.data) return <Skeleton kind="list" />
  const all = sources.data
  const entries: Entry[] = [
    ...people.data.people.map((p): Entry => ({ kind: 'person', id: p.id, name: p.name, email: p.email, role: p.role, state: p.disabled ? 'off' : 'active', p })),
    ...people.data.invites.map((i): Entry => ({ kind: 'invite', id: i.id, name: i.name || nameFromEmail(i.email), email: i.email, role: i.role, state: daysLeft(i.expires_at) > 0 ? 'pending' : 'expired', i })),
  ]
  const tally = (s: State) => entries.filter((e) => e.state === s).length
  const q = find.trim().toLowerCase()
  const list = entries.filter((e) => (show === 'all' || e.state === show) && (!q || `${e.name} ${e.email}`.toLowerCase().includes(q)))
  const picked = entries.find((e) => e.id === open)
  const tabs = ([['all', 'Everyone', entries.length], ['active', 'Active', tally('active')], ['pending', 'Invited', tally('pending')], ['expired', 'Link expired', tally('expired')], ['off', 'Turned off', tally('off')]] as const)
    .filter(([v, , n]) => v === 'all' || n > 0)

  return <>
    <header><div><h1>People and access</h1><p className="muted">Who can sign in, and which data sources each person can ask about.</p></div>
      <Button onClick={() => setInviting(true)}><Icon name="plus" />Invite people</Button></header>
    <CompanySignIn />
    <div className="srcbar">
      <label className="findbox"><Icon name="search" size={15} /><span className="sr">Find a person</span><input type="search" placeholder="Find by name or email" value={find} onChange={(e) => setFind(e.target.value)} /></label>
      {tabs.length > 1 && <div className="tabs" role="group" aria-label="Show">{tabs.map(([v, t, n]) => <button key={v} type="button" aria-pressed={show === v} onClick={() => setShow(v)}>{t} {n}</button>)}</div>}
    </div>
    <div className={css.ppl} role="table" aria-label="People">
      <div className={`${css.pplrow} ${css.pplhead}`} role="row"><span role="columnheader">Person</span><span role="columnheader">Role</span><span role="columnheader">Can ask about</span><span role="columnheader">Last sign-in</span><span role="columnheader">Status</span></div>
      {list.map((e) => <button key={e.id} type="button" role="row" className={`${css.pplrow}${e.state === 'off' ? ' off' : ''}`} onClick={() => setOpen(e.id)} aria-haspopup="dialog">
        <span role="cell" className={css.pplwho}><Face name={e.name} faded={e.kind === 'invite'} /><span><b>{e.name}{e.id === me.id && <small className="you">You</small>}</b><small>{e.email}</small></span></span>
        <span role="cell">{roleName(e.role)}</span>
        <span role="cell"><Access role={e.role} granted={e.kind === 'person' ? e.p.sources : e.i.sources} all={all} /></span>
        <span role="cell" className="muted">{e.kind === 'person' ? (e.p.last_login_at ? since(e.p.last_login_at) : 'Never') : e.state === 'pending' ? (daysLeft(e.i.expires_at) === 1 ? 'Link expires tomorrow' : `Link expires in ${daysLeft(e.i.expires_at)} days`) : `Link expired ${since(e.i.expires_at)}`}</span>
        <span role="cell"><Status s={e.state} /></span>
      </button>)}
      {!list.length && <p className={`muted ${css.pplnone}`}>{entries.length ? 'Nobody matches.' : 'Nobody here yet.'}</p>}
    </div>
    {picked && <Drawer key={picked.id} label={picked.name} onClose={() => setOpen(undefined)}>
      {picked.kind === 'person' ? <PersonPanel p={picked.p} me={me} all={all} reload={people.load} />
        : <InvitePanel i={picked.i} name={picked.name} state={picked.state} days={people.data.invite_days} all={all} reload={people.load} closed={() => setOpen(undefined)} />}
    </Drawer>}
    {inviting && <InviteDialog all={all} days={people.data.invite_days} onClose={() => setInviting(false)} onDone={people.load} />}
  </>
}

/** What a person may ask about, in a few words. */
function Access({ role, granted, all }: { role: Role; granted: string[]; all: SourceRow[] }) {
  if (role === 'admin') return <span>Every source</span>
  if (role === 'viewer') return <span className="muted">Shared chats only</span>
  const mine = all.filter((s) => granted.includes(s.id))
  if (!mine.length) return <span className={css.warnword}><Icon name="lock" size={13} />No sources yet</span>
  return <span className="srcstack" title={mine.map((s) => s.name).join(', ')}>{mine.slice(0, 3).map((s) => <SourceLogo key={s.id} s={s} />)}
    <span>{mine.length === all.length ? 'All sources' : mine.length === 1 ? mine[0]!.name : `${mine.length} of ${all.length}`}</span></span>
}

/** A panel from the right, over the list, so the list stays in view behind it. */
export function Drawer({ label, onClose, children }: { label: string; onClose: () => void; children: ReactNode }) {
  const box = useDialog(false, false)
  return <dialog {...box.bind} className={css.drawer} aria-label={label} onClose={onClose}>
    <button type="button" className={css.drawerx} aria-label="Close" onClick={box.close}><Icon name="x" /></button>
    <div className={css.drawerbody}>{children}</div>
  </dialog>
}

function RolePicker({ value, onPick, disabled }: { value: Role; onPick: (r: Role) => void; disabled?: boolean }) {
  return <div className={css.rolepick} role="group" aria-label="Role">{ROLES.map((r) =>
    <Pick key={r.role} on={value === r.role} onPick={() => { if (!disabled && r.role !== value) onPick(r.role) }} title={r.title} sub={r.sub} icon={r.icon} />)}</div>
}

/** Members see only the sources ticked here. Admins see all of them, and viewers ask nothing. */
function SourcePicker({ role, value, all, onChange }: { role: Role; value: string[]; all: SourceRow[]; onChange: (v: string[]) => void }) {
  if (role === 'admin') return <p className="hintbox"><Icon name="shield" size={15} />Admins can ask about every source, including ones added later.</p>
  if (role === 'viewer') return <p className="hintbox"><Icon name="eye" size={15} />Viewers do not ask questions, so they need no sources. They open chats others share with them.</p>
  if (!all.length) return <p className="hintbox"><Icon name="db" size={15} />There are no data sources yet. Add one, then come back to choose.</p>
  const every = all.every((s) => value.includes(s.id))
  return <div className="srcpick">
    <div className="srcpickhead"><small>{value.length ? `${value.length} of ${all.length} chosen` : 'None chosen yet'}</small>
      <button type="button" className="linkish" onClick={() => onChange(every ? [] : all.map((s) => s.id))}>{every ? 'Clear all' : 'Choose all'}</button></div>
    <ul>{all.map((s) => { const on = value.includes(s.id); return <li key={s.id} className={on ? 'on' : undefined}>
      <SourceLogo s={s} /><span className="grow"><b>{s.name}</b><small>{s.active ? s.place : 'Paused, so nobody can ask about it for now'}</small></span>
      <Switch on={on} label={`Can ask about ${s.name}`} onChange={(v) => onChange(v ? [...value, s.id] : value.filter((x) => x !== s.id))} />
    </li> })}</ul>
  </div>
}

const Section = ({ title, sub, children }: { title: string; sub?: ReactNode; children: ReactNode }) =>
  <section className={css.dsection}><div><h3>{title}</h3>{sub && <p className="muted">{sub}</p>}</div>{children}</section>

function PersonPanel({ p, me, all, reload }: { p: Person; me: User; all: SourceRow[]; reload: () => Promise<void> }) {
  const [sources, setSources] = useState(p.sources)
  const [naming, setNaming] = useState(false)
  const [name, setName] = useState(p.name)
  const [password, setPassword] = useState('')
  const [said, setSaid] = useState('')
  const [pwSaid, setPwSaid] = useState('')
  // The password just set, shown once, since it cannot be read back.
  const [made, setMade] = useState('')
  const [reset, setReset] = useState<{ link: string; hours: number }>()
  const act = useAction()
  const pw = useAction()
  const mine = p.id === me.id
  const change = (body: object, done = '') => act.run(async () => { setSaid(''); await api(`/people/${p.id}`, body, 'PATCH'); await reload(); setSaid(done) })
  const pickSources = (v: string[]) => { const was = sources; setSources(v); act.run(async () => { try { await api(`/people/${p.id}`, { sources: v }, 'PATCH'); await reload() } catch (e) { setSources(was); throw e } }) }
  const first = p.name.split(' ')[0]
  const setPw = (e: FormEvent) => { e.preventDefault(); pw.run(async () => { setPwSaid(''); setMade(''); setReset(undefined); await api(`/people/${p.id}/password`, { password }, 'POST'); setMade(password); setPassword(''); await reload(); setPwSaid(`Password saved. ${first} was signed out everywhere. Send it to them privately: they choose their own after signing in.`) }) }
  return <div className="stack">
    <div className="dhead"><Face name={p.name} /><div className="grow">
      {naming ? <form className="row" onSubmit={(e) => { e.preventDefault(); setNaming(false); if (name.trim() && name.trim() !== p.name) change({ name: name.trim() }) }}>
        <input className={css.nameinput} autoFocus maxLength={80} value={name} aria-label="Name" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); setName(p.name); setNaming(false) } }} onBlur={(e) => e.currentTarget.form?.requestSubmit()} />
      </form> : <h2 className="row">{p.name}{mine && <small className="you">You</small>}<button type="button" className="iconbtn" aria-label="Change name" title="Change name" onClick={() => setNaming(true)}><Icon name="pen" size={13} /></button></h2>}
      <p className="muted">{p.email}</p>
      <p className={css.dmeta}><Status s={p.disabled ? 'off' : 'active'} />{p.sign_ins.map((l) => <span key={l.kind}><SsoLogo kind={l.kind} size={13} />{SSO_NAMES[l.kind]}</span>)}<span><Icon name="clock" size={13} />{p.last_login_at ? `Signed in ${since(p.last_login_at)}` : 'Has not signed in yet'}</span><span>Joined {day(p.created_at)}</span></p>
    </div></div>
    <Note>{act.error}</Note><Note tone="good">{said}</Note>
    <Section title="Role" sub={mine ? `You cannot change your own role, so ${NAME} always keeps an admin.` : undefined}><RolePicker value={p.role} disabled={mine} onPick={(role) => change({ role })} /></Section>
    <Section title="Data sources" sub={p.role === 'member' ? 'What they can ask about. Changes apply to their next question.' : undefined}><SourcePicker role={p.role} value={sources} all={all} onChange={pickSources} /></Section>
    {!p.disabled && !mine && <Section title="Password" sub={!p.password ? `${first} signs in with your company sign-in and has no password here. Set one only if they need another way in.` : p.choose_password ? `${first} is still using a password an admin set. They are asked to choose their own when they sign in.` : 'Set one for them, or make a one-time link so they choose it themselves.'}>
      <form className="stack" onSubmit={setPw}>
        <Field label="New password" type="password" generate autoComplete="new-password" minLength={12} required help="At least 12 characters. They choose their own after signing in." value={password} onValue={setPassword} />
        <div className="row"><Button kind="plain" type="submit" busy={pw.busy} disabled={password.length < 12}>Set password</Button>
          <Button kind="text" busy={pw.busy} onClick={() => pw.run(async () => { setPwSaid(''); setReset(await api<{ link: string; hours: number }>(`/people/${p.id}/reset`, {})) })}><Icon name="link" size={15} />Make a reset link</Button></div>
      </form>
      <Note>{pw.error}</Note><Note tone="good">{pwSaid}</Note>
      {made && <div className={`${css.linkbox} up`}><p><b>{first}’s new password.</b> It is shown only now.</p><div className="row"><code className="mono cut">{made}</code><Copy text={made} label="Copy password" /></div></div>}
      {reset && <div className={`${css.linkbox} up`}><p><b>Send {first} this link privately.</b> It works once, for {reset.hours} hours, and older links stop working.</p><div className="row"><code className="mono cut">{reset.link}</code><Copy text={reset.link} label="Copy link" /></div></div>}
    </Section>}
    {mine && <Section title="Password"><p className="muted">Change your own password from <Link to="/account">your account</Link>.</p></Section>}
    <SignIns p={p} mine={mine} first={first ?? p.name} reload={reload} />
    <ConnectedApps p={p} first={first ?? p.name} />
    {!mine && <Section title={p.disabled ? 'Turned off' : 'Turn off'} sub={p.disabled ? `${first} cannot sign in. Their chats are kept.` : `${first} is signed out at once and cannot sign in. Their chats are kept, and you can turn them on again.`}>
      <div>{p.disabled ? <Button kind="plain" busy={act.busy} onClick={() => change({ disabled: false }, `${first} can sign in again.`)}>Turn on</Button>
        : <ConfirmButton ask={`Turn off ${first}`} busy={act.busy} onConfirm={() => change({ disabled: true }, `${first} is turned off.`)}>Turn off…</ConfirmButton>}</div>
    </Section>}
  </div>
}

/** The ways this person signs in, and a way to undo each. */
function SignIns({ p, mine, first, reload }: { p: Person; mine: boolean; first: string; reload: () => Promise<void> }) {
  const act = useAction()
  const [said, setSaid] = useState('')
  const run = (f: () => Promise<unknown>, done: string) => act.run(async () => { setSaid(''); await f(); await reload(); setSaid(done) })
  return <Section title="Sign-in" sub={mine ? 'How you sign in.' : `How ${first} signs in. Removing a company account signs ${first} out; signing in with that provider again links whichever account they use, if its email is ${p.email}.`}>
    <ul className={css.ways} aria-label="Ways to sign in">
      <li><span className={css.wayicon} aria-hidden><Icon name="lock" size={16} /></span>
        <span className="grow"><b>Password</b><small>{p.password ? (p.choose_password ? 'Set by an admin. They choose their own at next sign-in.' : 'Has a password here.') : 'No password here.'}</small></span></li>
      {p.sign_ins.map((l) => <li key={l.kind}><span className={css.wayicon} aria-hidden><SsoLogo kind={l.kind} size={18} /></span>
        <span className="grow"><b>{SSO_NAMES[l.kind]}</b><small>{l.email} · linked {day(l.created_at)}{l.last_used_at ? ` · last used ${since(l.last_used_at)}` : ''}</small></span>
        <ConfirmButton ask={mine ? `Remove ${SSO_NAMES[l.kind]}` : `Remove and sign ${first} out`} busy={act.busy}
          onConfirm={() => run(() => api(`/people/${p.id}/sign-ins/${l.kind}`, undefined, 'DELETE'), `${SSO_NAMES[l.kind]} is no longer linked.`)}>Remove…</ConfirmButton></li>)}
    </ul>
    <Note>{act.error}</Note><Note tone="good">{said}</Note>
    {!mine && !p.disabled && <div><ConfirmButton ask={`Sign ${first} out everywhere`} busy={act.busy}
      onConfirm={() => run(() => api(`/people/${p.id}/sign-out`, {}), `${first} is signed out on every device, and their connected AI apps have to be approved again. They can sign in again.`)}>Sign out everywhere…</ConfirmButton></div>}
  </Section>
}

type Connection = { id: string; app: string; host: string; created_at: string; last_used_at: string | null; person: { id: string } }

/** AI apps this person connected to Elmu, which use their access. */
function ConnectedApps({ p, first }: { p: Person; first: string }) {
  const apps = useLoad(() => api<{ connections: Connection[] }>('/apps'), 'apps')
  const act = useAction()
  const mine = apps.data?.connections.filter((c) => c.person.id === p.id) ?? []
  if (!apps.data) return apps.error ? <Section title="Connected apps"><Note>{apps.error}</Note></Section> : null
  return <Section title="Connected apps" sub={mine.length ? `AI apps ${first} connected. They ask with ${first}’s access. Disconnecting stops them at once.` : undefined}>
    {mine.length ? <ul className={css.ways} aria-label="Connected apps">{mine.map((c) => <li key={c.id}>
      <span className={css.wayicon} aria-hidden><Icon name="code" size={16} /></span>
      <span className="grow"><b>{c.app}</b><small>{c.host} · connected {day(c.created_at)}{c.last_used_at ? ` · last used ${since(c.last_used_at)}` : ''}</small></span>
      <ConfirmButton ask={`Disconnect ${c.app}`} busy={act.busy} onConfirm={() => act.run(async () => { await api(`/apps/${c.id}`, undefined, 'DELETE'); await apps.load() })}>Disconnect…</ConfirmButton>
    </li>)}</ul> : <p className="muted">{first} has not connected any AI apps.</p>}
    <Note>{act.error}</Note>
  </Section>
}

function InvitePanel({ i, name, state, days, all, reload, closed }: { i: Invite; name: string; state: State; days: number; all: SourceRow[]; reload: () => Promise<void>; closed: () => void }) {
  const [sources, setSources] = useState(i.sources)
  const [link, setLink] = useState('')
  const act = useAction()
  const first = name.split(' ')[0]
  const edit = (body: object) => act.run(async () => { await api(`/invites/${i.id}`, body, 'PATCH'); await reload() })
  const pickSources = (v: string[]) => { const was = sources; setSources(v); act.run(async () => { try { await api(`/invites/${i.id}`, { sources: v }, 'PATCH'); await reload() } catch (e) { setSources(was); throw e } }) }
  const left = daysLeft(i.expires_at)
  return <div className="stack">
    <div className="dhead"><Face name={name} faded /><div className="grow"><h2>{name}</h2><p className="muted">{i.email}</p>
      <p className={css.dmeta}><Status s={state} />{state === 'pending' && <span><Icon name="clock" size={13} />{left === 1 ? 'Link expires tomorrow' : `Link expires in ${left} days`}</span>}
        <span>Invited {since(i.created_at)}{i.invited_by ? ` by ${i.invited_by}` : ''}</span></p></div></div>
    <Note>{act.error}</Note>
    <Section title="Invite link" sub={state === 'expired' ? `The link has expired, so ${first} cannot join with it. Make a new one and send it again.` : `${NAME} does not email invites, so send ${first} their link yourself, for example in chat. A new link replaces the old one.`}>
      {link ? <div className={`${css.linkbox} up`}><p><b>Send {first} this link.</b> It works once, for {days} days.</p><div className="row"><code className="mono cut">{link}</code><Copy text={link} label="Copy link" /></div></div>
        : <div className="row"><Button kind={state === 'expired' ? 'primary' : 'plain'} busy={act.busy} onClick={() => act.run(async () => { setLink((await api<{ link: string }>(`/invites/${i.id}/resend`, {})).link); await reload() })}><Icon name="refresh" size={15} />{state === 'expired' ? 'Send a new link' : 'Resend invite'}</Button></div>}
    </Section>
    <Section title="Role" sub="What they get when they join. You can change it later too."><RolePicker value={i.role} onPick={(role) => edit({ role })} /></Section>
    <Section title="Data sources" sub={i.role === 'member' ? 'Ready for them when they join.' : undefined}><SourcePicker role={i.role} value={sources} all={all} onChange={pickSources} /></Section>
    <Section title="Cancel invite" sub="The link stops working. You can invite them again at any time.">
      <div><ConfirmButton ask="Cancel the invite" busy={act.busy} onConfirm={() => act.run(async () => { await api(`/invites/${i.id}`, undefined, 'DELETE'); closed(); await reload() })}>Cancel invite…</ConfirmButton></div>
    </Section>
  </div>
}

type Made = { mode: 'link'; links: { email: string; name: string; link: string }[] } | { mode: 'password'; email: string; name: string; password: string; sign_in: string }

/** Invites one or many people with a link, or makes an account at once with a password. */
function InviteDialog({ all, days, onClose, onDone }: { all: SourceRow[]; days: number; onClose: () => void; onDone: () => Promise<void> }) {
  const box = useRef<HTMLDialogElement>(null)
  const [mode, setMode] = useState<'link' | 'password'>('link')
  const [emails, setEmails] = useState('')
  const [name, setName] = useState('')
  const [named, setNamed] = useState(false)
  const [password, setPassword] = useState('')
  const [role, setRole] = useState<Role>('member')
  const [sources, setSources] = useState<string[]>([])
  const [made, setMade] = useState<Made>()
  const act = useAction()
  // React focuses before the window opens, so focus the first box once it is open.
  useEffect(() => { box.current?.showModal(); box.current?.querySelector<HTMLElement>('textarea, input')?.focus() }, [])
  useEffect(() => { box.current?.querySelector<HTMLElement>('textarea, input')?.focus() }, [mode])
  const list = [...new Set(emails.split(/[\s,;]+/).map((e) => e.trim().toLowerCase()).filter(Boolean))]
  const looks = (e: string) => /^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(e)
  const one = list[0] ?? ''
  const shownName = named ? name : nameFromEmail(one)
  const ready = mode === 'link' ? list.length > 0 && list.every(looks) : looks(one) && list.length === 1 && password.length >= 12
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (!ready || act.busy) return
    act.run(async () => {
      if (mode === 'link') setMade({ mode, links: (await api<{ links: { email: string; name: string; link: string }[] }>('/invites', { emails: list.join(' '), role, sources })).links })
      else { const r = await api<{ email: string; name: string; sign_in: string }>('/people', { email: one, name: shownName, role, sources, password }); setMade({ mode, ...r, password }) }
      await onDone()
    })
  }
  const all_links = made?.mode === 'link' ? made.links.map((l) => `${l.name} (${l.email}): ${l.link}`).join('\n') : ''
  return <dialog ref={box} className={`confirm ${css.invitebox}`} aria-labelledby="invite-title" onClose={onClose} onPointerDown={(e) => { if (e.target === box.current && !act.busy) box.current.close() }}>
    {made ? <div className="stack">
      <div className="confirm-head"><span className={css.okdot} aria-hidden><Icon name="check" size={16} /></span><h2 id="invite-title">{made.mode === 'link' ? (made.links.length === 1 ? 'Invite ready' : `${made.links.length} invites ready`) : 'Account ready'}</h2></div>
      {made.mode === 'link' ? <>
        <p className="muted">{NAME} does not email invites, so send each person their link, for example in chat. Each link works once, for {days} days. You can make a new one from their row at any time.</p>
        <ul className={css.madelist}>{made.links.map((l) => <li key={l.email}><Face name={l.name} faded /><span className="grow"><b>{l.name}</b><small>{l.email}</small></span><Copy text={l.link} label="Copy link" /></li>)}</ul>
        {made.links.length > 1 && <div><Copy text={all_links} label="Copy all links" /></div>}
      </> : <>
        <p className="muted">Send {made.name.split(' ')[0]} these privately. They will be asked to choose their own password after signing in.</p>
        <dl className={css.creds}><dt>Address</dt><dd><code className="mono cut">{made.sign_in}</code><Copy text={made.sign_in} /></dd><dt>Email</dt><dd><code className="mono cut">{made.email}</code><Copy text={made.email} /></dd><dt>Password</dt><dd><code className="mono cut">{made.password}</code><Copy text={made.password} /></dd></dl>
      </>}
      <div className="row end"><Button kind="text" onClick={() => { setMade(undefined); setEmails(''); setPassword(''); setNamed(false) }}>Invite more</Button><Button onClick={() => box.current?.close()}>Done</Button></div>
    </div>
      : <form className="stack" onSubmit={submit}>
        <div className="confirm-head"><span className={css.inviteicon} aria-hidden><Icon name="people" size={16} /></span><h2 id="invite-title">Invite people</h2></div>
        <div className="picks two">
          <Pick on={mode === 'link'} onPick={() => setMode('link')} icon="link" title="Send an invite link" sub={`They choose their own password. Works for ${days} days.`} />
          <Pick on={mode === 'password'} onPick={() => setMode('password')} icon="lock" title="Set a password" sub="The account is ready now. They change it after signing in." />
        </div>
        {mode === 'link' ? <div className="field"><label htmlFor="invite-emails">Email addresses</label>
          <textarea id="invite-emails" rows={3} autoFocus placeholder="e.g. ayu.putri@company.com, bima@company.com" value={emails} onChange={(e) => setEmails(e.target.value)} />
          <small>Separate several with commas or new lines. Up to 100 at a time.</small>
          {list.length > 0 && <ul className="guess">{list.slice(0, 8).map((e) => <li key={e} className={looks(e) ? undefined : 'bad'}><Face name={nameFromEmail(e)} faded /><span><b>{looks(e) ? nameFromEmail(e) : 'Not an email address'}</b><small>{e}</small></span></li>)}
            {list.length > 8 && <li className={css['more-people']}>and {count(list.length - 8, 'more person', 'more people')}</li>}</ul>}
        </div> : <>
          <Field label="Email address" type="email" autoFocus autoComplete="off" placeholder="e.g. ayu.putri@company.com" value={emails} onValue={setEmails} />
          <Field label="Name" placeholder="e.g. Ayu Putri" maxLength={80} help={named ? undefined : 'Filled in from the email. They can change it.'} value={shownName} onValue={(v) => { setName(v); setNamed(true) }} />
          <Field label="Password" type="password" generate autoComplete="new-password" minLength={12} help="At least 12 characters." value={password} onValue={setPassword} />
        </>}
        <div className="stack tight"><b className={css.lab}>Role</b><RolePicker value={role} onPick={setRole} /></div>
        <div className="stack tight"><b className={css.lab}>Data sources</b><SourcePicker role={role} value={sources} all={all} onChange={setSources} /></div>
        <Note>{act.error}</Note>
        <div className="row end"><Button kind="text" disabled={act.busy} onClick={() => box.current?.close()}>Cancel</Button>
          <Button type="submit" busy={act.busy} disabled={!ready}>{mode === 'password' ? 'Create account' : list.length > 1 ? `Make ${list.length} invite links` : 'Make invite link'}</Button></div>
      </form>}
  </dialog>
}

/** Anyone's own name and password. */
export function Account({ me, onChanged }: { me: User; onChanged: () => Promise<void> }) {
  const [name, setName] = useState(me.name)
  const [current, setCurrent] = useState('')
  const [password, setPassword] = useState('')
  const [said, setSaid] = useState<[string, string]>(['', ''])
  const nameAct = useAction()
  const pwAct = useAction()
  const saveName = (e: FormEvent) => { e.preventDefault(); nameAct.run(async () => { setSaid(['', said[1]]); await api('/me', { name }, 'PATCH'); await onChanged(); setSaid(['Name saved.', said[1]]) }) }
  const savePw = (e: FormEvent) => { e.preventDefault(); pwAct.run(async () => { setSaid([said[0], '']); await api('/me/password', { current, password }); setCurrent(''); setPassword(''); await onChanged(); setSaid([said[0], 'Password changed. You were signed out on your other devices.']) }) }
  return <>
    <header><div><h1>Your account</h1><p className="muted">{me.email} · {roleName(me.role)}</p></div></header>
    {me.choose_password && <p className="hintbox warn"><Icon name="lock" size={15} />An admin set your password. Choose one only you know.</p>}
    <div className={css.acct}>
      <section className="box stack"><h2>Name</h2><form className="stack" onSubmit={saveName}>
        <Field label="Your name" autoComplete="name" maxLength={80} required value={name} onValue={setName} />
        <Note>{nameAct.error}</Note><Note tone="good">{said[0]}</Note>
        <div><Button kind="plain" type="submit" busy={nameAct.busy} disabled={!name.trim() || name.trim() === me.name}>Save name</Button></div></form></section>
      {me.password === false ? <section className="box stack"><h2>Password</h2><p className="muted">You sign in with your company account, so you have no password here.</p></section>
      : <section className="box stack"><h2>Password</h2><form className="stack" onSubmit={savePw}>
        <input className="sr" type="email" autoComplete="username" value={me.email} readOnly tabIndex={-1} aria-hidden />
        <Field label="Current password" type="password" autoComplete="current-password" required value={current} onValue={setCurrent} />
        <Field label="New password" type="password" generate autoComplete="new-password" required minLength={12} help="At least 12 characters. You stay signed in here." value={password} onValue={setPassword} />
        <Note>{pwAct.error}</Note><Note tone="good">{said[1]}</Note>
        <div><Button kind="plain" type="submit" busy={pwAct.busy} disabled={!current || password.length < 12}>Change password</Button></div></form></section>}
    </div>
  </>
}

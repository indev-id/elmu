import { NAME } from './brand'
import { useState, type FormEvent, type ReactNode } from 'react'
import { api } from './api'
import { BrandPage, type BrandData } from './BrandPage'
import { MailPage, type Mail } from './MailPage'
import { SignInPage, activeOf, type SsoData } from './Sso'
import { SsoLogo } from './ssoBrands'
import { Button, Chip, Icon, Link, Note, Skeleton, Field, useAction, useLoad, type IconName } from './ui'
import css from './Settings.module.css'

type Workspace = { name: string; about: string }
type Limits = { activity_days: number; usage_days: number; files_max_gb: number; files_query_seconds: number; files_memory_gb: number; bigquery_max_gb: number }
type LimitsData = { limits: Limits; defaults: Limits; saved: boolean }
type Server = { public_url: string; version: string; behind_proxy: boolean }

/** Settings is an overview that leads to one page for each part. */
export function Settings({ path }: { path: string }) {
  const part = path.replace(/^\/settings\/?/, '')
  if (part === 'workspace') return <WorkspacePage />
  if (part === 'brand') return <BrandPage back={<Back />} />
  if (part === 'sign-in' || part.startsWith('sign-in/')) return <SignInPage back={<Back />} kind={part.split('/')[1]} />
  if (part === 'email') return <MailPage back={<Back />} />
  if (part === 'storage') return <StoragePage />
  if (part === 'server') return <ServerPage />
  return <Overview />
}

const Back = () => <Link to="/settings" className={css.crumb}><Icon name="chev" size={14} />Settings</Link>
const Head = ({ title, sub }: { title: string; sub: string }) =>
  <header><div><Back /><h1>{title}</h1><p className="muted">{sub}</p></div></header>

function Overview() {
  const ws = useLoad(() => api<Workspace>('/workspace'), 'workspace')
  const sso = useLoad(() => api<SsoData>('/sso'), 'sso')
  const lim = useLoad(() => api<LimitsData>('/limits'), 'limits')
  const srv = useLoad(() => api<Server>('/server'), 'server')
  const look = useLoad(() => api<BrandData>('/brand'), 'brand')
  const mail = useLoad(() => api<{ mail: Mail | null }>('/mail'), 'mail')
  const s = activeOf(sso.data)
  const set = sso.data?.providers.length ?? 0
  const l = lim.data?.limits
  const problem = [ws, sso, lim, srv, look, mail].find((x) => x.error)?.error
  return <>
    <header><div><h1>Settings</h1><p className="muted">How {NAME} works for everyone in this workspace. Only admins see these.</p></div></header>
    <Note>{problem}</Note>
    <div className={css.cards}>
      <Card to="/settings/workspace" icon={<Icon name="folder" size={18} />} title="Workspace" sub="Its name and what it does."
        now={ws.data ? ws.data.name : undefined} />
      <Card to="/settings/brand" icon={<Icon name="image" size={18} />} title="Branding" sub="The system’s own name, logo and colour."
        now={look.data ? <>{look.data.name || 'Elmu'}{look.data.color && <i className={css.dot} style={{ background: look.data.color }} />}{!look.data.name && !look.data.logo && !look.data.color && <Chip tone="plain">As it came</Chip>}</> : undefined} />
      <Card to="/settings/sign-in" icon={s ? <SsoLogo kind={s.kind} size={18} /> : <Icon name="lock" size={18} />} title="Sign-in" sub="Passwords, or company sign-in with Google, Microsoft, Okta and others."
        now={sso.data ? (s ? <>Company sign-in with {s.label} <Chip tone="green">On</Chip></> : <>Passwords only <Chip tone="plain">{set ? `${set} provider${set === 1 ? '' : 's'} set up, none in use` : 'Company sign-in off'}</Chip></>) : undefined} />
      <Card to="/settings/email" icon={<Icon name="mail" size={18} />} title="Email" sub="The mail server that sends people their scheduled answers."
        now={mail.data ? (mail.data.mail ? <>From {mail.data.mail.from} <Chip tone="green">On</Chip></> : <Chip tone="plain">Not set up</Chip>) : undefined} />
      <Card to="/settings/storage" icon={<Icon name="clock" size={18} />} title="Data and storage" sub="How long records are kept, and what files and BigQuery may use."
        now={l ? `History kept ${l.activity_days} and ${l.usage_days} days · ${l.files_max_gb} GB per file source` : undefined} />
      <Card to="/settings/server" icon={<Icon name="screen" size={18} />} title="Server" sub={`Its address and version, set where ${NAME} is installed.`}
        now={srv.data ? `${srv.data.public_url} · version ${srv.data.version}` : undefined} />
    </div>
    <section className={`stack ${css.also}`}><h2>More in {NAME}</h2>
      <div className={css.links}>
        <Small to="/people" icon="people" title="People and access" sub="Invites, roles, and who can ask about what." />
        <Small to="/engine" icon="spark" title="AI engine" sub="Models, rules the AI follows, and web search." />
        <Small to="/sources" icon="db" title="Data sources" sub={`What ${NAME} reads, notes, and what is masked.`} />
        <Small to="/developers" icon="code" title="Developers" sub="Connected AI apps, and chat on your website." />
      </div>
    </section>
  </>
}

const Card = ({ to, icon, title, sub, now }: { to: string; icon: ReactNode; title: string; sub: string; now?: ReactNode }) =>
  <Link to={to} className={css.card}>
    <span className={css.icon} aria-hidden>{icon}</span>
    <span className={css.text}><b>{title}</b><small>{sub}</small><span className={css.now}>{now ?? '…'}</span></span>
    <span className={css.go} aria-hidden><Icon name="chev" /></span>
  </Link>

const Small = ({ to, icon, title, sub }: { to: string; icon: IconName; title: string; sub: string }) =>
  <Link to={to} className={css.link}><Icon name={icon} /><span><b>{title}</b><small>{sub}</small></span></Link>

function WorkspacePage() {
  const saved = useLoad(() => api<Workspace>('/workspace'), 'workspace')
  const [w, setW] = useState<Workspace>()
  const [done, setDone] = useState('')
  const { busy, error, run } = useAction()
  const head = <Head title="Workspace" sub="Its name shows on the sign-in page. The description helps the AI read your data the right way." />
  if (!saved.data) return <>{head}{saved.error ? <Note>{saved.error}</Note> : <Skeleton kind="list" />}</>
  const now = w ?? saved.data
  const dirty = now.name.trim() !== saved.data.name || now.about.trim() !== saved.data.about
  const submit = (e: FormEvent) => { e.preventDefault(); run(async () => { await api('/workspace', now, 'PUT'); await saved.load(); setW(undefined); setDone('Saved.') }) }
  return <>{head}
    <form className={`stack ${css.panel}`} onSubmit={submit}>
      <Field label="Workspace name" required maxLength={80} value={now.name} onValue={(name) => { setW({ ...now, name }); setDone('') }} />
      <div className="field"><label htmlFor="ws-about">What the workspace does</label>
        <textarea id="ws-about" rows={4} maxLength={600} value={now.about} placeholder="e.g. We roast coffee and sell it online and in three cafés. Prices are in rupiah."
          onChange={(e) => { setW({ ...now, about: e.target.value }); setDone('') }} />
        <small>The AI reads this before every question. Up to 600 characters.</small></div>
      <Note>{error}</Note><Note tone="good">{done}</Note>
      <div className="row"><Button type="submit" busy={busy} disabled={!dirty || busy}>Save</Button>
        {dirty && <Button kind="text" disabled={busy} onClick={() => setW(undefined)}>Cancel</Button>}</div>
    </form>
  </>
}

/** Each limit: what it is called, its unit, and what it does. */
const LIMITS: { key: keyof Limits; label: string; unit: string; min: number; max: number; help: string }[] = [
  { key: 'activity_days', label: 'Keep activity history', unit: 'days', min: 7, max: 3650, help: 'Who signed in and what they changed, and conversations with chat on your website. Older ones are removed once an hour.' },
  { key: 'usage_days', label: 'Keep usage history', unit: 'days', min: 7, max: 3650, help: `Questions asked and AI use, for counting what ${NAME} costs.` },
  { key: 'files_max_gb', label: 'Storage for each file source', unit: 'GB', min: 1, max: 10000, help: `The most data ${NAME} keeps from one folder, bucket or drive. Files past it are left out.` },
  { key: 'files_query_seconds', label: 'Time for a question on files', unit: 'seconds', min: 10, max: 3600, help: 'A longer question on files is stopped. Questions on databases always stop after 30 seconds.' },
  { key: 'files_memory_gb', label: 'Memory for a question on files', unit: 'GB', min: 1, max: 1024, help: 'Past it, the work moves to disk, which is slower. Keep it well under the server’s memory.' },
  { key: 'bigquery_max_gb', label: 'Data read for one question', unit: 'GB', min: 1, max: 100000, help: 'Google charges by how much a question reads. BigQuery works out the size first, so a question over the limit is refused before it costs anything.' },
]

function StoragePage() {
  const saved = useLoad(() => api<LimitsData>('/limits'), 'limits')
  const [edit, setEdit] = useState<Record<keyof Limits, string>>()
  const [done, setDone] = useState('')
  const { busy, error, run } = useAction()
  const head = <Head title="Data and storage" sub={`How long ${NAME} keeps its records, and how much files and BigQuery may use. Changes apply at once.`} />
  if (!saved.data) return <>{head}{saved.error ? <Note>{saved.error}</Note> : <Skeleton kind="list" />}</>
  const { limits, defaults } = saved.data
  const text = (l: Limits) => Object.fromEntries(LIMITS.map(({ key }) => [key, String(l[key])])) as Record<keyof Limits, string>
  const now = edit ?? text(limits)
  const dirty = LIMITS.some(({ key }) => now[key] !== String(limits[key]))
  const differs = LIMITS.some(({ key }) => limits[key] !== defaults[key])
  const submit = (e: FormEvent) => {
    e.preventDefault()
    run(async () => {
      await api('/limits', Object.fromEntries(LIMITS.map(({ key }) => [key, Number(now[key])])), 'PUT')
      await saved.load(); setEdit(undefined); setDone('Saved. The new limits apply now.')
    })
  }
  const reset = () => run(async () => { await api('/limits', undefined, 'DELETE'); await saved.load(); setEdit(undefined); setDone('Back to the defaults.') })
  const field = (l: typeof LIMITS[number]) => <div key={l.key} className={`field ${css.limit}`}>
    <label htmlFor={`limit-${l.key}`}>{l.label}</label>
    <div className={css.amount}><input id={`limit-${l.key}`} type="number" inputMode="numeric" required min={l.min} max={l.max} step={1} value={now[l.key]}
      aria-describedby={`limit-${l.key}-help`} onChange={(e) => { setEdit({ ...now, [l.key]: e.target.value }); setDone('') }} /><span className={css.unit}>{l.unit}</span></div>
    <small id={`limit-${l.key}-help`}>{l.help} Default {defaults[l.key].toLocaleString()} {l.unit}.</small></div>
  return <>{head}
    <form className="stack" onSubmit={submit}>
      <section className={`stack ${css.panel}`}><h2>History</h2>{LIMITS.slice(0, 2).map(field)}</section>
      <section className={`stack ${css.panel}`}><h2>File sources</h2>{LIMITS.slice(2, 5).map(field)}</section>
      <section className={`stack ${css.panel}`}><h2>BigQuery</h2>{LIMITS.slice(5).map(field)}</section>
      <Note>{error}</Note><Note tone="good">{done}</Note>
      <div className="row"><Button type="submit" busy={busy && dirty} disabled={!dirty || busy}>Save</Button>
        {dirty && <Button kind="text" disabled={busy} onClick={() => setEdit(undefined)}>Cancel</Button>}
        {!dirty && differs && <Button kind="text" disabled={busy} onClick={reset}>Use the defaults</Button>}</div>
    </form>
  </>
}

function ServerPage() {
  const s = useLoad(() => api<Server>('/server'), 'server')
  const head = <Head title="Server" sub={`These are set where ${NAME} is installed, so they change there, not here.`} />
  if (!s.data) return <>{head}{s.error ? <Note>{s.error}</Note> : <Skeleton kind="list" />}</>
  const rows: [string, ReactNode, string, string][] = [
    ['Address', <code>{s.data.public_url}</code>, 'ELMU_PUBLIC_URL', `The address in every link ${NAME} makes, and the one company sign-in sends people back to.`],
    ['Behind a reverse proxy', s.data.behind_proxy ? 'Yes' : 'No', 'ELMU_TRUST_PROXY', `Set it when a proxy such as Caddy or nginx passes visitors on, so ${NAME} sees their own addresses.`],
    ['Version', s.data.version, '', 'Run the install command again to update.'],
  ]
  return <>{head}
    <dl className={css.server}>{rows.map(([k, v, env, help]) => <div key={k}><dt>{k}</dt><dd><span>{v}</span><small>{help}</small></dd><dd className={css.env}>{env && <code>{env}</code>}</dd></div>)}</dl>
    <p className={`muted ${css.note}`}>To change them, edit the <code>.env</code> file next to <code>compose.yaml</code>, then run the install command again or <code>docker compose up -d</code>.</p>
  </>
}

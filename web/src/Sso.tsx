import { NAME } from './brand'
import { useEffect, useState, type ReactNode } from 'react'
import { api } from './api'
import { SsoLogo, type SsoKind } from './ssoBrands'
import { Button, Chip, ConfirmButton, Copy, Field, Icon, Link, Note, Pick, Skeleton, Switch, go, useAction, useLoad } from './ui'
import css from './Sso.module.css'

export type Provider = { kind: SsoKind; issuer: string; client_id: string; label: string; domains: string[]; role: 'member' | 'viewer'; active: boolean }
export type SsoData = { redirect: string; admin_passwords_only: boolean; people: Record<SsoKind, number>; providers: Provider[] }
type Step = { step: 'issuer' | 'keys' | 'client'; ok: boolean | null; say: string }
type Trial = { ok: true; email: string; then: string } | { ok: false; error: string }
/** What the provider's issuer is built from: fixed for Google, a tenant for Microsoft, a domain for Okta. */
type Place = 'fixed' | 'tenant' | 'domain' | 'issuer'

const ext = (href: string, text: string) => <a href={href} target="_blank" rel="noopener noreferrer">{text} <Icon name="external" size={12} /></a>

/** For each provider: what it is, where Elmu is registered, and what to copy back. */
const GUIDES: Record<SsoKind, { title: string; sub: string; place: Place; label: string; open?: [string, string]; steps: (redirect: ReactNode) => ReactNode[] }> = {
  google: {
    title: 'Google', sub: 'Google Workspace accounts', place: 'fixed', label: 'Google',
    open: ['https://console.cloud.google.com/apis/credentials', 'Open Google Cloud console'],
    steps: (redirect) => [
      <>In Google Cloud console, open {ext('https://console.cloud.google.com/apis/credentials', 'APIs and services, then Credentials')}. Pick your company’s project, or make one called {NAME}.</>,
      <>If Google asks you to set up the OAuth consent screen first, choose <b>Internal</b>, so only people in your Google Workspace can use it.</>,
      <>Choose <b>Create credentials</b>, then <b>OAuth client ID</b>. For the application type choose <b>Web application</b>, and name it {NAME}.</>,
      <>Under <b>Authorized redirect URIs</b>, choose Add URI and paste this address: {redirect}</>,
      <>Choose <b>Create</b>. Google shows the <b>Client ID</b> and <b>Client secret</b>: paste them below.</>,
    ],
  },
  microsoft: {
    title: 'Microsoft', sub: 'Microsoft Entra ID, formerly Azure AD', place: 'tenant', label: 'Microsoft',
    open: ['https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade', 'Open Microsoft Entra admin center'],
    steps: (redirect) => [
      <>In the {ext('https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade', 'Microsoft Entra admin center')}, open <b>App registrations</b> and choose <b>New registration</b>.</>,
      <>Name it {NAME}. Under supported account types, choose <b>Accounts in this organizational directory only</b>.</>,
      <>Under <b>Redirect URI</b>, choose the platform <b>Web</b> and paste this address: {redirect} Then choose <b>Register</b>.</>,
      <>On the app’s <b>Overview</b>, copy the <b>Application (client) ID</b> and the <b>Directory (tenant) ID</b>.</>,
      <>Open <b>Certificates and secrets</b>, choose <b>New client secret</b>, and copy its <b>Value</b>, not its Secret ID. Microsoft shows it only once.</>,
    ],
  },
  okta: {
    title: 'Okta', sub: 'Okta Workforce Identity', place: 'domain', label: 'Okta',
    steps: (redirect) => [
      <>In the Okta Admin Console, open <b>Applications</b>, then <b>Applications</b>, and choose <b>Create App Integration</b>.</>,
      <>Choose <b>OIDC - OpenID Connect</b>, then <b>Web Application</b>.</>,
      <>Name it {NAME}. Under <b>Sign-in redirect URIs</b>, paste this address: {redirect} Keep the grant type <b>Authorization Code</b>.</>,
      <>Under <b>Assignments</b>, choose who may use {NAME}: everyone, or some groups. Then save.</>,
      <>On the <b>General</b> tab, copy the <b>Client ID</b> and <b>Client secret</b>. Your Okta domain, such as acme.okta.com, is in the menu under your name.</>,
    ],
  },
  other: {
    title: 'Other', sub: 'Keycloak, Authentik, Auth0, Zitadel and others', place: 'issuer', label: '',
    steps: (redirect) => [
      <>In your sign-in service, add an <b>OpenID Connect</b> client or app of the <b>web</b> or <b>confidential</b> kind, using the <b>authorization code</b> flow.</>,
      <>Set its redirect or callback address to this: {redirect}</>,
      <>Allow the scopes <b>openid</b>, <b>email</b> and <b>profile</b>.</>,
      <>Make sure people cannot change their own email address there without confirming it. {NAME} finds their account by that address.</>,
      <>Copy its <b>client ID</b> and <b>client secret</b>, and its <b>issuer</b>: the address that comes before /.well-known/openid-configuration. In Keycloak that looks like https://sso.acme.com/realms/main.</>,
    ],
  },
}

/** The issuer, from what the admin typed for this provider. */
function issuerOf(kind: SsoKind, place: string) {
  const v = place.trim().replace(/\/+$/, '')
  if (kind === 'google') return 'https://accounts.google.com'
  if (kind === 'microsoft') return v ? `https://login.microsoftonline.com/${v}/v2.0` : ''
  if (kind === 'okta') return !v ? '' : /^https?:\/\//.test(v) ? v : `https://${v}`
  return v
}
/** What the admin typed, from a saved issuer. */
function placeOf(kind: SsoKind, issuer: string) {
  if (kind === 'microsoft') return issuer.match(/microsoftonline\.com\/([^/]+)\/v2\.0/)?.[1] ?? ''
  if (kind === 'okta') return issuer.replace(/^https:\/\//, '')
  return kind === 'google' ? '' : issuer
}

const KINDS: SsoKind[] = ['google', 'microsoft', 'okta', 'other']
const nameOf = (k: SsoKind) => k === 'other' ? 'Other provider' : GUIDES[k].title
const joining = (s: Provider) => s.domains.length ? `Anyone with an email at ${s.domains.join(', ')} can join as a ${s.role}.` : 'Only people you invite or add can join.'
const people = (n: number) => n === 0 ? 'No one has signed in with it yet' : n === 1 ? '1 person has signed in with it' : `${n} people have signed in with it`
export const activeOf = (d?: SsoData) => d?.providers.find((p) => p.active)

/** On the People page: which provider people sign in with, and a way to the page that sets it up. */
export function CompanySignIn() {
  const data = useLoad(() => api<SsoData>('/sso'), 'sso')
  if (!data.data) return data.error ? <Note>{data.error}</Note> : null
  const s = activeOf(data.data)
  return <div className={css.bar}>
    <span className={css.mark} aria-hidden>{s ? <SsoLogo kind={s.kind} size={18} /> : <Icon name="lock" />}</span>
    <div className="grow"><b>Company sign-in {s ? <Chip tone="green">{nameOf(s.kind)}</Chip> : <Chip tone="plain">Off</Chip>}</b>
      <small>{s ? `People sign in with ${s.label}. ${joining(s)}${data.data.admin_passwords_only ? ' Only admins use passwords.' : ''}`
        : `Let people sign in with their Google, Microsoft, Okta or other company account, instead of a password for ${NAME}.`}</small></div>
    <Link to="/settings/sign-in" className="btn plain">{s ? 'Manage in Settings' : 'Set up in Settings'}</Link>
  </div>
}

/** Results of trying the settings in another window, which tells this page when it is done. */
function useTrial() {
  const [result, setResult] = useState<Trial>()
  useEffect(() => {
    const channel = 'BroadcastChannel' in window ? new BroadcastChannel('elmu-sso-test') : undefined
    if (channel) channel.onmessage = (e: MessageEvent<Trial>) => setResult(e.data)
    const on = (e: MessageEvent) => { if (e.origin === location.origin && e.data?.elmuSsoTest) setResult(e.data.elmuSsoTest as Trial) }
    addEventListener('message', on)
    return () => { channel?.close(); removeEventListener('message', on) }
  }, [])
  return [result, setResult] as const
}

/** Settings, then Sign-in: every provider, or one provider's set-up. */
export function SignInPage({ back, kind }: { back: ReactNode; kind?: string }) {
  const data = useLoad(() => api<SsoData>('/sso'), 'sso')
  if (data.error) return <Note>{data.error}</Note>
  if (!data.data) return <Skeleton kind="page" />
  const k = KINDS.find((x) => x === kind)
  if (kind && !k) return <><header><div>{back}<h1>Sign-in</h1></div></header><Note>{NAME} does not know that provider.</Note></>
  return k ? <ProviderPage key={k} kind={k} data={data.data} reload={data.load} />
    : <Providers back={back} data={data.data} reload={data.load} />
}

function Providers({ back, data, reload }: { back: ReactNode; data: SsoData; reload: () => Promise<void> }) {
  const act = useAction()
  const [said, setSaid] = useState('')
  const active = activeOf(data)
  const use = (kind: SsoKind | null, done: string) => act.run(async () => { setSaid(''); await api('/sso/active', { kind }, 'PUT'); await reload(); setSaid(done) })
  return <>
    <header><div>{back}<h1>Sign-in</h1>
      <p className="muted">How people sign in to {NAME}. Set up the providers you have, then choose the one people use. {NAME} never sees their company password.</p></div></header>
    <div className={css.flow}>
      <section className={css.panel} aria-labelledby="sso-company">
        <div><h2 id="sso-company">Company sign-in</h2>
          <p className={`muted ${css.small}`}>{active ? `People sign in with ${nameOf(active.kind)}. Only one provider is in use at a time.` : 'Off. People sign in with a password. Set up a provider, then use it.'}</p></div>
        <Note>{act.error}</Note><Note tone="good">{said}</Note>
        <ul className={css.list} aria-label="Providers">
          {KINDS.map((k) => {
            const p = data.providers.find((x) => x.kind === k)
            const n = data.people[k] ?? 0
            return <li key={k} className={p?.active ? css.on : undefined}>
              <Link to={`/settings/sign-in/${k}`} className={css.item} aria-label={`${nameOf(k)}: ${p ? (p.active ? 'in use' : 'set up') : 'not set up'}`}>
                <span className={css.big} aria-hidden><SsoLogo kind={k} size={24} /></span>
                <span className="grow"><b>{nameOf(k)} {p?.active ? <Chip tone="green">In use</Chip> : p ? <Chip tone="plain">Set up</Chip> : <Chip tone="plain">Not set up</Chip>}</b>
                  <small>{p ? <>Button: Continue with {p.label} · {people(n)}</> : <>{GUIDES[k].sub}{n ? ` · ${people(n)}` : ''}</>}</small></span>
              </Link>
              <span className={css.acts}>
                {p?.active ? <ConfirmButton ask={`Stop using ${nameOf(k)}`} busy={act.busy} onConfirm={() => use(null, `Company sign-in is off. Everyone signs in with a password.`)}>Stop using</ConfirmButton>
                  : p ? <Button kind="plain" busy={act.busy} onClick={() => use(k, `People now sign in with ${nameOf(k)}.`)}>{active ? `Switch to ${nameOf(k)}` : 'Use this'}</Button>
                  : null}
                <Link to={`/settings/sign-in/${k}`} className="btn text">{p ? 'Edit' : 'Set up'}<span className={css.go} aria-hidden><Icon name="chev" size={14} /></span></Link>
              </span>
            </li>
          })}
        </ul>
        {active && <p className={`muted ${css.small}`}>When you switch, people sign in with the new provider next time, and {NAME} finds their account by email. Accounts linked to the old one stay linked, so you can switch back.</p>}
      </section>

      <section className={css.panel} aria-labelledby="sso-passwords">
        <h2 id="sso-passwords">Passwords</h2>
        <PasswordsSwitch on={data.admin_passwords_only} label={active?.label} reload={reload} />
      </section>
    </div>
  </>
}

function PasswordsSwitch({ on: saved, label, reload }: { on: boolean; label?: string; reload: () => Promise<void> }) {
  const act = useAction()
  const [on, setOn] = useState(saved)
  const flip = (v: boolean) => { setOn(v); act.run(async () => { try { await api('/sso/passwords', { admin_passwords_only: v }, 'PUT'); await reload() } catch (e) { setOn(!v); throw e } }) }
  return <div className="stack">
    <Switch on={on} label="Only admins use passwords" onChange={flip}>
      <b>Only admins use passwords</b><small className="muted"> {label ? `Everyone else must use ${label}.` : 'Applies once company sign-in is on.'} Admins keep theirs, in case the provider is down.</small></Switch>
    <Note>{act.error}</Note>
  </div>
}

function ProviderPage({ kind, data, reload }: { kind: SsoKind; data: SsoData; reload: () => Promise<void> }) {
  const saved = data.providers.find((p) => p.kind === kind)
  const other = activeOf(data)
  const g = GUIDES[kind]
  const [place, setPlace] = useState(saved ? placeOf(kind, saved.issuer) : '')
  const [clientId, setClientId] = useState(saved?.client_id ?? '')
  const [secret, setSecret] = useState('')
  const [label, setLabel] = useState(saved?.label ?? g.label)
  const [open, setOpen] = useState(!!saved?.domains.length)
  const [domains, setDomains] = useState(saved?.domains.join(', ') ?? '')
  const [role, setRole] = useState<'member' | 'viewer'>(saved?.role ?? 'member')
  const [steps, setSteps] = useState<Step[]>()
  const [said, setSaid] = useState('')
  const [result, setResult] = useTrial()
  const act = useAction()
  const check = useAction()
  const issuer = issuerOf(kind, place)
  // The saved secret is only kept for the provider it was entered for.
  const sameClient = !!saved && saved.client_id === clientId.trim() && saved.issuer.replace(/\/+$/, '') === issuer.replace(/\/+$/, '')
  const draft = { kind, issuer, client_id: clientId, secret, domains: open ? domains : '', role }
  const filled = !!issuer && !!clientId.trim() && (!!secret || sameClient)
  const ready = filled && !!label.trim() && (!open || !!domains.trim())
  const changed = () => { setSteps(undefined); setResult(undefined); setSaid('') }
  const redirect = <span className={`row ${css.redirect}`}><code className="mono cut">{data.redirect}</code><Copy text={data.redirect} /></span>
  const save = (activate: boolean) => act.run(async () => {
    setSaid('')
    await api(`/sso/providers/${kind}`, { issuer, client_id: clientId, secret, label, domains: open ? domains : '', role, activate }, 'PUT')
    setSecret(''); await reload()
    setSaid(activate ? `Saved. People now sign in with ${nameOf(kind)}.` : 'Saved.')
  })
  const who = kind === 'other' ? 'your provider' : g.title
  const inUse = !!saved?.active

  return <>
    <header><div>
      <div className="row"><Link to="/settings" className={css.crumb}><Icon name="chev" size={14} />Settings</Link><span className="muted">/</span><Link to="/settings/sign-in" className={css.crumb}>Sign-in</Link></div>
      <h1 className={css.title}><span className={css.big} aria-hidden><SsoLogo kind={kind} size={26} /></span>{nameOf(kind)}
        {inUse ? <Chip tone="green">In use</Chip> : saved ? <Chip tone="plain">Set up</Chip> : <Chip tone="plain">Not set up</Chip>}</h1>
      <p className="muted">{g.sub}. {inUse ? 'People sign in with it now.' : other ? `People sign in with ${nameOf(other.kind)} now. You can set this one up and switch when it is ready.` : 'Set it up, try it, then use it.'}</p>
    </div></header>
    <div className={css.flow}>
      <section className={css.panel} aria-labelledby="sso-1">
        <h2 id="sso-1"><span className={css.num}>1</span>Register {NAME} {kind === 'other' ? 'with your sign-in service' : `at ${g.title}`}</h2>
        <ol className={css.guide}>{g.steps(redirect).map((step, i) => <li key={i}>{step}</li>)}</ol>
        {g.open && <div><a className="btn plain" href={g.open[0]} target="_blank" rel="noopener noreferrer"><SsoLogo kind={kind} size={16} />{g.open[1]}<Icon name="external" size={13} /></a></div>}
      </section>

      <section className={css.panel} aria-labelledby="sso-2">
        <h2 id="sso-2"><span className={css.num}>2</span>Paste what {kind === 'other' ? 'it' : g.title} gave you</h2>
        <div className="stack">
          {g.place === 'tenant' && <Field label="Directory (tenant) ID" mono autoComplete="off" placeholder="e.g. 72f988bf-86f1-41af-91ab-2d7cd011db47" value={place} onValue={(v) => { setPlace(v); changed() }} />}
          {g.place === 'domain' && <Field label="Okta domain" mono autoComplete="off" placeholder="e.g. acme.okta.com" value={place} onValue={(v) => { setPlace(v); changed() }}
            help="With a custom authorization server, paste its whole issuer, such as https://acme.okta.com/oauth2/default." />}
          {g.place === 'issuer' && <Field label="Issuer" mono autoComplete="off" placeholder="e.g. https://sso.acme.com/realms/main" value={place} onValue={(v) => { setPlace(v); changed() }} />}
          <Field label="Client ID" mono autoComplete="off" value={clientId} onValue={(v) => { setClientId(v); changed() }} />
          <Field label="Client secret" type="password" autoComplete="new-password" placeholder={sameClient ? 'Saved. Leave empty to keep it.' : undefined} value={secret}
            onValue={(v) => { setSecret(v); changed() }} help={`Kept encrypted with ${NAME}’s secret key.`} />
          {g.place !== 'fixed' && issuer && <p className={`muted ${css.small}`}>Issuer: <code>{issuer}</code></p>}
          <div className="row"><Button kind="plain" busy={check.busy} disabled={!filled || check.busy}
            onClick={() => check.run(async () => { setSteps((await api<{ steps: Step[] }>('/sso/check', draft)).steps) })}><Icon name="check" />Check these</Button>
            <span className={`muted ${css.small}`}>Checks {who} and the client ID and secret, without signing anyone in.</span></div>
          <Note>{check.error}</Note>
          {steps && <ul className={css.checks} aria-label="Check results">{steps.map((st) => <li key={st.step} className={st.ok ? css.good : st.ok === false ? css.bad : css.unsure}>
            <span aria-hidden><Icon name={st.ok ? 'check' : st.ok === false ? 'x' : 'clock'} size={13} /></span><div><b>{STEP_NAMES[st.step]}</b> {st.say}</div></li>)}</ul>}
        </div>
      </section>

      <section className={css.panel} aria-labelledby="sso-3">
        <h2 id="sso-3"><span className={css.num}>3</span>Who can join</h2>
        <div className="stack">
          <div className="picks two">
            <Pick on={!open} onPick={() => { setOpen(false); setSaid('') }} icon="mail" title="People you invite" sub="Invite them as usual. They join with their company account." />
            <Pick on={open} onPick={() => { setOpen(true); setSaid('') }} icon="people" title="Anyone at your company" sub="People with an email at your domains join on their first sign-in." />
          </div>
          {open && <>
            <Field label="Email domains" placeholder="e.g. company.com, company.co.id" help="Separate several with commas." value={domains} onValue={(v) => { setDomains(v); setSaid('') }} />
            <div className="picks two" role="group" aria-label="They join as">
              <Pick on={role === 'member'} onPick={() => { setRole('member'); setSaid('') }} icon="chat" title="Member" sub="Asks questions once you give them sources." />
              <Pick on={role === 'viewer'} onPick={() => { setRole('viewer'); setSaid('') }} icon="eye" title="Viewer" sub="Opens chats others share. Asks nothing." />
            </div>
          </>}
        </div>
      </section>

      <section className={css.panel} aria-labelledby="sso-4">
        <h2 id="sso-4"><span className={css.num}>4</span>The sign-in button</h2>
        <div className={css.preview}>
          <Field label="Name on the button" maxLength={40} placeholder="e.g. Acme SSO" value={label} onValue={(v) => { setLabel(v); setSaid('') }} />
          <div className={css.sample}><small className="muted">People will see</small>
            <span className="btn sso full" aria-hidden><SsoLogo kind={kind} />Continue with {label.trim() || '…'}</span></div>
        </div>
      </section>

      {saved && <section className={css.panel} aria-labelledby="sso-remove">
        <h2 id="sso-remove">Remove these settings</h2>
        <p className={`muted ${css.small}`}>{inUse ? 'Company sign-in turns off, and people who have no password here need a reset link from you. ' : ''}People who signed in with {nameOf(kind)} keep their accounts.</p>
        <div><ConfirmButton ask={`Remove ${nameOf(kind)}`} busy={act.busy} onConfirm={() => act.run(async () => { await api(`/sso/providers/${kind}`, undefined, 'DELETE'); await reload(); go('/settings/sign-in') })}>Remove…</ConfirmButton></div>
      </section>}

      <div className={`${css.panel} ${css.finish}`}>
        <TrialResult result={result} />
        <Note>{act.error}</Note><Note tone="good">{said}</Note>
        <div className="row">
          <Button kind="plain" disabled={!filled || act.busy} onClick={() => tryIt(act.run, draft, setResult)}><Icon name="play" />Try signing in</Button>
          <span className={`muted grow ${css.small}`}>Opens {who} in a small window. It signs no one in to {NAME}.</span>
          {inUse ? <Button busy={act.busy} disabled={!ready || act.busy} onClick={() => save(false)}>Save</Button> : <>
            <Button kind="plain" busy={act.busy} disabled={!ready || act.busy} onClick={() => save(false)}>Save</Button>
            <Button busy={act.busy} disabled={!ready || act.busy} onClick={() => save(true)}>{other ? `Save and switch to ${nameOf(kind)}` : 'Save and use it'}</Button></>}
        </div>
      </div>
    </div>
  </>
}
/** Opens the provider in a small window, signing in with these settings without saving them. */
function tryIt(run: (f: () => Promise<void>) => Promise<void>, draft: object, clear: (t: undefined) => void) {
  clear(undefined)
  // Opened now, while the click still counts, or the browser blocks it.
  const w = window.open('', 'elmu-sso-test', 'popup,width=520,height=720')
  return run(async () => {
    try {
      const r = await api<{ url: string }>('/sso/test', draft)
      if (w) w.location.href = r.url; else location.href = r.url
    } catch (e) { w?.close(); throw e }
  })
}

const TrialResult = ({ result }: { result?: Trial }) => !result ? null
  : <div className={`${css.result} ${result.ok ? css.good : css.bad} up`} role="status">
    <span aria-hidden><Icon name={result.ok ? 'check' : 'x'} size={14} /></span>
    {result.ok ? <div><b>Signing in works.</b> {result.email} signed in at the provider, and {NAME} checked everything it sent. {result.then} No one was signed in to {NAME}.</div>
      : <div><b>Signing in did not work.</b> {result.error}</div>}
  </div>

const STEP_NAMES: Record<Step['step'], string> = { issuer: 'Provider', keys: 'Signing keys', client: 'Client ID and secret' }


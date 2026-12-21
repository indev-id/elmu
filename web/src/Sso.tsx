import { useEffect, useRef, useState, type FormEvent } from 'react'
import { api } from './api'
import { Button, Chip, ConfirmButton, Copy, Field, Icon, Note, Pick, Switch, useAction, useLoad } from './ui'
import css from './Sso.module.css'

type Saved = { issuer: string; client_id: string; label: string; domains: string[]; role: 'member' | 'viewer'; admin_passwords_only: boolean }
type Data = { redirect: string; settings: Saved | null }
type Kind = 'google' | 'microsoft' | 'okta' | 'other'

/** Where each provider keeps what Elmu needs, so the admin knows where to look. */
const KINDS: Record<Kind, { title: string; label: string; issuer: string; placeholder: string; how: string }> = {
  google: { title: 'Google', label: 'Google', issuer: 'https://accounts.google.com', placeholder: 'https://accounts.google.com',
    how: 'In Google Cloud console, open APIs and services, then Credentials, and create an OAuth client ID of the type Web application.' },
  microsoft: { title: 'Microsoft', label: 'Microsoft', issuer: '', placeholder: 'https://login.microsoftonline.com/<tenant-id>/v2.0',
    how: 'In the Microsoft Entra admin center, register Elmu under App registrations as a Web app, then add a client secret. The issuer has your tenant ID in it.' },
  okta: { title: 'Okta', label: 'Okta', issuer: '', placeholder: 'https://your-company.okta.com',
    how: 'In Okta, open Applications and create an OIDC Web Application.' },
  other: { title: 'Other', label: '', issuer: '', placeholder: 'https://sso.your-company.com/realms/main',
    how: 'Keycloak, Authentik, Auth0, Zitadel and others work too. The issuer is the address that comes before /.well-known/openid-configuration.' },
}
const kindOf = (issuer: string): Kind => issuer.includes('accounts.google.com') ? 'google' : issuer.includes('microsoftonline.com') ? 'microsoft' : /okta(preview)?\.com/.test(issuer) ? 'okta' : 'other'

const joining = (s: Saved) => s.domains.length
  ? `Anyone with an email at ${s.domains.join(', ')} can join as a ${s.role}.`
  : 'Only people you invite or add can join.'

/** On the People page: whether people can sign in with the company's account, and a way to set it up. */
export function CompanySignIn() {
  const data = useLoad(() => api<Data>('/sso'), 'sso')
  const [open, setOpen] = useState(false)
  if (!data.data) return data.error ? <Note>{data.error}</Note> : null
  const s = data.data.settings
  return <>
    <div className={css.bar}>
      <span className={css.icon} aria-hidden><Icon name="shield" /></span>
      <div className="grow"><b>Company sign-in {s ? <Chip tone="green">On</Chip> : <Chip tone="plain">Off</Chip>}</b>
        <small>{s ? `People sign in with ${s.label}. ${joining(s)}${s.admin_passwords_only ? ' Only admins use passwords.' : ''}`
          : 'Let people sign in with their Google, Microsoft, Okta or other company account, instead of a password for Elmu.'}</small></div>
      <Button kind="plain" onClick={() => setOpen(true)}>{s ? 'Change' : 'Set up'}</Button>
    </div>
    {open && <SsoDialog data={data.data} onClose={() => setOpen(false)} onDone={data.load} />}
  </>
}

function SsoDialog({ data, onClose, onDone }: { data: Data; onClose: () => void; onDone: () => Promise<void> }) {
  const box = useRef<HTMLDialogElement>(null)
  const s = data.settings
  const [kind, setKind] = useState<Kind>(s ? kindOf(s.issuer) : 'google')
  const [issuer, setIssuer] = useState(s?.issuer ?? KINDS.google.issuer)
  const [clientId, setClientId] = useState(s?.client_id ?? '')
  const [secret, setSecret] = useState('')
  const [label, setLabel] = useState(s?.label ?? KINDS.google.label)
  const [open, setOpen] = useState(!!s?.domains.length)
  const [domains, setDomains] = useState(s?.domains.join(', ') ?? '')
  const [role, setRole] = useState<'member' | 'viewer'>(s?.role ?? 'member')
  const [adminsOnly, setAdminsOnly] = useState(s?.admin_passwords_only ?? false)
  const act = useAction()
  useEffect(() => { box.current?.showModal() }, [])
  const choose = (k: Kind) => { setKind(k); setIssuer(KINDS[k].issuer); setLabel(KINDS[k].label) }
  const k = KINDS[kind]
  const ready = issuer.trim() && clientId.trim() && label.trim() && (secret || s) && (!open || domains.trim())
  const save = (e: FormEvent) => {
    e.preventDefault()
    if (!ready || act.busy) return
    act.run(async () => {
      await api('/sso', { issuer, client_id: clientId, secret, label, domains: open ? domains : '', role, admin_passwords_only: adminsOnly }, 'PUT')
      await onDone(); box.current?.close()
    })
  }
  const turnOff = () => act.run(async () => { await api('/sso', undefined, 'DELETE'); await onDone(); box.current?.close() })
  return <dialog ref={box} className={`confirm ${css.box}`} aria-labelledby="sso-title" onClose={onClose} onPointerDown={(e) => { if (e.target === box.current && !act.busy) box.current.close() }}>
    <form className="stack" onSubmit={save}>
      <div className="confirm-head"><span className={css.icon} aria-hidden><Icon name="shield" size={16} /></span><h2 id="sso-title">Company sign-in</h2></div>
      <p className="muted">People sign in with their company account through OpenID Connect. Elmu never sees their company password.</p>

      <div className={`picks ${css.kinds}`} role="group" aria-label="Provider">
        {(Object.keys(KINDS) as Kind[]).map((x) => <Pick key={x} on={kind === x} onPick={() => choose(x)} title={KINDS[x].title} sub="" />)}
      </div>

      <ol className={css.steps}>
        <li><div><b>Register Elmu with {k.title === 'Other' ? 'your provider' : k.title}</b><span>{k.how} Give it this redirect address:</span>
          <div className={`row ${css.redirect}`}><code className="mono cut">{data.redirect}</code><Copy text={data.redirect} /></div></div></li>
        <li><div className="stack"><b>Paste what it gives you</b>
          <Field label="Issuer" mono placeholder={k.placeholder} value={issuer} onValue={setIssuer} />
          <Field label="Client ID" mono autoComplete="off" value={clientId} onValue={setClientId} />
          <Field label="Client secret" type="password" autoComplete="new-password" placeholder={s ? 'Saved. Leave empty to keep it.' : undefined} value={secret} onValue={setSecret} help="Kept encrypted with Elmu’s secret key." />
          <Field label="Name on the button" maxLength={40} placeholder="e.g. Google" help={label.trim() ? `The button says “Continue with ${label.trim()}”.` : undefined} value={label} onValue={setLabel} />
        </div></li>
        <li><div className="stack"><b>Who can join</b>
          <div className="picks two">
            <Pick on={!open} onPick={() => setOpen(false)} icon="mail" title="People you invite" sub="Invite them as usual. They join with their company account." />
            <Pick on={open} onPick={() => setOpen(true)} icon="people" title="Anyone at your company" sub="People with an email at your domains join on their first sign-in." />
          </div>
          {open && <>
            <Field label="Email domains" placeholder="e.g. company.com, company.co.id" help="Separate several with commas." value={domains} onValue={setDomains} />
            <div className="picks two" role="group" aria-label="They join as">
              <Pick on={role === 'member'} onPick={() => setRole('member')} icon="chat" title="Member" sub="Asks questions once you give them sources." />
              <Pick on={role === 'viewer'} onPick={() => setRole('viewer')} icon="eye" title="Viewer" sub="Opens chats others share. Asks nothing." />
            </div>
          </>}
          <Switch on={adminsOnly} onChange={setAdminsOnly} label="Only admins use passwords"><b>Only admins use passwords</b><small className="muted"> Everyone else must use {label.trim() || 'company sign-in'}. Admins keep theirs, in case the provider is down.</small></Switch>
        </div></li>
      </ol>

      <Note>{act.error}</Note>
      <div className="row end">
        {s && <span className="grow"><ConfirmButton ask="Turn off company sign-in" busy={act.busy} onConfirm={turnOff}>Turn off…</ConfirmButton></span>}
        <Button kind="text" disabled={act.busy} onClick={() => box.current?.close()}>Cancel</Button>
        <Button type="submit" busy={act.busy} disabled={!ready}>{act.busy ? 'Checking' : s ? 'Save' : 'Turn on'}</Button>
      </div>
      {s && <p className={`muted ${css.small}`}>If you turn it off, people who have no password here need a reset link from you to sign in.</p>}
    </form>
  </dialog>
}

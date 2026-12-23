import { NAME } from './brand'
import { useState, type ReactNode } from 'react'
import { api } from './api'
import { Button, Chip, ConfirmButton, Field, Icon, Note, Pick, Select, Skeleton, useAction, useLoad } from './ui'
import { SsoLogo } from './ssoBrands'
import css from './Settings.module.css'
import own from './Saved.module.css'

type Security = 'tls' | 'starttls' | 'none'
export type Mail = { host: string; port: number; security: Security; user: string; from: string; has_password: boolean }
type Form = { host: string; port: string; security: Security; user: string; from: string; password: string }
type Service = 'google' | 'microsoft' | 'other'
type Server = { host: string; port: string; security: Security }
const HOSTS: Record<Exclude<Service, 'other'>, Server> = { google: { host: 'smtp.gmail.com', port: '465', security: 'tls' }, microsoft: { host: 'smtp.office365.com', port: '587', security: 'starttls' } }
const serviceOf = (host: string): Service => host === HOSTS.google.host ? 'google' : host === HOSTS.microsoft.host ? 'microsoft' : 'other'
const out = (href: string, text: string) => <a href={href} target="_blank" rel="noopener noreferrer">{text}</a>
const STEPS: Record<Service, ReactNode[]> = {
  google: [<>Choose the Google account to send from, and turn on 2-Step Verification for it.</>, <>Open {out('https://myaccount.google.com/apppasswords', 'App passwords')} and create one named “{NAME}”.</>, <>Paste the 16 letters below as the password. The normal password does not work here.</>],
  microsoft: [<>Choose the Microsoft 365 mailbox to send from.</>, <>In the {out('https://admin.microsoft.com', 'admin center')}, open that user, then Mail, then Manage email apps, and tick Authenticated SMTP. Microsoft keeps it off unless an admin allows it.</>, <>Type the mailbox’s address and password below.</>],
  other: [<>Ask your email service for its SMTP details. Amazon SES, Mailgun, Postmark and your own mail server all have them.</>, <>Make sure it lets you send from the address you choose below.</>],
}

/** The mail server scheduled answers go out through. */
export function MailPage({ back }: { back: ReactNode }) {
  const saved = useLoad(() => api<{ mail: Mail | null }>('/mail'), 'mail')
  const [edit, setEdit] = useState<Form>()
  const [picked, setPicked] = useState<Service>()
  const [done, setDone] = useState('')
  const save = useAction()
  const test = useAction()
  const head = <header><div>{back}<h1>Email</h1><p className="muted">Lets {NAME} email people the answers they scheduled. It only writes to people who sign in here.</p></div>
    {saved.data && <Chip tone={saved.data.mail ? 'green' : 'plain'}>{saved.data.mail ? 'On' : 'Not set up'}</Chip>}</header>
  if (!saved.data) return <>{head}{saved.error ? <Note>{saved.error}</Note> : <Skeleton kind="list" />}</>
  const old = saved.data.mail
  const f: Form = edit ?? (old ? { ...old, port: String(old.port), password: '' } : { host: '', port: '587', security: 'starttls', user: '', from: '', password: '' })
  const service = picked ?? (old ? serviceOf(old.host) : undefined)
  const set = (c: Partial<Form>) => { setEdit({ ...f, ...c }); setDone(''); test.setError('') }
  const choose = (s: Service) => { setPicked(s); setDone(''); if (s !== 'other') set(HOSTS[s]); else if (serviceOf(f.host) !== 'other') set({ host: '' }) }
  const body = { host: f.host, port: Number(f.port) || 0, security: f.security, user: f.user, from: f.from || f.user, password: f.password || null }
  const known = service !== 'other'
  const keeps = !!old?.has_password && f.host === old.host && f.user === old.user && Number(f.port) === old.port && f.security === old.security
  return <>{head}
    <section className={`stack ${css.panel}`}><h2>1. Where should it send from?</h2>
      <div className={own.three}>
        <Pick on={service === 'google'} onPick={() => choose('google')} art={<SsoLogo kind="google" />} title="Gmail" sub="Or Google Workspace" />
        <Pick on={service === 'microsoft'} onPick={() => choose('microsoft')} art={<SsoLogo kind="microsoft" />} title="Microsoft 365" sub="Outlook for work" />
        <Pick on={service === 'other'} onPick={() => choose('other')} icon="gear" title="Another service" sub="Any mail server" />
      </div></section>
    {service && <form className="stack" onSubmit={(e) => { e.preventDefault(); save.run(async () => { saved.setData(await api('/mail', body, 'PUT')); setEdit(undefined); setPicked(undefined); setDone('Saved. People can now have scheduled answers emailed to them.') }) }}>
      <section className={`stack ${css.panel}`}><h2>2. Get it ready</h2><ol className={own.steps}>{STEPS[service].map((s, i) => <li key={i}>{s}</li>)}</ol></section>
      <section className={`stack ${css.panel}`}><h2>3. Fill in the details</h2>
        {!known && <div className={own.times}>
          <Field label="Mail server" required value={f.host} onValue={(host) => set({ host })} placeholder="smtp.example.com" spellCheck={false} />
          <Field label="Port" type="number" required min={1} max={65535} value={f.port} onValue={(port) => set({ port })} />
          <Select label="Encryption" value={f.security} onValue={(v) => set({ security: v as Security, port: v === 'tls' ? '465' : v === 'starttls' ? '587' : '25' })} options={[['starttls', 'STARTTLS, usually port 587'], ['tls', 'TLS, usually port 465'], ['none', 'None, private network only']]} />
        </div>}
        <Field label={known ? 'Email address' : 'User name'} type={known ? 'email' : 'text'} required={known} value={f.user} onValue={(user) => set({ user })} autoComplete="off" spellCheck={false} placeholder={known ? 'reports@example.com' : 'Leave empty if the server needs none'} />
        <Field label={service === 'google' ? 'App password' : 'Password'} type="password" value={f.password} onValue={(password) => set({ password })} autoComplete="new-password" placeholder={keeps ? 'Leave empty to keep the saved one' : ''} />
        <Field label="Send from" type="email" required={!known} value={f.from} onValue={(from) => set({ from })} placeholder={known ? f.user || 'The same address' : 'reports@example.com'} help="The address people see the email come from." />
      </section>
      <Note>{save.error || test.error}</Note><Note tone="good">{done}</Note>
      <div className="row"><Button type="submit" busy={save.busy} disabled={!edit || save.busy}>Save</Button>
        <Button kind="plain" busy={test.busy} disabled={!f.host || test.busy} onClick={() => { setDone(''); test.run(async () => setDone(`Sent a test to ${(await api<{ to: string }>('/mail/test', body)).to}. Check that it arrived.`)) }}><Icon name="mail" size={14} />Send me a test</Button>
        {edit && <Button kind="text" onClick={() => { setEdit(undefined); setPicked(undefined); test.setError(''); save.setError('') }}>Cancel</Button>}
        {old && !edit && <ConfirmButton ask="Stop sending email" busy={save.busy} onConfirm={() => save.run(async () => { saved.setData(await api('/mail', undefined, 'DELETE')); setPicked(undefined); setDone('Email is off. Scheduled answers still show up in chats.') })}>Remove…</ConfirmButton>}</div>
    </form>}
    {!service && <Note tone="good">{done}</Note>}
  </>
}

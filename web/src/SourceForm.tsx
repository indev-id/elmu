import { useState, type FormEvent, type ReactNode } from 'react'
import { api, choices, count, type Check, type Inspection, type Kind, type Table } from './api'
import type { BrandDef } from './catalog'
import { guideFor } from './guides'
import { SchemaTree, type Draft } from './SchemaTree'
import { Button, CodeBox, Field, Icon, Note, Select, Tick, useAction } from './ui'
import css from './Sources.module.css'

export const Checks = ({ checks }: { checks: Check[] }) => <ul className="checks">{checks.map((c) =>
  <li key={c.title} className={c.outcome}><span className="dot"><Icon name={c.outcome === 'pass' ? 'check' : c.outcome === 'fail' ? 'x' : 'eye'} size={12} /></span><div><b>{c.title}</b><small>{c.detail}</small></div></li>)}</ul>

/** How to make a login that can only read, for each kind. */
function readOnlyHelp(kind: Kind, db: string): { intro: string; code: string } {
  const d = db || (kind === 'files' ? 'your-bucket' : 'your_database')
  switch (kind) {
    case 'postgres': return { intro: 'Run this once as the database owner, with a password of your own.',
      code: `create role elmu_reader login password 'choose-a-password';\ngrant connect on database "${d}" to elmu_reader;\ngrant usage on schema public to elmu_reader;\ngrant select on all tables in schema public to elmu_reader;` }
    case 'mysql': return { intro: 'Run this once as an admin, with a password of your own.',
      code: `create user 'elmu_reader'@'%' identified by 'choose-a-password';\ngrant select on \`${d}\`.* to 'elmu_reader'@'%';` }
    case 'mongodb': return { intro: 'Run this once in mongosh as an admin. The user lives in the admin database, so keep “admin” as the auth database.',
      code: `use admin\ndb.createUser({\n  user: "elmu_reader",\n  pwd: "choose-a-password",\n  roles: [{ role: "read", db: "${d}" }]\n})` }
    case 'files': return { intro: 'On AWS, give Elmu its own IAM user with only this policy. Other storage has a similar read-only key.',
      code: JSON.stringify({ Version: '2012-10-17', Statement: [
        { Effect: 'Allow', Action: ['s3:ListBucket'], Resource: `arn:aws:s3:::${d}` },
        { Effect: 'Allow', Action: ['s3:GetObject'], Resource: `arn:aws:s3:::${d}/*` }] }, null, 2) }
  }
}

/** `code` and **bold** inside a guide step. */
const Rich = ({ text }: { text: string }) => <>{text.split(/(`[^`]+`|\*\*[^*]+\*\*)/).map((p, i) =>
  p.startsWith('`') ? <code key={i}>{p.slice(1, -1)}</code> : p.startsWith('**') ? <b key={i}>{p.slice(2, -2)}</b> : p)}</>

function Help({ kind, brand, db, titled = true }: { kind: Kind; brand: BrandDef; db: string; titled?: boolean }) {
  const h = readOnlyHelp(kind, db)
  const steps = guideFor(brand.id, kind)
  return <div className="stack tight">
    {steps.length > 0 && <>{titled && <h3>Where to find these details</h3>}
      <ol className="guide">{steps.map((s, i) => <li key={i}><span className={css.gnum}>{i + 1}</span><span><Rich text={s} /></span></li>)}</ol></>}
    {!steps.length && brand.tip && <p className={css.brandtip}><Icon name="spark" size={14} />{brand.tip}</p>}
    {/* Atlas users and most storage keys are made in the provider's console, so the steps above cover them. */}
    {!(brand.id === 'atlas' || (kind === 'files' && !['s3', 's3-other'].includes(brand.id))) && <>
      <h3>{kind === 'files' ? 'A key that can only read' : 'A login that can only read'}</h3>
      <p className="muted">{h.intro}</p>
      <CodeBox text={h.code} /></>}
    {kind === 'files' && <><h3>What Elmu reads</h3><p className="muted">Data files (CSV, TSV, Parquet, JSON and Excel) become tables. Files split by year=2024 folders, or one export a day or month, become one table. PDF, Word and text documents are read for searching. Other files are only listed.</p></>}
    {kind === 'mongodb' && <><h3>How collections are read</h3><p className="muted">Each collection gets one note. Fields are learned from a sample of documents, and those that look private, such as emails and phone numbers, are always masked.</p></>}
  </div>
}

const TLS: Record<Kind, [string, string][]> = {
  postgres: [['prefer', 'When the server offers it'], ['require', 'Always'], ['verify', 'Always, and verify the certificate']],
  mysql: [['prefer', 'When the server offers it'], ['require', 'Always'], ['verify', 'Always, and verify the certificate']],
  mongodb: [['prefer', 'Off'], ['require', 'On'], ['verify', 'On, and verify the certificate']],
  files: [['verify', 'HTTPS'], ['require', 'HTTPS, any certificate'], ['prefer', 'Plain HTTP (private networks only)']],
}

/**
 * Connects a source of one brand: asks what that brand needs, checks the login, then lets the admin
 * choose what to share. `wide` puts the help beside the form; otherwise it folds away below it.
 * `after` sits beside the main button, for Back and Skip in setup.
 */
export function SourceForm({ brand, onSaved, after, wide }: { brand: BrandDef; onSaved: (id: string) => void; after?: ReactNode; wide?: boolean }) {
  const kind = brand.kind as Kind
  const files = kind === 'files'
  const [f, setF] = useState({
    name: '', description: '', host: '', port: String(brand.port ?? (files ? 443 : '')), database: '', user: '', password: '', tls: brand.tls ?? 'prefer',
    srv: brand.srv ?? false, auth_db: 'admin', region: brand.region ?? '', account: brand.account ?? '', prefix: '',
  })
  const [seen, setSeen] = useState<Inspection>()
  const { busy, error, run } = useAction()
  // Any change to the connection needs a new check.
  const on = (k: keyof typeof f) => (v: string | boolean) => { setF({ ...f, [k]: v }); if (k !== 'name') setSeen(undefined) }
  const fixed = files && brand.endpoint
  const host = fixed ? brand.endpoint!(f.region.trim(), f.account.trim()) : f.host
  const port = fixed ? 443 : Number(f.port) || 0
  const connection = { kind, host, port, database: f.database, user: f.user, password: f.password, tls: f.tls, srv: f.srv, auth_db: f.auth_db, region: f.region, prefix: f.prefix }
  const canWrite = seen?.checks.some((c) => c.outcome === 'fail')
  const check = (e: FormEvent) => {
    e.preventDefault()
    run(async () => {
      const r = await api<Inspection>('/sources/check', connection)
      setSeen({ ...r, tables: r.tables.map((t) => ({ ...t, allowed: true })) })
    })
  }
  const explain = async (batch: Table[], signal: AbortSignal) => (await api<{ tables: Draft[] }>('/sources/explain', { connection, tables: choices(batch) }, 'POST', signal)).tables
  const save = () => run(async () => onSaved((await api<{ id: string }>('/sources', { ...connection, brand: brand.id, name: f.name || f.database, description: f.description, tables: choices(seen!.tables) })).id))
  const what = kind === 'mongodb' ? 'collections' : 'tables'

  const fields = <div className="fields">
    <Field wide label="Name people will see" placeholder={files ? 'e.g. Finance exports' : 'e.g. Sales database'} maxLength={80} value={f.name} onValue={on('name')} />
    <Field wide label="What it’s for" placeholder={files ? 'e.g. Monthly exports from finance and marketing: revenue, budgets and ad spend.' : 'e.g. Orders, customers and stock for our online shop, used by sales and finance.'}
      maxLength={300} value={f.description} onValue={on('description')} help="One sentence is enough. The AI reads it to pick the right source for a question." />
    {files ? <>
      {brand.account !== undefined && <Field wide label="Account ID" mono required placeholder="e.g. 4f1c0e2a9b8d7c6e5f4a3b2c1d0e9f8a" value={f.account} onValue={on('account')} help="In Cloudflare, on the R2 overview page" />}
      {fixed && brand.regionHint && <Field label="Region" mono required placeholder={brand.regionHint} value={f.region} onValue={on('region')} />}
      {!fixed && <><Field label="Endpoint" mono required placeholder={brand.hostHint ?? 'e.g. storage.example.com'} value={f.host} onValue={on('host')} help="The host name only, without https://" />
        <Field label="Port" mono required inputMode="numeric" pattern="[0-9]{1,5}" value={f.port} onValue={on('port')} />
        <Field label="Region" mono placeholder="e.g. us-east-1" value={f.region} onValue={on('region')} help="Leave it as is unless the storage asks for one" /></>}
      <Field label="Bucket" mono required placeholder="e.g. company-exports" value={f.database} onValue={on('database')} />
      <Field label="Folder" mono placeholder="e.g. reports/2026/" value={f.prefix} onValue={on('prefix')} help="Optional. Elmu reads only files under it." />
      <Field label="Access key ID" mono required autoComplete="off" placeholder="e.g. AKIAIOSFODNN7EXAMPLE" value={f.user} onValue={on('user')} />
      <Field label="Secret access key" type="password" autoComplete="off" required help="Encrypted before it is stored" value={f.password} onValue={on('password')} />
      {!fixed && <Select label="Connection" value={f.tls} onValue={on('tls')} options={TLS.files} />}
      {fixed && <p className="muted endpoint"><Icon name="globe" size={14} /><span>Connects to <span className="mono">{host}</span></span></p>}
    </> : <>
      <Field label="Host" mono required placeholder={brand.hostHint ?? 'e.g. db.example.com'} value={f.host} onValue={on('host')} help={brand.hostHint ? undefined : 'For a database on this same machine, use host.docker.internal'} />
      {!f.srv && <Field label="Port" mono required inputMode="numeric" pattern="[0-9]{1,5}" value={f.port} onValue={on('port')} />}
      <Field label="Database" mono required placeholder="e.g. shop" value={f.database} onValue={on('database')} />
      <Field label="User" mono required autoComplete="off" placeholder="e.g. elmu_reader" value={f.user} onValue={on('user')} />
      <Field label="Password" type="password" autoComplete="off" help="Encrypted before it is stored" value={f.password} onValue={on('password')} />
      {kind !== 'mongodb' && <Select label="Encryption" value={f.tls} onValue={on('tls')} options={TLS[kind]} />}
    </>}
  </div>
  const more = kind === 'mongodb' && <details className={css.moreopts}><summary>More options</summary><div className="fields">
    <Field label="Auth database" mono value={f.auth_db} onValue={on('auth_db')} help="Where the user was created. Usually admin." />
    {!f.srv && <Select label="TLS" value={f.tls} onValue={on('tls')} options={TLS.mongodb} />}
    {brand.id !== 'atlas' && <div className="field wide"><Tick checked={f.srv} onChange={on('srv')}>Find the servers through DNS, as a <span className="mono">mongodb+srv://</span> address does</Tick></div>}
  </div></details>

  const form = <form className="stack" onSubmit={check}>
    {fields}{more}
    {!wide && <details className={css.guidebox}><summary><Icon name="spark" size={14} />Where to find these details</summary><Help kind={kind} brand={brand} db={f.database} titled={false} /></details>}
    {!seen && <><Note>{error}</Note><div className="row"><Button type="submit" busy={busy}>{busy ? (files ? 'Reading the files' : 'Checking') : 'Check connection'}</Button>{after}</div>
      {busy && files && <small className="muted">Files are downloaded the first time, so this can take a minute.</small>}</>}
  </form>

  return <div className="stack wide-gap">
    {wide ? <div className="connect"><div>{form}</div><aside className="box">{<Help kind={kind} brand={brand} db={f.database} />}</aside></div> : form}
    {seen && <div className="stack wide-gap up">
      <div className="box"><h3>Safety checks</h3><Checks checks={seen.checks} /></div>
      {canWrite ? <Note>Elmu turns down logins that can change data. Make a read-only login as shown, then check again.</Note>
        : !seen.tables.length && !seen.documents ? <Note>{files ? 'No files Elmu can read were found here. It reads CSV, Parquet, JSON, Excel, PDF, Word, PowerPoint and text files. Check the bucket and the folder.' : `This login works but cannot see any ${what}. Let it read the ones you want.`}</Note>
        : !seen.tables.length ? <><div className="box"><h3>Documents</h3><p className="muted">{count(seen.documents ?? 0, 'document')} will be read in the background once you save, so the AI can search what they say. Personal details in them are masked first. You can choose folders on the source's Files tab.</p></div>
          <Note>{error}</Note><div className="row"><Button busy={busy} onClick={save}>Save source</Button>{after}</div></>
        : <><div><h2>What Elmu may read</h2><p className="muted">{kind === 'mongodb'
            ? 'Choose the collections to share and say what each one holds. Fields that look private are always masked.'
            : 'Choose the tables to share and mask private columns. Columns that look personal start out masked; the guess goes by name, so check it. Notes tell the AI what each table and column means.'}</p></div>
          <SchemaTree tables={seen.tables} onChange={(tables) => setSeen({ ...seen, tables })} explain={explain} documents={kind === 'mongodb'} bare={kind === 'mongodb' || files} />
          {!!seen.documents && <p className="muted">There are also {count(seen.documents, 'document')}. They are read in the background once you save, so the AI can search them.</p>}
          <Note>{error}</Note><div className="row"><Button busy={busy} disabled={!seen.tables.some((t) => t.allowed) && !seen.documents} onClick={save}>Save source</Button>{after}</div></>}
    </div>}
  </div>
}

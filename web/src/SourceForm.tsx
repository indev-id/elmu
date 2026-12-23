import { NAME, named } from './brand'
import { useRef, useState, type FormEvent, type ReactNode } from 'react'
import { api, choices, count, type Check, type Inspection, type Kind, type Table } from './api'
import type { BrandDef } from './catalog'
import { guideFor } from './guides'
import { SchemaTree, type Draft } from './SchemaTree'
import { Button, CodeBox, Field, Icon, Note, Select, Tick, useAction } from './ui'
import css from './Sources.module.css'

export const Checks = ({ checks }: { checks: Check[] }) => <ul className="checks">{checks.map((c) =>
  <li key={c.title} className={c.outcome}><span className="dot"><Icon name={c.outcome === 'pass' ? 'check' : c.outcome === 'fail' ? 'x' : 'eye'} size={12} /></span><div><b>{named(c.title)}</b><small>{named(c.detail)}</small></div></li>)}</ul>

/** How to make a login that can only read, for each kind. */
function readOnlyHelp(kind: Kind, db: string, brand: string, user: string): { intro: string; code: string } {
  const d = db || (kind === 'files' ? 'your-bucket' : 'your_database')
  switch (kind) {
    case 'postgres': return { intro: 'Run this once as the database owner, with a password of your own.',
      code: `create role elmu_reader login password 'choose-a-password';\ngrant connect on database "${d}" to elmu_reader;\ngrant usage on schema public to elmu_reader;\ngrant select on all tables in schema public to elmu_reader;` }
    case 'mysql': return { intro: 'Run this once as an admin, with a password of your own.',
      code: `create user 'elmu_reader'@'%' identified by 'choose-a-password';\ngrant select on \`${d}\`.* to 'elmu_reader'@'%';` }
    case 'sqlserver': return brand === 'azure-sql'
      ? { intro: 'Run this once in the database itself, as an admin, with a password of your own.',
        code: `create user elmu_reader with password = 'Choose-a-Passw0rd';\nalter role db_datareader add member elmu_reader;` }
      : { intro: 'Run this once as an admin, with a password of your own.',
        code: `create login elmu_reader with password = 'Choose-a-Passw0rd';\ngo\nuse [${d}];\ngo\ncreate user elmu_reader for login elmu_reader;\nalter role db_datareader add member elmu_reader;` }
    case 'bigquery': {
      const [project, set] = d.includes('.') ? [d.slice(0, d.lastIndexOf('.')), d.slice(d.lastIndexOf('.') + 1)] : [user.match(/@(.+)\.iam\.gserviceaccount\.com$/)?.[1] ?? 'your-project', db || 'your_dataset']
      const who = `elmu-reader@${project}.iam.gserviceaccount.com`
      return { intro: 'The same steps as commands, for Google’s Cloud Shell.',
        code: `gcloud iam service-accounts create elmu-reader --project=${project}\ngcloud projects add-iam-policy-binding ${project} \\\n  --member="serviceAccount:${who}" \\\n  --role=roles/bigquery.jobUser --condition=None\nbq query --project_id=${project} --use_legacy_sql=false \\\n  'grant \`roles/bigquery.dataViewer\` on schema \`${project}.${set}\` to "serviceAccount:${who}"'\ngcloud iam service-accounts keys create elmu-reader.json --iam-account=${who}` }
    }
    case 'mongodb': return { intro: 'Run this once in mongosh as an admin. The user lives in the admin database, so keep “admin” as the auth database.',
      code: `use admin\ndb.createUser({\n  user: "elmu_reader",\n  pwd: "choose-a-password",\n  roles: [{ role: "read", db: "${d}" }]\n})` }
    case 'files': return { intro: `On AWS, give ${NAME} its own IAM user with only this policy. Other storage has a similar read-only key.`,
      code: JSON.stringify({ Version: '2012-10-17', Statement: [
        { Effect: 'Allow', Action: ['s3:ListBucket'], Resource: `arn:aws:s3:::${d}` },
        { Effect: 'Allow', Action: ['s3:GetObject'], Resource: `arn:aws:s3:::${d}/*` }] }, null, 2) }
  }
}

/** `code` and **bold** inside a guide step. */
const Rich = ({ text }: { text: string }) => <>{text.split(/(`[^`]+`|\*\*[^*]+\*\*)/).map((p, i) =>
  p.startsWith('`') ? <code key={i}>{p.slice(1, -1)}</code> : p.startsWith('**') ? <b key={i}>{p.slice(2, -2)}</b> : p)}</>

function Help({ kind, brand, db, user, titled = true }: { kind: Kind; brand: BrandDef; db: string; user: string; titled?: boolean }) {
  const h = readOnlyHelp(kind, db, brand.id, user)
  const steps = guideFor(brand.id, kind)
  return <div className="stack tight">
    {steps.length > 0 && <>{titled && <h3>Where to find these details</h3>}
      <ol className="guide">{steps.map((s, i) => <li key={i}><span className={css.gnum}>{i + 1}</span><span><Rich text={s} /></span></li>)}</ol></>}
    {!steps.length && brand.tip && <p className={css.brandtip}><Icon name="spark" size={14} />{brand.tip}</p>}
    {/* Atlas users and most storage keys are made in the provider's console, so the steps above cover them. */}
    {!(brand.id === 'atlas' || (kind === 'files' && !['s3', 's3-other'].includes(brand.id))) && <>
      <h3>{kind === 'files' ? 'A key that can only read' : kind === 'bigquery' ? 'Or with commands' : 'A login that can only read'}</h3>
      <p className="muted">{h.intro}</p>
      <CodeBox text={h.code} /></>}
    {kind === 'files' && <><h3>What {NAME} reads</h3><p className="muted">Data files (CSV, TSV, Parquet, JSON and Excel) become tables. Files split by year=2024 folders, or one export a day or month, become one table. PDF, Word and text documents are read for searching. Other files are only listed.</p></>}
    {kind === 'bigquery' && <><h3>What a question costs</h3><p className="muted">Google charges for the data each question reads. {NAME} asks for the size first and refuses anything over the limit in Settings, under Data and storage.</p></>}
    {kind === 'mongodb' && <><h3>How collections are read</h3><p className="muted">Each collection gets one note. Fields are learned from a sample of documents, and those that look private, such as emails and phone numbers, are always masked.</p></>}
  </div>
}

const TLS: Record<Kind, [string, string][]> = {
  postgres: [['prefer', 'When the server offers it'], ['require', 'Always'], ['verify', 'Always, and verify the certificate']],
  mysql: [['prefer', 'When the server offers it'], ['require', 'Always'], ['verify', 'Always, and verify the certificate']],
  sqlserver: [['require', 'Always'], ['verify', 'Always, and verify the certificate']],
  bigquery: [['verify', 'HTTPS']],
  mongodb: [['prefer', 'Off'], ['require', 'On'], ['verify', 'On, and verify the certificate']],
  files: [['verify', 'HTTPS'], ['require', 'HTTPS, any certificate'], ['prefer', 'Plain HTTP (private networks only)']],
}

type KeyFile = { type?: string; project_id?: string; client_email?: string; private_key?: string }
const readKey = (text: string): KeyFile | undefined => {
  try { const k = JSON.parse(text) as KeyFile; return k && k.type === 'service_account' && k.client_email && k.private_key ? k : undefined } catch { return undefined }
}

/** A service account's key: the file itself, or its text pasted. Once read, only whose key it is stays on screen. */
function KeyField({ value, onValue }: { value: string; onValue: (text: string, account: string) => void }) {
  const picker = useRef<HTMLInputElement>(null)
  const [wrong, setWrong] = useState(false)
  const key = readKey(value)
  const take = (text: string) => { const k = readKey(text); setWrong(!k && !!text.trim()); onValue(k ? text : '', k?.client_email ?? '') }
  const file = async (f?: File) => { if (f) take(f.size > 20_000 ? '-' : await f.text()) }
  return <div className="field wide" role="group" aria-label="Service account key">
    <div className="labelrow"><label htmlFor="account-key">Service account key</label></div>
    <input ref={picker} type="file" accept=".json,application/json" hidden aria-label="Key file" onChange={(e) => { void file(e.target.files?.[0]); e.target.value = '' }} />
    {key ? <div className={css.keyread}><Icon name="check" size={15} /><span><b>{key.client_email}</b><small>Project {key.project_id}</small></span><button type="button" className="linkish" onClick={() => take('')}>Change</button></div>
      : <div className={css.keydrop} onDragOver={(e) => e.preventDefault()} onDrop={(e) => { e.preventDefault(); void file(e.dataTransfer.files[0]) }}>
        <button type="button" className="btn plain small" onClick={() => picker.current?.click()}><Icon name="file" size={14} />Choose the key file</button>
        <input id="account-key" className="mono" autoComplete="off" spellCheck={false} placeholder="or paste its contents" value="" onChange={(e) => take(e.target.value)} onPaste={(e) => { e.preventDefault(); take(e.clipboardData.getData('text')) }} /></div>}
    <small>{wrong ? <span className={css.keywrong} role="alert">That is not a service account key. It is a JSON file that begins with "type": "service_account".</span> : 'The JSON file from Google Cloud. Encrypted before it is stored.'}</small>
  </div>
}

/**
 * Connects a source of one brand: asks what that brand needs, checks the login, then lets the admin
 * choose what to share. `wide` puts the help beside the form; otherwise it folds away below it.
 * `after` sits beside the main button, for Back and Skip in setup.
 */
export function SourceForm({ brand, onSaved, after, wide }: { brand: BrandDef; onSaved: (id: string) => void; after?: ReactNode; wide?: boolean }) {
  const kind = brand.kind as Kind
  const files = kind === 'files'
  const google = kind === 'bigquery'
  const [f, setF] = useState({
    name: '', description: '', host: '', port: String(brand.port ?? (files ? 443 : '')), database: '', user: '', password: '', tls: brand.tls ?? 'prefer',
    srv: brand.srv ?? false, auth_db: 'admin', region: brand.region ?? '', account: brand.account ?? '', prefix: '',
  })
  const [seen, setSeen] = useState<Inspection>()
  const { busy, error, run } = useAction()
  // Any change to the connection needs a new check. Its name and description are not part of that.
  const on = (k: keyof typeof f) => (v: string | boolean) => { setF({ ...f, [k]: v }); if (k !== 'name' && k !== 'description') setSeen(undefined) }
  const fixed = files && brand.endpoint
  const host = fixed ? brand.endpoint!(f.region.trim(), f.account.trim()) : f.host
  const port = fixed ? 443 : Number(f.port) || 0
  const connection = { kind, host, port, database: f.database, user: f.user, password: f.password, tls: f.tls, srv: f.srv, auth_db: f.auth_db, region: f.region, prefix: f.prefix }
  const needsKey = google && !f.password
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
      <Field label="Folder" mono placeholder="e.g. reports/2026/" value={f.prefix} onValue={on('prefix')} help={`Optional. ${NAME} reads only files under it.`} />
      <Field label="Access key ID" mono required autoComplete="off" placeholder="e.g. AKIAIOSFODNN7EXAMPLE" value={f.user} onValue={on('user')} />
      <Field label="Secret access key" type="password" autoComplete="off" required help="Encrypted before it is stored" value={f.password} onValue={on('password')} />
      {!fixed && <Select label="Connection" value={f.tls} onValue={on('tls')} options={TLS.files} />}
      {fixed && <p className="muted endpoint"><Icon name="globe" size={14} /><span>Connects to <span className="mono">{host}</span></span></p>}
    </> : google ? <>
      <KeyField value={f.password} onValue={(password, user) => { setF({ ...f, password, user }); setSeen(undefined) }} />
      <Field wide label="Dataset" mono required placeholder="e.g. sales" value={f.database} onValue={on('database')} help="For a dataset in another project, put the project first, as in my-project.sales" />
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
    {!wide && <details className={css.guidebox}><summary><Icon name="spark" size={14} />Where to find these details</summary><Help kind={kind} brand={brand} db={f.database} user={f.user} titled={false} /></details>}
    {!seen && <><Note>{error}</Note><div className="row"><Button type="submit" busy={busy} disabled={needsKey}>{busy ? (files ? 'Reading the files' : 'Checking') : 'Check connection'}</Button>{after}</div>
      {busy && files && <small className="muted">Files are downloaded the first time, so this can take a minute.</small>}</>}
  </form>

  return <div className="stack wide-gap">
    {wide ? <div className="connect"><div>{form}</div><aside className="box">{<Help kind={kind} brand={brand} db={f.database} user={f.user} />}</aside></div> : form}
    {seen && <div className="stack wide-gap up">
      <div className="box"><h3>Safety checks</h3><Checks checks={seen.checks} /></div>
      {canWrite ? <Note>{NAME} turns down logins that can change data. Make a read-only login as shown, then check again.</Note>
        : !seen.tables.length && !seen.documents ? <Note>{files ? `No files ${NAME} can read were found here. It reads CSV, Parquet, JSON, Excel, PDF, Word, PowerPoint and text files. Check the bucket and the folder.` : `This login works but cannot see any ${what}. Let it read the ones you want.`}</Note>
        : !seen.tables.length ? <><div className="box"><h3>Documents</h3><p className="muted">{count(seen.documents ?? 0, 'document')} will be read in the background once you save, so the AI can search what they say. Personal details in them are masked first. You can choose folders on the source's Files tab.</p></div>
          <Note>{error}</Note><div className="row"><Button busy={busy} onClick={save}>Save source</Button>{after}</div></>
        : <><div><h2>What {NAME} may read</h2><p className="muted">{kind === 'mongodb'
            ? 'Choose the collections to share and say what each one holds. Fields that look private are always masked.'
            : 'Choose the tables to share and mask private columns. Columns that look personal start out masked; the guess goes by name, so check it. Notes tell the AI what each table and column means.'}</p></div>
          <SchemaTree tables={seen.tables} onChange={(tables) => setSeen({ ...seen, tables })} explain={explain} documents={kind === 'mongodb'} bare={kind === 'mongodb' || files} />
          {!!seen.documents && <p className="muted">There are also {count(seen.documents, 'document')}. They are read in the background once you save, so the AI can search them.</p>}
          <Note>{error}</Note><div className="row"><Button busy={busy} disabled={!seen.tables.some((t) => t.allowed) && !seen.documents} onClick={save}>Save source</Button>{after}</div></>}
    </div>}
  </div>
}

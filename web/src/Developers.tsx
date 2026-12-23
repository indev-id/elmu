import { NAME } from './brand'
import { useEffect, useState, type ReactNode } from 'react'
import { api, type Kind, type User } from './api'
import { SourceLogo } from './catalog'
import claudeLogo from './logos/claude.svg?raw'
import cursorLogo from './logos/cursor.svg?raw'
import openaiLogo from './logos/openai.svg?raw'
import css from './Developers.module.css'
import { Split } from './Login'
import { Drawer, since } from './People'
import { Embeds } from './Embeds'
import { Brand, Button, CodeBox, ConfirmButton, Copy, Icon, Link, Loader, Note, Skeleton, Switch, useAction, useLoad, type IconName } from './ui'

type AppSource = { id: string; kind: Kind; brand: string; name: string; description: string; logo?: string }
type Connection = { id: string; app: string; uri: string; host: string; sources: string[]; created_at: string; last_used_at: string | null; mine: boolean; person: { id: string; name: string; email: string } }
type Apps = { url: string; allowed: boolean; may_connect: boolean; connections: Connection[]; sources: AppSource[] }

/** An app's logo, by the name it gave itself or where it signs in from. Anything else gets its initials. */
function AppLogo({ name, host, size }: { name: string; host?: string; size?: 'big' }) {
  const n = `${name} ${host ?? ''}`.toLowerCase()
  const art = /claude|anthropic/.test(n) ? claudeLogo : /chatgpt|openai/.test(n) ? openaiLogo : /cursor/.test(n) ? cursorLogo : ''
  const cls = `logo ${css.applogo}${size ? ` ${size}` : ''}`
  if (art) return <span className={cls} aria-hidden dangerouslySetInnerHTML={{ __html: art }} />
  const initials = name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]!.toUpperCase()).join('') || 'AI'
  return <span className={`${cls} swatch`} aria-hidden><b>{initials}</b></span>
}

/** Which sources go to an app: a ticked list, with logos and what each is for. */
function SourceChecks({ all, value, onChange }: { all: AppSource[]; value: string[]; onChange: (v: string[]) => void }) {
  const every = all.length > 0 && all.every((s) => value.includes(s.id))
  return <div className="srcpick">
    <div className="srcpickhead"><small>{value.length ? `${value.length} of ${all.length} chosen` : 'Choose at least one'}</small>
      {all.length > 1 && <button type="button" className="linkish" onClick={() => onChange(every ? [] : all.map((s) => s.id))}>{every ? 'Clear all' : 'Choose all'}</button>}</div>
    <ul>{all.map((s) => { const on = value.includes(s.id); return <li key={s.id} className={on ? 'on' : undefined}>
      <label className={css.srccheck}><input type="checkbox" checked={on} onChange={(e) => onChange(e.target.checked ? [...value, s.id] : value.filter((x) => x !== s.id))} />
        <SourceLogo s={s} /><span className="grow"><b>{s.name}</b><small>{s.description || 'No description yet'}</small></span></label>
    </li> })}</ul>
  </div>
}

const PROMISES: [IconName, string, string][] = [
  ['eye', 'Read only', 'It can look things up. It can never change, add or delete data.'],
  ['shield', 'Private stays private', 'Masked columns and your privacy rules apply to every result, before the app sees it.'],
  ['db', 'Only what you pick', 'It reads the sources you choose, and loses any you lose access to.'],
  ['clock', 'On the record', `Every lookup is saved in ${NAME}’s activity log, with the app’s name.`],
]

type Client = { id: string; name: string; logo?: string; icon?: IconName; steps: (url: string) => ReactNode[]; remote?: boolean }
const Code = ({ children }: { children: string }) => <CodeBox text={children} />
const CLIENTS: Client[] = [
  { id: 'claude', name: 'Claude', logo: claudeLogo, remote: true, steps: (url) => [
    <>In Claude on the web or the desktop app, open <b>Settings → Connectors</b> and choose <b>Add custom connector</b>.</>,
    <>Name it <b>{NAME}</b> and paste the server address: <Code>{url}</Code></>,
    <>Choose <b>Connect</b>. {NAME} opens and asks you to approve it and pick sources.</>,
    <>In a chat, turn {NAME} on from the tools menu and ask away. On Team and Enterprise plans an owner adds the connector first.</>,
  ] },
  { id: 'claude-code', name: 'Claude Code', logo: claudeLogo, steps: (url) => [
    <>Add {NAME} in a terminal: <Code>{`claude mcp add --transport http elmu ${url}`}</Code></>,
    <>In Claude Code, type <b>/mcp</b>, pick <b>elmu</b> and choose <b>Authenticate</b>.</>,
    <>Your browser opens {NAME}. Approve it and pick sources, then go back to Claude Code.</>,
  ] },
  { id: 'chatgpt', name: 'ChatGPT', logo: openaiLogo, remote: true, steps: (url) => [
    <>In ChatGPT, open <b>Settings → Apps</b>, then <b>Advanced settings</b>, and turn on <b>Developer mode</b>.</>,
    <>Create a new app, paste the server address and choose <b>OAuth</b> to sign in: <Code>{url}</Code></>,
    <>{NAME} opens and asks you to approve it and pick sources. Developer mode needs a paid plan, and its menus may move.</>,
  ] },
  { id: 'cursor', name: 'Cursor', logo: cursorLogo, steps: (url) => [
    <>Add {NAME} to <b>~/.cursor/mcp.json</b>, or from <b>Settings → MCP</b>: <Code>{JSON.stringify({ mcpServers: { elmu: { url } } }, null, 2)}</Code></>,
    <>Next to elmu, choose <b>Needs login</b>. Approve it in {NAME} and pick sources.</>,
  ] },
  { id: 'vscode', name: 'VS Code', icon: 'code', steps: (url) => [
    <>Run <b>MCP: Add Server</b> from the command palette, choose <b>HTTP</b> and paste the address, or add it to <b>.vscode/mcp.json</b>: <Code>{JSON.stringify({ servers: { elmu: { type: 'http', url } } }, null, 2)}</Code></>,
    <>Start the server when VS Code asks, then approve it in {NAME} and pick sources.</>,
  ] },
  { id: 'other', name: 'Other apps', icon: 'globe', steps: (url) => [
    <>Any app that speaks MCP over Streamable HTTP with OAuth sign-in can connect. Give it this address: <Code>{url}</Code></>,
    <>It finds how to sign in on its own, registers itself, and opens {NAME} for you to approve. Apps that only take a fixed key can’t connect yet.</>,
  ] },
]

export function Developers({ me, path }: { me: User; path: string }) {
  const admin = me.role === 'admin'
  const embed = admin && path.startsWith('/developers/embed')
  const tabs = <div className="tabs pagetabs" role="tablist" aria-label="Developer tools">
    <Link to="/developers" role="tab" aria-selected={!embed}><Icon name="link" size={14} />MCP</Link>
    {admin ? <Link to="/developers/embed" role="tab" aria-selected={embed}><Icon name="chat" size={14} />Chat embed</Link>
      : <button type="button" role="tab" aria-selected={false} aria-disabled title="Admins set up chat widgets" className="soon"><Icon name="chat" size={14} />Chat embed</button>}
  </div>
  const head = <header><div><h1>Developers</h1><p className="muted">Ways to use {NAME} from other tools and websites. Each one checks who is asking and what they may read, the same as {NAME}’s own chat.</p></div></header>
  if (embed) return <>{path.split('/').length <= 3 && <>{head}{tabs}</>}<Embeds path={path} /></>
  return <Mcp me={me} head={head} tabs={tabs} />
}

function Mcp({ me, head, tabs }: { me: User; head: ReactNode; tabs: ReactNode }) {
  const admin = me.role === 'admin'
  const apps = useLoad(() => api<Apps>('/apps'), 'apps')
  const [client, setClient] = useState('claude')
  const [editing, setEditing] = useState<Connection>()
  const act = useAction()
  if (!apps.data) return <>{apps.error ? <Note>{apps.error}</Note> : <Skeleton kind="page" />}</>
  const { url, allowed, connections, sources } = apps.data
  const local = /^http:\/\/|\/\/(localhost|127\.|\[::1\])/.test(url)
  const mine = connections.filter((c) => c.mine)
  const others = connections.filter((c) => !c.mine)
  const picked = CLIENTS.find((c) => c.id === client)!
  const disconnect = (c: Connection) => act.run(async () => { await api(`/apps/${c.id}`, undefined, 'DELETE'); await apps.load() })

  return <>
    {head}
    {tabs}

    <section className={css.devhero}>
      <div className={css.devflow} aria-hidden><AppLogo name="Claude" size="big" /><span className={css.devline} /><span className={`logo big ${css.elmumark}`}><Brand art="mark" size={22} /></span><span className={css.devline} /><span className="logo big plainicon"><Icon name="db" size={20} /></span></div>
      <div className="stack tight">
        <h2>Ask your data from Claude and other AI apps</h2>
        <p className="muted">Connect any app that supports MCP. It looks things up as you, in only the sources you pick. The app’s own AI does the thinking, so your AI engine here isn’t used and its key isn’t charged.</p>
      </div>
      <div className={css.urlbox}><Icon name="globe" size={15} /><code>{url}</code><Copy text={url} label="Copy address" /></div>
      {!allowed && <p className="hintbox warn"><Icon name="lock" size={15} />{admin ? 'Connecting AI apps is turned off for this workspace. Turn it on under Workspace settings below.' : 'An admin has turned off connecting AI apps in this workspace.'}</p>}
    </section>

    <section className={css.devsection}>
      <div><h3>Connect an app</h3><p className="muted">Pick the app you use. You approve it in {NAME}, and can disconnect it here at any time.</p></div>
      <div className={css.clientpick} role="tablist" aria-label="App">{CLIENTS.map((c) => <button key={c.id} type="button" role="tab" aria-selected={client === c.id} onClick={() => setClient(c.id)}>
        {c.logo ? <span className="logo" aria-hidden dangerouslySetInnerHTML={{ __html: c.logo }} /> : <span className="logo plainicon" aria-hidden><Icon name={c.icon ?? 'code'} size={16} /></span>}{c.name}</button>)}</div>
      {picked.remote && local && <p className="hintbox warn"><Icon name="globe" size={15} /><span>{picked.name} connects from its own servers, so it can’t reach {NAME} at <b>{url.replace(/\/mcp$/, '')}</b>. Put {NAME} on a public https address and set ELMU_PUBLIC_URL to it, or try Claude Code, Cursor or VS Code on this computer.</span></p>}
      <ol className={css.appsteps}>{picked.steps(url).map((s, i) => <li key={i}><span className={css.stepno}>{i + 1}</span><div>{s}</div></li>)}</ol>
    </section>

    <section className={css.devsection}>
      <div><h3>Your connected apps</h3><p className="muted">Apps you approved, and the sources each one can read.</p></div>
      {mine.length ? <ul className={css.appconns}>{mine.map((c) => <ConnectionRow key={c.id} c={c} all={sources}>
        <Button kind="plain" className="btn plain small" onClick={() => setEditing(c)}>Change sources</Button>
        <ConfirmButton ask="Disconnect" busy={act.busy} onConfirm={() => disconnect(c)}>Disconnect</ConfirmButton>
      </ConnectionRow>)}</ul>
        : <div className={css.emptybox}><Icon name="link" size={18} /><p><b>No apps yet.</b> Connect one above. {NAME} asks you to approve it and choose its sources.</p></div>}
      <Note>{act.error}</Note>
    </section>

    <section className={css.devsection}>
      <div><h3>What a connected app can do</h3></div>
      <ul className={css.promises}>{PROMISES.map(([icon, title, sub]) => <li key={title}><Icon name={icon} size={17} /><b>{title}</b><span>{sub}</span></li>)}</ul>
      <p className="muted small">The app writes its own lookups, so unlike {NAME}’s chat it may show them to you. Its answers come from its own AI, under its own provider’s terms.</p>
    </section>

    {admin && <section className={css.devsection}>
      <div><h3>Workspace settings</h3><p className="muted">For admins only.</p></div>
      <div className={css.setrow}><span className="grow"><b>Let people connect AI apps</b><small>Admins and members can connect apps to their own sources. Viewers never can. Turning this off stops every connected app at once.</small></span>
        <Switch on={allowed} label="Let people connect AI apps" busy={act.busy} onChange={(v) => act.run(async () => { await api('/apps/allowed', { allowed: v }, 'PUT'); await apps.load() })} /></div>
      <div><h4 className={css.subhead}>Everyone else’s connections</h4>
        {others.length ? <ul className={css.appconns}>{others.map((c) => <ConnectionRow key={c.id} c={c} all={sources} person>
          <ConfirmButton ask="Disconnect" busy={act.busy} onConfirm={() => disconnect(c)}>Disconnect</ConfirmButton></ConnectionRow>)}</ul>
          : <p className="muted small">Nobody else has connected an app.</p>}</div>
    </section>}

    {editing && <Drawer label={`Sources for ${editing.app}`} onClose={() => setEditing(undefined)}>
      <EditSources c={editing} all={sources} done={async () => { await apps.load(); setEditing(undefined) }} />
    </Drawer>}
  </>
}

function ConnectionRow({ c, all, person, children }: { c: Connection; all: AppSource[]; person?: boolean; children: ReactNode }) {
  const mine = all.filter((s) => c.sources.includes(s.id))
  return <li className={css.appconn}>
    <AppLogo name={c.app} host={c.host} />
    <span className={`grow ${css.conninfo}`}><b>{c.app}{c.host && <small className={css.hostword}>{c.host === 'localhost' ? 'on a computer' : c.host}</small>}</b>
      <small>{person ? `${c.person.name} · ` : ''}Connected {since(c.created_at)} · {c.last_used_at ? `Last used ${since(c.last_used_at)}` : 'Not used yet'}</small></span>
    {person ? <span className="muted small">{c.sources.length} {c.sources.length === 1 ? 'source' : 'sources'}</span>
      : <span className="srcstack" title={mine.map((s) => s.name).join(', ')}>{mine.slice(0, 3).map((s) => <SourceLogo key={s.id} s={s} />)}
        <span>{mine.length === 0 ? 'No sources left' : mine.length === 1 ? mine[0]!.name : `${mine.length} sources`}</span></span>}
    <span className={`row ${css.connacts}`}>{children}</span>
  </li>
}

function EditSources({ c, all, done }: { c: Connection; all: AppSource[]; done: () => Promise<void> }) {
  const [value, setValue] = useState(c.sources.filter((id) => all.some((s) => s.id === id)))
  const act = useAction()
  return <div className="stack">
    <div className="dhead"><AppLogo name={c.app} host={c.host} size="big" /><div className="grow"><h2>{c.app}</h2><p className="muted">Choose what it can read. The change applies to its next lookup.</p></div></div>
    {all.length ? <SourceChecks all={all} value={value} onChange={setValue} /> : <p className="hintbox"><Icon name="db" size={15} />You have no sources to share right now.</p>}
    <Note>{act.error}</Note>
    <div className="row end"><Button busy={act.busy} disabled={!value.length} onClick={() => act.run(async () => { await api(`/apps/${c.id}`, { sources: value }, 'PATCH'); await done() })}>Save sources</Button></div>
  </div>
}

type Open = { app: { name: string; uri: string; host: string }; sources: AppSource[]; chosen: string[]; blocked: string | null }

/** The page an AI app sends a person to: approve it, and choose the sources it may read. */
export function Authorize({ user, workspace, signedOut }: { user: User; workspace: string | null; signedOut: () => Promise<void> }) {
  const [params] = useState(() => {
    const q = new URLSearchParams(location.search)
    const get = (k: string) => q.get(k) ?? undefined
    return { client_id: get('client_id') ?? '', redirect_uri: get('redirect_uri'), response_type: get('response_type') ?? '', code_challenge: get('code_challenge') ?? '', code_challenge_method: get('code_challenge_method') ?? '', state: get('state') }
  })
  const [info, setInfo] = useState<Open>()
  const [failed, setFailed] = useState('')
  const [chosen, setChosen] = useState<string[]>([])
  const [leaving, setLeaving] = useState('')
  const act = useAction()
  useEffect(() => {
    api<Open>('/oauth/request', params).then((o) => {
      setInfo(o)
      // Connecting again starts from the sources picked last time.
      const before = o.chosen.filter((id) => o.sources.some((s) => s.id === id))
      setChosen(before.length ? before : o.sources.length === 1 ? [o.sources[0]!.id] : [])
    }, (e: Error) => setFailed(e.message))
  }, [params])
  const send = (path: string, body: object, word: string) => act.run(async () => {
    const r = await api<{ redirect: string }>(path, { ...params, ...body })
    setLeaving(word)
    location.assign(r.redirect)
  })

  const side = info ? <div className={`glass pitch ${css.connectside}`}><div className={css.devflow} aria-hidden><AppLogo name={info.app.name} host={info.app.host} size="big" /><span className={css.devline} /><span className={`logo big ${css.elmumark}`}><Brand art="mark" size={22} /></span></div>
    <p className="big">Your data, in {info.app.name}.</p><p>It reads only what you pick, and only ever reads. Private values stay masked.</p></div> : undefined
  if (failed) return <Split><div className="pane up"><div className="lead"><h1>This link didn’t work</h1><p className="muted">{failed}</p></div><a className="btn plain" href="/">Go to {NAME}</a></div></Split>
  if (!info) return <Loader />
  const back = info.app.host === 'localhost' ? 'the app on your computer' : info.app.host
  if (leaving) return <Split side={side}><div className="pane up"><div className="lead"><h1>{leaving}</h1><p className="muted">Taking you back to {back}. You can close this tab if nothing happens.</p></div></div></Split>

  return <Split side={side}><div className={`pane up ${css.authpane}`}>
    <div className="lead"><p className="eyebrow">Connect an app</p><h1>{info.app.name} wants to use {workspace ? `${workspace}’s` : 'your'} data</h1>
      <p className="muted">As {user.name} ({user.email}). <button type="button" className="linkish" onClick={() => act.run(async () => { await api('/logout', {}); await signedOut() })}>Not you?</button></p></div>
    <ul className={css.grants}>
      <li><Icon name="check" size={15} />Read the sources you choose, with the notes about them</li>
      <li><Icon name="check" size={15} />Look things up in them as you, with read-only queries</li>
      <li className="no"><Icon name="x" size={15} />Change any data, see masked values, or open other sources</li>
    </ul>
    {info.blocked ? <p className="hintbox warn"><Icon name="lock" size={15} />{info.blocked}</p>
      : info.sources.length ? <div className="stack tight"><h3>Choose sources</h3><SourceChecks all={info.sources} value={chosen} onChange={setChosen} /></div>
      : <p className="hintbox"><Icon name="db" size={15} />You have no sources to share yet. Ask an admin for access to one, then connect again.</p>}
    <Note>{act.error}</Note>
    <div className={`row ${css.authbtns}`}>
      {!info.blocked && info.sources.length > 0 && <Button busy={act.busy} disabled={!chosen.length} onClick={() => send('/oauth/approve', { sources: chosen }, `${info.app.name} is connected`)}>Allow access</Button>}
      <Button kind="plain" disabled={act.busy} onClick={() => send('/oauth/deny', {}, 'Not connected')}>Cancel</Button>
    </div>
    <p className="muted small">{NAME} then sends you back to <b>{back}</b>. Disconnect it any time under Developers. “{info.app.name}” is the name the app gave itself.</p>
  </div></Split>
}

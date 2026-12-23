import { NAME } from './brand'
import { useEffect, useRef, useState } from 'react'
import { api, type Status, type User } from './api'
import { Transcript, type Message } from './Chat'
import { Login } from './Login'
import { Brand, Button, Copy, Copyright, Field, Icon, Link, Loader, Note, Pick, Tick, useAction } from './ui'
import css from './Chat.module.css'

type Mode = 'public' | 'password' | 'members'
type Person = { id: string; name: string; email: string }
type Share = { token: string; mode: Mode; updated_at: string; newer: boolean; members: Person[] }
const when = (iso: string) => new Date(iso).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })

const MODES: [Mode, string, string, 'globe' | 'lock' | 'people'][] = [
  ['public', 'Anyone with the link', 'No sign-in needed.', 'globe'],
  ['password', 'Anyone with the link and a password', 'They type the password once on each device.', 'lock'],
  ['members', 'Only people I choose', `They sign in to ${NAME} and find it under Shared with you.`, 'people'],
]

/** Shares a chat read-only. The link shows the chat as it is now; later messages stay private until the link is updated. */
export function ShareDialog({ chat, me, onClose }: { chat: string; me: User; onClose: () => void }) {
  const box = useRef<HTMLDialogElement>(null)
  const [share, setShare] = useState<Share | null>()
  const [mode, setMode] = useState<Mode>('public')
  const [password, setPassword] = useState('')
  // The password just set, shown once, since it cannot be read back.
  const [made, setMade] = useState('')
  const [picked, setPicked] = useState<Set<string>>(new Set())
  const [people, setPeople] = useState<Person[]>()
  const [find, setFind] = useState('')
  const [done, setDone] = useState('')
  const act = useAction()
  const take = (s: Share | null) => { setShare(s); if (s) { setMode(s.mode); setPicked(new Set(s.members.map((m) => m.id))) } }
  useEffect(() => {
    box.current?.showModal()
    act.run(async () => take((await api<{ share: Share | null }>(`/chats/${chat}/share`)).share))
  }, [chat])
  useEffect(() => { if (mode === 'members' && !people) api<Person[]>('/share/people').then(setPeople, (e: Error) => act.setError(e.message)) }, [mode])

  if (share === undefined) return <dialog ref={box} className={`confirm ${css.sharebox}`} aria-label="Share this chat" onClose={onClose}>{act.error ? <div className="stack"><Note>{act.error}</Note><div className="row end"><Button kind="plain" onClick={() => box.current?.close()}>Close</Button></div></div> : <Loader />}</dialog>
  const link = share ? `${location.origin}/s/${share.token}` : ''
  const sameMembers = !!share && share.members.length === picked.size && share.members.every((m) => picked.has(m.id))
  const changed = !share || share.mode !== mode || (mode === 'password' && !!password) || (mode === 'members' && !sameMembers)
  const save = (refresh = false) => act.run(async () => {
    const r = await api<{ share: Share }>(`/chats/${chat}/share`, { mode, password: mode === 'password' ? password : undefined, members: mode === 'members' ? [...picked] : undefined, refresh }, 'PUT')
    take(r.share); setMade(mode === 'password' ? password : ''); setPassword('')
    setDone(refresh ? 'The link now shows the newest messages.' : share ? 'Saved.' : 'The link is ready to send.')
  })
  const off = () => act.run(async () => { await api(`/chats/${chat}/share`, undefined, 'DELETE'); setShare(null); setDone('The link no longer works.') })
  const q = find.trim().toLowerCase()
  const shown = (people ?? []).filter((p) => !q || p.name.toLowerCase().includes(q) || p.email.toLowerCase().includes(q))
  const flip = (id: string, on: boolean) => { const n = new Set(picked); if (on) n.add(id); else n.delete(id); setPicked(n); setDone('') }
  return <dialog ref={box} className={`confirm ${css.sharebox}`} aria-labelledby="share-title" onClose={onClose} onPointerDown={(e) => { if (e.target === box.current && !act.busy && !password) box.current.close() }}>
    <form method="dialog" className="stack" onSubmit={(e) => { e.preventDefault(); if (changed && !act.busy) save() }}>
      <div className="confirm-head"><span className={css['share-dot']} aria-hidden><Icon name="share" size={16} /></span><h2 id="share-title">Share this chat</h2>
        <button type="button" className={`btn text ${css.closex}`} aria-label="Close" onClick={() => box.current?.close()}><Icon name="x" size={16} /></button></div>

      <fieldset className={css.sharemodes}><legend>Who can open it</legend>
        {MODES.map(([m, title, sub, icon]) => <Pick key={m} on={mode === m} onPick={() => { setMode(m); setDone('') }} title={title} sub={sub} icon={icon} />)}</fieldset>

      {mode === 'password' && <Field label={share?.mode === 'password' ? 'New password' : 'Password'} type="password" generate autoComplete="new-password" value={password} onValue={(v) => { setPassword(v); setMade(''); setDone('') }}
        placeholder={share?.mode === 'password' ? 'Leave empty to keep the current one' : 'At least 8 characters'} help="Send it separately from the link, for example in another app." />}

      {mode === 'password' && made && <div className="row"><code className="mono cut">{made}</code><Copy text={made} label="Copy password" /></div>}

      {mode === 'members' && <div className="stack tight">
        <Field label="People" hideLabel placeholder="Find someone by name or email" value={find} onValue={setFind} />
        {!people ? <Loader /> : people.length === 0 ? <p className="muted small">Nobody else is in this workspace yet. Admins invite people from People and access.</p>
          : <ul className={css.sharepeople}>{shown.map((p) => <li key={p.id}><Tick checked={picked.has(p.id)} onChange={(v) => flip(p.id, v)}><b>{p.name}</b><small>{p.email}</small></Tick></li>)}
            {!shown.length && <li className="muted small">Nobody matches.</li>}</ul>}
        <small className="muted">{picked.size ? `${picked.size} ${picked.size === 1 ? 'person' : 'people'} chosen.` : `Only you, ${me.name.split(' ')[0]}, can open it until you choose someone.`}</small>
      </div>}

      <p className={css.sharewarn}><Icon name="shield" size={15} /><span>Whoever opens it sees the answers, tables and charts in this chat, even from sources they can't use. How {NAME} looked things up stays hidden.</span></p>

      {share && <div className="stack tight">
        <div className={css.linkrow}><input readOnly aria-label="Link" className="mono" value={link} onFocus={(e) => e.currentTarget.select()} /><Copy text={link} label="Copy link" /></div>
        <small className="muted">Shows the chat as it was on {when(share.updated_at)}.
          {share.newer && <> Newer messages are not in it yet. <button type="button" className="linkish" disabled={act.busy} onClick={() => save(true)}>Add them</button></>}</small>
      </div>}

      <Note>{act.error}</Note>
      {done && !act.error && <Note tone="good">{done}</Note>}
      <div className="row end">
        {share && <Button kind="text" className={`btn text ${css['danger-text']} ${css['grow-left']}`} busy={act.busy} onClick={off}>Stop sharing</Button>}
        <Button type="submit" busy={act.busy} disabled={!changed || (mode === 'password' && share?.mode !== 'password' && password.length < 8)}>{share ? 'Save changes' : 'Create link'}</Button>
      </div>
    </form>
  </dialog>
}

type View = { title: string; owner: string; shared_at: string; mine: boolean; chat: string | null; messages: Message[] } | { locked: 'password' | 'signin' | 'not_member' }

/** What a shared link opens. It works without signing in, unless the chat was shared with chosen people. */
export function SharedPage({ token, workspace, sso, signedIn, refresh }: { token: string; workspace?: string | null; sso?: Status['sso']; signedIn: boolean; refresh: () => Promise<void> }) {
  const [data, setData] = useState<View>()
  const [error, setError] = useState('')
  const load = () => api<View>(`/share/${token}`).then(setData, (e: Error) => setError(e.message))
  useEffect(() => { load() }, [token])
  useEffect(() => { if (data && 'title' in data) document.title = `${data.title} · ${NAME}`; return () => { document.title = NAME } }, [data])

  if (error) return <div className={`center ${css.sharegate}`}><Brand art="logo" label={NAME} /><div className={`${css.gatecard} stack`}><h1>This link does not work</h1><p className="muted">{error}</p>{signedIn && <Link to="/" className="btn plain">Go to {NAME}</Link>}</div></div>
  if (!data) return <Loader />
  if ('locked' in data) {
    if (data.locked === 'signin') return <Login workspace={workspace} sso={sso} onDone={refresh} />
    if (data.locked === 'not_member') return <div className={`center ${css.sharegate}`}><Brand art="logo" label={NAME} /><div className={`${css.gatecard} stack`}><span className={css.gateicon} aria-hidden><Icon name="lock" size={20} /></span><h1>This chat wasn't shared with you</h1>
      <p className="muted">Ask the person who sent the link to add you.</p><Link to="/" className="btn plain">Go to {NAME}</Link></div></div>
    return <Unlock token={token} onOpen={load} />
  }
  return <div className={css.sharedpage}>
    <header className={css.sharehead}><Brand art="logo" label={NAME} /><div className="grow"><h1>{data.title}</h1><small>Shared by {data.owner} · {when(data.shared_at)}</small></div>
      {data.mine && data.chat ? <Link to={`/chat/${data.chat}`} className="btn plain small">Open in your chats</Link> : signedIn ? <Link to="/" className="btn plain small">Go to {NAME}</Link> : null}</header>
    <main className={`chat ${css.sharedchat}`}><div className={css.talk}><Transcript messages={data.messages} files={`/api/share/${token}/files`} results={`/share/${token}/results`} /></div></main>
    <footer className={css.sharefoot}><Icon name="eye" size={14} />Read-only. The answers come from {data.owner}'s data in {NAME}.</footer><Copyright className={css.sharecopy} />
  </div>
}

function Unlock({ token, onOpen }: { token: string; onOpen: () => void }) {
  const [password, setPassword] = useState('')
  const act = useAction()
  const open = () => act.run(async () => { await api(`/share/${token}/unlock`, { password }); onOpen() })
  return <div className={`center ${css.sharegate}`}><Brand art="logo" label={NAME} />
    <form className={`${css.gatecard} stack`} onSubmit={(e) => { e.preventDefault(); if (password && !act.busy) open() }}>
      <span className={css.gateicon} aria-hidden><Icon name="lock" size={20} /></span><h1>This chat needs a password</h1>
      <p className="muted">The person who shared it can tell you the password.</p>
      <Field label="Password" type="password" autoFocus autoComplete="off" value={password} onValue={setPassword} />
      <Note>{act.error}</Note>
      <Button type="submit" busy={act.busy} disabled={!password}>Open the chat</Button>
    </form></div>
}

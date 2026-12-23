import { NAME } from './brand'
import { useEffect, useLayoutEffect, useRef, useState, type DragEvent, type ReactNode, type RefObject } from 'react'
import { api, type ChatRow, type Code, type Library, type User } from './api'
import { stop, useStates } from './live'
import { Brand, Button, Copyright, Icon, Link, MAC, Menu, Note, Theme, go, useAction, type IconName } from './ui'
import css from './Sidebar.module.css'

type Props = { user: User; source?: Code; path: string; chat?: string; library?: Library; setLibrary: (l: Library) => void; reload: () => void; open: boolean; slim: boolean; onToggle: () => void; onSearch: () => void; signedOut: () => void }

/** Projects and chats on top, places below them, the account last. */
export function Sidebar({ user, source, path, chat, library, setLibrary, reload, open, slim, onToggle, onSearch, signedOut }: Props) {
  const admin = user.role === 'admin'
  const leave = useAction()
  const nav: [string, string, IconName][] = [['/sources', 'Data sources', 'db'], ...(admin ? [['/reports', 'Reported answers', 'flag'], ['/people', 'People and access', 'people'], ['/engine', 'AI engine', 'spark'], ['/settings', 'Settings', 'gear']] as [string, string, IconName][] : []),
    ...(user.role !== 'viewer' ? [['/developers', 'Developers', 'code']] as [string, string, IconName][] : [])]
  const initials = user.name.split(/\s+/).slice(0, 2).map((w) => w[0]).join('').toUpperCase()
  const toggle = slim ? 'Expand sidebar' : 'Collapse sidebar'
  return (
    <nav aria-label="Main" className={open ? 'open' : undefined}>
      <div className={css.navtop}><Brand art="logo" label={NAME} /><Brand art="mark" /><button type="button" className={css.fold} aria-label={toggle} title={toggle} onClick={onToggle}><Icon name="panel" size={17} /></button></div>
      <Link to="/" className="newchat" title="New chat" aria-label="New chat" aria-current={path === '/' ? 'page' : undefined}><Icon name="plus" /><span className={css.label}>New chat</span></Link>
      <div className="links"><button type="button" className="find" title="Search chats" aria-label="Search chats" onClick={onSearch}><Icon name="search" /><span className={css.label}>Search chats</span><kbd className={css.label}>{MAC ? '⌘' : 'Ctrl '}F</kbd></button>
        {user.role !== 'viewer' && <Link to="/saved" title="Saved questions" aria-label="Saved questions" aria-current={path === '/saved' ? 'page' : undefined}><Icon name="bookmark" /><span className={css.label}>Saved questions</span></Link>}</div>
      <Chats path={path} chat={chat} library={library} setLibrary={setLibrary} reload={reload} />
      <SharedWithMe />
      <div className={`links ${css.foot}`}>{nav.map(([to, label, icon]) => <Link key={to} to={to} title={label} aria-label={label} aria-current={path.startsWith(to) ? 'page' : undefined}><Icon name={icon} /><span className={css.label}>{label}</span>{to === '/reports' && !!library?.reports && <span className={css.badge} aria-label={`${library.reports} waiting`}>{library.reports}</span>}</Link>)}</div>
      <Menu className="full" button={<><span className={css.face} aria-hidden>{initials}</span><span className={`who ${css.label}`}><b>{user.name}</b><small>{user.email}</small></span><span className={`${css.cog} ${css.label}`}><Icon name="gear" /></span><span className="sr">Account and settings</span></>}>
        <small>Signed in as {user.role}</small><Theme /><Button kind="text" onClick={() => go('/account')}><Icon name="user" />Your account</Button>{admin && <Button kind="text" onClick={() => go('/settings')}><Icon name="gear" />Settings</Button>}
        {source?.url && <a className="btn text" href={source.url} target="_blank" rel="noopener noreferrer"><Icon name="code" />Source code<small className={css.version}>{source.version}</small></a>}<Button kind="text" onClick={() => leave.run(async () => { await api('/logout', {}); signedOut() })}><Icon name="out" />Sign out</Button></Menu>
      <Note>{leave.error && `You are still signed in. ${leave.error}`}</Note>
      <Copyright className={css.label} />
    </nav>
  )
}

/** Chats others shared with this person by name. Shown only when there are some. */
function SharedWithMe() {
  const [list, setList] = useState<{ token: string; title: string; owner: string }[]>([])
  useEffect(() => { api<typeof list>('/shared').then(setList, () => {}) }, [])
  if (!list.length) return null
  return <section className={`${css.recent} ${css.sharedlist}`} aria-label="Shared with you"><div className={css.heading}><small>Shared with you</small></div>
    <ul className="chats">{list.map((s) => <li key={s.token}><Link to={`/s/${s.token}`} title={`${s.title}, from ${s.owner}`}><span>{s.title}</span><small className="from">{s.owner.split(' ')[0]}</small></Link></li>)}</ul></section>
}

/** What is being dragged: a chat, or a project when `project` is set, and where it would land. */
type Held = { id: string; over?: string; below?: boolean; project?: boolean }
const LOOSE = 'loose'
const savedClosed = () => { try { return new Set<string>(JSON.parse(localStorage.getItem('closed-projects') ?? '[]')) } catch { return new Set<string>() } }

function Chats({ path, chat, library, setLibrary, reload }: Pick<Props, 'path' | 'chat' | 'library' | 'setLibrary' | 'reload'>) {
  const [held, setHeld] = useState<Held>()
  const [menu, setMenu] = useState<string>()
  const [naming, setNaming] = useState<string>()
  const [closed, setClosed] = useState(savedClosed)
  const [problem, setProblem] = useState('')
  const here = new Map(useStates().split(' ').map((s) => s.split(':') as [string, ChatRow['state']]))
  if (!library) return <div className={css.recent} />
  const { projects, chats } = library
  const failed = (e: Error) => { setProblem(e.message); reload() }
  const inside = (project: string | null) => chats.filter((c) => c.project_id === project)
  const fold = (id: string, shut: boolean) => {
    const next = new Set(closed)
    if (shut) next.add(id); else next.delete(id)
    setClosed(next)
    try { localStorage.setItem('closed-projects', JSON.stringify([...next])) } catch { /* private window */ }
  }

  /** Shows the new place at once; a refusal brings the saved one back. */
  const place = (id: string, project: string | null, before?: string) => {
    if (id === before) return
    const rest = chats.filter((c) => c.id !== id)
    const at = before ? rest.findIndex((c) => c.id === before) : rest.length
    const was = chats.find((c) => c.id === id)!
    const next = [...rest.slice(0, at), { ...was, project_id: project }, ...rest.slice(at)]
    if (was.project_id === project && next.every((c, i) => c.id === chats[i]!.id)) return
    setProblem('')
    setLibrary({ ...library, projects, chats: next })
    api(`/chats/${id}/move`, { before: before ?? null, project }).catch(failed)
  }
  const file = (id: string, project: string | null) => { if (project) fold(project, false); place(id, project, inside(project).find((c) => c.id !== id)?.id) }

  const lower = (e: DragEvent<HTMLElement>) => { const r = e.currentTarget.getBoundingClientRect(); return e.clientY > r.top + r.height / 2 }
  const over = (e: DragEvent<HTMLElement>, id: string, row: boolean, forProject = false) => {
    // A project lands only among projects, and a chat only in a list or on a heading.
    if (!held || !!held.project !== forProject) return
    e.preventDefault()
    e.dataTransfer.dropEffect = 'move'
    const below = row && lower(e)
    if (held.over !== id || held.below !== below) setHeld({ ...held, over: id, below })
  }
  const drop = (e: DragEvent<HTMLElement>, f: (id: string) => void) => { if (!held) return; e.preventDefault(); setHeld(undefined); f(held.id) }
  /** Dropping on a heading files the chat there. */
  const target = (key: string, project: string | null) => ({ onDragEnter: (e: DragEvent<HTMLElement>) => over(e, key, false), onDragOver: (e: DragEvent<HTMLElement>) => over(e, key, false), onDrop: (e: DragEvent<HTMLElement>) => drop(e, (id) => file(id, project)) })

  const copy = (id: string) => { setProblem(''); api<{ id: string }>(`/chats/${id}/copy`, {}).then((c) => { reload(); go(`/chat/${c.id}`) }, failed) }
  const remove = (id: string) => { setProblem(''); stop(id); api(`/chats/${id}`, undefined, 'DELETE').then(() => { reload(); if (id === chat) go('/') }, failed) }
  const create = (name: string) => { setNaming(undefined); setProblem(''); api('/projects', { name }).then(reload, failed) }
  const rename = (id: string, name: string) => { setNaming(undefined); setProblem(''); setLibrary({ ...library, chats, projects: projects.map((p) => (p.id === id ? { ...p, name } : p)) }); api(`/projects/${id}`, { name }, 'PATCH').catch(failed) }
  /** Puts a project before another, or last. Shows the new order at once; a refusal brings the saved one back. */
  const order = (id: string, before?: string) => {
    if (id === before) return
    const rest = projects.filter((p) => p.id !== id)
    const at = before ? rest.findIndex((p) => p.id === before) : rest.length
    const next = [...rest.slice(0, at), projects.find((p) => p.id === id)!, ...rest.slice(at)]
    if (next.every((p, i) => p.id === projects[i]!.id)) return
    setProblem('')
    setLibrary({ ...library, chats, projects: next })
    api(`/projects/${id}/move`, { before: before ?? null }).catch(failed)
  }
  const discard = (id: string) => { setProblem(''); api(`/projects/${id}`, undefined, 'DELETE').then(() => { reload(); if (path === `/project/${id}`) go('/') }, failed) }

  const rows = (project: string | null) => {
    const list = inside(project)
    return list.map((c, i) => <li key={c.id} draggable
      className={[c.id === chat && 'on', held?.id === c.id && css.held, held?.over === c.id && held.id !== c.id && (held.below ? 'below' : 'above')].filter(Boolean).join(' ')}
      onDragStart={(e) => { e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', c.title); setMenu(undefined); setHeld({ id: c.id }) }} onDragEnd={() => setHeld(undefined)}
      onDragEnter={(e) => over(e, c.id, true)} onDragOver={(e) => over(e, c.id, true)}
      // Below a row means above the next one that is not the row being moved.
      onDrop={(e) => { const below = lower(e); drop(e, (id) => place(id, project, below ? list.slice(i + 1).find((x) => x.id !== id)?.id : c.id)) }}>
      <Link to={`/chat/${c.id}`} draggable={false} aria-current={c.id === chat ? 'page' : undefined} title={c.title}><span>{c.title}</span></Link>
      <State of={here.get(c.id) ?? c.state} unread={!!c.unread && c.id !== chat} />
      <ChatMenu c={c} projects={projects} open={menu === c.id} setOpen={(o) => setMenu(o ? c.id : undefined)} file={(p) => file(c.id, p)} copy={() => copy(c.id)} remove={() => remove(c.id)}
        up={i > 0 ? () => place(c.id, project, list[i - 1]!.id) : undefined} down={i < list.length - 1 ? () => place(c.id, project, list[i + 2]?.id) : undefined} />
    </li>)
  }

  /** A project's heading takes a chat dropped on it, and can itself be dragged among the projects. */
  const head = (p: Library['projects'][number], i: number) => ({
    draggable: naming !== p.id,
    onDragStart: (e: DragEvent<HTMLElement>) => { e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', p.name); setMenu(undefined); setHeld({ id: p.id, project: true }) },
    onDragEnd: () => setHeld(undefined),
    onDragEnter: (e: DragEvent<HTMLElement>) => (held?.project ? over(e, p.id, true, true) : over(e, p.id, false)),
    onDragOver: (e: DragEvent<HTMLElement>) => (held?.project ? over(e, p.id, true, true) : over(e, p.id, false)),
    onDrop: (e: DragEvent<HTMLElement>) => {
      if (!held?.project) { drop(e, (id) => file(id, p.id)); return }
      // Below a heading means above the next project that is not the one being moved.
      const below = lower(e)
      drop(e, (id) => order(id, below ? projects.slice(i + 1).find((x) => x.id !== id)?.id : p.id))
    },
  })

  const loose = inside(null)
  const grouped = projects.length > 0 || naming === 'new'
  const newProject = <button type="button" className="more" aria-label="New project" title="New project" onClick={() => setNaming('new')}><Icon name="folderAdd" /></button>
  return <div className={css.recent}>
    {grouped && <section aria-label="Projects" className="projects">
      <div className={css.heading}><small>Projects</small>{newProject}</div>
      {naming === 'new' && <NameBox value="" onSave={create} onCancel={() => setNaming(undefined)} />}
      {projects.map((p, i) => {
        const shut = closed.has(p.id)
        const list = inside(p.id)
        const line = held?.project && held.over === p.id && held.id !== p.id ? (held.below ? ' below' : ' above') : ''
        return <section key={p.id} aria-label={p.name} className={`project${!held?.project && held?.over === p.id ? ` ${css.into}` : ''}${held?.project && held.id === p.id ? ` ${css.held}` : ''}`}>
          {naming === p.id ? <NameBox value={p.name} onSave={(n) => rename(p.id, n)} onCancel={() => setNaming(undefined)} /> :
            <div className={`${css.phead}${path === `/project/${p.id}` ? ' on' : ''}${line}`} {...head(p, i)}>
              <button type="button" className="pname" aria-expanded={!shut} title={p.name} onClick={() => fold(p.id, !shut)}><span>{p.name}</span><Icon name="chev" size={13} />{shut && list.length > 0 && <small>{list.length}</small>}</button>
              <Link to={`/project/${p.id}`} draggable={false} className="more" aria-label={`New chat in ${p.name}`} title="New chat in this project"><Icon name="plus" /></Link>
              <ProjectMenu name={p.name} open={menu === p.id} setOpen={(o) => setMenu(o ? p.id : undefined)} rename={() => setNaming(p.id)} remove={() => discard(p.id)}
                up={i > 0 ? () => order(p.id, projects[i - 1]!.id) : undefined} down={i < projects.length - 1 ? () => order(p.id, projects[i + 2]?.id) : undefined} />
            </div>}
          {!shut && <ul className="chats">{list.length ? rows(p.id) : <li className={css.hint} {...target(p.id, p.id)}>{chats.length ? 'Drag a chat here' : 'Nothing in here yet'}</li>}</ul>}
        </section>
      })}
    </section>}
    {/* Chats not in a project come last. Being last, the section fills the rest of the list, so a chat can be dropped anywhere below. */}
    <section aria-label="Chats" className={css.alone}><div className={`${css.heading} ${held?.over === LOOSE ? css.into : ''}`} {...target(LOOSE, null)}><small>Chats</small>{!grouped && newProject}</div>
      {chats.length === 0 ? <div className="none"><span><Icon name="chat" size={18} /></span><b>No chats yet</b><p>Ask your first question and the conversation will be saved here.</p></div>
        : loose.length === 0 ? <ul className="chats"><li className={css.hint} {...target(LOOSE, null)}>All your chats are in projects</li></ul>
          : <ul className="chats">{rows(null)}</ul>}</section>
    <Note>{problem}</Note>
  </div>
}

const STATES = { busy: 'Answering', done: 'New answer', stopped: 'Stopped before the answer was finished' }
/** A dot only while answering (a grey pulse), or for an answer not yet seen. A read chat has none. */
const State = ({ of, unread }: { of: ChatRow['state']; unread: boolean }) => of === 'busy' || unread
  ? <i className={`state ${of}`} role="img" aria-label={STATES[of]} title={STATES[of]} /> : <i className={`state ${css.quiet}`} aria-hidden />

function NameBox({ value, onSave, onCancel }: { value: string; onSave: (n: string) => void; onCancel: () => void }) {
  // Enter and Escape remove the box, which also blurs it, so only the first of them counts.
  const done = useRef(false)
  const end = (text: string, save: boolean) => {
    if (done.current) return
    done.current = true
    const n = text.trim().replace(/\s+/g, ' ')
    if (save && n && n !== value) onSave(n); else onCancel()
  }
  return <div className={css.namebox}><Icon name="folder" /><input aria-label="Project name" placeholder="Project name" defaultValue={value} maxLength={60} autoFocus onFocus={(e) => e.target.select()} onBlur={(e) => end(e.target.value, true)}
    onKeyDown={(e) => { if (e.nativeEvent.isComposing) return; if (e.key === 'Enter') end(e.currentTarget.value, true); if (e.key === 'Escape') { e.stopPropagation(); end('', false) } }} /></div>
}

type MenuProps = { open: boolean; setOpen: (o: boolean) => void }
function ChatMenu({ c, projects, open, setOpen, up, down, copy, remove, file }: MenuProps & { c: ChatRow; projects: Library['projects']; up?: () => void; down?: () => void; copy: () => void; remove: () => void; file: (p: string | null) => void }) {
  const [view, setView] = useState('')
  const item = (icon: IconName, label: string, f?: () => void) => <Button key={label} kind="text" disabled={!f} onClick={() => { setOpen(false); f?.() }}><Icon name={icon} /><span>{label}</span></Button>
  return <RowMenu label={`Actions for ${c.title}`} open={open} setOpen={(o) => { setView(''); setOpen(o) }} view={view}>
    {view === 'sure' ? <Sure ask="Delete this chat for good?" yes={() => { setOpen(false); remove() }} no={() => setOpen(false)} />
      : view === 'file' ? <><small>Move to</small>{projects.filter((p) => p.id !== c.project_id).map((p) => <Button key={p.id} kind="text" onClick={() => { setOpen(false); file(p.id) }}><Icon name="folder" /><span>{p.name}</span></Button>)}{c.project_id && item('chat', 'No project', () => file(null))}</>
        : <>{(projects.length > 1 || (projects.length === 1 && !c.project_id) || c.project_id) && <Button key="file" kind="text" onClick={() => setView('file')}><Icon name="folder" />Move to project</Button>}
          {item('copy', 'Copy to new chat', copy)}{item('up', 'Move up', up)}{item('low', 'Move down', down)}<Button key="trash" kind="text" onClick={() => setView('sure')}><Icon name="trash" />Delete</Button></>}</RowMenu>
}
function ProjectMenu({ name, open, setOpen, rename, remove, up, down }: MenuProps & { name: string; rename: () => void; remove: () => void; up?: () => void; down?: () => void }) {
  const [view, setView] = useState('')
  const item = (icon: IconName, label: string, f?: () => void) => <Button key={label} kind="text" disabled={!f} onClick={() => { setOpen(false); f?.() }}><Icon name={icon} /><span>{label}</span></Button>
  return <RowMenu label={`Actions for ${name}`} open={open} setOpen={(o) => { setView(''); setOpen(o) }} view={view}>
    {view ? <Sure ask="Delete this project? Its chats are kept." yes={() => { setOpen(false); remove() }} no={() => setOpen(false)} />
      : <>{item('pen', 'Rename', rename)}{(up || down) && <>{item('up', 'Move up', up)}{item('low', 'Move down', down)}</>}<Button key="trash" kind="text" onClick={() => setView('sure')}><Icon name="trash" />Delete</Button></>}</RowMenu>
}
const Sure = ({ ask, yes, no }: { ask: string; yes: () => void; no: () => void }) => <><p>{ask}</p><Button key="yes" kind="danger" onClick={yes}>Delete</Button><Button key="no" kind="text" onClick={no}>Cancel</Button></>

function RowMenu({ label, open, setOpen, view, children }: MenuProps & { label: string; view: string; children: ReactNode }) {
  const button = useRef<HTMLButtonElement>(null)
  return <><button type="button" ref={button} className="more" aria-label={label} aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="more" /></button>
    {open && <Panel button={button} view={view} close={() => setOpen(false)}>{children}</Panel>}</>
}
/** Sits in the browser's top layer, so neither the scrolling list nor the glass can clip it. */
function Panel({ button, view, close, children }: { button: RefObject<HTMLButtonElement | null>; view: string; close: () => void; children: ReactNode }) {
  const panel = useRef<HTMLDivElement>(null)
  const shut = useRef(close)
  shut.current = close
  useLayoutEffect(() => {
    const p = panel.current!
    const r = button.current!.getBoundingClientRect()
    if (!p.matches(':popover-open')) p.showPopover()
    p.style.left = `${Math.max(8, Math.min(r.left, innerWidth - p.offsetWidth - 8))}px`
    p.style.top = `${Math.max(8, Math.min(r.bottom + 4, innerHeight - p.offsetHeight - 8))}px`
    p.querySelector('button')?.focus()
  }, [view, button])
  useEffect(() => {
    const away = (e: Event) => { if (!panel.current?.contains(e.target as Node) && !button.current?.contains(e.target as Node)) shut.current() }
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); shut.current(); button.current?.focus() } }
    const resize = () => shut.current()
    addEventListener('pointerdown', away)
    addEventListener('keydown', key, true)
    addEventListener('scroll', away, true)
    addEventListener('resize', resize)
    return () => { removeEventListener('pointerdown', away); removeEventListener('keydown', key, true); removeEventListener('scroll', away, true); removeEventListener('resize', resize) }
  }, [button])
  return <div ref={panel} popover="manual" className="pop at">{children}</div>
}

import { NAME } from './brand'
import '@fontsource-variable/schibsted-grotesk'
// Shared styles first, so each page's own module comes after them and wins a tie, as it did inside one file.
import './styles.css'
import { Suspense, lazy, useCallback, useEffect, useState, type ComponentType } from 'react'
import { createRoot } from 'react-dom/client'
import { api, type Code, type Library, type Status, type User } from './api'
import { ChatPage } from './Chat'
import { ChoosePassword, Forgot, Invite, Login, Reset } from './Login'
import { listen, stopAll } from './live'
import { SharedPage } from './Share'
import { Sidebar } from './Sidebar'
import { Brand, Icon, Link, Loader, MAC, Note, Safe, Skeleton, go, usePath } from './ui'

/** Pages that are not the chat load the first time they are opened, so signing in and asking stay quick. */
function later<M, K extends keyof M>(load: () => Promise<M>, name: K) {
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  return lazy(() => load().then((m) => ({ default: m[name] as ComponentType<any> })))
}
const Developers = later(() => import('./Developers'), 'Developers')
const Authorize = later(() => import('./Developers'), 'Authorize')
const Engine = later(() => import('./Engine'), 'Engine')
const People = later(() => import('./People'), 'People')
const Account = later(() => import('./People'), 'Account')
const Settings = later(() => import('./Settings'), 'Settings')
const Search = later(() => import('./Search'), 'Search')
const Setup = later(() => import('./Setup'), 'Setup')
const Saved = later(() => import('./Saved'), 'Saved')
const Reports = later(() => import('./Reports'), 'Reports')
const Sources = later(() => import('./Sources'), 'Sources')
const SourcePage = later(() => import('./Sources'), 'SourcePage')
const AddSource = later(() => import('./Sources'), 'AddSource')

function App() {
  const [status, setStatus] = useState<Status>()
  const [error, setError] = useState('')
  const path = usePath()
  const refresh = useCallback(() => api<Status>('/status').then((s) => { setStatus(s); setError('') }, (e: Error) => setError(e.message)), [])
  const [later, setLater] = useState(() => { try { return sessionStorage.getItem('password-later') === '1' } catch { return false } })
  useEffect(() => { refresh() }, [refresh])

  if (error) return <div className="center"><Note>{error}</Note><button className="btn plain" onClick={refresh}>Try again</button></div>
  if (!status) return <Loader />
  const { user, setup } = status
  if (path === '/invite') return <Invite sso={status.sso} onDone={async () => { await refresh(); go('/') }} />
  if (path === '/reset') return <Reset onDone={async () => { go('/'); await refresh() }} />
  // A shared chat opens on its own page, signed in or not.
  const shared = path.match(/^\/s\/([A-Za-z0-9_-]{20,64})$/)?.[1]
  if (shared && status.has_admin) return <SharedPage key={`${shared}:${user?.id ?? ''}`} token={shared} workspace={status.workspace} sso={status.sso} signedIn={!!user} refresh={refresh} />
  if (!status.has_admin || (user && setup && !setup.done)) return <Suspense fallback={<Loader />}><Setup status={status} refresh={refresh} /></Suspense>
  if (!user) return path === '/forgot' ? <Forgot /> : <Login workspace={status.workspace} sso={status.sso} onDone={refresh} />
  // An AI app sent the person here to approve it; once signed in, that comes first.
  if (path === '/oauth/authorize') return <Suspense fallback={<Loader />}><Authorize user={user} workspace={status.workspace} signedOut={refresh} /></Suspense>
  if (user.choose_password && !later && path !== '/account') return <ChoosePassword email={user.email} onDone={refresh} onLater={() => { try { sessionStorage.setItem('password-later', '1') } catch { /* private window */ } setLater(true) }} />
  return <Shell user={user} path={path} source={status.source} signedOut={refresh} />
}

function Shell({ user, path, source, signedOut }: { user: User; path: string; source?: Code; signedOut: () => Promise<void> }) {
  const admin = user.role === 'admin'
  const [library, setLibrary] = useState<Library>()
  const loadChats = useCallback(() => { api<Library>('/chats').then(setLibrary, () => {}) }, [])
  useEffect(loadChats, [loadChats])
  useEffect(() => stopAll, [])
  // The server says when an answer starts or finishes, even in another window, and the side menu updates.
  useEffect(() => listen(loadChats), [loadChats])
  const id = path.match(/^\/sources\/([0-9a-f-]{36})$/)?.[1]
  const brand = path.match(/^\/sources\/new\/([a-z0-9-]{1,40})$/)?.[1]
  const chat = path.match(/^\/chat\/([0-9a-f-]{36})$/)?.[1]
  const project = library?.projects.find((p) => path === `/project/${p.id}`)
  const page = path === '/people' && admin ? <People me={user} />
    : path === '/account' ? <Account me={user} onChanged={signedOut} />
    : path === '/saved' && user.role !== 'viewer' ? <Saved />
    : (path === '/reports' || path.startsWith('/reports/')) && admin ? <Reports path={path} />
    : path === '/engine' && admin ? <Engine />
    : (path === '/settings' || path.startsWith('/settings/')) && admin ? <Settings path={path} />
    : (path === '/developers' || path.startsWith('/developers/')) && user.role !== 'viewer' ? <Developers me={user} path={path} />
    : (path === '/sources/new' || brand) && admin ? <AddSource key={brand ?? ''} brandId={brand} />
    : id ? <SourcePage id={id} admin={admin} />
    : path === '/sources' ? <Sources admin={admin} /> : null
  const [open, setOpen] = useState(false)
  const [slim, setSlim] = useState(() => { try { return localStorage.getItem('sidebar') === 'slim' } catch { return false } })
  const [searching, setSearching] = useState(false)
  useEffect(() => setOpen(false), [path])
  useEffect(() => {
    // Takes the place of the browser's find. Pressed again with search open, the browser's own one comes up.
    const key = (e: KeyboardEvent) => { if ((MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'f' && !document.querySelector('dialog.search')) { e.preventDefault(); setSearching(true) } }
    addEventListener('keydown', key)
    return () => removeEventListener('keydown', key)
  }, [])
  const toggle = () => {
    // On a phone the sidebar is a drawer, so the same button closes it.
    if (open) { setOpen(false); return }
    setSlim(!slim)
    try { localStorage.setItem('sidebar', slim ? 'wide' : 'slim') } catch { /* private window */ }
  }
  return (
    <div className={slim ? 'shell slim' : 'shell'} onKeyDown={(e) => { if (e.key === 'Escape') setOpen(false) }}>
      <div className="bar"><button className="btn text" aria-label="Menu" aria-expanded={open} onClick={() => setOpen(true)}><Icon name="menu" size={18} /></button><Brand art="logo" label={NAME} /><Link to="/" className="btn text" aria-label="New chat"><Icon name="plus" size={18} /></Link></div>
      {open && <div className="shade" onClick={() => setOpen(false)} />}
      <Sidebar user={user} source={source} path={path} chat={chat} library={library} setLibrary={setLibrary} reload={loadChats} open={open} slim={slim} onToggle={toggle} onSearch={() => { setOpen(false); setSearching(true) }} signedOut={signedOut} />
      {searching && <Suspense fallback={null}><Search library={library} onClose={() => setSearching(false)} /></Suspense>}
      {page ? <main key={path} className="up"><Safe><Suspense fallback={<Skeleton kind="page" />}>{page}</Suspense></Safe></main> : <ChatPage id={chat} project={project} user={user} onChange={loadChats} />}
    </div>
  )
}

createRoot(document.getElementById('root')!).render(<Safe><App /></Safe>)

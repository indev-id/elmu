import { NAME } from './brand'
import { useEffect, useState, type FormEvent, type ReactNode } from 'react'
import { api, type Status } from './api'
import { BRANDS, BrandLogo, type BrandDef } from './catalog'
import { Head, Split } from './Login'
import { SourceForm } from './SourceForm'
import { EffortPick, Logo, PRESETS, short, type Effort, type Preset } from './providers'
import { SampleData, SourceGallery } from './Sources'
import { Button, Field, Icon, Note, Pick, Select, Tick, go, useAction } from './ui'
import css from './Login.module.css'

const STEPS: [string, string][] = [['Your account', `Who runs ${NAME}`], ['Your workspace', 'Its name and what you do'], ['AI model', 'The AI that answers'], ['First source', 'Something to read, optional']]

/** One question at a time. Picks up where it was left: every finished step is already saved on the server. */
export function Setup({ status, refresh }: { status: Status; refresh: () => Promise<void> }) {
  const [step, setStep] = useState(() => (!status.user ? 0 : !status.workspace ? 1 : !status.setup?.ai ? 2 : !status.setup.sources ? 3 : 4))
  const [name, setName] = useState(status.user?.name ?? '')
  const next = () => setStep((s) => s + 1)
  const back = step > 1 && step < 4 ? () => setStep(step - 1) : undefined
  const eyebrow = `${step + 1} of 4 · ${STEPS[step]?.[0]}`
  const trail = <ol className={`glass ${css.trail}`}>{STEPS.map(([t, sub], i) => <li key={t} className={i < step ? 'done' : i === step ? 'on' : ''} aria-current={i === step ? 'step' : undefined}>
    <span className="num">{i < step ? <Icon name="check" size={13} /> : i + 1}</span><span><b>{t}</b><small>{sub}</small></span></li>)}</ol>
  return <Split className={css.onboard} side={trail}><div key={step} className="pane up">
    {step === 0 && <Account eyebrow={eyebrow} named={setName} next={async () => { await refresh(); next() }} />}
    {step === 1 && <Workspace eyebrow={eyebrow} next={next} />}
    {step === 2 && <><Head eyebrow={eyebrow} title="Which AI should answer questions?" sub="Keys are encrypted before they are stored. You can add more providers later." /><Model next={next} after={back && <BackButton onClick={back} />} /></>}
    {step === 3 && <FirstSource eyebrow={eyebrow} next={next} back={back} />}
    {step === 4 && <Ready name={name} done={async () => { await api('/setup/finish', {}); go('/'); await refresh() }} />}
  </div></Split>
}

/** A question with a Continue button. Enter answers it. */
function Ask({ eyebrow, title, sub, onAnswer, busy, error, action = 'Continue', back, extra, children }: {
  eyebrow: string; title: ReactNode; sub?: ReactNode; onAnswer: () => void; busy?: boolean; error?: string; action?: string; back?: () => void; extra?: ReactNode; children: ReactNode }) {
  return <form className={`${css['ask-one']} stack wide-gap`} onSubmit={(e) => { e.preventDefault(); onAnswer() }}>
    <Head eyebrow={eyebrow} title={title} sub={sub} />{children}<Note>{error}</Note>
    <div className="row"><Button type="submit" busy={busy}>{action}<Icon name="arrow" size={15} /></Button>{back && <BackButton onClick={back} />}{extra}</div>
  </form>
}

const BackButton = ({ onClick }: { onClick: () => void }) => <Button kind="text" onClick={onClick}>Back</Button>

function Account({ eyebrow, named, next }: { eyebrow: string; named: (n: string) => void; next: () => Promise<void> }) {
  const [given] = useState(location.hash.slice(1))
  const asks = [...(given ? [] : ['code' as const]), 'name' as const, 'email' as const, 'password' as const]
  const [i, setI] = useState(0)
  const [f, setF] = useState({ code: given, name: '', email: '', password: '' })
  const on = (k: keyof typeof f) => (v: string) => setF({ ...f, [k]: v })
  const { busy, error, run, setError } = useAction()
  const at = asks[i]!
  const first = f.name.trim().split(/\s+/)[0]
  const answer = () => {
    setError('')
    if (i < asks.length - 1) return setI(i + 1)
    run(async () => { await api('/setup/admin', f); history.replaceState(null, '', '/setup'); named(f.name.trim()); await next() })
  }
  const q = { eyebrow, onAnswer: answer, busy, error, back: i > 0 ? () => { setError(''); setI(i - 1) } : undefined }
  return <div key={at} className="up">
    {at === 'code' && <Ask {...q} title="Paste your setup code" sub={`${NAME} prints a setup link in its log when it starts. Open that link, or paste the part after the #.`}>
      <Field hideLabel label="Setup code" mono required autoFocus autoComplete="off" placeholder="e.g. Xk4pQ9wLm2Tz7bNa" value={f.code} onValue={on('code')} /></Ask>}
    {at === 'name' && <Ask {...q} title="First, what should we call you?" sub="This first account is the admin. It stays on your server.">
      <Field hideLabel label="Your name" autoComplete="name" required autoFocus maxLength={80} placeholder="e.g. Alex Morgan" value={f.name} onValue={on('name')} /></Ask>}
    {at === 'email' && <Ask {...q} title={<>Nice to meet you, {first}. What’s your work email?</>} sub={`You sign in with it. ${NAME} never sends you mail.`}>
      <Field hideLabel label="Work email" type="email" autoComplete="username" required autoFocus placeholder="e.g. alex@company.com" value={f.email} onValue={on('email')} /></Ask>}
    {at === 'password' && <Ask {...q} title="Choose a password" sub={`At least 12 characters, or let ${NAME} make a strong one.`} action="Create my account">
      <input className="sr" type="email" autoComplete="username" value={f.email} readOnly tabIndex={-1} aria-hidden />
      <Field label="Password" type="password" generate autoComplete="new-password" required minLength={12} autoFocus value={f.password} onValue={on('password')} /></Ask>}
  </div>
}

function Workspace({ eyebrow, next }: { eyebrow: string; next: () => void }) {
  const [i, setI] = useState(0)
  const [w, setW] = useState({ name: '', about: '' })
  const { busy, error, run } = useAction()
  // Filled in again after Back.
  useEffect(() => { api<typeof w>('/workspace').then((v) => v.name && setW(v), () => {}) }, [])
  const save = (about: string) => run(async () => { await api('/workspace', { ...w, about }, 'PUT'); next() })
  return <div key={i} className="up">
    {i === 0 ? <Ask eyebrow={eyebrow} onAnswer={() => setI(1)} title="What’s your workspace called?" sub="Usually your company or team. People see it when they sign in.">
        <Field hideLabel label="Workspace name" required autoFocus maxLength={80} placeholder="e.g. Lumen Coffee" value={w.name} onValue={(name) => setW({ ...w, name })} /></Ask>
      : <Ask eyebrow={eyebrow} onAnswer={() => save(w.about)} busy={busy} error={error} back={() => setI(0)} title={<>What does {w.name.trim()} do?</>}
          sub="A sentence or two helps the AI read your data the right way. You can skip this." extra={<Button kind="text" disabled={busy} onClick={() => save('')}>Skip</Button>}>
        <div className="field"><label className="sr" htmlFor="about">What the workspace does</label>
          <textarea id="about" rows={3} maxLength={600} autoFocus value={w.about} placeholder="e.g. We roast coffee and sell it online and in three cafés. Prices are in rupiah."
            onChange={(e) => setW({ ...w, about: e.target.value })} onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); e.currentTarget.form?.requestSubmit() } }} />
          <small>Shift + Enter starts a new line.</small></div></Ask>}
  </div>
}

/** Picks a provider, finds its models with the key, then tests and saves one. */
export function Model({ next, action = 'Test and continue', offerPrimary, after, onBusy }: { next: () => void | Promise<void>; action?: string; offerPrimary?: boolean; after?: ReactNode; onBusy?: (busy: boolean) => void }) {
  const [on, setOn] = useState(PRESETS[0]!)
  const [key, setKey] = useState('')
  const [url, setUrl] = useState('')
  const [found, setFound] = useState<string[]>()
  const [model, setModel] = useState('')
  const [effort, setEffort] = useState<Effort>('medium')
  const [primary, setPrimary] = useState(!offerPrimary)
  const { busy, error, run, setError } = useAction()
  useEffect(() => onBusy?.(busy), [busy])
  const reset = () => { setFound(undefined); setError('') }
  const pick = (p: Preset) => { setOn(p); setKey(''); setUrl(p.kind === 'ollama' ? 'http://host.docker.internal:11434' : p.url ?? ''); reset() }
  const ownServer = on.kind === 'ollama' || on.id === 'other'
  const body = { kind: on.kind, key: key || null, base_url: url || null }
  const submit = (e: FormEvent) => {
    e.preventDefault()
    run(async () => {
      if (found) { await api('/ai', { ...body, model, effort, primary }); return next() }
      const r = await api<{ models: string[]; suggested: string | null }>('/ai/models', body)
      setFound(r.models)
      setModel(r.suggested ?? '')
    })
  }
  return <><div className={`picks ${css.brands}`}>{PRESETS.map((p) => <Pick key={p.id} on={on === p} onPick={() => pick(p)} title={p.name} sub={p.sub} art={<Logo of={p} />} />)}</div>
    <form className="stack" onSubmit={submit}>
      {ownServer && <Field label="Server address" mono required type="url" value={url} onValue={(v) => { setUrl(v); reset() }} placeholder="e.g. https://ai.example.com/v1"
        help={on.kind === 'ollama' ? `host.docker.internal is the machine ${NAME}’s container runs on.` : 'The address that ends before /chat/completions.'} />}
      {on.kind !== 'ollama' && <Field label={ownServer ? 'API key, if it needs one' : `${on.name} API key`} type="password" autoComplete="off" required={!ownServer} placeholder={on.hint ? `e.g. ${on.hint}…` : undefined} value={key} onValue={(v) => { setKey(v); reset() }} />}
      {found && <div className="up stack"><Select label="Model" value={model} onValue={setModel} options={found.map((m) => [m, short(m)])} />
        <div className="field"><label>Effort</label><div><EffortPick label="Effort" value={effort} onValue={setEffort} /></div><small>How hard the model thinks. Medium suits most questions.</small></div>
        {offerPrimary && <Tick checked={primary} onChange={setPrimary}>Make it the primary one</Tick>}</div>}
      <Note>{error}</Note>
      <div className="row"><Button type="submit" busy={busy}>{found ? action : 'Find models'}</Button>{after}{found && <small>Sends one short test message.</small>}</div>
    </form></>
}

/** Sample data first, then any kind of source from the gallery. Once one is picked, only its form shows. */
function FirstSource({ eyebrow, next, back }: { eyebrow: string; next: () => void; back?: () => void }) {
  const [brand, setBrand] = useState<BrandDef>()
  const sample = BRANDS[0]!
  const skip = <Button kind="text" onClick={next}>Skip for now</Button>
  if (brand) return <><Head eyebrow={eyebrow} title={brand.kind === 'sample' ? 'Add the sample company' : `Connect ${brand.name}`} sub={brand.kind === 'sample' ? 'A made-up coffee company, kept apart from your own data.' : `${NAME} checks the login before it saves anything, and turns down one that can write.`} />
    <div className="chosen"><BrandLogo of={brand} /><span><b>{brand.name}</b><small>{brand.sub}</small></span><Button kind="text" className="btn text small" onClick={() => setBrand(undefined)}>Change</Button></div>
    {brand.kind === 'sample' ? <SampleData onSaved={next} after={<><BackButton onClick={() => setBrand(undefined)} />{skip}</>} />
      : <SourceForm key={brand.id} brand={brand} onSaved={next} after={<><BackButton onClick={() => setBrand(undefined)} />{skip}</>} />}</>
  return <><Head eyebrow={eyebrow} title={`What should ${NAME} read first?`} sub={`One source is enough to start. ${NAME} only ever reads, and you can skip this for now.`} />
    <button type="button" className="trysample pick-sample" onClick={() => setBrand(sample)}><BrandLogo of={sample} /><span className="grow"><b>Try the sample company</b><small>Ask questions straight away, no login needed</small></span><Icon name="arrow" size={16} /></button>
    <div className="or"><span>or connect your own</span></div>
    <SourceGallery compact onPick={setBrand} />
    <div className="row">{back && <BackButton onClick={back} />}{skip}</div></>
}

function Ready({ name, done }: { name: string; done: () => Promise<void> }) {
  const { busy, error, run } = useAction()
  const first = name.trim().split(/\s+/)[0]
  return <><Head title={first ? `You’re all set, ${first}` : 'You’re all set'} sub="Invite your team any time from People and access. Anything you skipped is waiting in the side menu." />
    <Note>{error}</Note><div><Button busy={busy} onClick={() => run(done)}>Ask your first question<Icon name="arrow" size={15} /></Button></div></>
}
